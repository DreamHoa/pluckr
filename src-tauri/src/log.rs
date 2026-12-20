//! 日志：写到数据文件夹下 logs/Pluckr.log（超过 2 MB 改名成 .old 再重写）。
//! 级别在设置里调：关闭 / 错误 / 警告 / 信息 / 调试。写文件在单独线程，调用方不等磁盘。
//! 不记：平时的按键（只记设置页录入快捷键那几秒录到了什么）、选中的文字、剪贴板内容、插件存的数据、
//! 设置里填的值（密钥等）。这些只记事件和长度。

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Off => "OFF",
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
        }
    }
}

const MAX_BYTES: u64 = 2 * 1024 * 1024;
static LEVEL: AtomicU8 = AtomicU8::new(Level::Debug as u8);
static TX: OnceLock<Sender<String>> = OnceLock::new();
static PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn log_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// 程序一启动就调（在 Tauri 之前）；只有第一次有效
pub fn init(data_dir: &Path, level: Level) {
    set_level(level);
    let dir = log_dir(data_dir);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("Pluckr.log");
    if PATH.set(path.clone()).is_err() {
        return;
    }
    let (tx, rx) = channel::<String>();
    let _ = TX.set(tx);
    std::thread::spawn(move || {
        let mut file = open(&path);
        for line in rx {
            if file.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.len() > MAX_BYTES) {
                let _ = std::fs::rename(&path, path.with_extension("log.old"));
                file = open(&path);
            }
            if let Some(f) = file.as_mut() {
                let _ = f.write_all(line.as_bytes());
            }
        }
    });
    // panic=abort 时写日志线程来不及写，所以 panic 信息直接同步写进文件
    std::panic::set_hook(Box::new(|info| {
        if let Some(mut f) = PATH.get().and_then(|p| open(p)) {
            let _ = f.write_all(line(Level::Error, "panic", &info.to_string()).as_bytes());
        }
    }));
}

fn open(path: &Path) -> Option<File> {
    OpenOptions::new().create(true).append(true).open(path).ok()
}

pub fn set_level(level: Level) {
    LEVEL.store(level as u8, Relaxed);
}

pub fn enabled(level: Level) -> bool {
    level != Level::Off && level as u8 <= LEVEL.load(Relaxed)
}

fn line(level: Level, module: &str, msg: &str) -> String {
    let module = module.trim_start_matches("pluckr_lib::");
    format!("{} [{}] [pid {}] {module}: {msg}\n", timestamp(), level.tag(), std::process::id())
}

pub fn write(level: Level, module: &str, msg: &str) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(line(level, module, msg));
    }
}

#[cfg(windows)]
fn timestamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

/// 非 Windows（只有开发机跑单元测试时用到，不进正式包）：Unix 秒数，不做日期换算
#[cfg(not(windows))]
fn timestamp() -> String {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{}.{:03}", d.as_secs(), d.subsec_millis())
}

/// 用法：log!(Info, "装好了，线程 {tid}")。级别没开时不拼字符串
#[macro_export]
macro_rules! log {
    ($level:ident, $($arg:tt)*) => {
        if $crate::log::enabled($crate::log::Level::$level) {
            $crate::log::write($crate::log::Level::$level, module_path!(), &format!($($arg)*));
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_filter() {
        set_level(Level::Warn);
        assert!(enabled(Level::Error));
        assert!(enabled(Level::Warn));
        // 干扰数据：只低一级的不记
        assert!(!enabled(Level::Info));
        set_level(Level::Off);
        assert!(!enabled(Level::Error));
        assert!(!enabled(Level::Off));
        set_level(Level::Debug);
        assert!(enabled(Level::Debug));
    }

    #[test]
    fn line_format() {
        let l = line(Level::Info, "pluckr_lib::keyboard_hook", "装好了");
        assert!(l.contains("[INFO]"), "{l}");
        assert!(l.contains(" keyboard_hook: 装好了\n"), "{l}");
        assert!(!l.contains("pluckr_lib::"));
    }
}
