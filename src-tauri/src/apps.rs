//! 本机应用：面板搜索框里搜出本机装的应用，点了就打开。
//!
//! 清单：Windows「所有应用」文件夹（shell:AppsFolder，就是开始菜单「所有应用」那张单子），普通程序和应用商店应用一次都有。
//! 对标 PowerToys Run 的 Program 插件（自己扫开始菜单、桌面、PATH，商店应用另读）：我们不扫 PATH，换来一套代码、和开始菜单一致。
//! 打开一律交给 `shell:AppsFolder\<解析名>`（shell_open，本软件以管理员身份运行时也以普通权限打开）。
//! 有真实路径的（读快捷方式目标属性，或解析名本身就是路径）才能「以管理员身份运行」「打开文件所在的位置」，商店应用没有。
//!
//! 什么时候读：不常驻扫描。面板唤起时清单超过 STALE 没读过，就在后台线程重读一次（refresh_if_stale），搜索先用旧的；
//! 读到的存进 apps/apps.json，下次启动第一次搜索不用等。
//! 图标：用到才取（网页显示到哪个才请求 appicon://），取过存成 apps/icons/<id 的散列>.png。
//!
//! 匹配（照 uTools 的拼音、Flow Launcher / Raycast 按词开头的匹配；尽量模糊，又不模糊到结果太多）：
//! 名字切成段（英文按词和大小写交界，汉字一字一段、每个读音都算，拼音写的英文名按音节拆），打的字能拆成**相邻几段各自的开头**就算命中：
//! vsc、vscode、vs code → Visual Studio Code，wc → WeChat，wx、weixin、wxin → 微信 / Weixin。不许跳过中间的段（vc 搜不到 Visual Studio Code），
//! 也不做「字母按顺序出现就算」的模糊匹配。
//! 档位：完全相同（名字，或只有它用的程序文件名；打汉字时比它的拼音）0 > 名字开头 1 > 名字或程序文件名从第一段起的段匹配 2 > 从中间某段起 3 >
//! 打的汉字转成拼音后匹配 4 > 名字中间包含（三个字以上）5；
//! 同一档里名字短的在前。和插件功能合在一起排、按打开次数排见 lib.rs 的 rank_search。
//! 应用在搜索结果、我的面板里也是一条 Hit：plugin_id = PLUGIN（插件 id 只许小写字母、数字、短横线，不会撞），code = 解析名。

use crate::plugins::Hit;
use pinyin::ToPinyinMulti;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 应用在 Hit、FeatureRef、打开次数里的「插件 id」
pub const PLUGIN: &str = "@app";
/// 清单多久算旧：面板唤起时超过它就在后台重读
const STALE: Duration = Duration::from_secs(60);
/// 一次搜索最多出几个应用（按档位和打开次数排完再截，见 lib.rs 的 rank_search）
pub const MAX_RESULTS: usize = 30;
/// 多音字展开后最多几种读法组合（再多的字只取第一个读音），防「行长重量」这类名字组合爆炸
const MAX_READINGS: usize = 16;
/// 图标边长（像素）：列表里 26、我的面板 34，显示比例 175% 时也够清楚
#[cfg(windows)]
const ICON_PX: i32 = 64;

/// 清单里的一个应用（apps.json 原样存）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct App {
    /// 解析名：商店应用是 AUMID，普通程序是快捷方式的路径（已知文件夹 GUID 开头）或程序自己登记的 AUMID
    pub id: String,
    pub name: String,
    /// 目标程序的真实路径（有才能以管理员身份运行、打开所在位置）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// 一段：能比的几种写法（小写）。汉字是字本身和它的每个读音；英文是一个词
type Seg = Vec<String>;

/// 读清单时就算好的比较用的段，搜索时只做字符串比较
#[derive(Debug, Default)]
struct Keys {
    lower: String,
    /// 程序文件名（不带扩展名，小写）：打的字和它完全相同也算完全相同（打 weixin、微信 → Weixin.exe 的 WeChat 排最前）。
    /// 好几个应用共用一个程序的（各种「命令提示符」都是 cmd.exe）不算，留空（见 entries）
    stem_lower: String,
    /// 名字切成的段（见 segments）
    name: Vec<Seg>,
    /// 目标程序的文件名（不带扩展名）切成的段：中文系统上「计算器」也能用 calc 搜到，WeChat 也能用 weixin（Weixin.exe）搜到
    stem: Vec<Seg>,
}

struct Entry {
    app: App,
    keys: Keys,
}

/// 拼音不带声调；ü 照输入法习惯写成 v
fn reading(p: pinyin::Pinyin) -> String {
    p.plain().replace('ü', "v")
}

