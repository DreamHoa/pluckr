//! 以管理员身份运行（只在 Windows）。early_exit 在 Tauri 启动之前调用。
//!
//! 单实例插件用一个命名互斥量「<identifier>-sim」判断是否已在运行。普通权限的进程打不开管理员进程建的互斥量
//! （被拒绝访问），单实例插件会误以为没在运行、再开一份，所以这里先查一遍。

use std::time::Duration;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenMutexW, OpenProcessToken, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// 重启时带上：新进程先等旧进程退出
pub const RESTART_ARG: &str = "--restart";

enum Instance {
    None,
    /// 同权限（或更低权限）的实例：交给单实例插件，它会在鼠标处打开已有的面板
    Same,
    /// 更高权限（管理员）的实例：普通权限的进程和它通不了信，只能自己退出
    Higher,
}

fn instance(identifier: &str) -> Instance {
    let name = HSTRING::from(format!("{identifier}-sim"));
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
        Ok(h) => {
            unsafe {
                let _ = CloseHandle(h);
            }
            Instance::Same
        }
        Err(e) if e.code() == E_ACCESSDENIED => Instance::Higher,
        Err(_) => Instance::None,
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut info as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && info.TokenIsElevated != 0
    }
}

/// 弹 UAC 确认框，以管理员身份再开一份自己；用户点「否」返回 false
fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let file = HSTRING::from(exe.as_os_str());
    let verb = HSTRING::from("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info).is_ok() }
}

/// 返回 true = 本进程应该直接退出（已有更高权限的实例在运行，或已经以管理员身份另开了一份）
pub fn early_exit(identifier: &str, run_as_admin: bool) -> bool {
    let restarting = std::env::args().any(|a| a == RESTART_ARG);
    // 重启时等旧进程退出；更高权限的实例在运行时也等一会儿（可能是刚从管理员改回普通权限的重启）
    for _ in 0..50 {
        match instance(identifier) {
            Instance::None => break,
            Instance::Same if !restarting => break,
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    match instance(identifier) {
        Instance::Higher => {
            crate::log!(Info, "已有更高权限的实例在运行，本进程退出");
            true
        }
        Instance::Same => {
            crate::log!(Info, "已有实例在运行，交给单实例插件唤出它");
            // 单实例插件唤出那个实例后直接结束本进程，不会走到正常退出那里
            crate::log::flush();
            false
        }
        Instance::None => {
            let elevated = is_elevated();
            // 开发版不提权
            let want = run_as_admin && !cfg!(debug_assertions) && !elevated;
            let relaunched = want && relaunch_elevated();
            crate::log!(
                Info,
                "启动：已是管理员 {elevated}，设置要求管理员 {run_as_admin}，以管理员身份重开 {}",
                if !want { "不需要" } else if relaunched { "成功，本进程退出" } else { "被拒绝，继续以普通权限运行" }
            );
            relaunched
        }
    }
}

/// 重启本软件（调用方随后退出）。从管理员改回普通权限时，借资源管理器以普通权限启动
pub fn spawn_restart(run_as_admin: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    crate::log!(Info, "重启：当前管理员 {}，设置要求管理员 {run_as_admin}", is_elevated());
    let child = if is_elevated() && !run_as_admin {
        std::process::Command::new("explorer.exe").arg(&exe).spawn()
    } else {
        std::process::Command::new(&exe).arg(RESTART_ARG).spawn()
    };
    child.map(|_| ()).map_err(|e| crate::tr!("重启失败：{e}", "Couldn't restart: {e}"))
}
