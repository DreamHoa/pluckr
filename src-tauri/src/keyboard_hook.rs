//! 低级键盘钩子（只在 Windows）。只在两种时候装上，其余时间完全不监听键盘：
//! ① 设置页录入快捷键的那几秒：吞掉全部按键（Alt+Space、Win+键 也不会弹系统菜单 / 开始菜单），录到的组合发给设置窗口；
//! ② 有勾了「强制接管」的快捷键：只吞这几个组合，其它按键原样放行。
//! 钩子回调在每次按键时被调用，超时会被系统摘掉，所以回调里只做整数比较和查一张小表，真正的活丢给处理线程。

use crate::keys;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL,
    VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

/// 录入时多久没按键就自动结束
const RECORD_TIMEOUT: Duration = Duration::from_secs(10);
/// 不对应任何功能的键码，补发它让系统以为 Alt / Win 和别的键一起按过，松开时就不弹菜单栏 / 开始菜单
const VK_DUMMY: u16 = 0xFF;
/// 本软件自己模拟的按键带这个标记，钩子据此跳过（别的程序模拟的按键照常处理，例如远程控制软件转发的）
const OWN_MARK: usize = 0x5748_4B42;

enum Event {
    /// 录入中按下 / 松开了修饰键（显示给用户，也说明钩子收得到按键）
    Progress(u8),
    Recorded(String),
    Cancelled,
    Forced(u32),
    Refresh,
}

static TX: OnceLock<Sender<Event>> = OnceLock::new();
/// 钩子线程编号；0 = 没装
static HOOK_THREAD: Mutex<u32> = Mutex::new(0);
/// 回调最后一次被调用时那个按键的时间：钩子自检用（见 win_hook.rs）
static SEEN: AtomicU32 = AtomicU32::new(0);
static RECORDING: AtomicBool = AtomicBool::new(false);
/// 这次录入到什么时候自动结束（每次按键往后推）
static DEADLINE: Mutex<Option<Instant>> = Mutex::new(None);
/// 录入期间自己记的修饰键状态（按键都被吞了，系统的状态不可靠）
static REC_MODS: AtomicU8 = AtomicU8::new(0);
/// 「按下」被吞掉的键，它的「抬起」也要吞，否则系统会以为键还按着、或者弹出开始菜单
static SWALLOWED: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// 强制接管表：(修饰键位, 虚拟键码, 快捷键编号)
static FORCED: Mutex<Vec<(u8, u16, u32)>> = Mutex::new(Vec::new());
/// 正被强制接管按着的主键：吞掉它按住时的重复和抬起
static ACTIVE_VK: AtomicU16 = AtomicU16::new(0);

/// 程序启动时调一次：起处理线程。钩子本身按需装卸
pub fn start(app: AppHandle) {
    let (tx, rx) = channel();
    if TX.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || loop {
        let deadline = if RECORDING.load(Relaxed) { *DEADLINE.lock().unwrap() } else { None };
        let event = match deadline {
            Some(d) => match rx.recv_timeout(d.saturating_duration_since(Instant::now())) {
                Ok(e) => e,
                // 期间可能开始了新的一次录入（期限被推后了），回到循环开头重新算
                Err(RecvTimeoutError::Timeout) if Some(d) != *DEADLINE.lock().unwrap() => Event::Refresh,
                Err(RecvTimeoutError::Timeout) => {
                    crate::log!(Info, "录入超时（{} 秒没按键）", RECORD_TIMEOUT.as_secs());
                    Event::Cancelled
                }
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(e) => e,
                Err(_) => return,
            },
        };
        match event {
            Event::Progress(mods) => {
                extend_deadline();
                let text = keys::modifier_names(mods);
                crate::log!(Debug, "录入中，按着的修饰键：{text:?}");
                let _ = app.emit_to("settings", "shortcut-recording", text);
            }
            Event::Recorded(combo) => finish_recording(&app, Some(combo)),
            Event::Cancelled => finish_recording(&app, None),
            Event::Forced(id) => {
                crate::log!(Info, "强制接管命中，快捷键编号 {id}");
                crate::run_shortcut(&app, id)
            }
            Event::Refresh => {}
        }
        let _ = refresh();
    });
}

fn extend_deadline() {
    *DEADLINE.lock().unwrap() = Some(Instant::now() + RECORD_TIMEOUT);
}

/// 开始录入：装上钩子。装不上返回原因（设置页会显示，并退回网页自己听按键）
pub fn start_recording() -> Result<(), String> {
    REC_MODS.store(0, Relaxed);
    extend_deadline();
    RECORDING.store(true, Relaxed);
    crate::log!(Info, "开始录入快捷键");
    if let Err(e) = refresh() {
        RECORDING.store(false, Relaxed);
        crate::log!(Error, "录入时装键盘钩子失败：{e}");
        return Err(crate::tr!("无法录制按键，可能被安全软件拦截：{e}", "Can't record keys. Security software may be blocking it: {e}"));
    }
    send(Event::Refresh); // 让处理线程开始计时
    Ok(())
}

/// 设置页主动结束录入（点别处等），不再发结果
pub fn stop_recording() {
    if RECORDING.swap(false, Relaxed) {
        crate::log!(Info, "设置页结束录入（没录到）");
        let _ = refresh();
    }
}

