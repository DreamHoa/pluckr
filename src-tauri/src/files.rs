//! 宿主接口 helper.files：插件读写自己的文件夹 data/<插件 id>/（备忘录一条一个 .md 就放这里）。
//! 名字是这个文件夹里的相对路径，用 / 分段（如 "笔记.md"、".trash/123-笔记.md"），每段都得是合规的 Windows 文件名，
//! 不能有 ..、不能是绝对路径，跑不出这个文件夹；插件 id 由宿主认定（lib.rs 的 host_call），插件自己传不进来。
//! 写入先写临时文件再改名换上，写到一半断电不会留下半个文件；trash 进 Windows 回收站，remove 直接删。
//! 图片这类二进制用 write_bytes；copy_in / copy_out 在插件文件夹和外面（完整路径）之间复制，文件内容不经过网页。
//! 接口说明只写在 docs/plugin-format.md。

use crate::fsutil::{self, TMP_SUFFIX};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// list 带内容时，超过这么大的文件不读内容（text 为 null），免得一次读进几百 MB
const LIST_TEXT_MAX: u64 = 4 * 1024 * 1024;
/// 子文件夹最多几层（"a/b/c.md" 是三段）
const MAX_DEPTH: usize = 4;

pub struct Files {
    dir: PathBuf,
}

/// Windows 文件名的规矩：不能带 \ / : * ? " < > | 和控制字符；不能是 . 或 ..；结尾不能是点或空格；
/// con、aux、nul、com1 这类保留名带扩展名也不行；长度留余量（整个路径 260 字以内更稳）
pub fn valid_name(name: &str) -> bool {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
    let numbered = (stem.starts_with("com") || stem.starts_with("lpt"))
        && stem.len() == 4
        && stem.as_bytes()[3].is_ascii_digit()
        && stem.as_bytes()[3] != b'0';
    !name.is_empty()
        && name.chars().count() <= 200
        && name != "."
        && name != ".."
        && !name.ends_with('.')
        && !name.ends_with(' ')
        && !name.ends_with(TMP_SUFFIX)
        && !name.chars().any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        && !RESERVED.contains(&stem.as_str())
        && !numbered
}

fn io_err(e: std::io::Error) -> String {
    crate::tr!("文件操作失败：{e}", "File operation failed: {e}")
}

impl Files {
    /// 调用方保证 id 合法（宿主接口只用当前打开的插件的 id）
    pub fn new(data_dir: &Path, id: &str) -> Self {
        Files { dir: data_dir.join(id) }
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        let shallow = name.split('/').count() <= MAX_DEPTH;
        shallow.then(|| self.locate(name)).flatten().ok_or_else(|| crate::tr!("文件名「{name}」无效", "Invalid file name \"{name}\""))
    }

    /// name 在这个文件夹里的完整路径，每段都要是合规的文件名；不限几层（用户自己放进来的可能更深，页面照样能读，见 protocol.rs）
    pub fn locate(&self, name: &str) -> Option<PathBuf> {
        name.split('/').try_fold(self.dir.clone(), |dir, part| valid_name(part).then(|| dir.join(part)))
    }

