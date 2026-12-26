//! 本机文件搜索：Everything 当引擎，藏在后台，
//! 用户看到的只有 Pluckr 一个软件。只有这里管 Everything。
//!
//! - 本体：随安装包带的 Everything 1.4.1（安装目录 everything/everything.exe，tauri.windows.conf.json 映射）。
//!   以单独的实例名 INSTANCE 运行（和用户自己装的 Everything 互不干扰），`-startup` 不开窗口，配置 `show_tray_icon=0` 不显示托盘图标；
//!   配置和索引放在数据文件夹 everything/（每次启动前重写配置，见 ini_text）。
//! - 权限：普通权限读不了 NTFS 文件总表，靠 Everything 服务（安装包装上，src-tauri/windows/hooks.nsh；没装好时插件里给「修复」）。
//!   命名实例默认找自己名字的服务通道，所以配置里用 service_pipe_name 指向默认服务（在 Windows 上实测）。
//! - 生命周期：本软件启动、插件启用 → start；插件停用、本软件退出 → stop（`-exit` 会把索引存盘，下次启动 0.25 秒就能查）。
//!   用户自己开着 Everything（1.4 的默认实例、1.5 测试版的 1.5a）时直接问它，不起第二份；我们的已经在跑就关掉，不白占约 39 MB 内存。
//!   它被关掉了，下次搜索时换成我们自己的。
//! - 启停要几百毫秒到几秒，期间拿着引擎的锁：插件页面等着，面板搜索框不等（search_in_panel），这次先不出文件。
//! - 查询：Everything 1.4 的窗口消息协议（query_bytes / parse_reply，自己写的，见下面那一节的说明）。结果给面板搜索框（lib.rs 的 search_plugins，插件设置里勾了才查）和「文件搜索」插件（helper.searchFiles）。
//! - 图标：按扩展名取一次存下（程序、快捷方式这类每个文件图标不同的按路径），见 icon_key。
#![cfg_attr(not(windows), allow(dead_code))] // 引擎只在 Windows 上跑，纯逻辑在各平台都能测

use crate::plugins::Hit;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant, SystemTime};

/// 「文件搜索」插件的 id（plugins/file-search）
pub const PLUGIN: &str = "file-search";
/// 插件设置里「在面板搜索中显示文件」的 key
pub const SHOW_IN_PANEL: &str = "showInPanel";
/// 文件在面板搜索结果（Hit）里的「插件 id」（插件 id 只许小写字母、数字、短横线，不会撞）；code 是完整路径
pub const FILE: &str = "@file";
/// 面板搜索框：打几个字以上才查文件、最多出几条
pub const PANEL_MIN_CHARS: usize = 2;
pub const PANEL_MAX: u32 = 5;
/// 插件页面一次最多列几条
pub const PAGE_MAX: u32 = 200;
/// 我们自己的 Everything 实例名
const INSTANCE: &str = "Pluckr";

/// 现在能不能搜（插件页面按它显示提示）
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Ready,
    /// 刚拉起 Everything，还没连上
    Starting,
    /// 正在建索引（第一次约 2 秒）
    Indexing,
    /// 普通权限、服务装了但没在运行：建不出索引，要「修复」
    NoService,
    /// 普通权限、服务没装（安装时没勾「文件搜索」）：要「安装」（这时叫安装，不叫修复）
    NotInstalled,
    /// 引擎起不来（配置写不进、程序启动失败）：不再自动重试，插件里说明
    Failed,
}

/// 排序（插件页面的下拉框；面板固定按修改时间）
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Modified,
    Name,
    Size,
}

/// 类型筛选（插件页面的标签，照 Everything 的筛选器）
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    All,
    Folder,
    Doc,
    Pic,
    Audio,
    Video,
    Zip,
    Exe,
}

/// 对文件做什么：打开 / 以管理员身份运行 / 打开文件所在的位置
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Open,
    Admin,
    Locate,
}

/// 一条结果（插件页面、面板共用）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileItem {
    pub path: String,
    pub name: String,
    /// 所在文件夹
    pub dir: String,
    pub folder: bool,
    /// 字节数（文件夹没有）
    pub size: Option<u64>,
    /// 修改时间（1970 年起的毫秒）
    pub modified: Option<i64>,
    /// Everything 标的高亮：命中的部分用 * 包起来，名字里本来的 * 写成 **
    pub highlight: String,
    /// 能以管理员身份运行（程序、脚本、快捷方式）
    pub runnable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub status: Status,
    /// 一共命中多少（items 只是前 max 条）
    pub total: usize,
    pub items: Vec<FileItem>,
}

impl Found {
    fn empty(status: Status) -> Self {
        Found { status, total: 0, items: Vec::new() }
    }
}

/// 交给 Everything 的搜索文字：类型筛选写成 folder: / ext:扩展名;…，后面是用户打的字原样（Everything 的语法都能用）。
/// 不用 doc: pic: 这类写法：它们是 Everything「筛选器」列表里的宏，我们的实例用自己的配置、没有那份列表，写了一个也搜不到。
/// 扩展名照 Everything 1.4.1 默认筛选器的原文（从 everything.exe 里读出来的），只多加了 md、et、dps（文档）和 heic、heif、avif、svg（图片）
pub fn build_query(kind: Kind, text: &str) -> String {
    let prefix = match kind {
        Kind::All => "",
        Kind::Folder => "folder:",
        Kind::Doc => {
            "ext:c;chm;cpp;csv;cxx;doc;docm;docx;dot;dotm;dotx;h;hpp;htm;html;hxx;ini;java;lua;mht;mhtml;odt;pdf;potx;potm;ppam;ppsm;ppsx;pps;ppt;pptm;pptx;rtf;sldm;sldx;thmx;txt;vsd;wpd;wps;wri;xlam;xls;xlsb;xlsm;xlsx;xltm;xltx;xml;md;et;dps"
        }
        Kind::Pic => "ext:ani;bmp;gif;ico;jpe;jpeg;jpg;pcx;png;psd;tga;tif;tiff;webp;wmf;heic;heif;avif;svg",
        Kind::Audio => {
            "ext:aac;ac3;aif;aifc;aiff;au;cda;dts;fla;flac;it;m1a;m2a;m3u;m4a;m4b;m4p;mid;midi;mka;mod;mp2;mp3;mpa;ogg;ra;rmi;snd;spc;umx;voc;wav;wma;xm"
        }
        Kind::Video => {
            "ext:3g2;3gp;3gp2;3gpp;amr;amv;asf;avi;bdmv;bik;d2v;divx;drc;dsa;dsm;dss;dsv;evo;f4v;flc;fli;flic;flv;hdmov;ifo;ivf;m1v;m2p;m2t;m2ts;m2v;m4v;mkv;mp2v;mp4;mp4v;mpe;mpeg;mpg;mpls;mpv2;mpv4;mov;mts;ogm;ogv;pss;pva;qt;ram;ratdvd;rm;rmm;rmvb;roq;rpm;smil;smk;swf;tp;tpr;ts;vob;vp6;webm;wm;wmp;wmv"
        }
        Kind::Zip => {
            "ext:7z;ace;arj;bz2;cab;gz;gzip;jar;r00;r01;r02;r03;r04;r05;r06;r07;r08;r09;r10;r11;r12;r13;r14;r15;r16;r17;r18;r19;r20;r21;r22;r23;r24;r25;r26;r27;r28;r29;rar;tar;tgz;z;zip"
        }
        Kind::Exe => "ext:bat;cmd;exe;msi;msp;scr",
    };
    let text = text.trim();
    match (prefix.is_empty(), text.is_empty()) {
        (true, _) => text.to_string(),
        (false, true) => prefix.to_string(),
        (false, false) => format!("{prefix} {text}"),
    }
}

