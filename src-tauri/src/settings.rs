//! 本软件的设置（settings.json）和每个插件自己的小数据存储（data/<id>.json）。
//! 写文件先写临时文件、刷到硬盘再改名（fsutil.rs），断电不会写坏一半。读的时候三种情况分开：
//! 没有这个文件，用默认值；内容坏了，改名留底再用默认值；读不了（被别的程序占着、没权限），报错，
//! 这时文件里的东西多半是好的，谁都不许拿默认值写回去盖掉它。
//!
//! 密钥（插件设置里 password 类型的项）落盘时加密：Windows 的 DPAPI，只有当前 Windows 账号解得开，
//! 存成 "dpapi:<base64>"；内存里一直是明文，别处不用知道。读到明文照常用，下次保存就变成密文（旧设置文件自动迁移）；
//! 解不开（文件是从别的电脑、别的账号拷来的）当作没填，要用户重填。防的是设置文件被别人拿走，防不了本机同一账号下运行的程序。
//! 别的系统上（开发机、单元测试）不加密。读写只走 load / save。

use crate::fsutil;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 面板唤起键，只有一个：MOUSE_BACK / MOUSE_FORWARD，或键盘快捷键的统一写法；空 = 不用（只从托盘打开）
    pub panel_trigger: String,
    /// 我的面板里固定的功能，按显示顺序
    pub panel_pins: Vec<FeatureRef>,
    /// DEFAULT_PINS 里前几个已经给过这份设置了：新版本往默认里加了功能，升级上来的补一次（见 migrate）；
    /// 用户之后从我的面板移除的不会再加回来。旧设置文件里没有这一项 = 1（那时默认只有「设置」）
    #[serde(default = "pins_seeded_before")]
    pub pins_seeded: usize,
    /// 选中文字后列出的功能的先后（用户在面板里拖过才有，见 plugins::text_order）：所有选中的文字共用这一份（照 PopClip）。
    /// 空 = 没拖过，按默认
    pub text_order: Vec<FeatureRef>,
    /// 「划词后直接显示结果」总开关，默认开。哪些功能参加由插件在 plugin.json 里声明（autoRun），用户不逐个选
    /// （旧的 auto_on / auto_off 不再认）
    pub auto_run: bool,
    /// 第一次运行时已经按默认打开过开机自启；之后以用户的选择为准，不再自动打开
    pub autostart_initialized: bool,
    /// 已经按安装时的选择（「选择组件」页勾没勾文件搜索）定过文件搜索插件启不启用；之后以设置里的开关为准（lib.rs 的 init_file_search）
    pub file_search_initialized: bool,
    pub disabled_plugins: Vec<String>,
    pub plugin_shortcuts: Vec<PluginShortcut>,
    /// 勾了「强制接管」的快捷键（统一写法）：不走系统注册，由键盘钩子抢先拿到
    pub forced_shortcuts: Vec<String>,
    /// 全屏程序（游戏、全屏视频）在前台时不响应本软件的唤起键和插件功能快捷键，侧键和强制接管的键原样交给那个程序。
    /// 默认开（照 Flow Launcher 的「全屏时忽略热键」；管全部键）
    pub ignore_fullscreen: bool,
    /// 「在这些程序里不生效」：这些程序在前台时和全屏时一样不响应本软件的键（照 WGestures、PowerToys 的排除名单）。
    /// 存的是 normalize_apps 整理过的程序名（小写、带 .exe、不带路径）
    pub excluded_apps: Vec<String>,
    /// 插件 id → (设置项 key → 用户填的值)
    pub plugin_settings: BTreeMap<String, BTreeMap<String, String>>,
    /// plugin_settings 里哪些项是密钥、落盘时要加密：(插件 id, 设置项 key)。不存进文件：读文件时见到密文就记上，
    /// 保存前 lib.rs 再把各插件 plugin.json 里 password 类型的项加进来（AppState::save_settings）
    #[serde(skip)]
    pub secret_keys: BTreeSet<(String, String)>,
    /// 插件 id → 插件用 setFeatures 改过的功能列表（盖掉 plugin.json 里的，见 plugins::load_all）。
    /// 原样存（可以分语言写，读插件时才按当前语言换，见 i18n::localize）
    pub plugin_features: BTreeMap<String, Value>,
    /// 以管理员身份运行（只在 Windows 上有意义）。默认关（照 PowerToys）：开着时管理员窗口里也能用，
    /// 但 Windows 不许普通权限的程序（资源管理器）往管理员窗口拖文件
    pub run_as_admin: bool,
    /// 日志级别。默认「错误和警告」；已存过设置的照旧，查问题时在设置里改成「全部」
    pub log_level: crate::log::Level,
    /// 深浅色：跟随系统，或固定一种
    pub theme: Theme,
    /// 显示比例（百分数，ZOOMS 之一）：面板、设置窗口、插件页面整页缩放，在 Windows 自己的缩放之上再乘一层
    pub zoom: u16,
    /// 界面语言 "zh" / "en"；空或不认识 = 还没定，启动时按 Windows 的显示语言定下并写回（见 i18n.rs）
    pub language: String,
    /// 从面板搜索框打开过几次（键见 lib.rs 的 launch_key）：搜索结果同一档里多的在前（见 lib.rs 的 rank_search）
    pub launch_counts: BTreeMap<String, u32>,
    /// 滚动模式（scroll.rs）里鼠标移动一像素滚多少
    pub scroll_speed: ScrollSpeed,
}