    /// dir 里的文件（dir 空 = 插件文件夹本身）：[{ name, size, modified（毫秒时间戳）, text? }]，name 是文件名（不带 dir）；
    /// 文件夹还没有就是空列表；只列文件，不进子文件夹
    pub fn list(&self, dir: &str, with_text: bool) -> Result<Value, String> {
        let mut out = Vec::new();
        let dir = if dir.is_empty() { self.dir.clone() } else { self.path(dir)? };
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(json!([]));
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() || name.ends_with(TMP_SUFFIX) {
                continue;
            }
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            let mut item = json!({ "name": name, "size": meta.len(), "modified": modified });
            if with_text {
                let text = (meta.len() <= LIST_TEXT_MAX)
                    .then(|| fs::read(e.path()).ok())
                    .flatten()
                    // 不是 UTF-8 的（如 GBK）也是 null：硬转出来是乱码，插件拿着它一保存，原文就没了
                    .and_then(|b| String::from_utf8(b).ok());
                item["text"] = json!(text);
            }
            out.push(item);
        }
        Ok(Value::Array(out))
    }

    pub fn read(&self, name: &str) -> Result<String, String> {
        let bytes = fs::read(self.path(name)?).map_err(io_err)?;
        String::from_utf8(bytes).map_err(|_| crate::tr!("「{name}」不是 UTF-8 编码", "\"{name}\" isn't UTF-8"))
    }

    pub fn write(&self, name: &str, text: &str) -> Result<(), String> {
        self.write_bytes(name, text.as_bytes())
    }

    /// 新建：已有同名的（文件、文件夹）就不写，返回 false
    pub fn create(&self, name: &str, text: &str) -> Result<bool, String> {
        fsutil::atomic_create(&self.path(name)?, text.as_bytes()).map_err(io_err)
    }

    /// 先写临时文件再换上（见 fsutil.rs）；所在的子文件夹没有就建
    pub fn write_bytes(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        fsutil::atomic_write(&self.path(name)?, bytes).map_err(io_err)
    }

    /// 把外面的文件 src（完整路径）复制进来，叫 name；同样先复制成临时文件再换上
    pub fn copy_in(&self, src: &Path, name: &str) -> Result<(), String> {
        if !src.is_absolute() || !src.is_file() {
            return Err(crate::tr!("「{}」不存在", "\"{}\" doesn't exist", src.display()));
        }
        fsutil::atomic_copy(src, &self.path(name)?).map_err(io_err)
    }

    /// 把 name 复制到外面的 dst（完整路径，所在文件夹没有就建，已有的同名文件盖掉）
    pub fn copy_out(&self, name: &str, dst: &Path) -> Result<(), String> {
        let src = self.path(name)?;
        if !dst.is_absolute() {
            return Err(crate::tr!("「{}」不是完整路径", "\"{}\" is not a full path", dst.display()));
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        fs::copy(&src, dst).map(|_| ()).map_err(io_err)
    }

    /// 改名或挪进 / 挪出子文件夹（目标所在的子文件夹没有就建）。目标已存在就报错，不盖掉；只差大小写的（A.md → a.md）是同一个文件，照改
    pub fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        let (src, dst) = (self.path(from)?, self.path(to)?);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        let same = from.eq_ignore_ascii_case(to);
        let moved = if same { fsutil::rename(&src, &dst).map(|_| true) } else { fsutil::rename_new(&src, &dst, &fsutil::PATIENT) };
        if moved.map_err(io_err)? { Ok(()) } else { Err(crate::tr!("「{to}」已存在", "\"{to}\" already exists")) }
    }

    /// 直接删掉（不进回收站），只删文件
    pub fn remove(&self, name: &str) -> Result<(), String> {
        let path = self.path(name)?;
        if !path.is_file() {
            return Err(crate::tr!("「{name}」不存在", "\"{name}\" doesn't exist"));
        }
        fs::remove_file(&path).map_err(io_err)
    }

    /// 进 Windows 回收站（别的系统上直接删，只为单元测试）
    pub fn trash(&self, name: &str) -> Result<(), String> {
        let path = self.path(name)?;
        if !path.is_file() {
            return Err(crate::tr!("「{name}」不存在", "\"{name}\" doesn't exist"));
        }
        #[cfg(windows)]
        return win::recycle(&path);
        #[cfg(not(windows))]
        fs::remove_file(&path).map_err(io_err)
    }

    /// 在文件资源管理器里打开所在文件夹并选中这个文件；name 为空就只打开文件夹
    pub fn reveal(&self, name: &str) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(io_err)?;
        let path = if name.is_empty() { self.dir.clone() } else { self.path(name)? };
        // 打开的是它实际所在的文件夹（可能在子文件夹里）
        #[cfg(windows)]
        return win::reveal(if name.is_empty() { &self.dir } else { path.parent().unwrap_or(&self.dir) }, &path);
        #[cfg(not(windows))]
        {
            let _ = path;
            Err(crate::tr!("仅支持 Windows", "Only works on Windows"))
        }
    }
}

/// 在文件资源管理器里打开 path 所在的文件夹并选中它（本机应用的「打开文件所在的位置」）
#[cfg(windows)]
pub fn reveal_path(path: &Path) -> Result<(), String> {
    win::reveal(path.parent().unwrap_or(path), path)
}