/// 一个汉字的各个读音（多音字都算），不是汉字 None
fn readings(c: char) -> Option<Vec<String>> {
    let mut list: Vec<String> = c.to_pinyin_multi()?.into_iter().map(reading).collect();
    list.dedup();
    Some(list)
}

/// 全部拼音音节（从拼音库的常用汉字读音里收集，第一次用到时算一次）。只要带元音的：
/// 「嗯」的 n、ng 这类会让 Paint 也被拆成 pai|n|t
fn syllables() -> &'static std::collections::HashSet<String> {
    static SET: std::sync::OnceLock<std::collections::HashSet<String>> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        ('\u{4e00}'..='\u{9fff}')
            .filter_map(readings)
            .flatten()
            .filter(|s| s.contains(['a', 'e', 'i', 'o', 'u', 'v']))
            .collect()
    })
}

/// 整个词能拆成两个以上拼音音节就拆开（Weixin → wei|xin，于是 wx 也能搜到），拆法取音节最少的；拆不开 None
fn split_pinyin(word: &str) -> Option<Vec<String>> {
    let set = syllables();
    let n = word.len();
    // best[i] = 从 i 到词尾最少几个音节、第一个音节多长
    let mut best: Vec<Option<(usize, usize)>> = vec![None; n + 1];
    best[n] = Some((0, 0));
    for i in (0..n).rev() {
        for len in 1..=6.min(n - i) {
            if let (Some(s), Some((count, _))) = (word.get(i..i + len), best[i + len])
                && set.contains(s)
                && best[i].is_none_or(|(c, _)| count + 1 < c)
            {
                best[i] = Some((count + 1, len));
            }
        }
    }
    let (count, _) = best[0]?;
    if count < 2 {
        return None;
    }
    let (mut out, mut i) = (Vec::new(), 0);
    while i < n {
        let (_, len) = best[i]?;
        out.push(word[i..i + len].to_string());
        i += len;
    }
    Some(out)
}

/// 名字切成段：汉字一字一段（字本身 + 每个读音）；字母数字按空格、标点、大小写交界（WeChat → we|chat，VSCode → vs|code）、
/// 字母和数字交界切成词，整词是拼音的再按音节拆开
fn segments(s: &str) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut Vec<Seg>| {
        if word.is_empty() {
            return;
        }
        let w = word.to_lowercase();
        word.clear();
        match split_pinyin(&w).filter(|_| w.chars().all(|c| c.is_ascii_lowercase())) {
            Some(parts) => out.extend(parts.into_iter().map(|p| vec![p])),
            None => out.push(vec![w]),
        }
    };
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if let Some(r) = readings(c) {
            flush(&mut word, &mut out);
            let mut seg = vec![c.to_string()];
            seg.extend(r);
            out.push(seg);
            continue;
        }
        if !c.is_alphanumeric() {
            flush(&mut word, &mut out);
            continue;
        }
        if let Some(&p) = word.chars().last().as_ref() {
            let next = chars.get(i + 1).copied();
            // 小写后跟大写（We|Chat）；连续大写后跟「大写 + 小写」（VS|Code）；字母和数字交界（Office|365）
            let camel = (p.is_lowercase() && c.is_uppercase())
                || (p.is_uppercase() && c.is_uppercase() && next.is_some_and(|n| n.is_lowercase()));
            if camel || p.is_ascii_digit() != c.is_ascii_digit() {
                flush(&mut word, &mut out);
            }
        }
        word.push(c);
    }
    flush(&mut word, &mut out);
    out
}

/// 打的字（去掉空白、小写）能不能拆成「相邻几段各自的开头」（每段至少一个字，不许跳过中间的段，见文件开头），
/// 能就返回从第几段开始的（越靠前越好）
fn seg_match(segs: &[Seg], q: &[char]) -> Option<usize> {
    if q.is_empty() {
        return None;
    }
    // 试过不行的（段, 打的字的位置），不再重试
    let mut failed = vec![false; (segs.len() + 1) * (q.len() + 1)];
    fn go(segs: &[Seg], q: &[char], i: usize, p: usize, failed: &mut [bool]) -> bool {
        if p == q.len() {
            return true;
        }
        let at = i * (q.len() + 1) + p;
        if i == segs.len() || failed[at] {
            return false;
        }
        for alt in &segs[i] {
            let common = alt.chars().zip(&q[p..]).take_while(|(a, b)| a == *b).count();
            if (1..=common).rev().any(|k| go(segs, q, i + 1, p + k, failed)) {
                return true;
            }
        }
        failed[at] = true;
        false
    }
    (0..segs.len()).find(|&start| go(segs, q, start, 0, &mut failed))
}

