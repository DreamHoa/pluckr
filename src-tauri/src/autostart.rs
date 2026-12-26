//! 开机自启，两种方式（只在 Windows 上有效）：
//! - 普通权限：当前用户「启动」注册表项（和任务管理器「启动」页是同一处）；
//! - 以管理员身份运行：任务计划，登录时以最高权限启动，不弹确认框（注册表启动项做不到这一点）。
//!   直接调任务计划程序的 COM 接口（同 PowerToys 的 auto_start_helper.cpp），不经过 schtasks 命令：schtasks 建任务要先把定义写成文件，
//!   放在用户能写的临时文件夹里，别的普通权限程序可以抢在它读之前换掉内容，得到登录时的管理员权限；
//!   它的报错还是按系统代码页输出的，接口的报错直接是 Unicode。
//!
//! 名字 Pluckr 在 src-tauri/windows/hooks.nsh（卸载时清理）里也用到，改名要一起改。

#[cfg_attr(not(windows), allow(dead_code))] // 只在 Windows 上调用，纯逻辑在各平台都能测
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 任务计划定义：登录时以最高权限启动；不限运行时长、用电池也启动
/// （默认是 72 小时后被杀、拔掉电源不启动，常驻程序不能用默认值）。
/// 优先级 4：CPU、磁盘、内存优先级都是正常，和用户自己双击启动的一样（PowerToys 也用 4）。默认的 7 三样都偏低，5、6 的内存优先级偏低，
/// 而且子进程（WebView2）跟着低，电脑忙时唤起变慢、低级钩子更容易超时被摘。对照表：
/// https://learn.microsoft.com/windows/win32/taskschd/taskschedulerschema-priority-settingstype-element
#[cfg_attr(not(windows), allow(dead_code))] // 只在 Windows 上调用，纯逻辑在各平台都能测
pub fn task_xml(user: &str, exe: &str) -> String {
    let (user, exe) = (xml_escape(user), xml_escape(exe));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Pluckr 开机自启（以管理员身份运行）</Description></RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec><Command>{exe}</Command></Exec>
  </Actions>
</Task>
"#
    )
}