#[cfg(windows)]
mod win {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        ILCreateFromPathW, ILFree, SHFileOperationW, SHOpenFolderAndSelectItems, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
        FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW,
    };

    fn wide(path: &Path, extra_nul: bool) -> Vec<u16> {
        let mut w: Vec<u16> = path.as_os_str().encode_wide().collect();
        w.push(0);
        if extra_nul {
            w.push(0);
        }
        w
    }

    /// SHFileOperationW + FOF_ALLOWUNDO = 进回收站（资源管理器里按 Delete 也是这样）；不弹任何系统窗口。
    /// pFrom 要以两个 \0 结尾
    pub fn recycle(path: &Path) -> Result<(), String> {
        let from = wide(path, true);
        let mut op = SHFILEOPSTRUCTW {
            wFunc: FO_DELETE,
            pFrom: PCWSTR(from.as_ptr()),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
            ..Default::default()
        };
        let r = unsafe { SHFileOperationW(&mut op) };
        if r == 0 && !op.fAnyOperationsAborted.as_bool() {
            Ok(())
        } else {
            crate::log!(Warn, "移到回收站失败，返回 {r}");
            Err(crate::tr!("无法移至回收站（错误 {r}）", "Couldn't move to the Recycle Bin (error {r})"))
        }
    }

    /// 打开文件夹并选中文件（资源管理器「打开文件所在的位置」用的同一个系统函数）。
    /// 由已经在运行的资源管理器打开，以管理员身份运行时打开的窗口也是普通权限
    pub fn reveal(dir: &Path, path: &Path) -> Result<(), String> {
        if path == dir {
            crate::shell_open::open(dir.as_os_str());
            return Ok(());
        }
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let (d, p) = (wide(dir, false), wide(path, false));
        let r = unsafe {
            let folder = ILCreateFromPathW(PCWSTR(d.as_ptr()));
            let item = ILCreateFromPathW(PCWSTR(p.as_ptr()));
            let r = if folder.is_null() || item.is_null() {
                Err(crate::tr!("找不到「{}」", "Can't find \"{}\"", path.display()))
            } else {
                SHOpenFolderAndSelectItems(folder, Some(&[item.cast_const()]), 0).map_err(|e| e.to_string())
            };
            ILFree(Some(folder.cast_const()));
            ILFree(Some(item.cast_const()));
            r
        };
        if com {
            unsafe { CoUninitialize() };
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pluckr-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn valid_name_follows_windows_rules() {
        for ok in ["笔记.md", "a b.md", "con2.md", "com0.md", ".hidden", "console.md", "a.b.c"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", ".", "..", "a/b.md", r"a\b.md", "a:b", "a?.md", "x.md.", "x.md ", "CON", "con.md", "Aux.txt", "nul", "com1.md", "LPT9", "a\u{7}.md", "x.md.pluckr-tmp"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(!valid_name(&"长".repeat(201)));
        assert!(valid_name(&"长".repeat(200)));
    }

    #[test]
    fn write_read_list_rename_trash() {
        let root = temp_root("files");
        let f = Files::new(&root, "memo");
        // 文件夹还没有：空列表，不报错
        assert_eq!(f.list("", true).unwrap(), json!([]));
        f.write("一.md", "# 一\n正文").unwrap();
        f.write("二.md", "二").unwrap();
        f.write("一.md", "# 一\n改过").unwrap();
        assert_eq!(f.read("一.md").unwrap(), "# 一\n改过");
        // 不是 UTF-8 的（GBK 的「你好」）：列出来但没有内容，读就报错，不给乱码；对照：同样两个字的 UTF-8
        fs::write(root.join("memo").join("gbk.md"), [0xc4, 0xe3, 0xba, 0xc3]).unwrap();
        fs::write(root.join("memo").join("utf8.md"), "你好").unwrap();
        let listed = f.list("", true).unwrap();
        let text = |name: &str| listed.as_array().unwrap().iter().find(|x| x["name"] == name).unwrap()["text"].clone();
        assert_eq!((text("gbk.md"), text("utf8.md")), (Value::Null, json!("你好")));
        assert!(f.read("gbk.md").is_err());
        assert_eq!(f.read("utf8.md").unwrap(), "你好");
        f.remove("gbk.md").unwrap();
        f.remove("utf8.md").unwrap();
        // 上次断电留下的临时文件不列出；没有临时文件残留
        fs::write(root.join("memo").join("三.md.pluckr-tmp"), "x").unwrap();
        let mut names: Vec<(String, Value)> = f
            .list("", true)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|i| (i["name"].as_str().unwrap().to_string(), i["text"].clone()))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(names, vec![("一.md".into(), json!("# 一\n改过")), ("二.md".into(), json!("二"))]);
        assert!(f.list("", false).unwrap()[0].get("text").is_none());
        // 新建：同名的不盖掉，返回 false；对照：没有的写成
        assert!(!f.create("二.md", "新").unwrap());
        assert_eq!(f.read("二.md").unwrap(), "二");
        assert!(f.create("四.md", "新").unwrap());
        assert_eq!(f.read("四.md").unwrap(), "新");
        f.remove("四.md").unwrap();
        assert!(f.create("../四.md", "x").is_err(), "名字不对照样报错，不是 false");
        // 改名：目标已存在就拒绝，两个文件都不动
        assert!(f.rename("一.md", "二.md").is_err());
        assert_eq!(f.read("二.md").unwrap(), "二");
        f.rename("一.md", "壹.md").unwrap();
        assert!(f.read("一.md").is_err());
        assert_eq!(f.read("壹.md").unwrap(), "# 一\n改过");
        // 删除只删这一个
        f.trash("壹.md").unwrap();
        assert!(f.read("壹.md").is_err());
        assert_eq!(f.read("二.md").unwrap(), "二");
        assert!(f.trash("壹.md").is_err());
        // 跑不出自己的文件夹
        for bad in ["../x.md", r"..\x.md", "sub/../../x.md", "/x.md", "a/b/c/d/e.md", "sub//x.md"] {
            assert!(f.write(bad, "x").is_err(), "{bad}");
            assert!(f.read(bad).is_err(), "{bad}");
        }
        assert!(!root.join("x.md").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn bytes_and_copy_in_out() {
        let root = temp_root("files-bytes");
        let f = Files::new(&root, "memo");
        let png = [0x89u8, b'P', b'N', b'G', 0, 0xff];
        f.write_bytes("assets/a.png", &png).unwrap();
        assert_eq!(fs::read(root.join("memo/assets/a.png")).unwrap(), png);
        // 复制进来：外面的文件不动
        let outside = root.join("外面.png");
        fs::write(&outside, [1u8, 2, 3]).unwrap();
        f.copy_in(&outside, "assets/b.png").unwrap();
        assert_eq!(fs::read(root.join("memo/assets/b.png")).unwrap(), [1, 2, 3]);
        assert!(outside.exists());
        assert!(f.copy_in(&root.join("没有.png"), "assets/c.png").is_err());
        assert!(f.copy_in(Path::new("外面.png"), "assets/c.png").is_err(), "相对路径不认");
        // 复制出去：目标文件夹没有就建，同名的盖掉
        let dst = root.join("导出/assets/a.png");
        f.copy_out("assets/a.png", &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), png);
        f.copy_out("assets/b.png", &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), [1, 2, 3]);
        // 名字照样跑不出自己的文件夹
        assert!(f.write_bytes("../x.png", &png).is_err());
        assert!(f.copy_in(&outside, "../x.png").is_err());
        assert!(f.copy_out("../外面.png", &root.join("y.png")).is_err());
        assert!(!root.join("x.png").exists() && !root.join("y.png").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn subfolder_move_list_and_remove() {
        let root = temp_root("files-sub");
        let f = Files::new(&root, "memo");
        f.write("笔记.md", "内容").unwrap();
        f.write("留着.md", "别动").unwrap();
        // 挪进还没有的子文件夹：自动建；根目录的列表里不再有它，也不列出子文件夹本身
        f.rename("笔记.md", ".trash/1-笔记.md").unwrap();
        let names = |dir: &str| -> Vec<String> {
            let mut v: Vec<String> = f.list(dir, false).unwrap().as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap().to_string()).collect();
            v.sort();
            v
        };
        assert_eq!(names(""), vec!["留着.md"]);
        assert_eq!(names(".trash"), vec!["1-笔记.md"]);
        assert_eq!(f.read(".trash/1-笔记.md").unwrap(), "内容");
        // 挪回来；再挪进去后直接删
        f.rename(".trash/1-笔记.md", "笔记.md").unwrap();
        assert_eq!(names(".trash"), Vec::<String>::new());
        f.rename("笔记.md", ".trash/2-笔记.md").unwrap();
        f.remove(".trash/2-笔记.md").unwrap();
        assert!(f.remove(".trash/2-笔记.md").is_err());
        assert_eq!(names(""), vec!["留着.md"]);
        // 子文件夹里也能直接写
        f.write(".trash/3-新.md", "x").unwrap();
        assert_eq!(names(".trash"), vec!["3-新.md"]);
        fs::remove_dir_all(&root).unwrap();
    }
}