/// 显示比例能选的值（设置页的下拉框照这个列）
pub const ZOOMS: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// 滚动模式的速度（三档）
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollSpeed {
    Slow,
    #[default]
    Medium,
    Fast,
}

pub const MOUSE_BACK: &str = "mouse:back";
pub const MOUSE_FORWARD: &str = "mouse:forward";

/// 某插件的某个功能
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureRef {
    pub plugin: String,
    pub code: String,
}

/// 我的面板最多几个图标：一行 4 个、两行。满了「添加」不显示，要先移除一个
pub const MAX_PINS: usize = 8;

/// 我的面板拖动排序后：order 里的（面板上显示的那些）按它排在前面，没在 order 里的（插件停用了、超出 8 个没显示的）保持原来的先后跟在后面。
/// order 里不是固定项的忽略
pub fn reorder_pins(pins: &mut Vec<FeatureRef>, order: &[FeatureRef]) {
    let mut sorted: Vec<FeatureRef> = Vec::new();
    for f in order {
        if pins.contains(f) && !sorted.contains(f) {
            sorted.push(f.clone());
        }
    }
    sorted.extend(pins.iter().filter(|f| !order.contains(f)).cloned());
    *pins = sorted;
}

/// 选中文字后的功能拖动排序后：order 是这次面板上显示的那些（全部功能里的一部分）的新先后。
/// 它们在 full 里占的那几格不变，按新先后填回去；没显示的功能位置不动。order 里不在 full 里的、重复的忽略
pub fn reorder_within(full: &mut [FeatureRef], order: &[FeatureRef]) {
    let mut shown: Vec<&FeatureRef> = Vec::new();
    for f in order {
        if full.contains(f) && !shown.contains(&f) {
            shown.push(f);
        }
    }
    let slots: Vec<usize> = (0..full.len()).filter(|&i| shown.contains(&&full[i])).collect();
    let shown: Vec<FeatureRef> = shown.into_iter().cloned().collect();
    for (i, f) in slots.into_iter().zip(shown) {
        full[i] = f;
    }
}

/// 自带的「打开设置」：早期版本里是插件 id 为空的「自带功能」，现在是自带插件 system 的功能
pub const SYSTEM: &str = "system";

/// 默认固定在我的面板里的功能（插件 id, 功能 code），按加进来的先后；只往后面加。
/// 搜索框就在我的面板顶部，所以默认的很少：打开设置、记事本（自带插件 tools）、备忘录
const DEFAULT_PINS: [(&str, &str); 3] = [(SYSTEM, "settings"), ("tools", "notepad"), ("memo", "memo")];

fn pins_seeded_before() -> usize {
    1
}

impl FeatureRef {
    fn new(plugin: &str, code: &str) -> Self {
        FeatureRef { plugin: plugin.into(), code: code.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginShortcut {
    pub shortcut: String,
    pub plugin: String,
    pub code: String,
}

/// 整理用户填的「在这些程序里不生效」（一行一个）：去掉两头的空白和引号、去掉路径只留文件名、转小写、没写扩展名的补 .exe；
/// 空行和重复的不要
pub fn normalize_apps(lines: &[String]) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for line in lines {
        let name = line.trim().trim_matches('"').trim();
        let name = name.rsplit(['\\', '/']).next().unwrap_or(name).trim().to_lowercase();
        if name.is_empty() {
            continue;
        }
        let name = if name.contains('.') { name } else { format!("{name}.exe") };
        if !list.contains(&name) {
            list.push(name);
        }
    }
    list
}

/// 这个程序（完整路径或文件名）在不在名单里；list 是 normalize_apps 整理过的
#[cfg_attr(not(windows), allow(dead_code))] // 只有 Windows 上的钩子用
pub fn app_excluded(exe: &str, list: &[String]) -> bool {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
    list.contains(&name)
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            panel_trigger: MOUSE_BACK.into(),
            panel_pins: DEFAULT_PINS.iter().map(|(plugin, code)| FeatureRef::new(plugin, code)).collect(),
            pins_seeded: DEFAULT_PINS.len(),
            text_order: Vec::new(),
            auto_run: true,
            autostart_initialized: false,
            file_search_initialized: false,
            disabled_plugins: Vec::new(),
            plugin_shortcuts: Vec::new(),
            forced_shortcuts: Vec::new(),
            ignore_fullscreen: true,
            excluded_apps: Vec::new(),
            plugin_settings: BTreeMap::new(),
            secret_keys: BTreeSet::new(),
            plugin_features: BTreeMap::new(),
            run_as_admin: false,
            log_level: crate::log::Level::Warn,
            theme: Theme::System,
            zoom: 100,
            language: String::new(),
            launch_counts: BTreeMap::new(),
            scroll_speed: ScrollSpeed::Medium,
        }
    }
}