#[cfg(windows)]
mod imp {
    const NAME: &str = "Pluckr";
    use windows::core::{w, BSTR, PCWSTR};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY,
        RRF_RT_REG_SZ,
    };
    use windows::Win32::System::TaskScheduler::{
        ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
    };
    use windows::Win32::System::Variant::VARIANT;

    const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    /// 任务管理器「启动」页的开关记在这里：首字节为奇数 = 被禁用
    const APPROVED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
    const VALUE: PCWSTR = w!("Pluckr");

    fn exe() -> Result<String, String> {
        std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| crate::tr!("找不到 Pluckr 程序文件：{e}", "Can't find the Pluckr program file: {e}"))
    }

    fn run_key_enabled() -> bool {
        unsafe {
            if RegGetValueW(HKEY_CURRENT_USER, RUN, VALUE, RRF_RT_REG_SZ, None, None, None) != ERROR_SUCCESS {
                return false;
            }
            let mut buf = [0u8; 12];
            let mut len = buf.len() as u32;
            let r = RegGetValueW(
                HKEY_CURRENT_USER,
                APPROVED,
                VALUE,
                RRF_RT_REG_BINARY,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            );
            r != ERROR_SUCCESS || len == 0 || buf[0] & 1 == 0
        }
    }

    fn set_run_key(enabled: bool) -> Result<(), String> {
        unsafe {
            if enabled {
                let value: Vec<u16> = format!("\"{}\"", exe()?).encode_utf16().chain(std::iter::once(0)).collect();
                let r = RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    VALUE,
                    REG_SZ.0,
                    Some(value.as_ptr().cast()),
                    (value.len() * 2) as u32,
                );
                if r != ERROR_SUCCESS {
                    return Err(crate::tr!("无法开启「开机时启动」（错误 {}）", "Couldn't turn on Run at startup (error {})", r.0));
                }
                // 清掉任务管理器里的「禁用」记录，让这次打开真正生效
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, VALUE);
            } else {
                let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, VALUE);
                if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
                    return Err(crate::tr!("无法关闭「开机时启动」（错误 {}）", "Couldn't turn off Run at startup (error {})", r.0));
                }
            }
        }
        Ok(())
    }

    /// 在任务计划程序的根文件夹上做一件事
    fn with_root<T>(f: impl FnOnce(&ITaskFolder) -> windows::core::Result<T>) -> windows::core::Result<T> {
        let _com = crate::apps::Com::init();
        // 四个参数都空 = 连本机、用当前用户
        let none = VARIANT::default();
        unsafe {
            let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            service.Connect(&none, &none, &none, &none)?;
            f(&service.GetFolder(&BSTR::from("\\"))?)
        }
    }

    /// 按定义登记任务。用户、权限都写在定义里，参数留空。flags 是 TASK_CREATION
    pub(super) fn register(xml: &str, flags: i32) -> windows::core::Result<()> {
        let none = VARIANT::default();
        with_root(|root| unsafe {
            match root.RegisterTask(&BSTR::from(NAME), &BSTR::from(xml), flags, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none) {
                // 只检查不登记（TASK_VALIDATE_ONLY）时成功也不返回任务，windows 库把空的当成出错，错误码是 0
                Err(e) if e.code().is_err() => Err(e),
                _ => Ok(()),
            }
        })
    }

    fn task_exists() -> bool {
        with_root(|root| unsafe { root.GetTask(&BSTR::from(NAME)) }.map(|_| ())).is_ok()
    }

    /// 建任务要管理员权限
    fn create_task() -> Result<(), String> {
        let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
        let xml = super::task_xml(&user, &exe()?);
        register(&xml, TASK_CREATE_OR_UPDATE.0)
            .map_err(|e| crate::tr!("无法开启「开机时启动」，请以管理员身份运行 Pluckr 后重试：{}", "Couldn't turn on Run at startup. Run Pluckr as administrator and try again: {}", e.message()))
    }

    fn delete_task() -> Result<(), String> {
        with_root(|root| unsafe { root.DeleteTask(&BSTR::from(NAME), 0) })
            .map_err(|e| crate::tr!("无法关闭「开机时启动」，请以管理员身份运行 Pluckr 后重试：{}", "Couldn't turn off Run at startup. Run Pluckr as administrator and try again: {}", e.message()))
    }

    pub fn is_enabled() -> bool {
        run_key_enabled() || task_exists()
    }

    /// use_task：用任务计划（以管理员身份运行时），否则用注册表启动项。两种只留一种
    pub fn set(enabled: bool, use_task: bool) -> Result<(), String> {
        if enabled && use_task {
            create_task()?;
            set_run_key(false)
        } else if enabled {
            set_run_key(true)?;
            if task_exists() {
                delete_task()?;
            }
            Ok(())
        } else {
            set_run_key(false)?;
            if task_exists() {
                delete_task()?;
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_enabled() -> bool {
        false
    }

    pub fn set(_enabled: bool, _use_task: bool) -> Result<(), String> {
        Err(crate::tr!("「开机时启动」仅支持 Windows", "Run at startup only works on Windows"))
    }
}

pub use imp::{is_enabled, set};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_xml_runs_elevated_forever_on_battery_too() {
        let xml = task_xml(r"PC\alice", r"C:\Program Files\Pluckr\pluckr.exe");
        for must in [
            "<RunLevel>HighestAvailable</RunLevel>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<LogonTrigger><Enabled>true</Enabled><UserId>PC\\alice</UserId></LogonTrigger>",
            r"<Command>C:\Program Files\Pluckr\pluckr.exe</Command>",
            "<Priority>4</Priority>",
        ] {
            assert!(xml.contains(must), "缺少：{must}");
        }
    }

    /// 只让任务计划程序检查定义，不真的登记（TASK_VALIDATE_ONLY）
    #[cfg(windows)]
    #[test]
    fn task_scheduler_accepts_the_definition() {
        use windows::Win32::System::TaskScheduler::TASK_VALIDATE_ONLY;
        // 从 SSH 里跑测试时 USERDOMAIN 可能是工作组名，不是本机名
        let var = |name| std::env::var(name).unwrap();
        let xml = task_xml(&format!("{}\\{}", var("COMPUTERNAME"), var("USERNAME")), r"C:\Program Files\Pluckr\pluckr.exe");
        imp::register(&xml, TASK_VALIDATE_ONLY.0).unwrap();
        // 反例：只有优先级超出 0～10
        let bad = xml.replace("<Priority>4<", "<Priority>11<");
        assert!(imp::register(&bad, TASK_VALIDATE_ONLY.0).is_err());
    }

    #[test]
    fn task_xml_escapes_special_characters() {
        let xml = task_xml("PC\\a&b", r"C:\x<y>\a.exe");
        assert!(xml.contains("<UserId>PC\\a&amp;b</UserId>"));
        assert!(xml.contains(r"<Command>C:\x&lt;y&gt;\a.exe</Command>"));
        assert!(!xml.contains("a&b"));
    }
}
