//! 用系统默认程序打开网址、文件夹，或启动程序；以管理员身份运行程序（只在 Windows）。
//!
//! 不经过 explorer.exe 的命令行：explorer 把「,」「=」当参数分隔符，不加引号的网址在 `?q=` 处被拆开，
//! 认不出来就退回打开「文档」文件夹。
//! - 普通权限：直接调 ShellExecuteExW（Tauri 的 opener 插件底层也是它）。
//! - 管理员权限：直接调会让浏览器也带上管理员权限，所以请桌面外壳（普通权限的 explorer 进程）代为 ShellExecute，
//!   做法来自 Raymond Chen「How can I launch an unelevated process from my elevated process」
//!   （https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643）。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::{w, Interface, Result, BSTR, HSTRING, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, ShellExecuteExW, ShellWindows,
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SID_STopLevelBrowser, SVGIO_BACKGROUND, SWC_DESKTOP,
    SWFO_NEEDDISPATCH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetShellWindow, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNORMAL,
};

/// 在单独的线程里打开，不卡调用方（界面线程）；出错只记日志
pub fn open(target: &OsStr) {
    let target = target.to_os_string();
    std::thread::spawn(move || {
        // 微软文档要求调 ShellExecuteEx 前先初始化 COM：打开动作可能交给用 COM 实现的外壳扩展
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
        let r = if crate::elevation::is_elevated() {
            via_desktop_shell(&target).or_else(|e| {
                crate::log!(Warn, "交给桌面外壳打开失败，改为直接打开（会带管理员权限）：{e}");
                direct(&target)
            })
        } else {
            direct(&target)
        };
        if let Err(e) = r {
            crate::log!(Warn, "打开网址或文件夹失败：{e}");
        }
        if com {
            unsafe { CoUninitialize() };
        }
    });
}

/// 以管理员身份运行（资源管理器右键「以管理员身份运行」同一个动词 runas，会弹 UAC）。用户点了「否」只记日志
pub fn run_as_admin(target: &OsStr) {
    let target = target.to_os_string();
    std::thread::spawn(move || {
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
        if let Err(e) = execute(&target, w!("runas")) {
            crate::log!(Warn, "以管理员身份运行失败：{e}");
        }
        if com {
            unsafe { CoUninitialize() };
        }
    });
}

/// 以管理员身份运行没成：用户在 UAC 里点了「否」，或别的原因（启动失败、超时）
pub enum AdminError {
    Cancelled,
    Failed(String),
}

/// 带参数以管理员身份运行一个不显示窗口的程序，等它运行完，最多等 timeout（会弹 UAC；在调用方的线程里等，别在界面线程调）。
/// 子进程的退出码不可靠（各程序含义不一），成没成由调用方按结果核对（如 everything.rs 的 repair 查服务在不在运行）
pub fn run_as_admin_wait(target: &OsStr, params: &str, timeout: std::time::Duration) -> std::result::Result<(), AdminError> {
    const CANCELLED: u32 = 0x800704C7; // HRESULT_FROM_WIN32(ERROR_CANCELLED)：UAC 里点了「否」
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
    let (file, args) = (HSTRING::from(target), HSTRING::from(params));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let r = match unsafe { ShellExecuteExW(&mut info) } {
        Err(e) if e.code().0 as u32 == CANCELLED => Err(AdminError::Cancelled),
        Err(e) => Err(AdminError::Failed(e.to_string())),
        Ok(()) if info.hProcess.is_invalid() => Ok(()),
        Ok(()) => unsafe {
            let waited = WaitForSingleObject(info.hProcess, timeout.as_millis() as u32);
            let _ = CloseHandle(info.hProcess);
            if waited == WAIT_TIMEOUT {
                Err(AdminError::Failed(crate::tr!("超过 {} 秒未完成", "Didn't finish within {} seconds", timeout.as_secs())))
            } else {
                Ok(())
            }
        },
    };
    if com {
        unsafe { CoUninitialize() };
    }
    r
}

fn direct(target: &OsStr) -> Result<()> {
    execute(target, PCWSTR::null())
}

fn execute(target: &OsStr, verb: PCWSTR) -> Result<()> {
    let file = HSTRING::from(target);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // 这个线程调完就结束，要等启动完成再返回
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

fn via_desktop_shell(target: &OsStr) -> Result<()> {
    unsafe {
        let shells: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut hwnd = 0;
        let desktop =
            shells.FindWindowSW(&VARIANT::default(), &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desktop.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        // 先按 IDispatch 要，再转成 IShellFolderViewDual（照原文）：直接要 IShellFolderViewDual，桌面视图不认（E_NOINTERFACE）
        let view: IShellFolderViewDual =
            browser.QueryActiveShellView()?.GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?.cast()?;
        let shell: IShellDispatch2 = view.Application()?.cast()?;
        // 打开的程序由 explorer 启动，explorer 不在前台；允许它把新窗口切到前台
        let mut pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let file = BSTR::from_wide(&target.encode_wide().collect::<Vec<u16>>());
        let empty = VARIANT::default();
        // 参数、工作目录、动作（空 = 默认动作，即打开）、显示方式都用默认
        shell.ShellExecute(&file, &empty, &empty, &empty, &empty)
    }
}