/// 文件搜索插件设置里的选项（plugin.json 的 settings：常用的几项 + 高级的「Everything 配置」）。
/// 排除 / 只包含 写进我们实例的配置文件（改了要重启实例，见 win 的 set_enabled），搜索选项每次查询时带上（search_flags）。
/// 用户自己开着的 Everything 只认搜索选项，排除 / 只包含 按它自己的设置
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// 排除的文件夹（完整路径）
    pub exclude_folders: Vec<String>,
    pub exclude_hidden: bool,
    pub exclude_system: bool,
    /// 只包含 / 排除的文件：分号分隔的通配符（Everything 原样认，如 *.tmp;*.log）
    pub include_only_files: String,
    pub exclude_files: String,
    pub match_case: bool,
    pub match_whole_word: bool,
    pub match_diacritics: bool,
    pub match_path: bool,
    /// 高级：直接写进配置文件的 key=value，一行一个（固定项、上面这些设置管的项不认，见 ini_text）
    pub extra: String,
}

impl Default for Options {
    /// 和 plugin.json 里的默认值一致（插件设置读不到时用）
    fn default() -> Self {
        Options::from_settings(&Default::default())
    }
}

impl Options {
    /// 从插件设置（已带上 plugin.json 的默认值）读；没写的项按 plugin.json 的默认
    pub fn from_settings(m: &std::collections::BTreeMap<String, String>) -> Self {
        let text = |k: &str, d: &str| m.get(k).map(String::as_str).unwrap_or(d).trim().to_string();
        let on = |k: &str, d: bool| m.get(k).map_or(d, |v| v == "true");
        Options {
            exclude_folders: text("excludeFolders", r"C:\Windows").lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(),
            exclude_hidden: on("excludeHidden", true),
            exclude_system: on("excludeSystem", true),
            include_only_files: text("includeOnlyFiles", ""),
            exclude_files: text("excludeFiles", ""),
            match_case: on("matchCase", false),
            match_whole_word: on("matchWholeWord", false),
            match_diacritics: on("matchDiacritics", false),
            match_path: on("matchPath", false),
            // 「高级」的开关关着时不认（默认关，打开才能填）
            extra: if on("everythingIniOn", false) { m.get("everythingIni").cloned().unwrap_or_default() } else { String::new() },
        }
    }

    /// EVERYTHING_IPC_QUERY2 的 search_flags：区分大小写 1、全字匹配 2、匹配路径 4、区分变音符号 0x10（SDK 的 EVERYTHING_IPC_MATCH*）
    pub fn search_flags(&self) -> u32 {
        [(self.match_case, 0x1), (self.match_whole_word, 0x2), (self.match_path, 0x4), (self.match_diacritics, 0x10)]
            .iter()
            .filter(|(on, _)| *on)
            .fold(0, |a, (_, bit)| a | bit)
    }
}

/// 我们的实例一定要的配置：不显示托盘图标、关掉窗口照样在后台跑（我们从不开它的窗口）、
/// 命名实例默认找「Everything Service (Pluckr)」没有这个服务，指向安装包装的默认服务。「Everything 配置」里写了也不认
const FORCED: [(&str, &str); 3] = [("show_tray_icon", "0"), ("run_in_background", "1"), ("service_pipe_name", r"\\.\PIPE\Everything Service")];

/// 我们自己的实例的配置（每次启动前重写；其余用 Everything 的默认，它退出时会把完整配置写回这个文件）。
/// 格式（在 Everything 1.4.1 上试过）：排除的文件夹写成 "C:\\a","D:\\b"（Everything 写回的样子；引号里单个 \ 会被当成转义吞掉），
/// 排除 / 只包含的文件写分号分隔的通配符
pub fn ini_text(o: &Options) -> String {
    // 值里的换行、NUL 去掉：配置文件一行一项，带换行的值会多出一个配置项，「固定项只写一次」就不成立了
    let clean = |v: &str| v.chars().filter(|c| !matches!(c, '\r' | '\n' | '\0')).collect::<String>();
    let folders: Vec<String> = o.exclude_folders.iter().filter(|f| !f.contains('"')).map(|f| format!("\"{}\"", clean(f).replace('\\', "\\\\"))).collect();
    let flag = |b: bool| if b { "1" } else { "0" };
    let mut lines: Vec<String> = FORCED.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let ours = [
        ("exclude_folders", folders.join(",")),
        ("exclude_hidden_files_and_folders", flag(o.exclude_hidden).into()),
        ("exclude_system_files_and_folders", flag(o.exclude_system).into()),
        ("include_only_files", clean(&o.include_only_files)),
        ("exclude_files", clean(&o.exclude_files)),
        // 大小、修改时间建进索引并能快速排序（插件按修改时间排是默认）
        ("index_size", "1".into()),
        ("fast_size_sort", "1".into()),
        ("index_date_modified", "1".into()),
        ("fast_date_modified_sort", "1".into()),
        // 不弹更新提示（更新跟着本软件的安装包走）
        ("check_for_updates_on_startup", "0".into()),
    ];
    lines.extend(ours.iter().map(|(k, v)| format!("{k}={v}")));
    // 高级：用户自己写的 key=value。固定项、上面已经管的项跳过（同一个键写两次不知道 Everything 认哪个）；不像配置项的行跳过
    let taken: Vec<&str> = FORCED.iter().map(|(k, _)| *k).chain(ours.iter().map(|(k, _)| *k)).collect();
    for line in o.extra.lines().map(str::trim) {
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') || taken.contains(&k) {
            continue;
        }
        lines.push(format!("{k}={}", clean(v.trim())));
    }
    format!("[Everything]\r\n{}\r\n", lines.join("\r\n"))
}

/// 服务能不能装成指向这个 everything.exe：只认 Program Files 里的（普通用户改不了）。服务以 SYSTEM 身份运行它登记的程序，
/// 程序放在普通用户能改的地方就等于把最高权限交出去；安装到自选位置的不装服务（安装包同一规则，hooks.nsh 的 PluckrServiceAllowed）
pub fn service_path_allowed(exe: &Path, program_files: &Path) -> bool {
    let (exe, pf) = (exe.to_string_lossy().to_lowercase(), program_files.to_string_lossy().to_lowercase());
    let pf = pf.trim_end_matches('\\');
    !pf.is_empty() && exe.starts_with(&format!("{pf}\\")) && !exe.contains("\\..\\")
}

/// 能以管理员身份运行的（资源管理器右键有「以管理员身份运行」的那几类）
pub fn runnable(path: &str) -> bool {
    matches!(ext_of(path).as_deref(), Some("exe" | "bat" | "cmd" | "com" | "msc" | "lnk"))
}

fn ext_of(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?;
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).filter(|e| !e.is_empty())
}