fn keys(app: &App) -> Keys {
    let stem = app.path.as_deref().map(|p| file_name(p).rsplit_once('.').map_or(file_name(p), |(s, _)| s)).unwrap_or_default();
    Keys { lower: app.name.to_lowercase(), stem_lower: stem.to_lowercase(), name: segments(&app.name), stem: segments(stem) }
}

/// 一个名字被打的字命中哪一档（见文件开头；没有程序文件名那一项）。插件功能的关键字也用它（plugins.rs 的 search，
/// 打「稿纸」要能搜到「计算稿纸」），面板搜索框里应用和功能只有这一套匹配规则。q 已小写、去掉首尾空白
pub fn name_tier(name: &str, q: &str) -> Option<u8> {
    tier(&Keys { lower: name.to_lowercase(), stem_lower: String::new(), name: segments(name), stem: Vec::new() }, q)
}

/// 打的字里的汉字换成拼音（多音字展开，最多 MAX_READINGS 种）：打「微信」也能搜到只登记了 Weixin 的应用
fn query_pinyin(q: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![Vec::new()];
    for &c in q {
        let alts = match readings(c) {
            Some(mut r) => {
                if out.len() * r.len() > MAX_READINGS {
                    r.truncate(1);
                }
                r
            }
            None => vec![c.to_string()],
        };
        out = out.iter().flat_map(|h| alts.iter().map(move |a| h.iter().copied().chain(a.chars()).collect())).collect();
    }
    out
}

/// 打的字（已小写、去掉首尾空白）命中哪一档，没命中 None。见文件开头
fn tier(k: &Keys, q: &str) -> Option<u8> {
    let compact: Vec<char> = q.chars().filter(|c| !c.is_whitespace()).collect();
    let chinese = compact.iter().any(|&c| readings(c).is_some());
    let pinyins = if chinese { query_pinyin(&compact) } else { Vec::new() };
    let is_stem = |q: &[char]| !k.stem_lower.is_empty() && k.stem_lower.chars().eq(q.iter().copied());
    if k.lower == q || is_stem(&compact) || pinyins.iter().any(|py| is_stem(py)) {
        return Some(0);
    }
    if k.lower.starts_with(q) {
        return Some(1);
    }
    // 名字、程序文件名都是从第一段起匹配的算 2 档，从中间某段起的 3 档
    let best = [seg_match(&k.name, &compact), seg_match(&k.stem, &compact)].into_iter().flatten().min();
    if let Some(start) = best {
        return Some(if start == 0 { 2 } else { 3 });
    }
    if pinyins.iter().any(|py| seg_match(&k.name, py).is_some() || seg_match(&k.stem, py).is_some()) {
        return Some(4);
    }
    // 名字中间包含：打三个字以上才算，不然 dd 也会搜出 Additional
    (compact.len() >= 3 && k.lower.contains(q)).then_some(5)
}

