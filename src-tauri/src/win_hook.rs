//! 低级钩子的公共写法（只在 Windows）：独立线程装钩子并跑消息循环（低级钩子要求有消息循环）；
//! 卸载时给那个线程发 WM_QUIT，线程退出前摘掉钩子。
//!
//! 自检：回调超时会被 Windows 悄悄摘掉钩子、不报错，所以钩子线程每 CHECK_MS 核对一次：
//! 系统最近有输入、钩子却一直没被调用（shortcuts::hook_lost）→ 当作被摘了，重装。只用键盘时鼠标钩子本来就收不到事件（反过来也一样），
//! 这时也会重装一次，没有副作用。不用「自己发一个假输入看收不收得到」：假输入会重置系统的空闲计时，妨碍息屏和睡眠。
//! 开销：每分钟一次整数比较；回调里多写一个原子变量。

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::channel;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, KillTimer, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, MSG,
    PM_NOREMOVE, WINDOWS_HOOK_ID, WM_QUIT, WM_TIMER,
};

pub type HookProc = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

/// 多久自检一次（毫秒）
const CHECK_MS: u32 = 60_000;

/// 装钩子；返回钩子线程编号，装不上返回原因。等钩子真正装好才返回。
/// seen = 回调每次被调用时写进去的事件时间（MSLLHOOKSTRUCT / KBDLLHOOKSTRUCT 的 time，和 GetTickCount 同一个钟），自检用
pub fn install(kind: WINDOWS_HOOK_ID, proc: HookProc, seen: &'static AtomicU32) -> Result<u32, String> {
    let (ready_tx, ready_rx) = channel();
    std::thread::spawn(move || unsafe {
        let mut hook = match SetWindowsHookExW(kind, Some(proc), None, 0) {
            Ok(h) => h,
            Err(e) => {
                let msg = format!("{}（{:#010x}）", e.message(), e.code().0);
                crate::log!(Error, "装钩子失败（类型 {}）：{msg}", kind.0);
                let _ = ready_tx.send(Err(msg));
                return;
            }
        };
        // 先建好消息队列，卸载时才收得到退出消息
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let tid = GetCurrentThreadId();
        crate::log!(Info, "钩子已装上（类型 {}，线程 {tid}）", kind.0);
        let _ = ready_tx.send(Ok(tid));
        seen.store(GetTickCount(), Relaxed);
        let timer = SetTimer(None, 0, CHECK_MS, None);
        let last = loop {
            let r = GetMessageW(&mut msg, None, 0, 0).0;
            if r <= 0 {
                break r;
            }
            if msg.message != WM_TIMER {
                continue;
            }
            let mut input = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            if !GetLastInputInfo(&mut input).as_bool() || !crate::shortcuts::hook_lost(seen.load(Relaxed), input.dwTime) {
                continue;
            }
            // 先装新的再摘旧的：都在这个线程上，中间不会有事件漏掉。旧的摘不掉 = 它早就不在了（真被系统摘过），记一条警告
            match SetWindowsHookExW(kind, Some(proc), None, 0) {
                Ok(new) => {
                    if UnhookWindowsHookEx(hook).is_ok() {
                        crate::log!(Debug, "钩子自检：系统有输入而钩子没收到，重装了一次（类型 {}）", kind.0);
                    } else {
                        crate::log!(Warn, "钩子自检：钩子已被系统摘掉，重新装上了（类型 {}）", kind.0);
                    }
                    hook = new;
                }
                Err(e) => crate::log!(Warn, "钩子自检：重装失败（类型 {}）：{}", kind.0, e.message()),
            }
            seen.store(GetTickCount(), Relaxed);
        };
        let _ = KillTimer(None, timer);
        let unhooked = UnhookWindowsHookEx(hook).is_ok();
        crate::log!(Info, "钩子线程退出（类型 {}，线程 {tid}，GetMessage 返回 {last}，摘钩子成功 {unhooked}）", kind.0);
    });
    ready_rx.recv().unwrap_or_else(|_| Err(crate::tr!("按键监听意外停止", "Key listener stopped unexpectedly")))
}

pub fn uninstall(thread: u32) {
    if thread != 0 {
        crate::log!(Debug, "请钩子线程 {thread} 退出");
        unsafe {
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}