/// 图标存盘用的键：大多数文件同一扩展名一个图标，按扩展名存；每个文件图标各不相同的（程序、快捷方式、图标文件、网址快捷方式）按路径存；
/// 文件夹一个键（普通文件夹都一样）
pub fn icon_key(path: &str, folder: bool) -> String {
    if folder {
        return "<folder>".into();
    }
    match ext_of(path) {
        Some(e) if matches!(e.as_str(), "exe" | "lnk" | "ico" | "url" | "cur" | "ani" | "msc" | "cpl" | "scr" | "appref-ms") => path.to_lowercase(),
        Some(e) => format!(".{e}"),
        None => "<none>".into(),
    }
}

/// FILETIME（1601 年起的 100 纳秒）→ 1970 年起的毫秒；0 和全 1 表示没有
pub fn filetime_ms(ft: u64) -> Option<i64> {
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    (ft != 0 && ft != u64::MAX && ft >= EPOCH_DIFF).then(|| ((ft - EPOCH_DIFF) / 10_000) as i64)
}

// ───── Everything 1.4 的窗口消息协议（SDK 的 everything_ipc.h；1.5 也认）─────
// 查询：给 Everything 的窗口发 WM_COPYDATA（dwData = QUERY2W），内容是 EVERYTHING_IPC_QUERY2：7 个 DWORD + 以 0 结尾的 UTF-16 搜索文字；
// 回复：Everything 往我们给的窗口发 WM_COPYDATA，内容是 EVERYTHING_IPC_LIST2：5 个 DWORD（总数、条数、起点、字段、排序）+
// 每条 8 字节（flags、数据在整段里的偏移）；每条的数据按字段的位从低到高排：字符串 = DWORD 字数 + 那么多个 UTF-16 + 一个 0，
// 大小、时间 8 字节，属性等 4 字节。不用 everything-ipc 库：它 0.1.4 按实例名找窗口时类名少一个下划线，找不到命名实例

/// WM_COPYDATA 的 dwData：查询（宽字符版 QUERY2）
pub const COPYDATA_QUERY2W: usize = 18;
/// 向 Everything 要的字段：文件名、所在文件夹、完整路径、大小、修改时间、高亮的文件名
pub const REQUEST: u32 = 0x1 | 0x2 | 0x4 | 0x10 | 0x40 | 0x2000;
/// 每个字段的位和数据长度（0 = 字符串），按位从低到高：Everything 就按这个先后把字段排在每条结果后面
const FIELDS: [(u32, usize); 16] = [
    (0x1, 0),
    (0x2, 0),
    (0x4, 0),
    (0x8, 0),
    (0x10, 8),
    (0x20, 8),
    (0x40, 8),
    (0x80, 8),
    (0x100, 4),
    (0x200, 0),
    (0x400, 4),
    (0x800, 8),
    (0x1000, 8),
    (0x2000, 0),
    (0x4000, 0),
    (0x8000, 0),
];
/// LIST2 里每条的 flags：是文件夹
const ITEM_FOLDER: u32 = 0x1;

/// 排序在协议里的编号（EVERYTHING_IPC_SORT_*）
pub fn sort_code(sort: SortBy) -> u32 {
    match sort {
        SortBy::Name => 1,      // 名称升序
        SortBy::Size => 6,      // 大小降序
        SortBy::Modified => 14, // 修改时间降序
    }
}

