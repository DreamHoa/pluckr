//! 写文件、改名的公共做法：设置和插件数据（settings.rs）、插件文件夹（files.rs）、应用清单（apps.rs）存盘都走这里，
//! 导入插件（plugins.rs）、手机互传（phone.rs）只用改名。
//! - 存盘：先写临时文件、刷到硬盘，再改名换上。只改名不刷盘的话，断电后可能名字换好了、内容还没写进去，得到空文件。
//!   临时文件的内容落盘之后才改名，所以断电后要么是旧的、要么是新的整份。
//! - 改名、读取被别的程序短暂挡住（杀毒、备份、同步软件正开着这个文件）时稍等重试。
//! - 「已有同名就不写」（`atomic_create`）由系统在改名那一步判断，不是先看有没有再写，中间不会被别的程序插进来
//!   （做法同 Rust 的 tempfile 库的 persist_noclobber：Windows 用不带「替换」的 MoveFileEx，别的系统用硬链接）。

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// 临时文件的后缀；列文件时不列出它们（写到一半断电留下的）
pub const TMP_SUFFIX: &str = ".pluckr-tmp";

/// 改名被挡住时每次等多久（毫秒），一共约 2.7 秒
pub const PATIENT: [u64; 10] = [50, 100, 150, 200, 250, 300, 350, 400, 450, 500];
/// 启动时也要走的（读设置）等得短，一共 0.3 秒
pub const BRIEF: [u64; 4] = [20, 40, 80, 160];

fn retry<T>(waits: &[u64], again: fn(&io::Error) -> bool, mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for ms in waits {
        match op() {
            Err(e) if again(&e) => std::thread::sleep(Duration::from_millis(*ms)),
            r => return r,
        }
    }
    op()
}