/// 换掉强制接管表，按需要装、卸钩子。装不上返回原因；表留着，之后再有录入或改设置时会再装一次，装上就生效
pub fn set_forced(table: Vec<(u8, u16, u32)>) -> Result<(), String> {
    crate::log!(Debug, "强制接管表：{table:?}（修饰键位, 键码, 快捷键编号）");
    *FORCED.lock().unwrap() = table;
    refresh()
}

/// 录到组合或取消：告诉设置窗口（None = 取消）。只发第一次
fn finish_recording(app: &AppHandle, combo: Option<String>) {
    if RECORDING.swap(false, Relaxed) {
        crate::log!(Info, "录入结果：{combo:?}");
        let _ = app.emit_to("settings", "shortcut-recorded", combo);
    }
}

/// 按现在的需要装上或卸下钩子。需不需要在拿到 HOOK_THREAD 以后才算：先算好再等锁的话，等的时候别处刚写进新的接管表，
/// 钩子仍会按旧的「不需要」被卸掉。锁的先后固定是 HOOK_THREAD → FORCED（别处拿 FORCED 时都不再等 HOOK_THREAD）
fn refresh() -> Result<(), String> {
    let mut tid = HOOK_THREAD.lock().unwrap();
    let need = RECORDING.load(Relaxed)
        || !FORCED.lock().unwrap().is_empty()
        || SWALLOWED.iter().any(|b| b.load(Relaxed));
    if need && *tid == 0 {
        *tid = crate::win_hook::install(WH_KEYBOARD_LL, hook_proc, &SEEN)?;
        crate::log!(Info, "键盘钩子装上（线程 {}，录入中 {}）", *tid, RECORDING.load(Relaxed));
    } else if !need && *tid != 0 {
        crate::log!(Info, "键盘钩子不再需要，卸下（线程 {}）", *tid);
        crate::win_hook::uninstall(*tid);
        *tid = 0;
        ACTIVE_VK.store(0, Relaxed);
    }
    Ok(())
}

fn send(event: Event) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(event);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            SEEN.store(k.time, Relaxed);
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if k.dwExtraInfo != OWN_MARK && handle(k.vkCode as u16, down) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

/// 返回 true = 吞掉这个按键事件
fn handle(vk: u16, down: bool) -> bool {
    let slot = &SWALLOWED[usize::from(vk & 0xFF)];
    if !down && slot.swap(false, Relaxed) {
        if let Some(bit) = keys::modifier_bit(vk) {
            let mods = REC_MODS.fetch_and(!bit, Relaxed) & !bit;
            if RECORDING.load(Relaxed) {
                send(Event::Progress(mods));
            }
        }
        if !RECORDING.load(Relaxed) {
            send(Event::Refresh); // 也许可以卸钩子了
        }
        return true;
    }
    if RECORDING.load(Relaxed) {
        if !down {
            // 录入前就按着的键：抬起照常放行
            if let Some(bit) = keys::modifier_bit(vk) {
                REC_MODS.fetch_and(!bit, Relaxed);
            }
            return false;
        }
        slot.store(true, Relaxed);
        if let Some(bit) = keys::modifier_bit(vk) {
            let before = REC_MODS.fetch_or(bit, Relaxed);
            if before & bit == 0 {
                send(Event::Progress(before | bit)); // 按住不放的重复不发
            }
        } else {
            let mods = REC_MODS.load(Relaxed);
            if vk == VK_ESCAPE.0 && mods == 0 {
                send(Event::Cancelled);
            } else if let Some(combo) = keys::combo(mods, vk) {
                send(Event::Recorded(combo));
            }
        }
        return true;
    }
    // 强制接管
    if !down {
        if ACTIVE_VK.load(Relaxed) == vk {
            ACTIVE_VK.store(0, Relaxed);
            return true;
        }
        return false;
    }
    if ACTIVE_VK.load(Relaxed) == vk {
        return true; // 按住不放时的重复
    }
    let mods = current_mods();
    let hit = FORCED.lock().unwrap().iter().find(|(m, v, _)| *m == mods && *v == vk).map(|e| e.2);
    let Some(id) = hit else {
        return false;
    };
    // 暂停、全屏时忽略、前台程序在排除名单里：原样交给那个程序（游戏里可能正用这个组合键）。钩子回调里不写日志（写文件慢，超时会被系统摘掉）
    if crate::mouse_hook::ignoring().is_some() {
        return false;
    }
    ACTIVE_VK.store(vk, Relaxed);
    if mods & (keys::ALT | keys::WIN) != 0 {
        send_dummy_key();
    }
    send(Event::Forced(id));
    true
}

fn current_mods() -> u8 {
    let pressed = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(vk.0)) } as u16 & 0x8000 != 0;
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        .filter(|&vk| pressed(vk))
        .filter_map(|vk| keys::modifier_bit(vk.0))
        .fold(0, |mods, bit| mods | bit)
}

pub(crate) fn send_dummy_key() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(VK_DUMMY), dwFlags: flags, dwExtraInfo: OWN_MARK, ..Default::default() },
        },
    };
    let inputs = [key(Default::default()), key(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