/// 拼 EVERYTHING_IPC_QUERY2：回复窗口、回复时 dwData 填什么、搜索选项（Options::search_flags）、从第几条起、最多几条、要的字段、排序，后面是搜索文字
pub fn query_bytes(reply_hwnd: u32, reply_id: u32, flags: u32, offset: u32, max: u32, sort: u32, search: &str) -> Vec<u8> {
    let mut out: Vec<u8> = [reply_hwnd, reply_id, flags, offset, max, REQUEST, sort].iter().flat_map(|v| v.to_le_bytes()).collect();
    out.extend(search.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    out
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

/// 一次回复最多多大：200 条、每条三个最长的路径也就几百 KB，再大就是坏数据
pub const MAX_REPLY: usize = 8 << 20;

/// 解析 EVERYTHING_IPC_LIST2：(一共命中多少, 这次给的几条)。max = 这次最多要了几条。
/// 数据不对就返回 None，不读越界：条数超过要的、比总数还多、条目表或某条的数据超出这段、字符串没有结尾的 0
pub fn parse_reply(data: &[u8], max: u32) -> Option<(usize, Vec<FileItem>)> {
    let (total, count, fields) = (u32_at(data, 0)?, u32_at(data, 4)?, u32_at(data, 12)?);
    if count > max || count > total || data.len() > MAX_REPLY || 20 + count as usize * 8 > data.len() {
        return None;
    }
    let mut items = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let flags = u32_at(data, 20 + i * 8)?;
        let mut at = u32_at(data, 20 + i * 8 + 4)? as usize;
        let mut item = FileItem {
            path: String::new(),
            name: String::new(),
            dir: String::new(),
            folder: flags & ITEM_FOLDER != 0,
            size: None,
            modified: None,
            highlight: String::new(),
            runnable: false,
        };
        for (bit, len) in FIELDS {
            if fields & bit == 0 {
                continue;
            }
            if len == 0 {
                let n = u32_at(data, at)? as usize;
                if data.get(at + 4 + n * 2..at + 6 + n * 2)? != [0, 0] {
                    return None;
                }
                let units: Vec<u16> = data.get(at + 4..at + 4 + n * 2)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                let s = String::from_utf16_lossy(&units);
                match bit {
                    0x1 => item.name = s,
                    0x2 => item.dir = s,
                    0x4 => item.path = s,
                    0x2000 => item.highlight = s,
                    _ => {}
                }
                at += 4 + (n + 1) * 2;
            } else {
                match bit {
                    0x10 if !item.folder => item.size = u64_at(data, at).filter(|&n| n != u64::MAX),
                    0x40 => item.modified = filetime_ms(u64_at(data, at)?),
                    _ => {}
                }
                at += len;
            }
        }
        item.runnable = !item.folder && runnable(&item.path);
        items.push(item);
    }
    Some((total as usize, items))
}

/// 面板搜索结果里的一条文件（kind = file；has_path 在这里表示「能以管理员身份运行」，见 plugins.rs 的 Hit）
pub fn hit(f: &FileItem) -> Hit {
    Hit {
        plugin_id: FILE.into(),
        plugin_name: crate::tr!("文件", "File"),
        logo: None,
        main: String::new(),
        height: 0,
        width: 0,
        code: f.path.clone(),
        label: f.name.clone(),
        explain: f.path.clone(),
        auto_run: false,
        auto_run_setting: None,
        main_hide: false,
        kind: "file",
        has_settings: false,
        has_path: f.runnable,
        show_all: false,
    }
}

/// 对一个文件动手（面板的文件行、插件页面共用这一处）
pub fn act(path: &str, how: How) -> Result<(), String> {
    let p = Path::new(path);
    if !p.exists() {
        // 只写文件名：完整路径很长，显示它的地方窄，后半句会被截掉
        let name = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy();
        return Err(crate::tr!("未找到「{name}」，可能已移动或删除", "Can't find \"{name}\". It may have been moved or deleted"));
    }
    crate::log!(Info, "文件搜索：{how:?} 一个文件");
    #[cfg(windows)]
    match how {
        How::Open => {
            crate::shell_open::open(p.as_os_str());
            Ok(())
        }
        How::Admin if runnable(path) => {
            crate::shell_open::run_as_admin(p.as_os_str());
            Ok(())
        }
        How::Admin => Err(crate::tr!("此文件无法以管理员身份运行", "This file can't be run as administrator")),
        How::Locate => crate::files::reveal_path(p),
    }
    #[cfg(not(windows))]
    {
        let _ = how;
        Err(crate::tr!("仅支持 Windows", "Only works on Windows"))
    }
}

/// 安装时「选择组件」页勾没勾文件搜索（安装包写进注册表，见 hooks.nsh）；None = 没写过（开发版、e2e 直接跑 exe、更早的安装包、别的系统）
pub fn chosen_at_install() -> Option<bool> {
    #[cfg(windows)]
    return win::chosen_at_install();
    #[cfg(not(windows))]
    None
}

/// 图标存这么久就重新取：换了默认打开程序、程序更新换了图标，最多过这么久跟上
const ICON_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// 删掉 dir 里 before 之前存的图标；看不出时间的留着
fn prune_icons(dir: &Path, before: SystemTime) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < before) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// 最多等 wait 拿锁，到点还拿不到就返回 None。标准库的锁不能带时限地等，隔几毫秒试一次
fn lock_within<T>(m: &Mutex<T>, wait: Duration) -> Option<MutexGuard<'_, T>> {
    let end = Instant::now() + wait;
    loop {
        match m.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= end => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// Everything 引擎（AppState 里一份）
pub struct Engine {
    /// 随安装包带的 everything.exe
    exe: PathBuf,
    /// 数据文件夹 everything/：配置、索引、图标
    dir: PathBuf,
    /// 在后台线程里按现在的设置调一次 sync（lib.rs 的 sync_file_search）：搜索时发现要起、要关我们的实例，不在搜索里等
    resync: Box<dyn Fn() + Send + Sync>,
    #[cfg(windows)]
    inner: Mutex<win::Inner>,
}

impl Engine {
    pub fn new(exe: PathBuf, dir: PathBuf, resync: Box<dyn Fn() + Send + Sync>) -> Self {
        Engine {
            exe,
            dir,
            resync,
            #[cfg(windows)]
            inner: Default::default(),
        }
    }

    /// 清掉存了太久的图标，下次用到重新取。启动时在后台线程调一次
    pub fn prune_icons(&self) {
        if let Some(before) = SystemTime::now().checked_sub(ICON_MAX_AGE) {
            prune_icons(&self.dir.join("icons"), before);
        }
    }

    /// 文件的图标（PNG）：存过的直接读，没有就取一次存下
    pub fn icon(&self, path: &str) -> Option<Vec<u8>> {
        let folder = Path::new(path).is_dir();
        let file = self.dir.join("icons").join(crate::apps::icon_name(&icon_key(path, folder)));
        if let Ok(bytes) = std::fs::read(&file) {
            return Some(bytes);
        }
        #[cfg(windows)]
        {
            let bytes = crate::apps::shell_icon_png(path).map_err(|e| crate::log!(Debug, "取文件图标失败：{e}")).ok()?;
            let _ = std::fs::create_dir_all(file.parent()?);
            let _ = std::fs::write(&file, &bytes);
            Some(bytes)
        }
        #[cfg(not(windows))]
        None
    }
}

#[cfg(not(windows))]
impl Engine {
    pub fn sync(&self, _current: impl FnOnce() -> (bool, Options)) {}
    pub fn shutdown(&self) {}
    pub fn status(&self) -> Status {
        Status::Failed
    }
    pub fn search(&self, _text: &str, _kind: Kind, _sort: SortBy, _offset: u32, _max: u32) -> Result<Found, String> {
        let _ = (&self.exe, &self.dir);
        Err(crate::tr!("仅支持 Windows", "Only works on Windows"))
    }
    pub fn search_in_panel(&self, _text: &str) -> Option<Found> {
        let _ = &self.resync;
        None
    }
    pub fn repair(&self) -> Result<(), String> {
        Err(crate::tr!("仅支持 Windows", "Only works on Windows"))
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::cell::RefCell;
    use std::process::{Child, Command};
    use std::sync::Once;
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
        SERVICE_STATUS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, MsgWaitForMultipleObjects,
        PeekMessageW, RegisterClassW, SendMessageTimeoutW, TranslateMessage, HWND_MESSAGE, MSG, MSGFLT_ALLOW, PM_REMOVE, QS_ALLINPUT,
        SMTO_ABORTIFHUNG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WM_USER, WNDCLASSW,
    };

    /// Everything 的消息窗口类名：默认实例是它，命名实例后面加 _(实例名)
    const CLASS: &str = "EVERYTHING_TASKBAR_NOTIFICATION";
    /// 用户自己的 Everything：1.4 的默认实例、1.5 测试版的实例名
    const OTHERS: [Option<&str>; 2] = [None, Some("1.5a")];
    /// EVERYTHING_IPC_IS_DB_LOADED（发给 Everything 窗口的 WM_USER 消息的 wParam）
    const IS_DB_LOADED: usize = 401;
    /// 一次查询最多等多久（面板每打一个字查一次，Everything 正常几毫秒就回）
    const QUERY_TIMEOUT: Duration = Duration::from_millis(1500);
    /// 面板搜索最多等引擎的锁多久：前一个字、插件页面的查询几毫秒就完，等得到；在启停 Everything 就等不到，这次不出文件
    const PANEL_WAIT: Duration = Duration::from_millis(100);
    /// 搜索时请后台启停一次之后，隔这么久才再请：起不来（exe 被拦、窗口出不来）时不会每打一个字就重来一遍
    const RESYNC_EVERY: Duration = Duration::from_secs(30);
    /// 回复里的 dwData（我们自己定，Everything 原样带回）
    const REPLY_ID: u32 = 0x5748;

    #[derive(Default)]
    pub struct Inner {
        enabled: bool,
        /// 本软件正在退出：不再拉起
        closing: bool,
        options: Options,
        /// 我们的实例启动时用的配置：和现在的设置不一样（插件设置改过）就重启它
        started_with: Option<String>,
        /// 搜索时在这之前不再请后台启停（RESYNC_EVERY）；启停成了就清掉
        resync_after: Option<Instant>,
        /// 我们拉起的进程：-exit 没让它退掉（窗口还没出来就要关）时按它结束
        child: Option<Child>,
    }

    impl Engine {
        /// 启停和配置更新只走这一个入口（本软件启动、插件启用 / 停用、插件设置保存后，lib.rs 的 sync_file_search）。
        /// current 在拿到锁以后才调：几次调用排着队，每次都按调用那一刻的设置来，最后一次一定是最新的设置。
        /// 要起进程、等它退出，调用方放在后台线程
        pub fn sync(&self, current: impl FnOnce() -> (bool, Options)) {
            let mut inner = self.inner.lock().unwrap();
            if inner.closing {
                return;
            }
            let (on, options) = current();
            inner.enabled = on;
            inner.options = options;
            let _ = self.settle(&mut inner);
        }

        /// 该跑我们的实例就让它跑着，不该跑（插件停用、用户自己开着 Everything）就关掉
        fn settle(&self, inner: &mut Inner) -> Result<(), String> {
            if inner.enabled && other().is_none() {
                return self.ensure_ours(inner).map(|_| ());
            }
            if inner.enabled && ours().is_some() {
                crate::log!(Info, "文件搜索：用户自己开着 Everything，改问它，关掉我们的实例");
            }
            self.stop(inner);
            Ok(())
        }

        /// 请后台按现在的情况启停一次，不等它
        fn ask_resync(&self, inner: &mut Inner) {
            let now = Instant::now();
            if inner.resync_after.is_none_or(|t| now >= t) {
                inner.resync_after = Some(now + RESYNC_EVERY);
                (self.resync)();
            }
        }

        /// 本软件退出：先不许再拉起，等正在进行的启动收尾（它拿着锁），再关掉我们的实例
        pub fn shutdown(&self) {
            let mut inner = self.inner.lock().unwrap();
            inner.closing = true;
            inner.enabled = false;
            self.stop(&mut inner);
        }

        /// 我们的实例在跑、并且配置和现在的设置一致
        fn ours_ready(&self, inner: &Inner) -> Option<HWND> {
            ours().filter(|_| inner.started_with.as_deref() == Some(ini_text(&inner.options).as_str()))
        }

        /// 我们的实例：ours_ready 就用它；配置不一致（插件设置改过、上次没正常退出留下的）就重启；没在跑就拉起
        fn ensure_ours(&self, inner: &mut Inner) -> Result<HWND, String> {
            if let Some(h) = self.ours_ready(inner) {
                return Ok(h);
            }
            if ours().is_some() {
                crate::log!(Info, "文件搜索：Everything 实例的配置和现在的设置不一致，重启");
                self.stop(inner);
            }
            let r = self.start(inner, ini_text(&inner.options));
            // 起来了：以后它又没了（被结束），马上能再请；没起来：从现在起过一阵再试
            inner.resync_after = r.is_err().then(|| Instant::now() + RESYNC_EVERY);
            r
        }

        /// 拉起我们的实例：配置写不进、程序起不来、窗口 3 秒内没出来都算失败（不启动、不记成已用的配置）
        fn start(&self, inner: &mut Inner, ini: String) -> Result<HWND, String> {
            if inner.closing {
                return Err(crate::tr!("Pluckr 正在退出", "Pluckr is closing"));
            }
            std::fs::create_dir_all(&self.dir).and_then(|_| std::fs::write(self.dir.join("everything.ini"), &ini)).map_err(|e| {
                crate::log!(Warn, "文件搜索：写 Everything 配置失败：{e}");
                crate::tr!("无法写入文件搜索的配置：{e}", "Couldn't write the file search settings: {e}")
            })?;
            let child = Command::new(&self.exe)
                .args(["-instance", INSTANCE, "-startup", "-config"])
                .arg(self.dir.join("everything.ini"))
                .arg("-db")
                .arg(self.dir.join("everything.db"))
                .spawn()
                .map_err(|e| {
                    crate::log!(Warn, "文件搜索：启动 Everything 失败（{}）：{e}", self.exe.display());
                    crate::tr!("无法启动文件搜索引擎：{e}", "Couldn't start the file search engine: {e}")
                })?;
            inner.child = Some(child);
            // 等它的窗口出来（一般零点几秒），免得紧接着的查询以为没起、又起一个
            let end = Instant::now() + Duration::from_secs(3);
            while ours().is_none() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(50));
            }
            match ours() {
                Some(h) => {
                    crate::log!(Info, "文件搜索：已启动 Everything 实例 {INSTANCE}");
                    inner.started_with = Some(ini);
                    Ok(h)
                }
                None => {
                    crate::log!(Warn, "文件搜索：Everything 实例 3 秒内没有出来");
                    self.stop(inner);
                    Err(crate::tr!("文件搜索引擎未启动", "The file search engine didn't start"))
                }
            }
        }

        /// 关掉我们的实例（-exit 让它存好索引再退）；用户自己的 Everything 不动。
        /// 窗口还没出来、-exit 没用时，按拉起时留的进程结束它。最多等几秒
        fn stop(&self, inner: &mut Inner) {
            inner.started_with = None;
            if ours().is_some() {
                let r = Command::new(&self.exe).args(["-instance", INSTANCE, "-exit"]).status();
                crate::log!(Info, "文件搜索：关闭 Everything 实例 {INSTANCE}（{r:?}）");
            }
            let end = Instant::now() + Duration::from_secs(5);
            if let Some(mut child) = inner.child.take() {
                while matches!(child.try_wait(), Ok(None)) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if matches!(child.try_wait(), Ok(None)) {
                    crate::log!(Warn, "文件搜索：Everything 实例没有自己退出，结束它");
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            // 上次没正常退出留下的实例没有进程句柄，只能等它的窗口消失
            while ours().is_some() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(100));
            }
            if ours().is_none() {
                inner.resync_after = None;
            }
        }

        /// 现在要问的 Everything（窗口，是不是我们的）：用户自己开着的优先，否则我们的
        fn target(&self, inner: &mut Inner) -> Result<(HWND, bool), String> {
            match self.users(inner) {
                Some(h) => Ok((h, false)),
                None => self.ensure_ours(inner).map(|h| (h, true)),
            }
        }

        /// 用户自己开着的 Everything。我们的实例这时用不着了，还在跑就请后台关掉
        fn users(&self, inner: &mut Inner) -> Option<HWND> {
            let h = other()?;
            if ours().is_some() {
                self.ask_resync(inner);
            }
            Some(h)
        }

        fn status_of(&self, hwnd: HWND, ours: bool) -> Status {
            if db_loaded(hwnd) {
                return Status::Ready;
            }
            // 以管理员身份运行时 Everything 自己就能读文件总表，用不着服务
            if !ours || crate::elevation::is_elevated() {
                return Status::Indexing;
            }
            match service() {
                None => Status::NotInstalled,
                Some(false) => Status::NoService,
                Some(true) => Status::Indexing,
            }
        }

        pub fn status(&self) -> Status {
            let mut inner = self.inner.lock().unwrap();
            if !inner.enabled {
                return Status::Starting;
            }
            match self.target(&mut inner) {
                Ok((h, ours)) => self.status_of(h, ours),
                Err(_) => Status::Failed,
            }
        }

        /// 从第 offset 条起最多要 max 条（插件页面滚到底接着要下一页）
        pub fn search(&self, text: &str, kind: Kind, sort: SortBy, offset: u32, max: u32) -> Result<Found, String> {
            // 一次只查一个（面板和插件页面同时查时排队）
            let mut inner = self.inner.lock().unwrap();
            if !inner.enabled {
                return Err(crate::tr!("文件搜索已停用", "File search is turned off"));
            }
            let target = self.target(&mut inner)?;
            self.ask(&inner, target, text, kind, sort, offset, max)
        }

        /// 面板搜索框要的文件。和应用、插件功能合成一次返回，所以不等 Everything 启停：正在启停、或我们的实例没在跑，
        /// 就返回 None（没在跑的请后台拉起，用户接着打字就有了）
        pub fn search_in_panel(&self, text: &str) -> Option<Found> {
            let mut inner = lock_within(&self.inner, PANEL_WAIT)?;
            if !inner.enabled {
                return None;
            }
            let target = match self.users(&mut inner) {
                Some(h) => (h, false),
                None => match self.ours_ready(&inner) {
                    Some(h) => (h, true),
                    None => {
                        self.ask_resync(&mut inner);
                        return None;
                    }
                },
            };
            self.ask(&inner, target, text, Kind::All, SortBy::Modified, 0, PANEL_MAX).ok()
        }

        /// 向 target（窗口，是不是我们的）查一次
        #[allow(clippy::too_many_arguments)]
        fn ask(&self, inner: &Inner, target: (HWND, bool), text: &str, kind: Kind, sort: SortBy, offset: u32, max: u32) -> Result<Found, String> {
            let (hwnd, ours) = target;
            let status = self.status_of(hwnd, ours);
            if status != Status::Ready {
                return Ok(Found::empty(status));
            }
            let search = build_query(kind, text);
            if search.is_empty() {
                return Ok(Found::empty(Status::Ready));
            }
            let (total, items) = query(hwnd, &search, inner.options.search_flags(), offset, max, sort_code(sort)).map_err(|e| {
                crate::log!(Warn, "文件搜索：查询失败：{e}");
                crate::tr!("搜索失败，请重试", "Search failed. Try again")
            })?;
            Ok(Found { status: Status::Ready, total, items })
        }

        /// 「安装」「修复」：以管理员身份让 Everything 服务跑起来（会弹一次 UAC），确认服务真的在运行了，再重启我们的实例让它连上服务。
        /// 服务已经有了（可能是用户自己装的 Everything 的）就只启动它，不改它指向的程序：
        /// 不然以后卸载本软件时会被当成我们的删掉（hooks.nsh 只删指向我们安装目录的）。
        /// 新装服务只认 Program Files 里的 everything.exe（service_path_allowed）
        pub fn repair(&self) -> Result<(), String> {
            let installing = service().is_none();
            if installing && !program_files().is_some_and(|pf| service_path_allowed(&self.exe, &pf)) {
                return Err(crate::tr!(
                    "Pluckr 未安装在 Program Files 中，无法安装文件搜索服务。请将 Pluckr 安装到 Program Files，或以管理员身份运行 Pluckr",
                    "Pluckr isn't installed in Program Files, so the file search service can't be installed. Install Pluckr to Program Files, or run Pluckr as administrator"
                ));
            }
            let args = if installing { "-install-service" } else { "-start-service" };
            crate::log!(Info, "文件搜索：修复（{args}）");
            crate::shell_open::run_as_admin_wait(self.exe.as_os_str(), args, Duration::from_secs(60)).map_err(|e| match e {
                crate::shell_open::AdminError::Cancelled => crate::tr!("已取消", "Canceled"),
                crate::shell_open::AdminError::Failed(e) => crate::tr!("无法安装文件搜索服务：{e}", "Couldn't install the file search service: {e}"),
            })?;
            // 以服务真的在运行为准（不信子进程的退出码）
            let end = Instant::now() + Duration::from_secs(5);
            while service() != Some(true) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(200));
            }
            if service() != Some(true) {
                return Err(crate::tr!("文件搜索服务未启动，请重试", "The file search service didn't start. Try again"));
            }
            let mut inner = self.inner.lock().unwrap();
            self.stop(&mut inner);
            self.settle(&mut inner)
        }
    }

    /// 本机的 Program Files（64 位的那个）
    fn program_files() -> Option<PathBuf> {
        std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles")).map(PathBuf::from)
    }

    fn find(instance: Option<&str>) -> Option<HWND> {
        let class = match instance {
            None => CLASS.to_string(),
            Some(name) => format!("{CLASS}_({name})"),
        };
        unsafe { FindWindowW(&HSTRING::from(class), PCWSTR::null()) }.ok().filter(|h| !h.is_invalid())
    }

    /// 我们的实例
    fn ours() -> Option<HWND> {
        find(Some(INSTANCE))
    }

    /// 用户自己开着的 Everything（不是我们的实例）
    fn other() -> Option<HWND> {
        OTHERS.iter().find_map(|name| find(*name))
    }

    /// 索引建好了没有（没响应也当没好）
    fn db_loaded(hwnd: HWND) -> bool {
        let mut r = 0usize;
        let sent = unsafe { SendMessageTimeoutW(hwnd, WM_USER, WPARAM(IS_DB_LOADED), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut r)) };
        sent.0 != 0 && r != 0
    }

    thread_local! {
        /// 这个线程上正在等的回复（回复窗口建在调用 query 的线程上，消息也在这个线程上处理）
        static REPLY: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn reply_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_COPYDATA {
            let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            if cds.dwData == REPLY_ID as usize && !cds.lpData.is_null() && (cds.cbData as usize) <= MAX_REPLY {
                let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) }.to_vec();
                REPLY.with(|r| *r.borrow_mut() = Some(bytes));
            }
            return LRESULT(1);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// 发一次查询、等回复：在当前线程建一个只收消息的隐藏窗口当回复地址，发完一边处理消息一边等；发和等一共最多 QUERY_TIMEOUT
    fn query(everything: HWND, search: &str, flags: u32, offset: u32, max: u32, sort: u32) -> Result<(usize, Vec<FileItem>), String> {
        let end = Instant::now() + QUERY_TIMEOUT;
        static REGISTER: Once = Once::new();
        let class = w!("pluckr-everything-reply");
        unsafe {
            let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            REGISTER.call_once(|| {
                let wc = WNDCLASSW { lpfnWndProc: Some(reply_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
                RegisterClassW(&wc);
            });
            let reply = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )
            .map_err(|e| e.to_string())?;
            // 本软件以管理员身份运行、用户自己的 Everything 是普通权限时，Windows 默认拦下它发回来的 WM_COPYDATA（UIPI）
            let _ = ChangeWindowMessageFilterEx(reply, WM_COPYDATA, MSGFLT_ALLOW, None);
            REPLY.with(|r| *r.borrow_mut() = None);
            let request = query_bytes(reply.0 as usize as u32, REPLY_ID, flags, offset, max, sort, search);
            let cds = COPYDATASTRUCT { dwData: COPYDATA_QUERY2W, cbData: request.len() as u32, lpData: request.as_ptr() as *mut _ };
            let mut r = 0usize;
            // 不带 SMTO_BLOCK：等的时候照样处理发给本线程的消息，Everything 可能在这期间就把回复发过来
            let sent = SendMessageTimeoutW(
                everything,
                WM_COPYDATA,
                WPARAM(reply.0 as usize),
                LPARAM(&cds as *const _ as isize),
                SMTO_ABORTIFHUNG,
                QUERY_TIMEOUT.as_millis() as u32,
                Some(&mut r),
            );
            let mut got = None;
            if sent.0 != 0 && r != 0 {
                loop {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    got = REPLY.with(|r| r.borrow_mut().take());
                    let left = end.saturating_duration_since(Instant::now());
                    if got.is_some() || left.is_zero() {
                        break;
                    }
                    MsgWaitForMultipleObjects(None, false, left.as_millis() as u32, QS_ALLINPUT);
                }
            }
            let _ = DestroyWindow(reply);
            if sent.0 == 0 || r == 0 {
                return Err(crate::tr!("Everything 没有接收查询", "Everything didn't accept the query"));
            }
            let data = got.ok_or_else(|| crate::tr!("等 Everything 回复超时", "Timed out waiting for Everything to reply"))?;
            parse_reply(&data, max).ok_or_else(|| crate::tr!("Everything 的回复不对（不完整或条数不符）", "Everything sent a bad reply (incomplete, or the wrong number of results)"))
        }
    }

    /// 安装时勾没勾「文件搜索」（安装包写的 HKLM\Software\Pluckr 的 FileSearch，见 hooks.nsh）：
    /// None = 没写过（开发版、e2e 直接跑 exe、更早的安装包）
    pub fn chosen_at_install() -> Option<bool> {
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
        let mut value = 0u32;
        let mut size = 4u32;
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!("Software\\Pluckr"),
                w!("FileSearch"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut _),
                Some(&mut size),
            )
        };
        r.is_ok().then_some(value != 0)
    }

    /// Everything 服务：None = 没装，Some(在不在运行)。普通用户也能查
    fn service() -> Option<bool> {
        unsafe {
            let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).ok()?;
            let state = OpenServiceW(scm, w!("Everything"), SERVICE_QUERY_STATUS).ok().map(|svc| {
                let mut st = SERVICE_STATUS::default();
                let running = QueryServiceStatus(svc, &mut st).is_ok() && st.dwCurrentState == SERVICE_RUNNING;
                let _ = CloseServiceHandle(svc);
                running
            });
            let _ = CloseServiceHandle(scm);
            state
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn panel_waits_for_a_short_query_but_not_for_a_start_or_stop() {
        let m = Mutex::new(1);
        assert_eq!(lock_within(&m, Duration::ZERO).as_deref(), Some(&1));
        std::thread::scope(|s| {
            let hold = |ms| {
                let (locked, ready) = std::sync::mpsc::channel();
                let m = &m;
                s.spawn(move || {
                    let _guard = m.lock().unwrap();
                    locked.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(ms));
                });
                ready.recv().unwrap();
            };
            // 前一个查询占着几十毫秒：等得到
            hold(30);
            assert!(lock_within(&m, Duration::from_secs(5)).is_some());
            // 在启停：到点就走，不等它完
            hold(1500);
            let start = Instant::now();
            assert!(lock_within(&m, Duration::from_millis(50)).is_none());
            assert!(start.elapsed() < Duration::from_millis(1000), "{:?}", start.elapsed());
        });
    }

    #[test]
    fn only_icons_older_than_the_limit_are_pruned() {
        let dir = std::env::temp_dir().join(format!("pluckr-file-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        let save = |name: &str, age: Duration| {
            let f = std::fs::File::create(dir.join("icons").join(name)).unwrap();
            f.set_modified(SystemTime::now() - age).unwrap();
        };
        // 只差一分钟
        save("old.png", ICON_MAX_AGE + Duration::from_secs(60));
        save("recent.png", ICON_MAX_AGE - Duration::from_secs(60));
        Engine::new(PathBuf::new(), dir.clone(), Box::new(|| {})).prune_icons();
        let left: Vec<_> = std::fs::read_dir(dir.join("icons")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["recent.png"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn query_adds_everything_filter_before_text() {
        assert_eq!(build_query(Kind::All, "  报告 "), "报告");
        assert_eq!(build_query(Kind::Folder, ""), "folder:");
        // 不用 doc: 这类宏（我们的实例没有筛选器列表）；扩展名一个个列出来，前后不带别的
        let doc = build_query(Kind::Doc, "报告");
        assert!(doc.starts_with("ext:") && doc.ends_with(" 报告"), "{doc}");
        let exts = |k| build_query(k, "").trim_start_matches("ext:").split(';').map(str::to_string).collect::<Vec<_>>();
        for (k, ext) in [(Kind::Doc, "docx"), (Kind::Doc, "md"), (Kind::Pic, "png"), (Kind::Audio, "mp3"), (Kind::Video, "mp4"), (Kind::Zip, "zip"), (Kind::Exe, "exe")] {
            assert!(exts(k).iter().any(|e| e == ext), "{k:?} 应含 {ext}");
        }
        assert!(!exts(Kind::Doc).iter().any(|e| e == "mp4"), "干扰：视频不算文档");
        assert_eq!(build_query(Kind::All, "   "), "");
    }

    #[test]
    fn ini_hides_tray_and_uses_default_service() {
        let ini = ini_text(&Options::default());
        assert!(ini.starts_with("[Everything]\r\n"));
        assert!(ini.contains("\r\nshow_tray_icon=0\r\n"));
        assert!(ini.contains(r"service_pipe_name=\\.\PIPE\Everything Service"));
        // 默认（和 plugin.json 一致）：排除 C:\Windows、隐藏和系统文件
        assert!(ini.contains(r#"exclude_folders="C:\\Windows""#), "{ini}");
        assert!(ini.contains("exclude_hidden_files_and_folders=1") && ini.contains("exclude_system_files_and_folders=1"));
    }

    #[test]
    fn ini_writes_settings_in_everything_format() {
        let m = BTreeMap::from([
            ("excludeFolders".to_string(), " C:\\Windows \r\n\r\nD:\\Temp\\缓存\n".to_string()),
            ("excludeHidden".into(), "false".into()),
            ("excludeFiles".into(), "*.tmp;*.log".into()),
            ("includeOnlyFiles".into(), "".into()),
        ]);
        let ini = ini_text(&Options::from_settings(&m));
        // 虚拟机里试出来的格式：每个文件夹加引号、反斜杠写两个、逗号隔开；空行不算
        assert!(ini.contains(r#"exclude_folders="C:\\Windows","D:\\Temp\\缓存""#), "{ini}");
        assert!(ini.contains("exclude_hidden_files_and_folders=0"));
        assert!(ini.contains("\r\nexclude_files=*.tmp;*.log\r\n"));
        assert!(ini.contains("\r\ninclude_only_files=\r\n"));
    }

    #[test]
    fn extra_ini_lines_cannot_override_fixed_or_owned_keys() {
        let mut m = BTreeMap::from([
            (
                "everythingIni".to_string(),
                "show_tray_icon=1\nexclude_files=*.x\nauto_include_removable_volumes=1\n[Everything]\n; 注释\nBad Key=1\nindex_folder_size = 1".to_string(),
            ),
            ("everythingIniOn".to_string(), "false".to_string()),
        ]);
        assert!(!ini_text(&Options::from_settings(&m)).contains("auto_include_removable_volumes"), "「高级」开关关着时不认");
        m.insert("everythingIniOn".into(), "true".into());
        let ini = ini_text(&Options::from_settings(&m));
        assert_eq!(ini.matches("show_tray_icon=").count(), 1, "固定项只出现一次");
        assert!(ini.contains("show_tray_icon=0"));
        assert!(!ini.contains("exclude_files=*.x"), "设置里管的项不认");
        assert!(ini.contains("\r\nauto_include_removable_volumes=1"));
        assert!(ini.contains("\r\nindex_folder_size=1"), "键值两边的空格去掉");
        assert_eq!(ini.matches("[Everything]").count(), 1);
        assert!(!ini.contains("Bad Key") && !ini.contains("注释"));
    }

    #[test]
    fn ini_values_cannot_add_lines() {
        let m = BTreeMap::from([
            ("excludeFiles".to_string(), "*.tmp\r\nshow_tray_icon=1".to_string()),
            ("includeOnlyFiles".into(), "*.txt\0".into()),
        ]);
        let ini = ini_text(&Options::from_settings(&m));
        assert_eq!(ini.lines().filter(|l| l.starts_with("show_tray_icon=")).count(), 1, "值里的换行不能多出一个配置项");
        assert!(ini.contains("\r\nexclude_files=*.tmpshow_tray_icon=1\r\n"), "{ini}");
        assert!(ini.contains("\r\ninclude_only_files=*.txt\r\n"));
    }

    #[test]
    fn service_only_from_program_files() {
        let pf = Path::new(r"C:\Program Files");
        assert!(service_path_allowed(Path::new(r"C:\Program Files\Pluckr\everything\everything.exe"), pf));
        assert!(service_path_allowed(Path::new(r"c:\program files\pluckr\everything\everything.exe"), Path::new(r"C:\Program Files\")));
        assert!(!service_path_allowed(Path::new(r"D:\Apps\Pluckr\everything\everything.exe"), pf), "自选到别处");
        assert!(!service_path_allowed(Path::new(r"C:\Program Files (x86)x\everything.exe"), pf), "只差一点的干扰路径");
        assert!(!service_path_allowed(Path::new(r"C:\Program Filesx\a\everything.exe"), pf));
        assert!(!service_path_allowed(Path::new(r"C:\Program Files\..\Temp\everything.exe"), pf), "带 .. 跳出去");
        assert!(!service_path_allowed(Path::new(r"C:\Program Files\a.exe"), Path::new("")));
    }

    #[test]
    fn search_flags_from_settings() {
        assert_eq!(Options::default().search_flags(), 0);
        let m = BTreeMap::from([("matchCase".to_string(), "true".to_string()), ("matchPath".into(), "true".into()), ("matchDiacritics".into(), "true".into())]);
        assert_eq!(Options::from_settings(&m).search_flags(), 0x1 | 0x4 | 0x10);
        let m = BTreeMap::from([("matchWholeWord".to_string(), "true".to_string())]);
        assert_eq!(Options::from_settings(&m).search_flags(), 0x2);
    }

    #[test]
    fn runnable_and_icon_keys() {
        assert!(runnable(r"D:\tools\a.EXE"));
        assert!(runnable(r"C:\x\run.bat"));
        assert!(!runnable(r"D:\报告.docx"));
        assert!(!runnable(r"D:\exe"), "没有扩展名");
        assert_eq!(icon_key(r"D:\a\报告.DOCX", false), ".docx");
        assert_eq!(icon_key(r"D:\a\b.docx", false), icon_key(r"E:\c.docx", false), "同扩展名共用一个图标");
        assert_eq!(icon_key(r"D:\Tools\A.exe", false), r"d:\tools\a.exe", "程序按路径");
        assert_ne!(icon_key(r"D:\a.exe", false), icon_key(r"D:\b.exe", false));
        assert_eq!(icon_key(r"D:\报告", true), "<folder>");
    }

    fn utf16z(s: &str) -> Vec<u8> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut out = (units.len() as u32).to_le_bytes().to_vec();
        out.extend(units.iter().chain([&0]).flat_map(|u| u.to_le_bytes()));
        out
    }

    /// 照 SDK 的格式拼一段 LIST2：一个文件、一个文件夹，字段 = REQUEST
    fn reply() -> Vec<u8> {
        let file: Vec<u8> = [
            utf16z("季度报告.docx"),
            utf16z(r"D:\工作"),
            utf16z(r"D:\工作\季度报告.docx"),
            1234u64.to_le_bytes().to_vec(),
            (116_444_736_000_000_000u64 + 10_000 * 5000).to_le_bytes().to_vec(),
            utf16z("季度*报告*.docx"),
        ]
        .concat();
        let folder: Vec<u8> = [
            utf16z("报告"),
            utf16z(r"D:\工作"),
            utf16z(r"D:\工作\报告"),
            u64::MAX.to_le_bytes().to_vec(),
            0u64.to_le_bytes().to_vec(),
            utf16z("*报告*"),
        ]
        .concat();
        let head = 20 + 2 * 8;
        let mut out: Vec<u8> = [8u32, 2, 0, REQUEST, 14].iter().flat_map(|v| v.to_le_bytes()).collect();
        for (flags, at) in [(0u32, head), (ITEM_FOLDER, head + file.len())] {
            out.extend(flags.to_le_bytes());
            out.extend((at as u32).to_le_bytes());
        }
        out.extend(file);
        out.extend(folder);
        out
    }

    #[test]
    fn parses_everything_reply() {
        let (total, items) = parse_reply(&reply(), 200).unwrap();
        assert_eq!(total, 8, "总数是全部命中的，不是这次给的条数");
        assert_eq!(items.len(), 2);
        let (f, d) = (&items[0], &items[1]);
        assert_eq!((f.name.as_str(), f.dir.as_str(), f.path.as_str()), ("季度报告.docx", r"D:\工作", r"D:\工作\季度报告.docx"));
        assert_eq!((f.size, f.modified, f.folder, f.highlight.as_str()), (Some(1234), Some(5000), false, "季度*报告*.docx"));
        assert_eq!((d.name.as_str(), d.folder, d.size, d.modified), ("报告", true, None, None), "文件夹没有大小；没有时间的是 None");
    }

    #[test]
    fn broken_reply_is_rejected_not_read_out_of_bounds() {
        let full = reply();
        for cut in [0, 10, 30, full.len() - 3] {
            assert!(parse_reply(&full[..cut], 200).is_none(), "截到 {cut} 字节");
        }
        assert!(parse_reply(&full, 1).is_none(), "条数比要的多");
        // 最后一个字符串结尾的 0 改掉
        let mut bad = full.clone();
        let n = bad.len();
        bad[n - 2] = b'x';
        assert!(parse_reply(&bad, 200).is_none(), "字符串没有结尾的 0");
        // 总数比这次给的条数还少
        let mut bad = full.clone();
        bad[0..4].copy_from_slice(&1u32.to_le_bytes());
        assert!(parse_reply(&bad, 200).is_none());
    }

    #[test]
    fn query_layout() {
        let q = query_bytes(0x1234, 7, 0x5, 400, 200, sort_code(SortBy::Modified), "ab");
        let dw = |i: usize| u32::from_le_bytes(q[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!([dw(0), dw(1), dw(2), dw(3), dw(4), dw(5), dw(6)], [0x1234, 7, 0x5, 400, 200, REQUEST, 14]);
        assert_eq!(&q[28..], &[b'a', 0, b'b', 0, 0, 0], "UTF-16 加一个 0 结尾");
    }

    #[test]
    fn filetime_to_unix_ms() {
        assert_eq!(filetime_ms(116_444_736_000_000_000), Some(0));
        assert_eq!(filetime_ms(116_444_736_000_000_000 + 10_000 * 1500), Some(1500));
        assert_eq!(filetime_ms(0), None);
        assert_eq!(filetime_ms(u64::MAX), None);
    }
}
