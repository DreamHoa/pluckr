//! 全局鼠标钩子（只在 Windows）：面板唤起键设成鼠标侧键时才装，按下那个侧键就唤起面板。
//!
//! 钩子回调在系统每个鼠标事件上都会被调用，超时会被系统摘掉，所以回调里只做几个整数比较，
//! 真正的活（取文字、开面板）丢给面板的处理线程。不轮询。

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, GWL_STYLE, HC_ACTION, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_XBUTTONDOWN, WM_XBUTTONUP, WS_CAPTION,
};

/// 钩子线程的编号；0 = 钩子没装
static HOOK_THREAD: Mutex<u32> = Mutex::new(0);
/// 唤起面板的侧键编号（鼠标数据高 16 位）：1 = 后退键，2 = 前进键；0 = 不用侧键
static BUTTON: AtomicU16 = AtomicU16::new(0);
/// 回调最后一次被调用时那个事件的时间：钩子自检用（见 win_hook.rs）
static SEEN: AtomicU32 = AtomicU32::new(0);
/// 这一次侧键的「按下」被吞了，对应的「抬起」也要吞（浏览器在抬起时才后退）
static SWALLOWING: AtomicBool = AtomicBool::new(false);

/// 按设置装上 / 卸下鼠标钩子（shortcuts::apply 里调）。None = 唤起键不是鼠标键：钩子卸下，
/// 侧键完全还给系统，本软件不再看任何鼠标事件。装不上返回原因；下次再调会再装一次
pub fn set_button(button: Option<u16>) -> Result<(), String> {
    let button = button.unwrap_or(0);
    // 要不要钩子和装、卸在同一把锁里定：先定好再拿锁的话，两处同时调时后装上的会被先算好的「不需要」卸掉
    let mut tid = HOOK_THREAD.lock().unwrap();
    if BUTTON.swap(button, Relaxed) != button {
        crate::log!(Info, "面板唤起键（鼠标）：{}", ["关", "后退键", "前进键"].get(button as usize).unwrap_or(&"?"));
    }
    if button != 0 && *tid == 0 {
        *tid = crate::win_hook::install(WH_MOUSE_LL, hook_proc, &SEEN)?;
    } else if button == 0 && *tid != 0 {
        crate::win_hook::uninstall(*tid);
        *tid = 0;
        SWALLOWING.store(false, Relaxed);
    }
    Ok(())
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            SEEN.store(info.time, Relaxed);
            let ours = (info.mouseData >> 16) as u16 == BUTTON.load(Relaxed);
            match wparam.0 as u32 {
                WM_XBUTTONDOWN if ours && ignoring().is_none() => {
                    SWALLOWING.store(true, Relaxed);
                    crate::panel::request(false);
                    return LRESULT(1);
                }
                WM_XBUTTONUP if ours && SWALLOWING.swap(false, Relaxed) => {
                    return LRESULT(1);
                }
                _ => {}
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

/// 「全屏时忽略本软件」开着没有（shortcuts::apply 按设置写）
static IGNORE_FULLSCREEN: AtomicBool = AtomicBool::new(true);

pub fn set_ignore_fullscreen(on: bool) {
    if IGNORE_FULLSCREEN.swap(on, Relaxed) != on {
        crate::log!(Info, "全屏时忽略本软件：{on}");
    }
}

/// 「在这些程序里不生效」的名单（shortcuts::apply 按设置写；settings::normalize_apps 整理过的程序名）
static EXCLUDED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_excluded(list: Vec<String>) {
    let mut now = EXCLUDED.lock().unwrap();
    if *now != list {
        crate::log!(Info, "在这些程序里不生效：{} 个", list.len());
        *now = list;
    }
}

/// 现在要不要忽略本软件的键；要忽略就返回原因（写日志用）：托盘里点了「暂停」/「全屏时忽略本软件」开着且全屏程序在前台 /
/// 前台程序在「在这些程序里不生效」的名单里。用到的三处都走这里：
/// 侧键（这里，不吞、原样给那个程序）、组合键唤起和插件功能快捷键（lib.rs 的 run_shortcut）、强制接管（keyboard_hook.rs，放行不吞）。
/// 只在本软件自己的键按下时才调（不是每个鼠标、键盘事件都调），几次系统调用，远不到钩子的超时
pub(crate) fn ignoring() -> Option<&'static str> {
    if crate::paused() {
        return Some("已暂停");
    }
    if IGNORE_FULLSCREEN.load(Relaxed) && unsafe { foreground_is_fullscreen() } {
        return Some("全屏程序在前台");
    }
    let list = EXCLUDED.lock().unwrap();
    if !list.is_empty() && unsafe { foreground_exe() }.is_some_and(|exe| crate::settings::app_excluded(&exe, &list)) {
        return Some("前台程序在排除名单里");
    }
    None
}

/// 前台窗口所属程序的完整路径；取不到（没有前台窗口、受保护的系统进程）返回 None
unsafe fn foreground_exe() -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// 前台是全屏程序（游戏、全屏视频等）：窗口盖住整块屏幕且没有标题栏。桌面本身不算。
/// 判断法同 Flow Launcher 的「全屏时忽略热键」
unsafe fn foreground_is_fullscreen() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == GetShellWindow() {
            return false;
        }
        let mut class = [0u16; 16];
        let n = GetClassNameW(fg, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        if class == "WorkerW" || class == "Progman" {
            return false;
        }
        if GetWindowLongW(fg, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}