impl Settings {
    /// 显示比例的倍数（1.0 = 100%）；设置文件里被改成不在列表里的值时按 100%
    pub fn zoom_factor(&self) -> f64 {
        if ZOOMS.contains(&self.zoom) { f64::from(self.zoom) / 100.0 } else { 1.0 }
    }

    /// 唤起键是键盘快捷键时返回它
    pub fn keyboard_trigger(&self) -> Option<&str> {
        let t = self.panel_trigger.trim();
        (!t.is_empty() && !t.starts_with("mouse:")).then_some(t)
    }

    /// 唤起键是鼠标侧键时返回侧键编号：1 = 后退键（XBUTTON1），2 = 前进键（XBUTTON2）
    #[cfg_attr(not(windows), allow(dead_code))] // 鼠标钩子只在 Windows
    pub fn mouse_trigger(&self) -> Option<u16> {
        match self.panel_trigger.as_str() {
            MOUSE_BACK => Some(1),
            MOUSE_FORWARD => Some(2),
            _ => None,
        }
    }

    /// 删除插件时把它在设置里留下的东西一起清掉
    pub fn forget_plugin(&mut self, id: &str) {
        self.panel_pins.retain(|f| f.plugin != id);
        self.disabled_plugins.retain(|p| p != id);
        self.plugin_shortcuts.retain(|s| s.plugin != id);
        self.plugin_settings.remove(id);
        self.plugin_features.remove(id);
        self.prune_forced();
    }

    /// 快捷键装不上时退回改之前的样子。只退快捷键这几项：装的这段时间里别处改的设置（打开次数、插件设置等）要留着
    pub fn restore_shortcuts(&mut self, old: Settings) {
        let Settings { panel_trigger, plugin_shortcuts, forced_shortcuts, .. } = old;
        (self.panel_trigger, self.plugin_shortcuts, self.forced_shortcuts) = (panel_trigger, plugin_shortcuts, forced_shortcuts);
    }

    /// 「强制接管」只留还在用的快捷键（换掉、删掉的一起清掉）
    pub fn prune_forced(&mut self) {
        let Settings { panel_trigger, plugin_shortcuts, forced_shortcuts, .. } = self;
        forced_shortcuts
            .retain(|f| f == panel_trigger || plugin_shortcuts.iter().any(|p| &p.shortcut == f));
    }
}

/// 文件不存在 → 默认值；读不懂（包括不是 UTF-8）→ 改名留底，再用默认值；读不了、或坏文件没能改名留底 → 报错，不能写回
fn read_or_backup<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let name = || path.file_name().unwrap_or_default().to_string_lossy();
    let failed = |e: io::Error| crate::tr!("无法读取「{}」：{e}", "Couldn't read \"{}\": {e}", name());
    let Some(bytes) = fsutil::read(path).map_err(failed)? else {
        return Ok(T::default());
    };
    if let Ok(v) = serde_json::from_slice(&bytes) {
        return Ok(v);
    }
    let bad = keep_bad(path).map_err(failed)?;
    crate::log!(Warn, "「{}」的内容坏了，改名成「{}」留底", name(), bad.display());
    Ok(T::default())
}