/// 路径的最后一段（Windows 路径在别的系统上单元测试时 Path 不认 \，自己切）
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// 真正的文件路径（盘符或 \\服务器 开头）。「运行」「控制面板」「文件资源管理器」的快捷方式指向 ::{GUID} 这类系统对象，
/// 不是文件：没法以管理员身份运行、打开所在位置，GUID 里的字母也不能拿来搜（bd 搜出「运行」）
fn is_file_path(p: &str) -> bool {
    let b = p.as_bytes();
    (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')) || p.starts_with(r"\\")
}

/// 清单里不要的：卸载程序（照 Flow Launcher 默认隐藏卸载程序）、说明文档和网址（开始菜单里软件附带的「帮助」「官网」）
fn keep(app: &App) -> bool {
    let lower = app.name.to_lowercase();
    if app.name.trim().is_empty() || lower.contains("uninstall") || app.name.contains("卸载") {
        return false;
    }
    let ext = app.path.as_deref().and_then(|p| file_name(p).rsplit_once('.')).map(|(_, e)| e.to_lowercase());
    !matches!(ext.as_deref(), Some("txt" | "chm" | "pdf" | "htm" | "html" | "url" | "rtf" | "md"))
}

pub fn hit(app: &App) -> Hit {
    Hit {
        plugin_id: PLUGIN.into(),
        plugin_name: crate::tr!("应用", "App"),
        logo: None,
        main: String::new(),
        height: 0,
        width: 0,
        code: app.id.clone(),
        label: app.name.clone(),
        explain: String::new(),
        auto_run: false,
        auto_run_setting: None,
        main_hide: false,
        kind: "app",
        has_settings: false,
        has_path: app.path.is_some(),
        show_all: false,
    }
}

/// 本机应用清单（AppState 里一份）
pub struct Apps {
    /// apps/：apps.json 和 icons/
    dir: PathBuf,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// apps.json 读过了（第一次用到时才读）
    loaded: bool,
    list: Vec<Entry>,
    scanned: Option<Instant>,
    scanning: bool,
}

impl Apps {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, inner: Mutex::default() }
    }

    fn with<R>(&self, f: impl FnOnce(&[Entry]) -> R) -> R {
        let mut inner = self.inner.lock().unwrap();
        if !inner.loaded {
            inner.loaded = true;
            let saved: Vec<App> = std::fs::read(self.dir.join("apps.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            inner.list = entries(saved);
        }
        f(&inner.list)
    }

    /// 打的字命中的全部应用：(档位, Hit)，按档位、名字长短排好（截断在和插件功能一起按打开次数排完之后）
    pub fn search(&self, query: &str) -> Vec<(u8, Hit)> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        self.with(|list| {
            let mut found: Vec<(u8, &App)> = list.iter().filter_map(|e| tier(&e.keys, &q).map(|t| (t, &e.app))).collect();
            found.sort_by(|(ta, a), (tb, b)| ta.cmp(tb).then(a.name.chars().count().cmp(&b.name.chars().count())).then(a.name.cmp(&b.name)));
            found.into_iter().map(|(t, a)| (t, hit(a))).collect()
        })
    }

    pub fn get(&self, id: &str) -> Option<App> {
        self.with(|list| list.iter().find(|e| e.app.id == id).map(|e| e.app.clone()))
    }

    /// 清单旧了、又没在读：记下「在读」并返回 true（由调用方去读，读完调 finish_scan）
    fn begin_scan(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.scanning || inner.scanned.is_some_and(|t| t.elapsed() < STALE) {
            return false;
        }
        inner.scanning = true;
        true
    }

    /// 读完：换上新清单，变了就存盘、清掉不再用的图标。读失败保留旧的（也算读过，不每次唤起都重试）
    fn finish_scan(&self, result: Result<Vec<App>, String>, started: Instant) {
        let fresh = result.map(|list| {
            let mut list: Vec<App> = list
                .into_iter()
                .filter(keep)
                .map(|mut a| {
                    a.path = a.path.filter(|p| is_file_path(p));
                    a
                })
                .collect();
            list.sort_by(|a, b| a.id.cmp(&b.id));
            list.dedup_by(|a, b| a.id == b.id);
            list
        });
        self.with(|_| ()); // 确保旧清单读过，下面比较才有意义
        let mut inner = self.inner.lock().unwrap();
        inner.scanning = false;
        inner.scanned = Some(Instant::now());
        let list = match fresh {
            Ok(list) => list,
            Err(e) => {
                crate::log!(Warn, "读应用清单失败：{e}");
                return;
            }
        };
        let with_path = list.iter().filter(|a| a.path.is_some()).count();
        crate::log!(Info, "读应用清单：{} 个（{with_path} 个有文件位置），用时 {} 毫秒", list.len(), started.elapsed().as_millis());
        if inner.list.iter().map(|e| &e.app).eq(list.iter()) {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string()).and_then(|_| crate::settings::write_atomic(&self.dir.join("apps.json"), &list)) {
            crate::log!(Warn, "存应用清单失败：{e}");
        }
        prune_icons(&self.dir.join("icons"), &list);
        inner.list = entries(list);
    }

    /// 应用的图标（PNG）：存过的直接读，没有就取一次存下。不在清单里的不取
    pub fn icon(&self, id: &str) -> Option<Vec<u8>> {
        self.get(id)?;
        let file = self.dir.join("icons").join(icon_name(id));
        if let Ok(bytes) = std::fs::read(&file) {
            return Some(bytes);
        }
        #[cfg(windows)]
        {
            let bytes = shell_icon_png(&format!("shell:AppsFolder\\{id}")).map_err(|e| crate::log!(Debug, "取应用图标失败 {id}：{e}")).ok()?;
            let _ = std::fs::create_dir_all(file.parent()?);
            let _ = std::fs::write(&file, &bytes);
            Some(bytes)
        }
        #[cfg(not(windows))]
        None
    }
}

fn entries(list: Vec<App>) -> Vec<Entry> {
    let mut out: Vec<Entry> = list.into_iter().map(|app| Entry { keys: keys(&app), app }).collect();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for e in &out {
        *seen.entry(e.keys.stem_lower.clone()).or_default() += 1;
    }
    for e in &mut out {
        if seen[&e.keys.stem_lower] > 1 {
            e.keys.stem_lower.clear();
        }
    }
    out
}

