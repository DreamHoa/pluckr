//! 把自己的窗口提到前台、拿到键盘焦点：面板、设置窗口、插件窗口都走这里，不直接调 tao 的 `set_focus`。
//!
//! 为什么：tao 的 `set_focus` 先试一次 SetForegroundWindow，失败（前台锁还没松，比如用户刚在原来的程序里打过字）就往系统里
//! 发一次假的 Alt 再试（tao 的 `force_window_active`，网上通行的 SendInput(ALT) 技巧）。那次 Alt 发给的是当时的前台窗口，
//! 也就是用户正在用的程序：Windows 11 新版记事本把单独的 Alt 当成「激活菜单栏」，焦点跑到 File 上，面板关掉后用户打的字进了菜单；
//! Word 之类会冒出功能区的按键提示。这里改成补发「不对应任何键的空键」（`keyboard_hook::send_dummy_key`，已经在用）再试一次，
//! 任何程序都不会把它当成菜单键。

use tauri::WebviewWindow;

pub fn bring_to_front(win: &WebviewWindow) {
    #[cfg(windows)]
    if let Ok(hwnd) = win.hwnd() {
        use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
        if unsafe { SetForegroundWindow(hwnd) }.as_bool() {
            return;
        }
        crate::keyboard_hook::send_dummy_key();
        let ok = unsafe { SetForegroundWindow(hwnd) }.as_bool();
        crate::log!(Debug, "抢前台：第一次没成功，补发空键后{}", if ok { "成功" } else { "还是不行" });
        if ok {
            return;
        }
    }
    // 最后一道（非 Windows、或空键也没用）：交给 tao，它会发假 Alt 再试
    let _ = win.set_focus();
}