/// 别的程序正占着：拒绝访问，或共享冲突（32、33，标准库没有给它们单独的类别）
fn busy(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied || cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// 文件（或所在的文件夹）确实不存在。Windows 上只认这两个错误码：网络位置连不上之类的，标准库也可能归进 NotFound
fn missing(e: &io::Error) -> bool {
    if cfg!(windows) { matches!(e.raw_os_error(), Some(2 | 3)) } else { e.kind() == io::ErrorKind::NotFound }
}

/// 读整个文件：不存在是 None；其余读不了的（被占用、没权限、硬盘出错）短暂重试，仍不行才报错。
/// 调用方要把「读不了」和「不存在」分开：读不了时不能当成没有、拿新内容盖上去
pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match retry(&BRIEF, |e| !missing(e), || fs::read(path)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if missing(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// 改名，目标已有就盖掉。Windows 上杀毒软件刚扫到新文件时，改名会短暂被拒，稍等重试几次（rustup 换目录也这样做）
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    retry(&PATIENT, busy, || fs::rename(from, to))
}

/// 改名，目标已有就不动、返回 false。waits：被占用时等多久（PATIENT / BRIEF）
pub fn rename_new(from: &Path, to: &Path, waits: &[u64]) -> io::Result<bool> {
    match retry(waits, busy, || move_new(from, to)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    windows::core::link!("kernel32.dll" "system" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32);
    // 标准库的文件函数自己会处理超过 260 字的路径，直接调系统接口要写成 \\?\ 开头的：canonicalize 返回的就是
    let wide = |p: &Path| -> Vec<u16> {
        let full = p.parent().and_then(|d| fs::canonicalize(d).ok()).zip(p.file_name()).map(|(d, name)| d.join(name));
        full.as_deref().unwrap_or(p).as_os_str().encode_wide().chain([0]).collect()
    };
    let (from, to) = (wide(from), wide(to));
    // flags 不带 MOVEFILE_REPLACE_EXISTING：目标已有就失败
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

#[cfg(not(windows))]
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

/// 写整个文件，已有的换掉；所在的文件夹没有就建
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    staged(path, |tmp| write_synced(tmp, bytes), |tmp| rename(tmp, path).map(|_| true)).map(|_| ())
}

/// 同 atomic_write，但已有同名文件就不写、返回 false
pub fn atomic_create(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    staged(path, |tmp| write_synced(tmp, bytes), |tmp| rename_new(tmp, path, &PATIENT))
}

/// 把 src 复制成 path，已有的换掉
pub fn atomic_copy(src: &Path, path: &Path) -> io::Result<()> {
    let copy = |tmp: &Path| {
        fs::copy(src, tmp)?;
        // 只读文件复制过来也是只读的，打不开就不刷盘：原件还在，不值得为它报错
        OpenOptions::new().write(true).open(tmp).map_or(Ok(()), |f| f.sync_all())
    };
    staged(path, copy, |tmp| rename(tmp, path).map(|_| true)).map(|_| ())
}

fn write_synced(tmp: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = File::create(tmp)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// fill 写好临时文件 → place 换上。没换上（出错、已有同名）就删掉临时文件
fn staged(path: &Path, fill: impl FnOnce(&Path) -> io::Result<()>, place: impl FnOnce(&Path) -> io::Result<bool>) -> io::Result<bool> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let slot = Slot::take();
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}{TMP_SUFFIX}", slot.0));
    let tmp = PathBuf::from(tmp);
    let placed = fill(&tmp).and_then(|_| place(&tmp));
    if !matches!(placed, Ok(true)) {
        let _ = fs::remove_file(&tmp);
    }
    placed
}

/// 临时文件名里的编号：正在写的各拿一个没人用的最小编号，两处同时写同一个文件时临时文件不是同一个。
/// 平时总是 0，上次断电留下的临时文件下次写就覆盖掉，不会越积越多
struct Slot(usize);

static SLOTS: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

impl Slot {
    fn take() -> Self {
        let mut used = SLOTS.lock().unwrap();
        let n = (0..).find(|n| !used.contains(n)).unwrap_or_default();
        used.insert(n);
        Slot(n)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        SLOTS.lock().unwrap().remove(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pluckr-fsutil-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn write_replaces_and_create_keeps_the_existing_file() {
        let root = temp_root("write");
        let file = root.join("子/a.md");
        atomic_write(&file, b"1").unwrap();
        atomic_write(&file, b"2").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"2");
        assert!(!atomic_create(&file, b"3").unwrap(), "已有同名：不写");
        assert_eq!(fs::read(&file).unwrap(), b"2");
        // 对照：只差一个字的名字照写
        assert!(atomic_create(&root.join("子/b.md"), b"3").unwrap());
        assert_eq!(fs::read(root.join("子/b.md")).unwrap(), b"3");
        // 叫这个名字的是文件夹：同样算已有
        fs::create_dir(root.join("子/c.md")).unwrap();
        assert!(!atomic_create(&root.join("子/c.md"), b"3").unwrap());
        assert_eq!(names(&root.join("子")), ["a.md", "b.md", "c.md"], "没留下临时文件");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn failed_write_leaves_no_temp_file() {
        let root = temp_root("fail");
        // 目标是个非空文件夹：换不上，报错，临时文件删掉
        fs::create_dir_all(root.join("a/in")).unwrap();
        assert!(atomic_write(&root.join("a"), b"1").is_err());
        assert!(atomic_copy(&root.join("没有"), &root.join("b")).is_err());
        assert_eq!(names(&root), ["a"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn concurrent_creates_have_one_winner_and_writes_never_mix() {
        let root = temp_root("threads");
        let run = |f: fn(&Path, u8) -> bool| -> Vec<bool> {
            let threads: Vec<_> = (0..8u8)
                .map(|t| {
                    let root = root.clone();
                    std::thread::spawn(move || f(&root, t))
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        };
        let created = run(|root, t| atomic_create(&root.join("new"), &[t; 5000]).unwrap());
        assert_eq!(created.iter().filter(|c| **c).count(), 1, "只有一个写成");
        run(|root, t| (0..5).all(|_| atomic_write(&root.join("same"), &[t; 5000]).is_ok()));
        for name in ["new", "same"] {
            let bytes = fs::read(root.join(name)).unwrap();
            assert_eq!(bytes.len(), 5000);
            assert!(bytes.iter().all(|b| *b == bytes[0]), "{name} 是某一次写的整份");
        }
        assert_eq!(names(&root), ["new", "same"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn read_tells_missing_from_unreadable() {
        let root = temp_root("read");
        fs::write(root.join("a"), b"x").unwrap();
        assert_eq!(read(&root.join("a")).unwrap().as_deref(), Some(&b"x"[..]));
        assert_eq!(read(&root.join("b")).unwrap(), None);
        assert_eq!(read(&root.join("没有/b")).unwrap(), None);
        // 路径是个文件夹：读必失败，但不是「不存在」；重试总时长要短
        let start = std::time::Instant::now();
        assert!(read(&root).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
        fs::remove_dir_all(&root).unwrap();
    }
}