/// 系统给的图标编成 PNG（ICON_PX 见方）：parsing_name 是文件路径，或 shell:AppsFolder\<解析名>。
/// 本机应用和文件搜索（everything.rs）共用
#[cfg(windows)]
pub fn shell_icon_png(parsing_name: &str) -> Result<Vec<u8>, String> {
    win::icon_png(parsing_name)
}

/// 图标文件名：解析名里有 \ : 这类不能进文件名的字，用它的散列（FNV-1a）
pub fn icon_name(id: &str) -> String {
    let h = id.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{h:016x}.png")
}

/// 清单里已经没有的应用，图标删掉（不让文件夹越积越多）
fn prune_icons(dir: &Path, list: &[App]) {
    let keep: Vec<String> = list.iter().map(|a| icon_name(&a.id)).collect();
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if !keep.iter().any(|k| f.file_name().to_string_lossy() == *k) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// 面板唤起时调：清单旧了就在后台线程重读（不卡唤起）
pub fn refresh_if_stale(app: &tauri::AppHandle) {
    use tauri::Manager;
    if !app.state::<crate::AppState>().apps.begin_scan() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        app.state::<crate::AppState>().apps.finish_scan(scan(), started);
    });
}

#[cfg(windows)]
use win::scan;
#[cfg(windows)]
pub(crate) use win::{encode_png, Com};

#[cfg(not(windows))]
fn scan() -> Result<Vec<App>, String> {
    Err("只在 Windows 上能读".into())
}

/// 打开方式：打开 / 以管理员身份运行 / 打开文件所在的位置
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Open,
    Admin,
    Locate,
}

pub fn launch(app: &App, how: How) -> Result<(), String> {
    let no_path = || crate::tr!("「{}」没有可用的文件位置", "\"{}\" has no file location", app.name);
    #[cfg(windows)]
    match how {
        How::Open => {
            crate::shell_open::open(std::ffi::OsStr::new(&format!("shell:AppsFolder\\{}", app.id)));
            Ok(())
        }
        How::Admin => {
            crate::shell_open::run_as_admin(std::ffi::OsStr::new(app.path.as_deref().ok_or_else(no_path)?));
            Ok(())
        }
        How::Locate => crate::files::reveal_path(Path::new(app.path.as_deref().ok_or_else(no_path)?)),
    }
    #[cfg(not(windows))]
    {
        let _ = (how, no_path);
        Err(crate::tr!("仅支持 Windows", "Only works on Windows"))
    }
}