/// 坏文件改名成 <文件名>.<时间>.bad 留底，返回新名字；不盖掉以前留的
fn keep_bad(path: &Path) -> io::Result<PathBuf> {
    let time: String = crate::log::timestamp().chars().filter(char::is_ascii_digit).collect();
    for n in 0..100 {
        let mut bad = path.as_os_str().to_owned();
        bad.push(if n == 0 { format!(".{time}.bad") } else { format!(".{time}-{n}.bad") });
        let bad = PathBuf::from(bad);
        if fsutil::rename_new(path, &bad, &fsutil::BRIEF)? {
            return Ok(bad);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub(crate) fn write_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    fsutil::atomic_write(path, text.as_bytes()).map_err(|e| crate::tr!("保存失败：{e}", "Couldn't save: {e}"))
}

/// 读设置。Err = 文件在但读不了：调用方这次按默认值运行，但不能再调 save（lib.rs 的 AppState::settings_readable）
pub fn load(path: &Path) -> Result<Settings, String> {
    let mut s: Settings = read_or_backup(path)?;
    s.migrate();
    s.open_secrets();
    Ok(s)
}

/// 加密过的值在文件里的开头
const SECRET_PREFIX: &str = "dpapi:";

#[cfg(windows)]
mod secret {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    /// DPAPI 加密（seal = true）或解密一段字节；失败返回 None
    fn run(input: &[u8], seal: bool) -> Option<Vec<u8>> {
        let blob = CRYPT_INTEGER_BLOB { cbData: input.len() as u32, pbData: input.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            if seal {
                CryptProtectData(&blob, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
            } else {
                CryptUnprotectData(&blob, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
            }
            let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            // 结果那块内存是系统分配的，用完要自己还
            let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
            Some(bytes)
        }
    }

    pub fn seal(plain: &str) -> Option<String> {
        run(plain.as_bytes(), true).map(|b| STANDARD.encode(b))
    }

    pub fn open(sealed: &str) -> Option<String> {
        String::from_utf8(run(&STANDARD.decode(sealed).ok()?, false)?).ok()
    }
}

#[cfg(not(windows))]
mod secret {
    pub fn seal(_plain: &str) -> Option<String> {
        None
    }

    pub fn open(_sealed: &str) -> Option<String> {
        None
    }
}

impl Settings {
    /// 读进来后把加密的值解开，并记下它们是密钥（保存时再加密回去）。解不开的当作没填
    fn open_secrets(&mut self) {
        let Settings { plugin_settings, secret_keys, .. } = self;
        for (plugin, values) in plugin_settings.iter_mut() {
            for (key, value) in values.iter_mut() {
                let Some(sealed) = value.strip_prefix(SECRET_PREFIX) else {
                    continue;
                };
                *value = secret::open(sealed).unwrap_or_else(|| {
                    crate::log!(Warn, "插件 {plugin} 的设置项 {key} 解不开（设置文件是从别的电脑或账号拷来的？），当作没填");
                    String::new()
                });
                secret_keys.insert((plugin.clone(), key.clone()));
            }
        }
    }
}

impl Settings {
    /// 旧设置里插件 id 为空的「自带功能」（打开设置）改指向自带插件 system。旧的「搜索」也一样改，反正找不到、自然不显示。
    /// system 不能停用，早期版本里停用过的恢复。后来加进默认的固定功能补上一次
    fn migrate(&mut self) {
        for (plugin, code) in DEFAULT_PINS.iter().skip(self.pins_seeded) {
            let f = FeatureRef::new(plugin, code);
            if !self.panel_pins.contains(&f) {
                self.panel_pins.push(f);
            }
        }
        self.pins_seeded = DEFAULT_PINS.len();
        self.disabled_plugins.retain(|p| p != SYSTEM);
        let fix = |plugin: &mut String| {
            if plugin.is_empty() {
                *plugin = SYSTEM.into();
            }
        };
        self.panel_pins.iter_mut().for_each(|f| fix(&mut f.plugin));
        self.plugin_shortcuts.iter_mut().for_each(|p| fix(&mut p.plugin));
    }
}

/// 写文件；secret_keys 里的项加密后再写。Windows 上加密失败就不写（原文件不动、报错），密钥不会以明文落盘；
/// 不是 Windows（开发机上的单元测试）没有 DPAPI，照原样写
pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    let mut sealed = settings.clone();
    for (plugin, key) in &settings.secret_keys {
        let Some(value) = sealed.plugin_settings.get_mut(plugin).and_then(|v| v.get_mut(key)) else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        match secret::seal(value) {
            Some(s) => *value = format!("{SECRET_PREFIX}{s}"),
            None if cfg!(windows) => {
                return Err(crate::tr!("无法加密保存密钥，设置未保存", "Couldn't encrypt the key. Settings weren't saved."));
            }
            None => {}
        }
    }
    write_atomic(path, &sealed)
}

/// 插件的小数据存储：一个插件一个 JSON 文件，里面是「键 → 任意 JSON 值」
pub struct Db {
    path: PathBuf,
}

/// 宿主接口在后台线程跑（lib.rs 的 host_call），面板和独立窗口里的同一插件可能同时存：
/// 「读整份 → 改 → 写回」整段加锁，免得后写的盖掉先写的键。只读也拿着：读到坏文件要改名留底，
/// 不能挪走别处刚写好的。数据都很小，所有插件共用一把就够
static DB_LOCK: Mutex<()> = Mutex::new(());

impl Db {
    /// 调用方保证 id 合法（宿主接口只用当前打开的插件的 id）
    pub fn new(data_dir: &Path, id: &str) -> Self {
        Db { path: data_dir.join(format!("{id}.json")) }
    }

    /// 读不了就报错：当成没有数据的话，存一个键就把别的键全盖掉了
    fn read(&self) -> Result<Map<String, Value>, String> {
        read_or_backup(&self.path)
    }

    pub fn get(&self, key: &str) -> Result<Value, String> {
        let _guard = DB_LOCK.lock().unwrap();
        Ok(self.read()?.remove(key).unwrap_or(Value::Null))
    }

    pub fn set(&self, key: &str, value: Value) -> Result<(), String> {
        let _guard = DB_LOCK.lock().unwrap();
        let mut map = self.read()?;
        map.insert(key.to_string(), value);
        write_atomic(&self.path, &map)
    }

    pub fn remove(&self, key: &str) -> Result<(), String> {
        let _guard = DB_LOCK.lock().unwrap();
        let mut map = self.read()?;
        if map.remove(key).is_some() {
            write_atomic(&self.path, &map)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pluckr-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// 真正的加密只在 Windows 上有；这里测两头的接线：标成密钥的项在别的系统上照原样写、读回来不变；
    /// 文件里的密文解不开时当作没填，并且仍记得它是密钥
    #[test]
    fn secrets_roundtrip_and_undecryptable_ones_become_empty() {
        let root = temp_root("secrets");
        let path = root.join("settings.json");
        let mut s = Settings::default();
        let values = s.plugin_settings.entry("tr".into()).or_default();
        values.insert("apiKey".into(), "sk-123".into());
        values.insert("mode".into(), "enter".into());
        s.secret_keys.insert(("tr".into(), "apiKey".into()));
        save(&path, &s).unwrap();
        #[cfg(not(windows))]
        {
            let loaded = load(&path).unwrap();
            assert_eq!(loaded.plugin_settings["tr"]["apiKey"], "sk-123");
            assert!(loaded.secret_keys.is_empty(), "文件里是明文，读的时候不知道它是密钥");
        }
        // 直接改 JSON 里的值：Windows 上 save 已经把它加密了，文件里没有 "sk-123" 可替换
        let mut doc: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        doc["plugin_settings"]["tr"]["apiKey"] = "dpapi:bm90LWEtcmVhbC1ibG9i".into();
        fs::write(&path, doc.to_string()).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.plugin_settings["tr"]["apiKey"], "", "解不开当作没填");
        // 干扰数据：同一个插件里不是密文的项原样读回
        assert_eq!(loaded.plugin_settings["tr"]["mode"], "enter");
        assert_eq!(loaded.secret_keys.iter().collect::<Vec<_>>(), vec![&("tr".to_string(), "apiKey".to_string())]);
    }

    #[test]
    fn excluded_apps_are_normalized_and_matched_by_file_name() {
        let lines: Vec<String> =
            [" MSTSC.exe ", "", "\"C:\\Games\\Game.EXE\"", "notepad", "mstsc.exe", "tool.com"].iter().map(|s| s.to_string()).collect();
        let list = normalize_apps(&lines);
        assert_eq!(list, vec!["mstsc.exe", "game.exe", "notepad.exe", "tool.com"]);
        assert!(app_excluded(r"C:\Windows\System32\mstsc.exe", &list));
        assert!(app_excluded(r"D:\x\NOTEPAD.EXE", &list), "不分大小写");
        // 干扰数据：名字只差一点的、名单里的名字只是路径里的文件夹名
        assert!(!app_excluded(r"C:\Windows\notepad2.exe", &list));
        assert!(!app_excluded(r"C:\mstsc.exe\other.exe", &list));
        assert!(!app_excluded(r"C:\Windows\notepad.exe", &[]));
    }

    #[test]
    fn missing_file_gives_defaults_and_save_round_trips() {
        let root = temp_root("settings");
        let path = root.join("settings.json");
        assert_eq!(load(&path).unwrap(), Settings::default());

        let mut s = Settings {
            panel_trigger: "control+alt+KeyK".into(),
            panel_pins: vec![FeatureRef { plugin: "demo".into(), code: "d".into() }],
            auto_run: false,
            disabled_plugins: vec!["demo".into()],
            theme: Theme::Dark,
            ..Settings::default()
        };
        s.plugin_settings.entry("tr".into()).or_default().insert("apiKey".into(), "x".into());
        save(&path, &s).unwrap();
        assert_eq!(load(&path).unwrap(), s);
        // 设置窗口按这个写法传值（"system" / "light" / "dark"）
        assert!(fs::read_to_string(&path).unwrap().contains(r#""theme": "dark""#));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "没留下临时文件");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn partial_file_keeps_defaults_for_missing_fields() {
        let root = temp_root("settings-partial");
        let path = root.join("settings.json");
        // 早期版本的旧字段不认、也不报错；缺的字段用默认值
        fs::write(&path, r#"{"run_as_admin":false,"search_shortcut":"alt+Space","back_button_popup":false}"#).unwrap();
        let s = load(&path).unwrap();
        assert!(!s.run_as_admin);
        assert_eq!(s.panel_trigger, MOUSE_BACK);
        assert_eq!(s.panel_pins, Settings::default().panel_pins);
        assert_eq!(s.theme, Theme::System);
        assert!(s.ignore_fullscreen, "老设置文件没有这一项：全屏时照旧忽略");
        assert_eq!(s.zoom_factor(), 1.0);
        assert_eq!(s.scroll_speed, ScrollSpeed::Medium);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_builtin_refs_point_to_system_plugin() {
        let root = temp_root("settings-migrate");
        let path = root.join("settings.json");
        fs::write(
            &path,
            r#"{"panel_pins":[{"plugin":"","code":"settings"},{"plugin":"calc","code":"calc"}],
                "plugin_shortcuts":[{"shortcut":"alt+KeyS","plugin":"","code":"settings"}],
                "disabled_plugins":["system","calc"],
                "auto_on":[{"plugin":"translate","code":"translate"}]}"#,
        )
        .unwrap();
        let s = load(&path).unwrap();
        // 干扰数据：本来就有插件 id 的不动
        assert_eq!(s.panel_pins[..2], [FeatureRef::new(SYSTEM, "settings"), FeatureRef::new("calc", "calc")]);
        assert_eq!(s.plugin_shortcuts[0].plugin, SYSTEM);
        // system 不能停用：以前停用过的恢复；干扰数据：别的插件照旧停用
        assert_eq!(s.disabled_plugins, vec!["calc"]);
        // 旧的逐个开关不认，回到总开关默认的「开」
        assert!(s.auto_run);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn pins_added_to_defaults_later_are_seeded_once() {
        let root = temp_root("settings-pins");
        let path = root.join("settings.json");
        let notepad = FeatureRef::new("tools", "notepad");
        let memo = FeatureRef::new("memo", "memo");
        // 没有记事本那时存的设置（用户还把「设置」移除了）：补上记事本和备忘录，移除过的「设置」不加回来
        fs::write(&path, r#"{"panel_pins":[{"plugin":"calc","code":"calc"}]}"#).unwrap();
        let mut s = load(&path).unwrap();
        assert_eq!(s.panel_pins, vec![FeatureRef::new("calc", "calc"), notepad.clone(), memo.clone()]);
        // 用户把记事本移除、存盘，再读：不再补
        s.panel_pins.retain(|f| f != &notepad);
        save(&path, &s).unwrap();
        assert_eq!(load(&path).unwrap().panel_pins, vec![FeatureRef::new("calc", "calc"), memo.clone()]);
        // 有记事本、还没有备忘录那时存的（pins_seeded = 2，用户移除过记事本）：只补备忘录
        fs::write(&path, r#"{"panel_pins":[{"plugin":"calc","code":"calc"}],"pins_seeded":2}"#).unwrap();
        assert_eq!(load(&path).unwrap().panel_pins, vec![FeatureRef::new("calc", "calc"), memo.clone()]);
        // 第一次运行（没有设置文件）：都在，各一个
        let fresh = load(&root.join("none.json")).unwrap();
        assert_eq!(fresh.panel_pins, vec![FeatureRef::new(SYSTEM, "settings"), notepad, memo]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reorder_pins_keeps_hidden_ones_after_the_shown() {
        let f = |p: &str| FeatureRef::new(p, "c");
        // hidden 是停用了插件、面板上没显示的固定项；拖完面板上只有 a、b、c 三个
        let mut pins = vec![f("a"), f("hidden"), f("b"), f("c")];
        reorder_pins(&mut pins, &[f("c"), f("a"), f("b")]);
        assert_eq!(pins, vec![f("c"), f("a"), f("b"), f("hidden")]);
        // 干扰数据：order 里有不是固定项的、重复的，忽略；固定项一个不丢
        let mut pins = vec![f("a"), f("b")];
        reorder_pins(&mut pins, &[f("b"), f("x"), f("a"), f("b")]);
        assert_eq!(pins, vec![f("b"), f("a")]);
    }

    #[test]
    fn reorder_within_keeps_unshown_features_in_place() {
        let f = |p: &str| FeatureRef::new(p, "c");
        // 这次面板上显示的是 a、c、e（选中的是一句话，b、d 是认格式的、没出现）；把 e 拖到最前
        let mut full = vec![f("a"), f("b"), f("c"), f("d"), f("e")];
        reorder_within(&mut full, &[f("e"), f("a"), f("c")]);
        assert_eq!(full, vec![f("e"), f("b"), f("a"), f("d"), f("c")]);
        // 干扰数据：order 里有不认识的、重复的，忽略；一个不丢、不多
        let mut full = vec![f("a"), f("b"), f("c")];
        reorder_within(&mut full, &[f("c"), f("x"), f("a"), f("c")]);
        assert_eq!(full, vec![f("c"), f("b"), f("a")]);
    }

    /// 留底的坏文件（<文件名>.<时间>.bad）的内容，按内容排
    fn backups(root: &Path) -> Vec<Vec<u8>> {
        let mut names: Vec<PathBuf> = fs::read_dir(root).unwrap().map(|e| e.unwrap().path()).collect();
        names.retain(|p| p.extension().is_some_and(|x| x == "bad"));
        let mut contents: Vec<Vec<u8>> = names.iter().map(|p| fs::read(p).unwrap()).collect();
        contents.sort();
        contents
    }

    /// 在但读不了的文件：指向自己的符号链接，读必失败，拿新文件改名盖上去却能成功（和被别的程序占着的后果一样）
    #[cfg(unix)]
    fn unreadable(path: &Path) {
        std::os::unix::fs::symlink(path, path).unwrap();
    }

    #[test]
    fn broken_file_is_kept_as_backup() {
        let root = temp_root("settings-bad");
        let path = root.join("settings.json");
        // 第二份不是 UTF-8（GBK 的「你」）；后坏的不盖掉先留的
        let gbk = [b'{', b'"', 0xc4, 0xe3, b'"', b':', b'1', b'}'];
        for bad in ["{ 写坏了".as_bytes(), &gbk] {
            fs::write(&path, bad).unwrap();
            assert_eq!(load(&path).unwrap(), Settings::default());
            assert!(!path.exists());
        }
        assert_eq!(backups(&root), ["{ 写坏了".as_bytes(), &gbk]);
        // 插件数据一样：留底后才写新的
        fs::write(root.join("a.json"), gbk).unwrap();
        Db::new(&root, "a").set("k", json!(1)).unwrap();
        assert_eq!(Db::new(&root, "a").get("k").unwrap(), json!(1));
        assert_eq!(backups(&root).len(), 3);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn unreadable_file_is_an_error_and_never_overwritten() {
        let root = temp_root("settings-unreadable");
        let path = root.join("a.json");
        let db = Db::new(&root, "a");
        let refused = || {
            assert!(load(&path).is_err());
            assert!(db.get("k").is_err(), "不能当成没有数据");
            assert!(db.set("k", json!(1)).is_err());
            assert!(db.remove("k").is_err());
        };
        unreadable(&path);
        refused();
        assert!(fs::symlink_metadata(&path).unwrap().is_symlink(), "原来的还在");
        fs::remove_file(&path).unwrap();
        // 路径是个文件夹：同样读不了
        fs::create_dir(&path).unwrap();
        refused();
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        assert!(backups(&root).is_empty(), "读不了的不算坏文件");
        // 对照：文件不存在照常用默认值、能写
        assert_eq!(load(&path).unwrap(), Settings::default());
        db.set("k", json!(1)).unwrap();
        assert_eq!(db.get("k").unwrap(), json!(1));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn short_lock_is_waited_out() {
        let root = temp_root("settings-wait");
        let path = root.join("a.json");
        unreadable(&path);
        let (dir, target) = (root.clone(), path.clone());
        let other = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            fs::write(dir.join("ok"), r#"{"k":7}"#).unwrap();
            fs::rename(dir.join("ok"), target).unwrap();
        });
        assert_eq!(Db::new(&root, "a").get("k").unwrap(), json!(7), "一会儿就好的，等到了");
        other.join().unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn forget_plugin_only_touches_that_plugin() {
        let mut s = Settings::default();
        for id in ["demo", "keep"] {
            s.disabled_plugins.push(id.into());
            s.plugin_shortcuts.push(PluginShortcut { shortcut: format!("alt+{id}"), plugin: id.into(), code: "c".into() });
            s.plugin_settings.entry(id.into()).or_default().insert("k".into(), "v".into());
        }
        s.forced_shortcuts = vec!["alt+demo".into(), "alt+keep".into()];
        s.panel_pins = vec![
            FeatureRef { plugin: "demo".into(), code: "c".into() },
            FeatureRef { plugin: "keep".into(), code: "c".into() },
            FeatureRef::new(SYSTEM, "settings"),
        ];
        s.plugin_features.insert("demo".into(), Value::Array(Vec::new()));
        s.forget_plugin("demo");
        assert_eq!(s.panel_pins.iter().map(|f| f.plugin.as_str()).collect::<Vec<_>>(), vec!["keep", SYSTEM]);
        assert_eq!(s.forced_shortcuts, vec!["alt+keep"]);
        assert_eq!(s.disabled_plugins, vec!["keep"]);
        assert_eq!(s.plugin_shortcuts.iter().map(|p| p.plugin.as_str()).collect::<Vec<_>>(), vec!["keep"]);
        assert_eq!(s.plugin_settings.keys().collect::<Vec<_>>(), vec!["keep"]);
        assert!(s.plugin_features.is_empty());
    }

    #[test]
    fn prune_forced_keeps_only_shortcuts_in_use() {
        let mut s = Settings {
            panel_trigger: "alt+Space".into(),
            plugin_shortcuts: vec![PluginShortcut { shortcut: "alt+KeyK".into(), plugin: "p".into(), code: "c".into() }],
            // 干扰数据：alt+KeyJ 只差一个字母，已经不在用了
            forced_shortcuts: vec!["alt+Space".into(), "alt+KeyK".into(), "alt+KeyJ".into()],
            ..Settings::default()
        };
        s.prune_forced();
        assert_eq!(s.forced_shortcuts, vec!["alt+Space", "alt+KeyK"]);
    }

    #[test]
    fn restoring_shortcuts_keeps_what_changed_elsewhere_meanwhile() {
        let old = Settings { panel_trigger: "alt+Space".into(), forced_shortcuts: vec!["alt+Space".into()], ..Settings::default() };
        let mut s = old.clone();
        // 换快捷键：唤起键、插件快捷键、强制使用都动了
        s.panel_trigger = "alt+KeyK".into();
        s.plugin_shortcuts.push(PluginShortcut { shortcut: "alt+KeyJ".into(), plugin: "p".into(), code: "c".into() });
        s.forced_shortcuts = vec!["alt+KeyK".into()];
        // 同时别处改了打开次数、生成了手机互传的密钥、插件改了功能列表
        s.launch_counts.insert("p/c".into(), 3);
        s.plugin_settings.entry("phone-transfer".into()).or_default().insert("key".into(), "Abcd1234".into());
        s.plugin_features.insert("p".into(), serde_json::json!([]));
        s.restore_shortcuts(old);
        assert_eq!(s.panel_trigger, "alt+Space");
        assert!(s.plugin_shortcuts.is_empty());
        assert_eq!(s.forced_shortcuts, ["alt+Space"]);
        assert_eq!(s.launch_counts["p/c"], 3);
        assert_eq!(s.plugin_settings["phone-transfer"]["key"], "Abcd1234");
        assert!(s.plugin_features.contains_key("p"));
    }

    #[test]
    fn zoom_factor_only_accepts_listed_values() {
        let with = |zoom| Settings { zoom, ..Settings::default() }.zoom_factor();
        assert_eq!(with(150), 1.5);
        assert_eq!(with(80), 0.8);
        // 干扰数据：只差 1、不在列表里的（手改设置文件）按 100%
        assert_eq!(with(151), 1.0);
        assert_eq!(with(0), 1.0);
    }

    #[test]
    fn trigger_is_either_mouse_or_keyboard() {
        let with = |t: &str| Settings { panel_trigger: t.into(), ..Settings::default() };
        assert_eq!((with(MOUSE_BACK).mouse_trigger(), with(MOUSE_BACK).keyboard_trigger()), (Some(1), None));
        assert_eq!(with(MOUSE_FORWARD).mouse_trigger(), Some(2));
        assert_eq!((with("alt+Space").mouse_trigger(), with("alt+Space").keyboard_trigger()), (None, Some("alt+Space")));
        assert_eq!((with("").mouse_trigger(), with("").keyboard_trigger()), (None, None));
        // 干扰数据：不认识的鼠标键既不是鼠标也不当键盘快捷键
        assert_eq!((with("mouse:middle").mouse_trigger(), with("mouse:middle").keyboard_trigger()), (None, None));
    }

    #[test]
    fn db_get_set_remove_per_plugin() {
        let root = temp_root("db");
        let a = Db::new(&root, "a");
        let b = Db::new(&root, "b");
        assert_eq!(a.get("k").unwrap(), Value::Null);
        a.set("k", json!({"n": 1})).unwrap();
        a.set("other", json!("x")).unwrap();
        // 干扰数据：另一个插件同名的键互不影响
        b.set("k", json!(2)).unwrap();
        assert_eq!(a.get("k").unwrap(), json!({"n": 1}));
        assert_eq!(b.get("k").unwrap(), json!(2));
        a.remove("k").unwrap();
        assert_eq!(a.get("k").unwrap(), Value::Null);
        assert_eq!(a.get("other").unwrap(), json!("x"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn db_concurrent_sets_keep_every_key() {
        let root = temp_root("db-threads");
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let root = root.clone();
                std::thread::spawn(move || {
                    for i in 0..10 {
                        Db::new(&root, "a").set(&format!("k{t}-{i}"), json!(i)).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let map: Map<String, Value> = read_or_backup(&root.join("a.json")).unwrap();
        assert_eq!(map.len(), 80);
        fs::remove_dir_all(&root).unwrap();
    }
}