#[cfg(windows)]
mod win {
    use super::{App, ICON_PX};
    use windows::core::{Interface, GUID, HSTRING, PWSTR};
    use windows::Win32::Foundation::{HGLOBAL, PROPERTYKEY, SIZE};
    use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory, WICBitmapEncoderNoCache,
        WICBitmapUsePremultipliedAlpha, WICConvertBitmapSource,
    };
    use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STREAM_SEEK_END,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Shell::{
        IEnumShellItems, IShellItem, IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName, SHGetKnownFolderItem, SHGetKnownFolderPath,
        BHID_EnumItems, FOLDERID_AppsFolder, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
    };

    /// winerror.h 的 E_PENDING（windows 库只在 Urlmon 模块里有，不为它多开一个模块）
    const E_PENDING: windows::core::HRESULT = windows::core::HRESULT(0x8000000A_u32 as i32);
    /// System.Link.TargetParsingPath：快捷方式指向的路径（propkey.h）
    const PKEY_LINK_TARGET: PROPERTYKEY =
        PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

    /// 本线程用 COM 期间一直持有；用完（离开作用域）配对释放
    pub struct Com(bool);
    impl Com {
        pub fn init() -> Self {
            Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn take(p: PWSTR) -> String {
        let s = unsafe { p.to_string() }.unwrap_or_default();
        unsafe { CoTaskMemFree(Some(p.0 as _)) };
        s
    }

    /// 读「所有应用」文件夹
    pub fn scan() -> Result<Vec<App>, String> {
        let _com = Com::init();
        let folder: IShellItem = unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }.map_err(|e| e.to_string())?;
        let items: IEnumShellItems = unsafe { folder.BindToHandler(None, &BHID_EnumItems) }.map_err(|e| e.to_string())?;
        let mut list = Vec::new();
        loop {
            let mut one = [None];
            let mut got = 0;
            if unsafe { items.Next(&mut one, Some(&mut got)) }.is_err() || got == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.map(take).unwrap_or_default();
            let id = unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) }.map(take).unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let target = item.cast::<IShellItem2>().ok().and_then(|i| unsafe { i.GetString(&PKEY_LINK_TARGET) }.ok()).map(take);
            let path = target.filter(|t| !t.is_empty()).or_else(|| path_of(&id));
            list.push(App { id, name, path });
        }
        Ok(list)
    }

    /// 没有快捷方式目标属性时，从解析名推路径：本身就是绝对路径，或「{已知文件夹 GUID}\相对路径」
    fn path_of(id: &str) -> Option<String> {
        if id.len() > 2 && id.as_bytes()[1] == b':' {
            return Some(id.to_string());
        }
        let rest = id.strip_prefix('{')?;
        let (guid, rel) = rest.split_once("}\\")?;
        let guid = GUID::try_from(guid).ok()?;
        let base = unsafe { SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None) }.ok().map(take)?;
        let path = std::path::Path::new(&base).join(rel);
        path.exists().then(|| path.to_string_lossy().into_owned())
    }

    /// 把一幅 BGRA 位图编成 PNG（WIC）。图标（icon_png）和手机互传的剪贴板图片（phone.rs）共用。
    /// 写进随写随长的内存流（CreateStreamOnHGlobal），编完按实际长度拷出：不按原图大小预先申请（4K 截图约 33 MB）
    pub fn encode_png(wic: &IWICImagingFactory, src: &IWICBitmapSource) -> windows::core::Result<Vec<u8>> {
        unsafe {
            let (mut w, mut h) = (0, 0);
            src.GetSize(&mut w, &mut h)?;
            let memory = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromIStream(&memory)?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            let mut options = None;
            encoder.CreateNewFrame(&mut frame, &mut options)?;
            let frame = frame.ok_or_else(windows::core::Error::empty)?;
            frame.Initialize(options.as_ref())?;
            frame.SetSize(w, h)?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format)?;
            frame.WriteSource(src, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;
            drop((frame, encoder, stream));
            // 内存块可能比写进去的长（按块增长），长度以流的末尾为准
            let mut len = 0u64;
            memory.Seek(0, STREAM_SEEK_END, Some(&mut len))?;
            let block = GetHGlobalFromStream(&memory)?;
            let p = GlobalLock(block);
            if p.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let png = std::slice::from_raw_parts(p as *const u8, len as usize).to_vec();
            let _ = GlobalUnlock(block);
            Ok(png)
        }
    }

    /// 取图标编成 PNG（Windows 自带的 WIC，不另带图片库）。parsing_name：文件路径，或 shell:AppsFolder\<解析名>
    pub fn icon_png(parsing_name: &str) -> Result<Vec<u8>, String> {
        let _com = Com::init();
        let e = |e: windows::core::Error| e.to_string();
        unsafe {
            let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None).map_err(e)?;
            // 偶尔回 E_PENDING（数据还没准备好；文档没写，Wine 的测试里记为 Windows 的偶发现象），隔一会儿重试。
            // 刚读完清单、第一批图标同时请求时会出现
            let get = || item.GetImage(SIZE { cx: ICON_PX, cy: ICON_PX }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK);
            let mut got = get();
            for _ in 0..3 {
                match &got {
                    Err(err) if err.code() == E_PENDING => std::thread::sleep(std::time::Duration::from_millis(100)),
                    _ => break,
                }
                got = get();
            }
            let bmp = got.map_err(e)?;
            let result = (|| {
                let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                // 外壳给的 32 位位图是预乘过透明度的；转成 PNG 要的不预乘的 BGRA
                let src = wic.CreateBitmapFromHBITMAP(bmp, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)?;
                let src = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &src)?;
                encode_png(&wic, &src)
            })();
            let _ = DeleteObject(bmp.into());
            result.map_err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, path: Option<&str>) -> App {
        App { id: format!("id-{name}"), name: name.into(), path: path.map(String::from) }
    }

    fn t(name: &str, q: &str) -> Option<u8> {
        tier(&keys(&app(name, None)), q)
    }

    #[test]
    fn pinyin_full_initials_and_mixed() {
        assert_eq!(t("微信", "微信"), Some(0));
        assert_eq!(t("微信", "微"), Some(1));
        assert_eq!(t("微信", "weixin"), Some(2));
        assert_eq!(t("微信", "wx"), Some(2));
        assert_eq!(t("微信", "wxin"), Some(2), "首字母和全拼混着打");
        assert_eq!(t("微信", "weix"), Some(2));
        assert_eq!(t("微信", "微x"), Some(2), "汉字和拼音混着打");
        assert_eq!(t("微信", "wei xin"), Some(2), "中间带空格也算");
        assert_eq!(t("微信开发者工具", "kf"), Some(3), "从中间某个字起");
        // 干扰数据：只差一个字母
        assert_eq!(t("微信", "wy"), None);
        assert_eq!(t("微信", "weixn"), None);
        assert_eq!(t("微信", "wxx"), None);
        // 字母数字原样、和汉字混着
        assert_eq!(t("QQ音乐", "qqyy"), Some(2));
        assert_eq!(t("QQ音乐", "qqyinyue"), Some(2));
        // ü 写成 v
        assert_eq!(t("绿色", "lvse"), Some(2));
    }

    #[test]
    fn heteronyms_all_readings() {
        // 「行」háng / xíng 都能搜到
        assert_eq!(t("银行", "yinhang"), Some(2));
        assert_eq!(t("银行", "yinxing"), Some(2));
        assert_eq!(t("银行", "yh"), Some(2));
        assert_eq!(t("银行", "yx"), Some(2));
    }

    #[test]
    fn query_pinyin_does_not_explode() {
        let q: Vec<char> = "行长重量还差得了".chars().collect();
        assert!(query_pinyin(&q).len() <= MAX_READINGS * 4, "{}", query_pinyin(&q).len());
    }

    #[test]
    fn english_words_camel_case_and_stem() {
        // 常见的几个
        assert_eq!(t("Visual Studio Code", "vscode"), Some(2));
        assert_eq!(t("Visual Studio Code", "vs code"), Some(2));
        assert_eq!(t("Visual Studio Code", "vs"), Some(2));
        assert_eq!(t("Visual Studio Code", "vsc"), Some(2));
        assert_eq!(t("Visual Studio Code", "code"), Some(3));
        assert_eq!(t("Visual Studio Code", "visual"), Some(1));
        assert_eq!(t("WeChat", "wc"), Some(2), "大小写交界也切开");
        assert_eq!(t("WeChat", "chat"), Some(3));
        assert_eq!(t("VSCode", "vc"), Some(2), "连续大写后跟大写 + 小写：VS|Code");
        assert_eq!(t("Office365", "o365"), Some(2), "字母和数字交界也切开");
        // 只算词中间包含的排最后；不到三个字的不算
        assert_eq!(t("Visual Studio Code", "dio"), Some(5));
        assert_eq!(t("Visual Studio Code", "di"), None);
        // 干扰数据：跳过中间的词、首字母只差一个、多打一个字母
        assert_eq!(t("Visual Studio Code", "vc"), None, "不许跳过 Studio");
        assert_eq!(t("Visual Studio Code", "vsd"), None);
        assert_eq!(t("Visual Studio Code", "vscodex"), None);
        assert_eq!(t("WeChat", "wx"), None, "名字不是拼音，程序文件名也没有：搜不到");
        let calc = app("计算器", Some(r"C:\Windows\System32\calc.exe"));
        assert_eq!(tier(&keys(&calc), "calc"), Some(0), "和程序文件名完全相同");
        assert_eq!(tier(&keys(&calc), "cal"), Some(2));
        assert_eq!(tier(&keys(&calc), "calx"), None);
    }

    #[test]
    fn wechat_named_in_english_found_by_chinese_and_initials() {
        // 微信 4.x：开始菜单里叫 WeChat，程序是 Weixin.exe（文件说明、产品名称也是 Weixin）
        let wechat = keys(&app("WeChat", Some(r"C:\Program Files\Tencent\Weixin\Weixin.exe")));
        assert_eq!(tier(&wechat, "wc"), Some(2));
        assert_eq!(tier(&wechat, "weixin"), Some(0), "和程序文件名完全相同");
        assert_eq!(tier(&wechat, "微信"), Some(0), "打汉字转成拼音，和程序文件名完全相同");
        assert_eq!(tier(&wechat, "wx"), Some(2), "Weixin 拆成 wei|xin");
        assert_eq!(tier(&wechat, "weix"), Some(2));
        assert_eq!(tier(&wechat, "微"), Some(4), "打汉字转成拼音再比");
        // 干扰数据：拼音只差一个字
        assert_eq!(tier(&wechat, "微博"), None);
        assert_eq!(tier(&wechat, "wb"), None);
    }

    #[test]
    fn shell_objects_are_not_file_paths() {
        assert!(is_file_path(r"C:\Windows\notepad.exe"));
        assert!(is_file_path(r"\\server\share\a.exe"));
        assert!(!is_file_path("::{2559A1F3-21D7-11D4-BDAF-00C04F60B9F0}"));
        assert!(!is_file_path("Microsoft.Windows.Explorer"));
        // 读清单时去掉：「运行」没有文件位置，GUID 里的 BDAF 也不再被 bd 搜到
        let apps = Apps::new(root("shell-objects"));
        apps.inner.lock().unwrap().loaded = true;
        let run = App { id: "Microsoft.Windows.Shell.RunDialog".into(), name: "Run".into(), path: Some("::{2559A1F3-21D7-11D4-BDAF-00C04F60B9F0}".into()) };
        apps.finish_scan(Ok(vec![run]), Instant::now());
        assert_eq!(apps.get("Microsoft.Windows.Shell.RunDialog").unwrap().path, None);
        assert!(apps.search("bd").is_empty());
        assert_eq!(apps.search("run").len(), 1);
        let _ = std::fs::remove_dir_all(root("shell-objects"));
    }

    #[test]
    fn shared_program_name_is_not_an_exact_match() {
        let apps = Apps::new(root("shared-stem"));
        apps.inner.lock().unwrap().loaded = true;
        let cmd = |n: &str| app(n, Some(r"C:\Windows\System32\cmd.exe"));
        apps.finish_scan(Ok(vec![cmd("Command Prompt"), cmd("Node.js command prompt"), app("Code", Some(r"C:\x\Code.exe"))]), Instant::now());
        let tiers: Vec<u8> = apps.search("cmd").into_iter().map(|(t, _)| t).collect();
        assert_eq!(tiers, [2, 2], "两个都是 cmd.exe：程序名不算完全相同");
        assert_eq!(apps.search("code")[0].0, 0);
        let _ = std::fs::remove_dir_all(root("shared-stem"));
    }

    #[test]
    fn pinyin_split_only_whole_pinyin_words() {
        assert_eq!(split_pinyin("weixin"), Some(vec!["wei".into(), "xin".into()]));
        assert_eq!(split_pinyin("bilibili").map(|v| v.len()), Some(4));
        // 不是拼音的英文词、只有一个音节的不拆
        assert_eq!(split_pinyin("chrome"), None);
        assert_eq!(split_pinyin("code"), None);
        assert_eq!(split_pinyin("paint"), None, "n、ng 这类没有元音的不算音节");
        assert_eq!(split_pinyin("xin"), None);
    }

    #[test]
    fn keep_drops_uninstallers_and_documents() {
        assert!(keep(&app("微信", Some(r"C:\a\Weixin.exe"))));
        assert!(keep(&app("微信", None)));
        assert!(!keep(&app("卸载微信", None)));
        assert!(!keep(&app("Uninstall Foo", None)));
        assert!(!keep(&app("Foo 帮助", Some(r"C:\a\help.chm"))));
        assert!(!keep(&app("Foo 官网", Some(r"C:\a\site.url"))));
        assert!(!keep(&app("  ", None)));
    }

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pluckr-apps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn search_orders_by_tier_then_shorter_name() {
        let apps = Apps::new(root("search"));
        apps.inner.lock().unwrap().loaded = true;
        apps.finish_scan(Ok(vec![app("微信开发者工具", None), app("微信", None), app("新闻", None), app("卸载微信", None)]), Instant::now());
        let names: Vec<String> = apps.search("wx").into_iter().map(|(_, h)| h.label).collect();
        assert_eq!(names, ["微信", "微信开发者工具"], "卸载程序不出现；「新闻」xw 不该命中");
        assert!(apps.search("  ").is_empty());
        let h = apps.search("微信").remove(0).1;
        assert_eq!((h.plugin_id.as_str(), h.kind, h.code.as_str()), (PLUGIN, "app", "id-微信"));
    }

    #[test]
    fn scan_result_saved_and_reloaded_failure_keeps_old() {
        let dir = root("save");
        let apps = Apps::new(dir.clone());
        apps.finish_scan(Ok(vec![app("记事本", Some(r"C:\Windows\notepad.exe"))]), Instant::now());
        assert!(apps.get("id-记事本").is_some());
        // 新的一份从文件读回来
        let again = Apps::new(dir.clone());
        assert_eq!(again.get("id-记事本").unwrap().path.as_deref(), Some(r"C:\Windows\notepad.exe"));
        // 读失败：旧的留着
        again.finish_scan(Err("x".into()), Instant::now());
        assert!(again.get("id-记事本").is_some());
        // 刚读过不算旧；正在读时不再开一次
        assert!(!again.begin_scan());
        let fresh = Apps::new(dir.clone());
        assert!(fresh.begin_scan());
        assert!(!fresh.begin_scan(), "正在读");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prune_removes_icons_of_gone_apps() {
        let dir = root("prune");
        let icons = dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let (kept, gone) = (app("a", None), app("b", None));
        std::fs::write(icons.join(icon_name(&kept.id)), b"x").unwrap();
        std::fs::write(icons.join(icon_name(&gone.id)), b"x").unwrap();
        prune_icons(&icons, std::slice::from_ref(&kept));
        assert!(icons.join(icon_name(&kept.id)).exists());
        assert!(!icons.join(icon_name(&gone.id)).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
