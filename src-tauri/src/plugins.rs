//! 插件：读 plugin.json、导入（文件夹或 zip）、删除、按功能匹配搜索和选中的文字。
//! plugin.json 的格式说明只写在 docs/plugin-format.md。

use crate::fsutil::rename;
use crate::settings::FeatureRef;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

/// 插件区默认高度
pub const DEFAULT_HEIGHT: u32 = 424;
/// 打开插件时面板默认多宽
pub const DEFAULT_WIDTH: u32 = 680;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// 小写字母、数字、连字符；同时用作安装目录名和网址的一段
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// 图标，相对插件文件夹
    #[serde(default)]
    pub logo: Option<String>,
    /// 入口网页，相对插件文件夹
    pub main: String,
    #[serde(default)]
    pub height: Option<u32>,
    /// 打开这个插件时面板多宽（像素），不写就是 DEFAULT_WIDTH
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// 插件自己的设置页（相对插件文件夹），设置 → 插件 →「设置」里显示它（表单生成不了的设置，如网页搜索的引擎列表）
    #[serde(rename = "settingsPage", default, skip_serializing_if = "Option::is_none")]
    pub settings_page: Option<String>,
    pub features: Vec<Feature>,
    #[serde(default)]
    pub settings: Vec<SettingField>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    pub code: String,
    #[serde(default)]
    pub explain: String,
    pub cmds: Vec<Cmd>,
    /// 能不能「划词后直接显示结果」：只给结果就地显示在面板里、不做别的事（不打开别的程序、不往外发内容）的功能写 true。
    /// 用户只有一个总开关（Settings.auto_run），不逐个选；见 pick_auto
    #[serde(rename = "autoRun", default)]
    pub auto_run: bool,
    /// 要往外发内容的功能（如翻译）想「划词后直接显示结果」：写本插件一个开关设置项（checkbox）的 key，
    /// 用户在插件设置里把它打开了才自动运行（默认关着，不会不知不觉把选中的文字发出去）。见 auto_on
    #[serde(rename = "autoRunSetting", default, skip_serializing_if = "Option::is_none")]
    pub auto_run_setting: Option<String>,
    /// 打开时不显示插件页面（照 uTools 的 mainHide）：插件在后台跑完自己 hideMainWindow / outPlugin
    #[serde(rename = "mainHide", default)]
    pub main_hide: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Cmd {
    /// 关键字：输入是它的开头就命中
    Keyword(String),
    Match(MatchCmd),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum MatchCmd {
    /// 正则：整段输入（或选中的文字）符合、且不符合 exclude 就命中
    Regex {
        label: String,
        #[serde(rename = "match")]
        pattern: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exclude: Option<String>,
    },
    /// 任意文字（只用于选中的文字）：字数在范围内、且不符合 exclude 就命中。字段照 uTools
    Over {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exclude: Option<String>,
        #[serde(rename = "minLength", default, skip_serializing_if = "Option::is_none")]
        min_length: Option<usize>,
        #[serde(rename = "maxLength", default, skip_serializing_if = "Option::is_none")]
        max_length: Option<usize>,
    },
    /// 选中的文件、文件夹（资源管理器、桌面上选中后唤起面板）：选了就命中。照 uTools 的 files；
    /// 它还能按文件 / 文件夹、扩展名、个数筛选，这里还没做
    Files { label: String },
}

/// over 的默认字数范围（和 uTools 一样最多 10000 字）
const OVER_MIN: usize = 1;
const OVER_MAX: usize = 10000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingField {
    /// 分组（section）可以不写 key；写了就是组标题上的开关
    #[serde(default)]
    pub key: String,
    pub label: String,
    #[serde(rename = "type", default)]
    pub kind: FieldKind,
    /// 输入框里的灰色提示（例如示例网址）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    /// 名字下面的一行小字说明
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// 这一项的详细说明（三五句，可写 {zh, en}）：写了，说明后面显示「了解更多」，点了弹出卡片
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// radio 的选项；order 要排的那些项
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SettingOption>,
    /// radio、number 没填过时显示的值。plugin.json 里数字、文字都行，读进来一律存成文字（设置值都是文字）
    #[serde(default, deserialize_with = "string_or_number", skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// number 的范围、步长、单位（单位显示在数字后面，如「像素」）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// section 用：这一组可以加多个（如几个 OpenAI 兼容服务）。第 n 个（n 从 2 起）的设置键是组里各项的 key 加 #n，见 Manifest::declares
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat: bool,
    /// 带开关的 section 用：开关关着时组里的设置项收起来不显示（默认只是变淡）。如文件搜索的「高级」
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapse: bool,
    /// 可以加多个的组里，哪一项（text）是这一个的名称：设置窗口和排序里拿它当名字
    #[serde(rename = "nameKey", default, skip_serializing_if = "Option::is_none")]
    pub name_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingOption {
    pub value: String,
    pub label: String,
    /// order 用：这一项只在这个开关（另一个设置项的 key，checkbox 或带开关的 section）开着时才列出来
    #[serde(rename = "enabledBy", default, skip_serializing_if = "Option::is_none")]
    pub enabled_by: Option<String>,
}

fn string_or_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Option::<serde_json::Value>::deserialize(d)? {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) => Some(s),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        Some(other) => return Err(serde::de::Error::custom(crate::tr!("default 须为文字或数字，不能是 {other}", "default must be text or a number, not {other}"))),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    #[default]
    Text,
    /// 多行文字（一行一项的列表这类），画在名字下面、占满一行
    Textarea,
    Password,
    /// 勾选框，值存成 "true" / "false"
    Checkbox,
    /// 分组标题：把后面的设置项（到下一个分组为止）放进一张卡片
    Section,
    /// 几个选项选一个（options），值是选中那项的 value
    Radio,
    /// 和 radio 一样，画成下拉框（选项多、一行放不下时用）
    Select,
    /// 数字（min / max / step / unit），值是数字的文字形式
    Number,
    /// 给几项排先后（options），每项有往前、往后按钮；值是排好的 value 用逗号连起来
    Order,
    /// 文件夹路径：文本框加「选择…」按钮（系统的选文件夹对话框），值是路径文字
    Folder,
}

/// 读进内存的插件：清单 + 编好的正则（导入时就编过一遍，坏正则进不来）
#[derive(Debug, Clone)]
pub struct Plugin {
    pub manifest: Manifest,
    matchers: Vec<RegexMatcher>,
    overs: Vec<OverMatcher>,
    /// 写了 files 的功能：(第几个功能, 显示名)
    files: Vec<(usize, String)>,
    /// 插件文件所在的文件夹
    pub dir: PathBuf,
    /// 随安装包带的（builtin-plugins/）：不能删、不能被同 id 的导入覆盖，能停用
    pub builtin: bool,
}

#[derive(Debug, Clone)]
struct RegexMatcher {
    feature: usize,
    label: String,
    re: Regex,
    exclude: Option<Regex>,
}

impl RegexMatcher {
    /// text 已去掉首尾空白
    fn accepts(&self, text: &str) -> bool {
        self.re.is_match(text) && !self.exclude.as_ref().is_some_and(|re| re.is_match(text))
    }
}

#[derive(Debug, Clone)]
struct OverMatcher {
    feature: usize,
    label: String,
    exclude: Option<Regex>,
    min: usize,
    max: usize,
}

impl OverMatcher {
    /// text 已去掉首尾空白，n 是它的字数
    fn accepts(&self, text: &str, n: usize) -> bool {
        n >= self.min && n <= self.max && !self.exclude.as_ref().is_some_and(|re| re.is_match(text))
    }
}

/// 一条结果 = 某插件的某个功能（搜索结果、面板里的功能、我的面板里的图标都用它）
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    /// 插件 id；本机应用是 apps::PLUGIN，本机文件是 everything::FILE
    pub plugin_id: String,
    pub plugin_name: String,
    pub logo: Option<String>,
    pub main: String,
    pub height: u32,
    pub width: u32,
    pub code: String,
    /// 命中的关键字或正则的显示名
    pub label: String,
    pub explain: String,
    /// plugin.json 里声明的能不能「划词后直接显示结果」（Feature.auto_run）
    pub auto_run: bool,
    /// 用户打开了这个开关才自动运行（Feature.auto_run_setting）
    #[serde(skip)]
    pub auto_run_setting: Option<String>,
    /// 打开时不显示插件页面（Feature.main_hide）
    pub main_hide: bool,
    /// 怎么找到的，打开插件时交给它（onEnter 的 type）：keyword 搜索框关键字 / regex 正则 / over 任意文字 /
    /// files 选中的文件 / direct 没经过匹配（我的面板、插件快捷键）/ app 本机应用（不是插件，见 apps.rs）/
    /// file 文件搜索出的文件（不是插件，见 everything.rs）
    pub kind: &'static str,
    /// 插件有设置（settings 或 settingsPage）：面板、独立窗口的标题栏上显示「设置」按钮
    pub has_settings: bool,
    /// 本机应用（kind = "app"，见 apps.rs）有真实路径：右键菜单里有「以管理员身份运行」「打开文件所在的位置」；
    /// 文件（kind = "file"，见 everything.rs）是程序：右键菜单里有「以管理员身份运行」（文件都能打开所在的位置）
    pub has_path: bool,
    /// 面板搜索结果里「显示所有结果」那一行（文件搜索插件的「搜索文件」挪到文件后面时，见 lib.rs 的 merge_files）：画成一行蓝字
    pub show_all: bool,
}

/// id 也是插件网页地址的主机名（见 protocol.rs），所以照域名的一段：最长 63 个字，开头结尾不能是 -
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 63
        && !id.starts_with('-')
        && !id.ends_with('-')
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn parse(text: &str) -> Result<Plugin, String> {
    let bad = |e: serde_json::Error| crate::tr!("plugin.json 格式无效：{e}", "plugin.json is invalid: {e}");
    let mut raw: serde_json::Value = serde_json::from_str(text).map_err(bad)?;
    crate::i18n::localize(&mut raw);
    let m: Manifest = serde_json::from_value(raw).map_err(bad)?;
    if m.features.is_empty() {
        return Err(crate::tr!("features 须至少包含一个功能", "features needs at least one feature"));
    }
    compile(m)
}

/// 检查清单、编好正则。功能可以一个都没有（插件用 setFeatures 把功能全关了）；plugin.json 里至少要有一个，在 parse 里查
fn compile(m: Manifest) -> Result<Plugin, String> {
    if !valid_id(&m.id) {
        return Err(crate::tr!("插件 id「{}」仅支持小写字母、数字和 -（- 不能在开头或结尾），最多 63 个字符", "Plugin id \"{}\" may only use lowercase letters, digits and - (not at either end), up to 63 characters", m.id));
    }
    if !is_safe_relative(&m.main) {
        return Err(crate::tr!("main「{}」须为插件文件夹内的相对路径", "main \"{}\" must be a relative path inside the plugin folder", m.main));
    }
    for (what, rel) in [("logo", &m.logo), ("settingsPage", &m.settings_page)] {
        if let Some(rel) = rel
            && !is_safe_relative(rel)
        {
            return Err(crate::tr!("{what}「{rel}」须为插件文件夹内的相对路径", "{what} \"{rel}\" must be a relative path inside the plugin folder"));
        }
    }
    let mut matchers = Vec::new();
    let mut overs = Vec::new();
    let mut files = Vec::new();
    for (i, f) in m.features.iter().enumerate() {
        if f.code.is_empty() || m.features[..i].iter().any(|g| g.code == f.code) {
            return Err(crate::tr!("功能 code「{}」为空或重复", "Feature code \"{}\" is empty or repeated", f.code));
        }
        if f.cmds.is_empty() {
            return Err(crate::tr!("功能「{}」缺少 cmds", "Feature \"{}\" has no cmds", f.code));
        }
        for c in &f.cmds {
            match c {
                Cmd::Keyword(k) if k.trim().is_empty() => {
                    return Err(crate::tr!("功能「{}」包含空关键字", "Feature \"{}\" has an empty keyword", f.code));
                }
                Cmd::Keyword(_) => {}
                Cmd::Match(MatchCmd::Regex { label, pattern, exclude }) => {
                    let re = Regex::new(pattern)
                        .map_err(|e| crate::tr!("功能「{}」的正则表达式无效：{e}", "Feature \"{}\" has an invalid regex: {e}", f.code))?;
                    let exclude = compile_exclude(exclude, &f.code)?;
                    matchers.push(RegexMatcher { feature: i, label: label.clone(), re, exclude });
                }
                Cmd::Match(MatchCmd::Over { label, exclude, min_length, max_length }) => {
                    let exclude = compile_exclude(exclude, &f.code)?;
                    overs.push(OverMatcher {
                        feature: i,
                        label: label.clone(),
                        exclude,
                        min: min_length.unwrap_or(OVER_MIN),
                        max: max_length.unwrap_or(OVER_MAX),
                    });
                }
                Cmd::Match(MatchCmd::Files { label }) => files.push((i, label.clone())),
            }
        }
    }
    for f in &m.features {
        if let Some(k) = &f.auto_run_setting
            && !m.settings.iter().any(|s| &s.key == k && s.kind == FieldKind::Checkbox)
        {
            return Err(crate::tr!("功能 {} 的 autoRunSetting「{k}」未对应任何开关（checkbox）设置项的 key", "autoRunSetting \"{k}\" of feature {} is not the key of a checkbox setting", f.code));
        }
    }
    for (i, s) in m.settings.iter().enumerate() {
        for o in &s.options {
            if let Some(k) = &o.enabled_by
                && !m.settings.iter().any(|f| &f.key == k)
            {
                return Err(crate::tr!("设置项「{}」的选项 {} 的 enabledBy「{k}」未对应任何设置项的 key", "enabledBy \"{k}\" of option {1} in setting \"{0}\" is not a setting key", s.key, o.value));
            }
        }
        let section = s.kind == FieldKind::Section;
        if section && s.label.trim().is_empty() {
            return Err(crate::tr!("分组（section）缺少 label", "A section needs a label"));
        }
        if (!section && s.key.is_empty()) || (!s.key.is_empty() && m.settings[..i].iter().any(|t| t.key == s.key)) {
            return Err(crate::tr!("设置项 key「{}」为空或重复", "Setting key \"{}\" is empty or repeated", s.key));
        }
        // # 留给可以加多个的组：第 n 个的键是原名加 #n
        if s.key.contains('#') {
            return Err(crate::tr!("设置项 key「{}」不能包含 #", "Setting key \"{}\" can't contain #", s.key));
        }
        if s.repeat {
            let group = m.settings[i + 1..].iter().take_while(|f| f.kind != FieldKind::Section);
            let named = |k: &String| group.clone().any(|f| &f.key == k && f.kind == FieldKind::Text);
            if !section || s.key.is_empty() || !s.name_key.as_ref().is_some_and(named) {
                return Err(crate::tr!("repeat 仅可用于带开关（含 key）的分组，且 nameKey 须为该组内的文本设置项：「{}」", "repeat only works on a section with a key, and nameKey must be a text setting in that section: \"{}\"", s.label));
            }
        }
        check_setting(s)?;
    }
    Ok(Plugin { manifest: m, matchers, overs, files, dir: PathBuf::new(), builtin: false })
}

impl Manifest {
    /// 插件的设置值：存过的值，没存过的用 plugin.json 里写的 default（helper.getSettings 和设置窗口的表单都用这个，默认值只在 plugin.json 定义）
    pub fn settings_with_defaults(&self, saved: Option<&BTreeMap<String, String>>) -> BTreeMap<String, String> {
        let mut values: BTreeMap<String, String> =
            self.settings.iter().filter_map(|f| Some((f.key.clone(), f.default.clone()?))).collect();
        values.extend(saved.cloned().unwrap_or_default());
        values
    }

    /// 设置项 key 所在的分组是不是可以加多个（repeat）；分组自己的开关也算在组里。不认识的 key = false
    pub fn repeatable(&self, key: &str) -> bool {
        let mut repeat = false;
        for f in &self.settings {
            if f.kind == FieldKind::Section {
                repeat = f.repeat;
            }
            if f.key == key {
                return repeat;
            }
        }
        false
    }

    /// 保存插件设置前：只有多行文字（textarea）能换行；单行的值里有换行、NUL 就不收（插件拿它拼一行一项的东西时会多出一项，
    /// 如文件搜索写 Everything 的配置文件）
    pub fn check_single_lines(&self, values: &BTreeMap<String, String>) -> Result<(), String> {
        for (k, v) in values {
            let field = self.declares(k).and_then(|base| self.settings.iter().find(|f| f.key == base));
            if let Some(f) = field.filter(|f| f.kind != FieldKind::Textarea && v.contains(['\r', '\n', '\0'])) {
                let label = &f.label;
                return Err(crate::tr!("「{label}」仅支持单行内容", "\"{label}\" must be a single line"));
            }
        }
        Ok(())
    }

    /// key 是不是 plugin.json 声明过的设置项：原名，或可以加多个的组里的项加 #n（n ≥ 2）。返回原名
    pub fn declares<'a>(&self, key: &'a str) -> Option<&'a str> {
        match copy_of(key) {
            Some((base, _)) => self.repeatable(base).then_some(base),
            None => self.settings.iter().any(|f| !f.key.is_empty() && f.key == key).then_some(key),
        }
    }
}

/// 可以加多个的组里第 n 个的设置键（原名#n，n ≥ 2）→ (原名, n)；别的键 = None
pub fn copy_of(key: &str) -> Option<(&str, u32)> {
    let (base, tail) = key.rsplit_once('#')?;
    let n: u32 = tail.parse().ok()?;
    // 只认写法唯一的：#2 认，#02、#+2 不认（不然同一个副本能有两个键）
    (!base.is_empty() && n >= 2 && n.to_string() == tail).then_some((base, n))
}

/// radio、number 的选项、范围、默认值写得对不对
fn check_setting(s: &SettingField) -> Result<(), String> {
    let bad = |why: String| Err(crate::tr!("设置项「{}」{why}", "Setting \"{}\" {why}", s.key));
    match s.kind {
        FieldKind::Radio | FieldKind::Select | FieldKind::Order => {
            let values: Vec<&str> = s.options.iter().map(|o| o.value.as_str()).collect();
            // order 的值用逗号连起来，value 里不能有逗号
            if values.len() < 2 || values.iter().enumerate().any(|(i, v)| v.is_empty() || v.contains(',') || values[..i].contains(v)) {
                return bad(crate::tr!("要有至少两个选项，value 不能为空、不能重复、不能带逗号", "needs at least two options, and each value must be non-empty, unique and without commas"));
            }
            let default_ok = match (&s.kind, s.default.as_deref()) {
                (_, None) => true,
                (FieldKind::Radio | FieldKind::Select, Some(d)) => values.contains(&d),
                (_, Some(d)) => d.split(',').all(|x| values.contains(&x)),
            };
            if !default_ok {
                return bad(crate::tr!("的 default 不在选项里", "has a default that isn't one of its options"));
            }
        }
        FieldKind::Number => {
            if let (Some(min), Some(max)) = (s.min, s.max)
                && min > max
            {
                return bad(crate::tr!("的 min 比 max 大", "has a min greater than its max"));
            }
            if s.step.is_some_and(|x| x <= 0.0) {
                return bad(crate::tr!("的 step 要大于 0", "needs a step greater than 0"));
            }
            if let Some(d) = &s.default {
                let Ok(n) = d.parse::<f64>() else { return bad(crate::tr!("的 default 不是数字", "has a default that isn't a number")) };
                if s.min.is_some_and(|m| n < m) || s.max.is_some_and(|m| n > m) {
                    return bad(crate::tr!("的 default 超出 min～max", "has a default outside min–max"));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

impl Plugin {
    /// 功能换成 features（插件调 setFeatures 改过的，存在设置里，可以和 plugin.json 一样分语言写），规则和 plugin.json 里的一样
    pub fn with_features(&self, features: &serde_json::Value) -> Result<Plugin, String> {
        let mut raw = features.clone();
        crate::i18n::localize(&mut raw);
        let features: Vec<Feature> =
            serde_json::from_value(raw).map_err(|e| crate::tr!("features 格式无效：{e}", "features is invalid: {e}"))?;
        let manifest = Manifest { features, ..self.manifest.clone() };
        Ok(Plugin { dir: self.dir.clone(), builtin: self.builtin, ..compile(manifest)? })
    }
}

fn compile_exclude(exclude: &Option<String>, code: &str) -> Result<Option<Regex>, String> {
    exclude
        .as_deref()
        .map(Regex::new)
        .transpose()
        .map_err(|e| crate::tr!("功能「{code}」的 exclude 正则表达式无效：{e}", "Feature \"{code}\" has an invalid exclude regex: {e}"))
}

/// 只允许留在插件文件夹里面的相对路径（不许 ..、不许绝对路径）
pub fn is_safe_relative(p: &str) -> bool {
    !p.is_empty() && Path::new(p).components().all(|c| matches!(c, Component::Normal(_)))
}

/// 读出全部插件：自带的（builtin_dir，随安装包带）+ 导入的（plugins_dir）。和自带的同 id 的导入插件不加载（自带的为准）。
/// features：插件用 setFeatures 改过的功能列表，盖掉 plugin.json 里的（改过的不合规矩就记日志、照 plugin.json）。按 id 排序
pub fn load_all(builtin_dir: &Path, plugins_dir: &Path, features: &BTreeMap<String, serde_json::Value>) -> Vec<Plugin> {
    let mut list = load_dir(builtin_dir, true);
    for p in load_dir(plugins_dir, false) {
        if list.iter().any(|b| b.manifest.id == p.manifest.id) {
            crate::log!(Warn, "导入的插件 {} 和自带插件同名，不加载", p.manifest.id);
        } else {
            list.push(p);
        }
    }
    for p in &mut list {
        if let Some(f) = features.get(&p.manifest.id) {
            match p.with_features(f) {
                Ok(changed) => *p = changed,
                Err(e) => crate::log!(Warn, "插件 {} 改过的功能列表不对，照 plugin.json：{e}", p.manifest.id),
            }
        }
    }
    list.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    list
}

/// 启动时、读插件之前调：导入的插件里和自带插件同 id 的那几份已经没人用了（自带的为准，见 load_all），挪进回收文件夹，
/// 返回挪了几份（调用方接着在后台 empty_trash）。翻译、计算稿纸后来改成随安装包带，以前手动导入过的升级后会走到这里
/// （翻译那份连词典约 70 MB）。只动插件自己的文件夹；插件数据、设置按 id 存在别处，原样接着用
pub fn retire_shadowed(builtin_dir: &Path, plugins_dir: &Path) -> usize {
    let builtin = load_dir(builtin_dir, true);
    let shadowed = load_dir(plugins_dir, false).into_iter().filter(|p| builtin.iter().any(|b| b.manifest.id == p.manifest.id));
    shadowed
        .filter(|p| {
            let gone = to_trash(&p.dir).is_ok();
            crate::log!(Info, "插件 {} 已随软件自带，以前导入的那份{}", p.manifest.id, if gone { "清掉了" } else { "清不掉，留着不加载" });
            gone
        })
        .count()
}

/// 一个文件夹下所有能解析、且文件夹名和 id 一致的插件；读不了的跳过
fn load_dir(dir: &Path, builtin: bool) -> Vec<Plugin> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let p = parse(&fs::read_to_string(e.path().join("plugin.json")).ok()?).ok()?;
            (e.file_name().to_str() == Some(p.manifest.id.as_str())).then(|| Plugin { dir: e.path(), builtin, ..p })
        })
        .collect()
}

/// 导入做到哪一步（设置页显示进度用）。复制、解压带完成比例（0～1）；检查、换上很快，不带
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "step", content = "done", rename_all = "lowercase")]
pub enum Step {
    Copy(f32),
    Unzip(f32),
    Check,
    Install,
}

/// 导入的唯一入口：src 是插件文件夹或 .zip 文件；report 报进度（很频繁，节流由调用方做）。
/// 先整份放进暂存文件夹、检查好，再一步换上（Windows 安装器、rustup 换目录也是这样）：
/// 中途出错旧版本原样留着；选的就是已装好的那个文件夹也不会把自己删掉。
/// 换下来的旧版本挪进回收文件夹，由调用方在后台 empty_trash（大插件几千个小文件，删一遍要好几秒）
/// reserved：自带插件的 id，导入同 id 的会被拒
pub fn import(
    src: &Path,
    plugins_dir: &Path,
    reserved: &[String],
    report: &mut dyn FnMut(Step),
) -> Result<Manifest, String> {
    // 同一时间只装一个：拖放导入和选择导入可能同时在跑
    static INSTALLING: Mutex<()> = Mutex::new(());
    let _guard = INSTALLING.lock().unwrap_or_else(|e| e.into_inner());
    clear_leftovers(plugins_dir);
    let staged = plugins_dir.join(format!(".import-{}", std::process::id()));
    let result = stage(src, &staged, report).and_then(|m| {
        if reserved.contains(&m.id) {
            return Err(crate::tr!("插件 id「{}」与内置插件冲突，无法导入", "Plugin id \"{}\" is taken by a built-in plugin", m.id));
        }
        report(Step::Install);
        install(&staged, &plugins_dir.join(&m.id)).map_err(|e| crate::tr!("新版本安装失败：{e}", "Couldn't install the new version: {e}"))?;
        Ok(m)
    });
    let _ = fs::remove_dir_all(&staged);
    result
}

/// 换新版本时旧的先改成这个名字挪开（install）
const OLD_PREFIX: &str = ".old-";

/// 上次换新版本换到一半断电：旧的已经挪开、新的还没就位，把旧的挪回来（不然这个插件就没了）。
/// 新的已经就位的不动，由 clear_leftovers 清掉。启动时读插件之前、每次导入前调
pub fn restore_interrupted(plugins_dir: &Path) {
    for e in fs::read_dir(plugins_dir).into_iter().flatten().flatten() {
        if !e.file_name().to_string_lossy().starts_with(OLD_PREFIX) {
            continue;
        }
        // 文件夹名里没有插件 id，从 plugin.json 里取
        let text = fs::read_to_string(e.path().join("plugin.json")).unwrap_or_default();
        let manifest: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let Some(id) = manifest["id"].as_str().filter(|id| valid_id(id)) else { continue };
        let dest = plugins_dir.join(id);
        if !dest.exists() {
            let r = rename(&e.path(), &dest);
            crate::log!(Warn, "插件 {id} 上次换新版本没换完，挪回旧版本：{r:?}");
        }
    }
}

/// 上次没走完（例如中途断电）留下的暂存、回收文件夹（以「.」开头，插件 id 不会以「.」开头）
fn clear_leftovers(plugins_dir: &Path) {
    restore_interrupted(plugins_dir);
    for e in fs::read_dir(plugins_dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with('.') && e.path().is_dir() {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

const TRASH_PREFIX: &str = ".trash-";

/// 把插件文件夹挪进回收文件夹（同一磁盘内改名，一瞬间），真正删由 empty_trash 在后台做。
/// 名字每次不同，后台还在删上一份时也不会撞上
fn to_trash(dir: &Path) -> std::io::Result<()> {
    static N: AtomicU32 = AtomicU32::new(0);
    let name = format!("{TRASH_PREFIX}{}-{}", std::process::id(), N.fetch_add(1, Relaxed));
    rename(dir, &dir.with_file_name(name))
}

/// 删掉回收文件夹（导入、删除插件后在后台线程调）。只删回收的，不碰正在导入的暂存文件夹
pub fn empty_trash(plugins_dir: &Path) {
    for e in fs::read_dir(plugins_dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(TRASH_PREFIX) {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// 把插件文件夹复制（或 zip 解压）到 staged，并检查 plugin.json、入口文件、图标
fn stage(src: &Path, staged: &Path, report: &mut dyn FnMut(Step)) -> Result<Manifest, String> {
    let _ = fs::remove_dir_all(staged);
    if src.is_dir() {
        // 按文件个数算进度：插件多是小文件（翻译插件的词典拆成三千多个），个数比字节准
        let total = count_files(src).max(1) as f32;
        let mut n = 0;
        report(Step::Copy(0.0));
        copy_dir(src, staged, &mut || {
            n += 1;
            report(Step::Copy((n as f32 / total).min(1.0)));
        })
        .map_err(|e| crate::tr!("复制失败：{e}", "Couldn't copy: {e}"))?;
    } else {
        let file = fs::File::open(src).map_err(|e| crate::tr!("无法打开 {}：{e}", "Can't open {}: {e}", src.display()))?;
        unzip(file, staged, report)?;
    }
    report(Step::Check);
    let text = fs::read_to_string(staged.join("plugin.json")).map_err(|e| crate::tr!("未找到 plugin.json，不是有效的插件：{e}", "No plugin.json found. This isn't a plugin: {e}"))?;
    let m = parse(&text)?.manifest;
    let names = [crate::tr!("入口文件", "Entry page"), crate::tr!("图标", "Icon"), crate::tr!("设置页", "Settings page")];
    let files = [Some(&m.main), m.logo.as_ref(), m.settings_page.as_ref()];
    for (what, rel) in names.iter().zip(files) {
        if let Some(rel) = rel
            && !staged.join(rel).is_file()
        {
            return Err(crate::tr!("{what} {rel} 不存在", "{what} {rel} is missing"));
        }
    }
    Ok(m)
}

/// 用 staged 换掉 dest：旧的先改名挪开，新的改名就位，成功后旧的进回收文件夹；新的没换上就把旧的挪回来
fn install(staged: &Path, dest: &Path) -> std::io::Result<()> {
    let old = dest.with_file_name(format!("{OLD_PREFIX}{}", std::process::id()));
    let _ = fs::remove_dir_all(&old);
    let had_old = dest.exists();
    if had_old {
        rename(dest, &old)?;
    }
    if let Err(e) = rename(staged, dest) {
        if had_old {
            let _ = rename(&old, dest);
        }
        return Err(e);
    }
    if had_old && to_trash(&old).is_err() {
        let _ = fs::remove_dir_all(&old);
    }
    Ok(())
}

/// 解压到 dest，用 zip 库自带的解压：路径不安全（带 ..、绝对路径、Windows 保留名）的包整个报错；
/// 最外层只有一个文件夹（常见的「右键压缩文件夹」）就进到里面（root_dir_common_filter 会忽略 __MACOSX 这类杂项）。
/// 符号链接库只放指向包内的，copy_dir 再一律不跟。
/// 进度 = 解压时读到 zip 文件的第几个字节（不自己重写解压）；打开时先读文件末尾的目录，那一下不算
fn unzip(file: fs::File, dest: &Path, report: &mut dyn FnMut(Step)) -> Result<(), String> {
    let len = file.metadata().map(|m| m.len()).unwrap_or(0).max(1) as f32;
    let extracting = Cell::new(false);
    let reader = ReadProgress {
        inner: file,
        pos: 0,
        on_read: |pos: u64| {
            if extracting.get() {
                report(Step::Unzip((pos as f32 / len).min(1.0)));
            }
        },
    };
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| crate::tr!("不是有效的 .zip 压缩包：{e}", "This isn't a valid .zip file: {e}"))?;
    extracting.set(true);
    archive
        .extract_unwrapped_root_dir(dest, zip::read::root_dir_common_filter)
        .map_err(|e| crate::tr!("解压失败：{e}", "Couldn't unzip: {e}"))
}

/// 记读到第几个字节的读取器：每读一次把当前位置交给 on_read
struct ReadProgress<R, F> {
    inner: R,
    pos: u64,
    on_read: F,
}

impl<R: Read, F: FnMut(u64)> Read for ReadProgress<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.pos += n as u64;
        (self.on_read)(self.pos);
        Ok(n)
    }
}

impl<R: Seek, F> Seek for ReadProgress<R, F> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.pos = self.inner.seek(to)?;
        Ok(self.pos)
    }
}

/// 文件夹里有几个文件（规则同 copy_dir：不跟符号链接）
fn count_files(dir: &Path) -> usize {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => count_files(&e.path()),
            Ok(t) if t.is_file() => 1,
            _ => 0,
        })
        .sum()
}

/// on_file：每复制完一个文件调一次（报进度）
fn copy_dir(src: &Path, dest: &Path, on_file: &mut dyn FnMut()) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dest.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &to, on_file)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), to)?;
            on_file();
        }
        // 符号链接不跟，避免把文件夹外的东西带进来
    }
    Ok(())
}

/// 删除插件文件夹：挪进回收文件夹，由调用方在后台 empty_trash。它的数据另外删（remove_data）
pub fn remove(id: &str, plugins_dir: &Path) -> Result<(), String> {
    if !valid_id(id) {
        return Err(crate::tr!("插件 id「{id}」无效", "Invalid plugin id \"{id}\""));
    }
    let dir = plugins_dir.join(id);
    if dir.exists() {
        to_trash(&dir).map_err(|e| crate::tr!("插件删除失败：{e}", "Couldn't remove the plugin: {e}"))?;
    }
    Ok(())
}

/// 删除插件的数据：data/<id>.json（helper.db）、data/<id>/（helper.files）。一样删不掉也照删另一样，再报错
pub fn remove_data(id: &str, data_dir: &Path) -> Result<(), String> {
    if !valid_id(id) {
        return Err(crate::tr!("插件 id「{id}」无效", "Invalid plugin id \"{id}\""));
    }
    let (data, files) = (data_dir.join(format!("{id}.json")), data_dir.join(id));
    let data = if data.exists() { fs::remove_file(&data) } else { Ok(()) };
    let files = if files.is_dir() { fs::remove_dir_all(&files) } else { Ok(()) };
    data.and(files).map_err(|e| crate::tr!("插件数据删除失败：{e}", "Couldn't delete the plugin's data: {e}"))
}

impl Plugin {
    fn hit(&self, feature: usize, label: &str, kind: &'static str) -> Hit {
        let m = &self.manifest;
        let f = &m.features[feature];
        Hit {
            plugin_id: m.id.clone(),
            plugin_name: m.name.clone(),
            logo: m.logo.clone(),
            main: m.main.clone(),
            height: m.height.unwrap_or(DEFAULT_HEIGHT),
            width: m.width.unwrap_or(DEFAULT_WIDTH),
            code: f.code.clone(),
            label: label.to_string(),
            explain: f.explain.clone(),
            auto_run: f.auto_run,
            auto_run_setting: f.auto_run_setting.clone(),
            main_hide: f.main_hide,
            kind,
            has_settings: !m.settings.is_empty() || m.settings_page.is_some(),
            has_path: false,
            show_all: false,
        }
    }

    /// 第 i 个功能本身（不经过匹配）：显示名用说明，没写说明用 code
    fn feature_hit(&self, i: usize) -> Hit {
        let f = &self.manifest.features[i];
        let label = if f.explain.is_empty() { &f.code } else { &f.explain };
        self.hit(i, label, "direct")
    }
}

fn enabled<'a>(plugins: &'a [Plugin], disabled: &'a [String]) -> impl Iterator<Item = &'a Plugin> {
    plugins.iter().filter(|p| !disabled.contains(&p.manifest.id))
}

/// 按「插件 id + 功能 code」找功能。停用的插件找不到
pub fn find_feature(plugins: &[Plugin], disabled: &[String], plugin: &str, code: &str) -> Option<Hit> {
    let p = enabled(plugins, disabled).find(|p| p.manifest.id == plugin)?;
    let i = p.manifest.features.iter().position(|f| f.code == code)?;
    Some(p.feature_hit(i))
}

/// 全部能用的功能：没停用的插件的每个功能（我的面板「＋」用）。只能靠选中文件触发的不算：
/// 我的面板是没选中东西时才出现的，固定上去点了也没有文件可交
pub fn all_features(plugins: &[Plugin], disabled: &[String]) -> Vec<Hit> {
    let files_only = |f: &Feature| f.cmds.iter().all(|c| matches!(c, Cmd::Match(MatchCmd::Files { .. })));
    let mut list = Vec::new();
    for p in enabled(plugins, disabled) {
        let features = p.manifest.features.iter().enumerate();
        list.extend(features.filter(|(_, f)| !files_only(f)).map(|(i, _)| p.feature_hit(i)));
    }
    list
}

/// 各插件已保存的设置（Settings.plugin_settings）：插件 id → 设置项 key → 值
pub type Saved = BTreeMap<String, BTreeMap<String, String>>;

/// 这个功能现在会不会「划词后直接显示结果」：声明了 autoRun，或者 autoRunSetting 指的那个开关被用户打开了
fn auto_on(hit: &Hit, saved: &Saved) -> bool {
    hit.auto_run
        || hit.auto_run_setting.as_ref().is_some_and(|k| saved.get(&hit.plugin_id).and_then(|v| v.get(k)).is_some_and(|v| v == "true"))
}

/// 会「划词后直接显示结果」的功能（现在会自动运行、并且能处理选中文字）：设置页的说明里列出名字
pub fn auto_features(plugins: &[Plugin], disabled: &[String], saved: &Saved) -> Vec<Hit> {
    let mut list = Vec::new();
    for p in enabled(plugins, disabled) {
        for i in 0..p.manifest.features.len() {
            let takes_text = p.matchers.iter().any(|m| m.feature == i) || p.overs.iter().any(|o| o.feature == i);
            let hit = p.feature_hit(i);
            if takes_text && auto_on(&hit, saved) {
                list.push(hit);
            }
        }
    }
    list
}

/// 选中的文字能交给哪些功能：regex 命中（整段去掉首尾空白后符合）的在前，over 命中的在后。
/// 普通关键字不参与。每个功能最多一条；停用的插件不参与；空文字不匹配。
pub fn match_text(plugins: &[Plugin], disabled: &[String], text: &str) -> Vec<Hit> {
    let t = text.trim();
    if t.is_empty() {
        return Vec::new();
    }
    let n = t.chars().count();
    let (mut regex_hits, mut over_hits) = (Vec::new(), Vec::new());
    for p in enabled(plugins, disabled) {
        for i in 0..p.manifest.features.len() {
            if let Some(m) = p.matchers.iter().find(|m| m.feature == i && m.accepts(t)) {
                regex_hits.push(p.hit(i, &m.label, "regex"));
            } else if let Some(o) = p.overs.iter().find(|o| o.feature == i && o.accepts(t, n)) {
                over_hits.push(p.hit(i, &o.label, "over"));
            }
        }
    }
    regex_hits.extend(over_hits);
    regex_hits
}

/// 选中的文件能交给哪些功能：写了 files 的功能，每个最多一条；停用的插件不参与。选中了文件才调
pub fn match_files(plugins: &[Plugin], disabled: &[String]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for p in enabled(plugins, disabled) {
        for i in 0..p.manifest.features.len() {
            if let Some((_, label)) = p.files.iter().find(|(f, _)| *f == i) {
                hits.push(p.hit(i, label, "files"));
            }
        }
    }
    hits
}

/// 选中文字后的功能默认的先后：什么文字都收的功能里，这几个按这里的先后排最前，其余的按插件 id
const DEFAULT_TEXT_FIRST: [(&str, &str); 2] = [("translate", "translate"), ("memo", "capture")];

/// 拖动排序后要存下的完整先后（见 lib.rs 的 reorder_text_features）：用户拖过的（saved，见 Settings.text_order）在前、照它排；
/// 没排过的照默认接在后面：写了 regex 的在前，只写了 over 的在后，后者里 DEFAULT_TEXT_FIRST 的排最前。
/// 停用的插件也排进来，重新启用后位置不变；删掉的插件不再出现
pub fn text_order(plugins: &[Plugin], saved: &[FeatureRef]) -> Vec<FeatureRef> {
    let (mut regex, mut over) = (Vec::new(), Vec::new());
    for p in plugins {
        for (i, f) in p.manifest.features.iter().enumerate() {
            let r = FeatureRef { plugin: p.manifest.id.clone(), code: f.code.clone() };
            if p.matchers.iter().any(|m| m.feature == i) {
                regex.push(r);
            } else if p.overs.iter().any(|o| o.feature == i) {
                over.push(r);
            }
        }
    }
    let first = |f: &FeatureRef| DEFAULT_TEXT_FIRST.iter().position(|(p, c)| f.plugin == *p && f.code == *c).unwrap_or(usize::MAX);
    over.sort_by_key(first); // 稳定排序：其余的保持插件 id 的先后
    regex.extend(over);
    let mut list: Vec<FeatureRef> = Vec::new();
    for f in saved {
        if regex.contains(f) && !list.contains(f) {
            list.push(f.clone());
        }
    }
    list.extend(regex.into_iter().filter(|f| !saved.contains(f)));
    list
}

/// 把 match_text 的结果排成显示的先后：用户拖过的（saved）照它排在前；没排过的接在后面，按这次实际怎么命中的排
/// （认出格式的在前；同一个功能可能既写了 regex 又写了 over，这次只当任意文字收的不算认出格式），
/// 什么文字都收的里 DEFAULT_TEXT_FIRST 的排最前，其余保持插件 id 的先后
pub fn sort_text_hits(hits: &mut [Hit], saved: &[FeatureRef]) {
    let first = |h: &Hit| DEFAULT_TEXT_FIRST.iter().position(|(p, c)| h.plugin_id == *p && h.code == *c).unwrap_or(usize::MAX);
    hits.sort_by_key(|h| {
        let at = saved.iter().position(|f| f.plugin == h.plugin_id && f.code == h.code).unwrap_or(usize::MAX);
        (at, h.kind != "regex", first(h))
    });
}

/// 「划词后直接显示结果」（总开关开着时才调）：match_text 的结果（已按 正则 > over 排好）里第一个会自动运行的功能（见 auto_on）。
/// 所以按格式认的（如只认算式的计算、只认单词的词典）优先于什么文字都收的
pub fn pick_auto(hits: &[Hit], saved: &Saved) -> Option<Hit> {
    hits.iter().find(|h| auto_on(h, saved)).cloned()
}

/// 搜索框结果的档位（越小越靠前）。和本机应用的档位（apps.rs 开头，0～5）放在一起排（lib.rs 的 rank_search）：
/// 关键字和应用名字同一套档位（0～5，见 apps.rs 开头），混在一起比；后面是其余插件功能：正则认出格式的、什么文字都收的；
/// 最后是文件（TIER_FILE）和「显示所有结果」（TIER_FILE_ALL，见 lib.rs 的 merge_files）。
/// 面板照这个先后画（src/searchLayout.js）：应用和所有插件功能是图标格，文件一行一条在下面
pub const TIER_REGEX: u8 = 6;
pub const TIER_OVER: u8 = 7;
pub const TIER_FILE: u8 = 8;
pub const TIER_FILE_ALL: u8 = 9;

/// 关键字：和本机应用的名字同一套规则（apps::name_tier：完全相同 0、开头 1、按段开头、拼音全拼 / 首字母、中间包含），
/// 几个关键字取命中最好的那个（打「稿纸」要能搜到「计算稿纸」）；正则：整段输入（去掉首尾空白）符合；
/// over：输入当作任意文字（照 uTools：打任意字也列出「Google 搜索」「翻译」这类）。
/// 每个功能最多出一条，带上档位（见 TIER_REGEX），按 关键字 > 正则 > over 排好（越具体越靠前）。空输入不匹配，停用的插件不参与。
pub fn search(plugins: &[Plugin], disabled: &[String], query: &str) -> Vec<(u8, Hit)> {
    let raw = query.trim();
    let q = raw.to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let n = raw.chars().count();
    let mut found = Vec::new();
    for p in enabled(plugins, disabled) {
        for (i, f) in p.manifest.features.iter().enumerate() {
            // 能靠关键字打开的功能，界面上显示的功能名也算一个关键字（照 Raycast、PowerToys Run：按标题搜）：
            // 英文界面显示「Phone transfer」，打 transfer 就该搜到，不靠插件作者把显示名再抄进 cmds
            let keywords: Vec<&String> = f.cmds.iter().filter_map(|c| if let Cmd::Keyword(k) = c { Some(k) } else { None }).collect();
            let name = (!keywords.is_empty() && !f.explain.is_empty()).then_some(&f.explain);
            let keyword = keywords.into_iter().chain(name).filter_map(|k| crate::apps::name_tier(k, &q).map(|t| (t, k))).min_by_key(|(t, _)| *t);
            if let Some((t, k)) = keyword {
                found.push((t, p.hit(i, k, "keyword")));
            } else if let Some(m) = p.matchers.iter().find(|m| m.feature == i && m.accepts(raw)) {
                found.push((TIER_REGEX, p.hit(i, &m.label, "regex")));
            } else if let Some(o) = p.overs.iter().find(|o| o.feature == i && o.accepts(raw, n)) {
                found.push((TIER_OVER, p.hit(i, &o.label, "over")));
            }
        }
    }
    // 先按档位排好（稳定排序：同一档里保持插件 id 的先后），这个函数单独测得了；和应用、文件合起来以后的最终先后由 lib.rs 的 rank_search 定
    found.sort_by_key(|(t, _)| *t);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn plugin(id: &str, features: &str) -> Plugin {
        parse(&format!(r#"{{"id":"{id}","name":"{id}","main":"index.html","features":{features}}}"#)).unwrap()
    }

    fn hits_of(found: Vec<(u8, Hit)>) -> Vec<Hit> {
        found.into_iter().map(|(_, h)| h).collect()
    }

    #[test]
    fn keyword_exact_beats_prefix_regardless_of_declared_order() {
        // 反例：关键字 ["notepad++", "notepad"]，搜 notepad 是完全相同，不看声明先后
        for cmds in [r#"["notepad++","notepad"]"#, r#"["notepad","notepad++"]"#] {
            let list = [plugin("n", &format!(r#"[{{"code":"a","cmds":{cmds}}}]"#))];
            let found = search(&list, &[], "NotePad");
            assert_eq!((found[0].0, found[0].1.label.as_str()), (0, "notepad"), "{cmds}");
        }
        // 干扰数据：只是开头相同
        let list = [plugin("n", r#"[{"code":"a","cmds":["notepad++"]}]"#)];
        assert_eq!(search(&list, &[], "notepad")[0].0, 1);
    }

    fn found(list: &[Plugin], disabled: &[&str], q: &str) -> Vec<String> {
        let disabled: Vec<String> = disabled.iter().map(|s| s.to_string()).collect();
        search(list, &disabled, q).into_iter().map(|(_, h)| format!("{}/{}", h.plugin_id, h.code)).collect()
    }

    #[test]
    fn keyword_prefix_case_insensitive() {
        let list = [
            plugin("hello", r#"[{"code":"read","cmds":["hello","剪贴板"]}]"#),
            plugin("calc", r#"[{"code":"calc","cmds":["calc"]}]"#),
        ];
        assert_eq!(found(&list, &[], "HEL"), vec!["hello/read"]);
        assert_eq!(found(&list, &[], "剪贴"), vec!["hello/read"]);
        assert_eq!(found(&list, &[], "  calc "), vec!["calc/calc"]);
    }

    #[test]
    fn feature_name_is_searchable_like_a_keyword() {
        // 英文界面显示「Phone transfer」，搜 transfer 却搜不到（关键字里没有 transfer）
        let list = [
            plugin("phone", r#"[{"code":"open","explain":"Phone transfer","cmds":["phone"]}]"#),
            plugin("tr", r#"[{"code":"translate","explain":"Translate","cmds":["translate"]}]"#),
            // 干扰数据：只能对文件用的功能，名字也含 transfer，但不能靠打字打开
            plugin("tools", r#"[{"code":"copy","explain":"Copy transfer path","cmds":[{"type":"files","label":"Copy transfer path"}]}]"#),
        ];
        assert_eq!(found(&list, &[], "transfer"), vec!["phone/open"]);
        // 关键字开头相同（1 档）排在功能名从中间某段起相同（3 档）前面：打 trans 翻译仍在第一
        assert_eq!(found(&list, &[], "trans"), vec!["tr/translate", "phone/open"]);
        assert_eq!(search(&list, &[], "transfer")[0].1.label, "Phone transfer");
    }

    #[test]
    fn keyword_near_misses() {
        // 干扰数据：只差一个字母 / 关键字在中间而不是开头
        let list = [
            plugin("hello", r#"[{"code":"a","cmds":["hello"]}]"#),
            plugin("shell", r#"[{"code":"a","cmds":["shell"]}]"#),
        ];
        assert!(found(&list, &[], "helo").is_empty());
        // 和应用同一套规则：名字中间包含（三个字以上）也算，但排在开头相同的后面
        assert_eq!(found(&list, &[], "hell"), vec!["hello/a", "shell/a"]);
        assert_eq!(found(&list, &[], "el"), Vec::<String>::new(), "中间包含要三个字以上");
        assert!(found(&list, &[], "   ").is_empty());
    }

    #[test]
    fn single_line_settings_reject_newlines() {
        let m = parse(include_str!("../../plugins/file-search/plugin.json")).unwrap().manifest;
        let ok = BTreeMap::from([("excludeFolders".to_string(), "C:\\Windows\nD:\\Temp".to_string()), ("excludeFiles".into(), "*.tmp".into())]);
        assert!(m.check_single_lines(&ok).is_ok(), "多行框可以换行");
        let bad = BTreeMap::from([("excludeFiles".to_string(), "*.tmp\nshow_tray_icon=1".to_string())]);
        assert!(m.check_single_lines(&bad).is_err(), "单行框不能换行");
        let nul = BTreeMap::from([("includeOnlyFiles".to_string(), "*.txt\0".to_string())]);
        assert!(m.check_single_lines(&nul).is_err());
    }

    #[test]
    fn phone_transfer_manifest_declares_the_agreed_settings() {
        let m = parse(include_str!("../../plugins/phone-transfer/plugin.json")).unwrap().manifest;
        let kinds: Vec<_> = m.settings.iter().map(|f| (f.key.as_str(), f.kind.clone())).collect();
        assert_eq!(
            kinds,
            [
                ("name", FieldKind::Text),
                ("port", FieldKind::Number),
                ("key", FieldKind::Password),
                ("saveDir", FieldKind::Folder)
            ]
        );
        let values = m.settings_with_defaults(None);
        assert_eq!(values.get("port").map(String::as_str), Some("53320"));
        // 保存文件夹是单行的：带换行的路径不收；常规路径能存
        let bad = BTreeMap::from([("saveDir".to_string(), "D:\\a\nb".to_string())]);
        assert!(m.check_single_lines(&bad).is_err());
        assert_eq!(m.declares("saveDir"), Some("saveDir"));
        let cmds = &m.features[0].cmds;
        for kw in ["手机互传", "手机", "互传", "phone"] {
            assert!(cmds.iter().any(|c| matches!(c, Cmd::Keyword(k) if k == kw)), "缺关键字 {kw}");
        }
        // 不能有 transfer：和 translate 开头一样，打 trans 时会抢在翻译前面
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::Keyword(k) if k == "transfer")));
    }

    #[test]
    fn keyword_matches_like_app_names() {
        // 打「稿纸」要能搜到「计算稿纸」；拼音全拼、首字母也行（和应用名字同一套规则）
        let list = [plugin("calc", r#"[{"code":"calc","cmds":["计算稿纸","calc"]}]"#), plugin("memo", r#"[{"code":"m","cmds":["备忘录"]}]"#)];
        for q in ["稿纸", "gz", "jsgz", "gaozhi", "计算"] {
            assert_eq!(found(&list, &[], q), vec!["calc/calc"], "{q}");
        }
        // 干扰：只差一个字
        assert!(found(&list, &[], "稿子").is_empty());
        // 开头相同的排在按段开头（从中间某段起）命中的前面
        let hits = search(&list, &[], "稿纸");
        assert!(hits[0].0 > 1, "从中间某段起，不算开头相同：{}", hits[0].0);
    }

    #[test]
    fn regex_matches_whole_input_and_keywords_come_first() {
        let list = [
            plugin(
                "calc",
                r#"[{"code":"calc","cmds":["calc",{"type":"regex","label":"计算","match":"^[\\d+\\-*/().\\s]+$"}]}]"#,
            ),
            plugin("num", r#"[{"code":"n","cmds":["1+"]}]"#),
        ];
        let hits = hits_of(search(&list, &[], "1+2*3"));
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].plugin_id.as_str(), hits[0].label.as_str()), ("calc", "计算"));
        // 干扰数据：只多一个字母，正则不再命中
        assert!(found(&list, &[], "1+2*3x").is_empty());
        // 关键字命中排在正则命中前面
        assert_eq!(found(&list, &[], "1+"), vec!["num/n", "calc/calc"]);
    }

    #[test]
    fn one_hit_per_feature_and_disabled_plugins_skipped() {
        let list = [
            plugin("tr", r#"[{"code":"tr","cmds":["fanyi","fy"]},{"code":"dict","cmds":["fy-dict"]}]"#),
            plugin("other", r#"[{"code":"o","cmds":["fyx"]}]"#),
        ];
        assert_eq!(found(&list, &[], "fy"), vec!["tr/tr", "tr/dict", "other/o"]);
        // 干扰数据：停用 tr 后，只差停用这一个条件的另一个插件仍要能搜到
        assert_eq!(found(&list, &["tr"], "fy"), vec!["other/o"]);
    }

    #[test]
    fn hello_example_parses_and_matches() {
        let list = [parse(include_str!("../../examples/hello-plugin/plugin.json")).unwrap()];
        // 关键字在前；selected 收任意文字（over），搜索框里也排在最后出现
        assert_eq!(found(&list, &[], "hello"), vec!["hello/demo", "hello/selected"]);
        assert_eq!(found(&list, &[], "hello:abc"), vec!["hello/echo", "hello/selected"]);
        // 干扰数据：冒号后面没东西，正则不命中，关键字也不再是前缀，只剩 over
        assert_eq!(found(&list, &[], "hello:"), vec!["hello/selected"]);
        // 选中的文字：e2e 用的两句，只差一个冒号
        assert_eq!(text_found(&list, &[], "hello:abc"), vec!["hello/echo", "hello/selected"]);
        assert_eq!(text_found(&list, &[], "hello world"), vec!["hello/selected"]);
    }

    fn text_found(list: &[Plugin], disabled: &[&str], text: &str) -> Vec<String> {
        let disabled: Vec<String> = disabled.iter().map(|s| s.to_string()).collect();
        match_text(list, &disabled, text).into_iter().map(|h| format!("{}/{}", h.plugin_id, h.code)).collect()
    }

    #[test]
    fn selected_text_matches_regex_before_over_and_ignores_keywords() {
        let list = [
            plugin("web", r#"[{"code":"bing","cmds":[{"type":"over","label":"Bing 搜索"}]}]"#),
            plugin(
                "calc",
                r#"[{"code":"calc","cmds":["calc",{"type":"regex","label":"计算","match":"^[\\d+\\-*/().\\s]+$"}]}]"#,
            ),
        ];
        // regex 命中的排在 over 前面（插件顺序相反也一样）；首尾空白不算
        assert_eq!(text_found(&list, &[], "  1+2 \n"), vec!["calc/calc", "web/bing"]);
        // 干扰数据：多一个字母，正则不再命中，只剩 over
        assert_eq!(text_found(&list, &[], "1+2x"), vec!["web/bing"]);
        // 关键字不匹配选中的文字：选中「calc」不会出现计算功能
        assert_eq!(text_found(&list, &[], "calc"), vec!["web/bing"]);
        assert!(text_found(&list, &[], " \n ").is_empty());
        // 停用后不出现
        assert!(text_found(&list, &["web"], "hello").is_empty());
        let hits = match_text(&list, &[], "1");
        assert_eq!((hits[0].label.as_str(), hits[1].label.as_str()), ("计算", "Bing 搜索"));
    }

    #[test]
    fn text_order_defaults_translate_before_memo_and_follows_user_drag() {
        let list = [
            plugin("aaa", r#"[{"code":"both","cmds":[{"type":"regex","label":"认数字","match":"^\\d+$"},{"type":"over","label":"什么都收"}]}]"#),
            plugin("calc", r#"[{"code":"calc","cmds":[{"type":"regex","label":"计算","match":"^[\\d+]+$"}]}]"#),
            plugin("memo", r#"[{"code":"memo","cmds":["memo"]},{"code":"capture","cmds":[{"type":"over","label":"记到备忘录"}]}]"#),
            plugin(
                "translate",
                r#"[{"code":"dict","cmds":[{"type":"regex","label":"查词典","match":"^[a-z]+$"}]},{"code":"translate","cmds":[{"type":"over","label":"翻译"}]}]"#,
            ),
            plugin("web", r#"[{"code":"bing","cmds":[{"type":"over","label":"Bing"}]}]"#),
        ];
        let sorted = |saved: &[FeatureRef], text: &str| {
            let mut hits = match_text(&list, &[], text);
            sort_text_hits(&mut hits, saved);
            hits.into_iter().map(|h| format!("{}/{}", h.plugin_id, h.code)).collect::<Vec<_>>()
        };
        // 默认：认格式的在前；什么都收的里翻译在备忘录前（memo 的 id 按字母排在 translate 前，以前备忘录排第一）；只有关键字的 memo/memo 不算
        assert_eq!(sorted(&[], "hello"), vec!["translate/dict", "translate/translate", "memo/capture", "aaa/both", "web/bing"]);
        // 干扰数据：只差这次怎么命中的——aaa/both 既写了 regex 又写了 over，选中数字时认出格式，排到认格式的那一组
        assert_eq!(sorted(&[], "12"), vec!["aaa/both", "calc/calc", "translate/translate", "memo/capture", "web/bing"]);
        // 用户拖过：照拖的排；删掉的插件（gone）忽略；没排过的（aaa、calc）接在后面
        let f = |p: &str, c: &str| FeatureRef { plugin: p.into(), code: c.into() };
        let saved = [f("web", "bing"), f("gone", "x"), f("memo", "capture"), f("translate", "translate"), f("translate", "dict")];
        assert_eq!(sorted(&saved, "hello"), vec!["web/bing", "memo/capture", "translate/translate", "translate/dict", "aaa/both"]);
        assert_eq!(sorted(&saved, "12"), vec!["web/bing", "memo/capture", "translate/translate", "aaa/both", "calc/calc"]);
        // 干扰数据：只差一个字母大写，词典的正则不再命中，只剩什么都收的
        assert_eq!(sorted(&[], "Hello"), vec!["translate/translate", "memo/capture", "aaa/both", "web/bing"]);
        // 拖动后存下的完整先后：没排过的照声明排（写了 regex 的在前）
        assert_eq!(
            text_order(&list, &saved[..1]).iter().map(|f| format!("{}/{}", f.plugin, f.code)).collect::<Vec<_>>(),
            vec!["web/bing", "aaa/both", "calc/calc", "translate/dict", "translate/translate", "memo/capture"]
        );
    }

    #[test]
    fn over_respects_length_and_exclude() {
        let list = [plugin(
            "w",
            r#"[{"code":"word","cmds":[{"type":"over","label":"查词","exclude":"\\n","minLength":2,"maxLength":5}]}]"#,
        )];
        assert_eq!(text_found(&list, &[], "abcde"), vec!["w/word"]);
        assert_eq!(text_found(&list, &[], "中文"), vec!["w/word"], "按字数算，不按字节");
        // 干扰数据：各只差一个条件
        assert!(text_found(&list, &[], "a").is_empty(), "少于 minLength");
        assert!(text_found(&list, &[], "abcdef").is_empty(), "多于 maxLength");
        assert!(text_found(&list, &[], "ab\ncd").is_empty(), "符合 exclude");
        // 不写范围时默认 1–10000 字
        let dflt = [plugin("d", r#"[{"code":"a","cmds":[{"type":"over","label":"x"}]}]"#)];
        assert_eq!(text_found(&dflt, &[], &"字".repeat(10000)), vec!["d/a"]);
        assert!(text_found(&dflt, &[], &"字".repeat(10001)).is_empty());
    }

    #[test]
    fn search_lists_over_last() {
        let list = [
            plugin("web", r#"[{"code":"bing","cmds":["bing",{"type":"over","label":"Bing 搜索","maxLength":5}]}]"#),
            plugin("calc", r#"[{"code":"c","cmds":[{"type":"regex","label":"计算","match":"^\\d+$"}]}]"#),
            plugin("hello", r#"[{"code":"h","cmds":["hello1"]}]"#),
        ];
        // 任意字：over 也出（排最后）；超过 maxLength 不出
        assert_eq!(found(&list, &[], "hello"), vec!["hello/h", "web/bing"]);
        assert!(found(&list, &[], "hello!").is_empty(), "6 个字超过 maxLength 5，关键字也不是它的开头");
        // 排序 关键字 > 正则 > over；同一功能只出一条（bi 是 bing 的关键字开头，不再按 over 出第二条）
        assert_eq!(found(&list, &[], "12"), vec!["calc/c", "web/bing"]);
        let hits = hits_of(search(&list, &[], "bi"));
        assert_eq!(hits.iter().map(|h| (h.code.as_str(), h.kind)).collect::<Vec<_>>(), vec![("bing", "keyword")]);
    }

    #[test]
    fn feature_lists_and_lookup() {
        let list = [
            plugin(
                "a",
                r#"[{"code":"k","explain":"只有关键字","autoRun":true,"cmds":["k"]},
                    {"code":"t","autoRun":true,"cmds":[{"type":"over","label":"x"}]},
                    {"code":"u","cmds":[{"type":"over","label":"z"}]}]"#,
            ),
            plugin("b", r#"[{"code":"r","autoRun":true,"cmds":[{"type":"regex","label":"y","match":"^\\d+$"}]}]"#),
        ];
        let ids = |hits: Vec<Hit>| hits.into_iter().map(|h| format!("{}/{}", h.plugin_id, h.code)).collect::<Vec<_>>();
        let none: Vec<String> = Vec::new();
        assert_eq!(ids(all_features(&list, &none)), vec!["a/k", "a/t", "a/u", "b/r"]);
        // 干扰数据：只有关键字的（写了 autoRun 也不算，处理不了文字）、能处理文字但没写 autoRun 的（a/u）
        let saved = Saved::new();
        assert_eq!(ids(auto_features(&list, &none, &saved)), vec!["a/t", "b/r"]);
        let off = vec!["b".to_string()];
        assert_eq!(ids(auto_features(&list, &off, &saved)), vec!["a/t"]);
        assert_eq!(find_feature(&list, &none, "a", "k").unwrap().label, "只有关键字");
        assert_eq!(find_feature(&list, &none, "a", "t").unwrap().label, "t", "没写说明用 code");
        assert!(find_feature(&list, &none, "a", "nope").is_none());
        assert!(find_feature(&list, &off, "b", "r").is_none(), "停用的插件找不到");
        assert!(find_feature(&list, &none, "", "settings").is_none(), "旧的「自带功能」（插件 id 为空）不再有");
    }

    #[test]
    fn builtin_plugins_parse() {
        let web = parse(include_str!("../../builtin-plugins/web-search/plugin.json")).unwrap();
        let system = parse(include_str!("../../builtin-plugins/system/plugin.json")).unwrap();
        let tools = parse(include_str!("../../builtin-plugins/tools/plugin.json")).unwrap();
        let list = [system, tools, web];
        assert_eq!(
            text_found(&list, &[], "hello world"),
            vec!["web-search/google", "web-search/bing", "web-search/yandex", "web-search/duckduckgo"]
        );
        assert!(text_found(&list, &[], &"x".repeat(501)).is_empty(), "超过 500 字不出现");
        let hits = hits_of(search(&list, &[], "设"));
        assert_eq!((hits[0].plugin_id.as_str(), hits[0].code.as_str(), hits[0].main_hide), ("system", "settings", true));
        assert_eq!(found(&list, &[], "SET")[0], "system/settings");
        assert_eq!(found(&list, &[], "duck")[0], "web-search/duckduckgo");
        // 小工具：选中文件时两个复制；记事本只能搜到 / 固定到我的面板，三个都不显示页面
        assert_eq!(files_found(&list, &[]), vec!["tools/copy-path:files", "tools/copy-name:files"]);
        assert_eq!(found(&list, &[], "note")[0], "tools/notepad");
        assert_eq!(found(&list, &[], "记事")[0], "tools/notepad");
        assert!(match_files(&list, &[]).iter().all(|h| h.main_hide));
        // 我的面板「添加」里没有两个复制：要选中文件才有用
        let addable: Vec<_> = all_features(&list, &[]).into_iter().filter(|h| h.plugin_id == "tools").collect();
        assert_eq!(
            addable.iter().map(|h| (h.code.as_str(), h.main_hide)).collect::<Vec<_>>(),
            vec![("notepad", true), ("open-url", true), ("open-path", true)]
        );
        // 整段是网址 / Windows 路径才有「打开链接」「打开路径」，排在什么文字都收的网页搜索前面
        let first = |text: &str| text_found(&list, &[], text).first().cloned().unwrap_or_default();
        assert_eq!(first("https://example.com/a?b=1"), "tools/open-url");
        assert_eq!(first("www.example.com"), "tools/open-url");
        assert_eq!(first(r"C:\Users\me\报告 1.docx"), "tools/open-path");
        assert_eq!(first(r#""D:\资料""#), "tools/open-path", "带引号的也认");
        assert_eq!(first(r"\\nas\share\x"), "tools/open-path");
        // 干扰数据：句子里夹着网址、没有盘符的相对路径、只有盘符没有反斜杠
        for text in ["see https://example.com", "example.com", r"docs\a.txt", "C:", "a: b"] {
            assert_eq!(first(text), "web-search/google", "{text}");
        }
    }

    fn files_found(list: &[Plugin], disabled: &[&str]) -> Vec<String> {
        let disabled: Vec<String> = disabled.iter().map(|s| s.to_string()).collect();
        match_files(list, &disabled).into_iter().map(|h| format!("{}/{}:{}", h.plugin_id, h.code, h.kind)).collect()
    }

    #[test]
    fn selected_files_only_match_files_features() {
        let list = [
            plugin(
                "tool",
                r#"[{"code":"path","cmds":["路径",{"type":"files","label":"复制路径"}]},
                    {"code":"any","cmds":[{"type":"over","label":"任意文字"}]}]"#,
            ),
            plugin("web", r#"[{"code":"bing","cmds":[{"type":"over","label":"Bing 搜索"}]}]"#),
        ];
        // 干扰数据：同一个插件里收任意文字的功能、别的插件的功能，选中文件时都不出现
        assert_eq!(files_found(&list, &[]), vec!["tool/path:files"]);
        assert_eq!(match_files(&list, &[])[0].label, "复制路径");
        assert!(files_found(&list, &["tool"]).is_empty(), "停用的插件不出现");
        // 反过来：选中文字、搜索框里打任意字，files 功能不出现（它的关键字照常能搜到）
        assert_eq!(text_found(&list, &[], "C:\\a.txt"), vec!["tool/any", "web/bing"]);
        assert_eq!(found(&list, &[], "abc"), vec!["tool/any", "web/bing"]);
        assert_eq!(found(&list, &[], "路")[0], "tool/path");
        // 只能靠选中文件触发的功能不进「添加到我的面板」；干扰数据：还带关键字的照常在
        let codes = |l: &[Plugin]| all_features(l, &[]).into_iter().map(|h| h.code).collect::<Vec<_>>();
        assert_eq!(codes(&list), vec!["path", "any", "bing"]);
        let only = [plugin("t", r#"[{"code":"path","cmds":[{"type":"files","label":"复制路径"}]}]"#)];
        assert!(codes(&only).is_empty());
    }

    #[test]
    fn hit_kind_tells_how_it_was_found() {
        let list = [parse(include_str!("../../plugins/translate/plugin.json")).unwrap()];
        let kinds = |hits: Vec<Hit>| hits.into_iter().map(|h| format!("{}:{}", h.code, h.kind)).collect::<Vec<_>>();
        // 搜索框打关键字（或它的开头）：translate 是关键字命中；单个英文单词同时符合查词典的正则
        assert_eq!(kinds(hits_of(search(&list, &[], "tr"))), vec!["translate:keyword", "dict:regex"]);
        // 干扰数据：同一个词是选中的文字，就不是关键字了
        assert_eq!(kinds(match_text(&list, &[], "translate")), vec!["dict:regex", "translate:over"]);
        assert_eq!(kinds(all_features(&list, &[])), vec!["dict:direct", "translate:direct"]);
    }

    #[test]
    fn translate_plugin_manifest() {
        let p = parse(include_str!("../../plugins/translate/plugin.json")).unwrap();
        let list = [p];
        assert_eq!(text_found(&list, &[], "went"), vec!["translate/dict", "translate/translate"]);
        assert_eq!(text_found(&list, &[], "went away"), vec!["translate/translate"]);
        assert!(text_found(&list, &[], &"x".repeat(5001)).is_empty(), "超过 5000 字不出现");
        // 搜索框里打一个英文单词，也能直接查词典（关键字命中的排在前面）
        assert_eq!(found(&list, &[], "fy"), vec!["translate/translate", "translate/dict"]);
        assert_eq!(found(&list, &[], "apple"), vec!["translate/dict", "translate/translate"]);
        let auto: Vec<_> = list[0].manifest.features.iter().map(|f| (f.code.as_str(), f.auto_run)).collect();
        assert_eq!(auto, vec![("dict", true), ("translate", false)]);
        let on = list[0].manifest.settings.iter().filter(|f| f.kind == FieldKind::Section && !f.key.is_empty()).count();
        assert_eq!(on, 6, "六家服务各一组，组标题上是「启用」开关");
        assert!(list[0].manifest.repeatable("openaiKey") && !list[0].manifest.repeatable("deeplKey"), "只有 OpenAI 兼容能加多个");
    }

    #[test]
    fn memo_plugin_manifest() {
        let list = [parse(include_str!("../../plugins/memo/plugin.json")).unwrap()];
        // 选中任意文字都有「记到备忘录」，不自动运行（会新建文件）；关键字打开备忘录本身
        assert_eq!(text_found(&list, &[], "随手记一句"), vec!["memo/capture"]);
        assert!(list[0].manifest.features.iter().all(|f| !f.auto_run));
        assert_eq!(found(&list, &[], "备忘")[0], "memo/memo");
        assert_eq!(found(&list, &[], "note")[0], "memo/memo");
    }

    #[test]
    fn calc_plugin_regex_takes_formulas_only() {
        let list = [parse(include_str!("../../plugins/calc/plugin.json")).unwrap()];
        for formula in [
            "28*325+1231-213=",
            " 28*325+1231-213 \n",
            "(1+2)*3",
            "1,234.5 × 2",
            "２８×３２５＝",
            "100+10%",
            "-5+3",
            "6/3",
            "2^10",
            "720×480",
            "720x480",
            "720 X 480",
        ] {
            assert_eq!(text_found(&list, &[], formula), vec!["calc/calc"], "{formula:?}");
        }
        // 干扰数据：只有一个数、多一个字、日期、手机号、座机号
        for not in ["123", "1,234", "28*325 元", "x+1", "3x", "0x1F", "2xx3", "2026-11-08", "2026/11/8", "138-1234-5678", "010-12345678", "1+"] {
            assert!(text_found(&list, &[], not).is_empty(), "{not:?}");
        }
        assert_eq!(found(&list, &[], "计算"), vec!["calc/calc"]);
        assert_eq!(found(&list, &[], "js"), vec!["calc/calc"]);
    }

    #[test]
    fn regex_exclude_also_applies_to_search() {
        let list = [plugin(
            "n",
            r#"[{"code":"n","cmds":[{"type":"regex","label":"数","match":"^\\d+$","exclude":"^0"}]}]"#,
        )];
        assert_eq!(text_found(&list, &[], "120"), vec!["n/n"]);
        assert_eq!(found(&list, &[], "120"), vec!["n/n"]);
        // 干扰数据：只差开头一个 0
        assert!(text_found(&list, &[], "012").is_empty());
        assert!(found(&list, &[], "012").is_empty());
        let bad = r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":[{"type":"regex","label":"x","match":"a","exclude":"("}]}]}"#;
        assert!(parse(bad).is_err(), "exclude 写错了导入时报错");
    }

    #[test]
    fn auto_run_only_picks_features_that_declare_it() {
        let list = [
            // 翻译排在前面导入，也不影响：正则命中的排在 over 前面
            parse(include_str!("../../plugins/translate/plugin.json")).unwrap(),
            parse(include_str!("../../plugins/calc/plugin.json")).unwrap(),
            parse(include_str!("../../plugins/convert/plugin.json")).unwrap(),
            parse(include_str!("../../builtin-plugins/web-search/plugin.json")).unwrap(),
        ];
        let pick_with = |text: &str, saved: &Saved| pick_auto(&match_text(&list, &[], text), saved).map(|h| format!("{}/{}", h.plugin_id, h.code));
        let saved = Saved::new();
        let pick = |text: &str| pick_with(text, &saved);
        // 单词查词典、算式直接算；一段话、中文没有能自动的（翻译要用户在它的设置里打开「划词后自动翻译」，网页搜索没写 autoRun）
        assert_eq!(pick("28*325+1231-213=").as_deref(), Some("calc/calc"));
        assert_eq!(pick("28*325+1231-213").as_deref(), Some("calc/calc"));
        assert_eq!(pick(" went. ").as_deref(), Some("translate/dict"));
        // 带单位、货币的直接换算（这里也验证生成的正则在 Rust 里能用）
        for t in ["100美元", "US$1,299.00", "¥5000", "5kg", "72°F", "5'10\"", "20×30×40 cm", "1米75", "3½ cups", "５公斤"] {
            assert_eq!(pick(t).as_deref(), Some("convert/convert"), "{t}");
        }
        // 干扰数据：像单位、货币但不是；没有单位的归计算
        for t in ["5G", "3C", "20K", "500 GB", "PHP 8", "CAD 2024", "5 apples", "3 in 1"] {
            assert_eq!(pick(t), None, "{t}");
        }
        assert_eq!(pick("1920x1080").as_deref(), Some("calc/calc"));
        assert_eq!(pick("The weather is nice"), None);
        assert_eq!(pick("苹果"), None, "中文不自动");
        // 干扰数据：日期不是算式；两个词不是单词
        assert_eq!(pick("2026-11-08"), None);
        assert_eq!(pick("went away"), None);
        // 干扰数据：两个一模一样的 over 功能只差 autoRun，没写的排在前面也不挑它
        let twins = [plugin(
            "t",
            r#"[{"code":"no","cmds":[{"type":"over","label":"a"}]},{"code":"yes","autoRun":true,"cmds":[{"type":"over","label":"b"}]}]"#,
        )];
        assert_eq!(pick_auto(&match_text(&twins, &[], "hello"), &saved).map(|h| h.code).as_deref(), Some("yes"));
        // 翻译插件的「划词后自动翻译」打开后：一段话、中文自动翻译；单词仍先查词典、算式仍先算（正则命中的排在前面）
        let on: Saved = [("translate".to_string(), [("autoTranslate".to_string(), "true".to_string())].into())].into();
        assert_eq!(pick_with("The weather is nice", &on).as_deref(), Some("translate/translate"));
        assert_eq!(pick_with("苹果", &on).as_deref(), Some("translate/translate"));
        assert_eq!(pick_with(" went. ", &on).as_deref(), Some("translate/dict"));
        assert_eq!(pick_with("1+2", &on).as_deref(), Some("calc/calc"));
        // 干扰数据：开关存的是 false、开的是别的插件的同名开关，都不算
        let off: Saved = [("translate".to_string(), [("autoTranslate".to_string(), "false".to_string())].into())].into();
        assert_eq!(pick_with("The weather is nice", &off), None);
        let other: Saved = [("calc".to_string(), [("autoTranslate".to_string(), "true".to_string())].into())].into();
        assert_eq!(pick_with("The weather is nice", &other), None);
        // autoRunSetting 要指向一个开关设置项
        let f = r#""features":[{"code":"a","autoRunSetting":"sw","cmds":[{"type":"over","label":"x"}]}]"#;
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"sw","label":"1","type":"checkbox"}}]}}"#)).is_ok());
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"sw","label":"1"}}]}}"#)).is_err(), "不是开关");
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f}}}"#)).is_err(), "没有这个设置项");
    }

    #[test]
    fn changed_features_replace_manifest_ones() {
        let p = plugin("web", r#"[{"code":"bing","cmds":[{"type":"over","label":"Bing 搜索"}]}]"#);
        let f: serde_json::Value =
            serde_json::from_str(r#"[{"code":"zh","explain":"知乎搜索","mainHide":true,"cmds":["知乎",{"type":"over","label":"知乎搜索"}]}]"#)
                .unwrap();
        let changed = p.with_features(&f).unwrap();
        assert_eq!(text_found(std::slice::from_ref(&changed), &[], "abc"), vec!["web/zh"], "原来的 bing 没了");
        assert!(changed.manifest.features[0].main_hide);
        // 全关掉也行（一个功能都没有）
        assert!(text_found(&[p.with_features(&serde_json::json!([])).unwrap()], &[], "abc").is_empty());
        // 规则和 plugin.json 一样：坏正则、重复 code 拒绝
        let bad = serde_json::json!([{"code":"a","cmds":[{"type":"regex","label":"x","match":"("}]}]);
        assert!(p.with_features(&bad).is_err());
        let dup = serde_json::json!([{"code":"a","cmds":["a"]},{"code":"a","cmds":["b"]}]);
        assert!(p.with_features(&dup).is_err());
        assert!(p.with_features(&serde_json::json!({"code":"a"})).is_err(), "不是列表");
    }

    #[test]
    fn load_all_builtin_wins_and_applies_changed_features() {
        let root = temp_root("load-builtin");
        let (builtin, user) = (root.join("builtin"), root.join("user"));
        let demo = |dir: &Path, name: &str| {
            fs::create_dir_all(dir.join("demo")).unwrap();
            fs::write(dir.join("demo/plugin.json"), DEMO.replace("\"Demo\"", &format!("\"{name}\""))).unwrap();
        };
        demo(&builtin, "自带的");
        demo(&user, "导入的");
        fs::create_dir_all(user.join("other")).unwrap();
        fs::write(user.join("other/plugin.json"), DEMO.replace("\"demo\"", "\"other\"")).unwrap();
        let mut changed = BTreeMap::new();
        changed.insert("other".to_string(), serde_json::from_str(r#"[{"code":"x","cmds":["xx"]}]"#).unwrap());
        let list = load_all(&builtin, &user, &changed);
        let got: Vec<_> = list.iter().map(|p| (p.manifest.id.as_str(), p.manifest.name.as_str(), p.builtin)).collect();
        assert_eq!(got, vec![("demo", "自带的", true), ("other", "Demo", false)]);
        assert_eq!(list[0].dir, builtin.join("demo"));
        assert_eq!(found(&list, &[], "xx"), vec!["other/x"], "改过的功能列表盖掉 plugin.json 的");
        assert_eq!(found(&list, &[], "demo"), vec!["demo/d"], "other 原来的关键字 demo 没了");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn repeat_section_declares_numbered_copies() {
        let f = r#""features":[{"code":"a","cmds":["h"]}]"#;
        let group = r#"{"type":"section","key":"aiOn","label":"AI","repeat":true,"nameKey":"aiName"},{"key":"aiName","label":"名称"},{"key":"aiKey","label":"密钥","type":"password"}"#;
        let json = format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"type":"section","key":"gOn","label":"G"}},{{"key":"gKey","label":"密钥","type":"password"}},{group}]}}"#);
        let m = parse(&json).unwrap().manifest;
        // 可以加多个的组里：原名、开关、#n 都认，返回原名
        for (key, base) in [("aiKey", "aiKey"), ("aiKey#2", "aiKey"), ("aiOn#3", "aiOn"), ("aiName#12", "aiName"), ("gKey", "gKey")] {
            assert_eq!(m.declares(key), Some(base), "{key}");
        }
        // 干扰数据：不在可以加多个的组里的项加 #n；#1、#02、#x 这些写法；没声明过的
        for key in ["gKey#2", "aiKey#1", "aiKey#02", "aiKey#x", "aiKey#", "nope", "nope#2", ""] {
            assert_eq!(m.declares(key), None, "{key}");
        }
        assert!(m.repeatable("aiKey") && m.repeatable("aiOn") && !m.repeatable("gKey"));
        // repeat 写错的拒绝：没开关的组、nameKey 不在组里或不是文字项、key 带 #
        for bad in [
            r#"{"type":"section","label":"AI","repeat":true,"nameKey":"aiName"},{"key":"aiName","label":"名称"}"#,
            r#"{"type":"section","key":"aiOn","label":"AI","repeat":true,"nameKey":"gKey"},{"key":"aiName","label":"名称"}"#,
            r#"{"type":"section","key":"aiOn","label":"AI","repeat":true,"nameKey":"aiKey"},{"key":"aiKey","label":"密钥","type":"password"}"#,
            r#"{"type":"section","key":"aiOn","label":"AI","repeat":true},{"key":"aiName","label":"名称"}"#,
            r#"{"key":"a#2","label":"名称"}"#,
        ] {
            let json = format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"gKey","label":"密钥"}},{bad}]}}"#);
            assert!(parse(&json).is_err(), "应拒绝：{bad}");
        }
    }

    #[test]
    fn manifest_validation() {
        let ok = r#"{"id":"hello-1","name":"Hello","main":"web/index.html","logo":"a.png",
            "features":[{"code":"a","cmds":["h",{"type":"regex","label":"x","match":"^\\d+$"}]}],
            "settings":[{"key":"k","label":"密钥","type":"password"},{"key":"u","label":"网址"},
                {"key":"on","label":"启用","type":"checkbox"},{"key":"m","label":"模型","placeholder":"如 gpt"}]}"#;
        let p = parse(ok).unwrap();
        assert_eq!(p.manifest.settings[0].kind, FieldKind::Password);
        assert_eq!(p.manifest.settings[1].kind, FieldKind::Text);
        assert_eq!(p.manifest.settings[2].kind, FieldKind::Checkbox);
        assert_eq!((p.manifest.settings[1].placeholder.as_str(), p.manifest.settings[3].placeholder.as_str()), ("", "如 gpt"));

        // 分组：带开关的（有 key）和只是标题的（没 key）都行；两个没 key 的分组不算重复
        let sections = format!(
            r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[
                {{"type":"section","label":"DeepL","key":"deeplOn","description":"说明"}},{{"key":"deeplKey","label":"密钥"}},
                {{"type":"section","label":"其它"}},{{"type":"section","label":"更多"}}]}}"#,
            f = r#""features":[{"code":"a","cmds":["h"]}]"#
        );
        let p = parse(&sections).unwrap();
        assert_eq!(p.manifest.settings[0].kind, FieldKind::Section);
        assert_eq!((p.manifest.settings[0].key.as_str(), p.manifest.settings[0].description.as_str()), ("deeplOn", "说明"));
        assert_eq!(p.manifest.settings[2].key, "");

        // radio、number：default 写数字也读成文字
        let typed = format!(
            r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[
                {{"key":"mode","label":"触发","type":"radio","default":"enter","options":[{{"value":"enter","label":"回车"}},{{"value":"input","label":"输入时"}}]}},
                {{"key":"size","label":"字号","type":"number","default":16,"min":12,"max":24,"unit":"像素"}}]}}"#,
            f = r#""features":[{"code":"a","cmds":["h"]}]"#
        );
        let p = parse(&typed).unwrap();
        assert_eq!(p.manifest.settings[0].kind, FieldKind::Radio);
        assert_eq!(p.manifest.settings[0].options[1].value, "input");
        assert_eq!(p.manifest.settings[1].kind, FieldKind::Number);
        assert_eq!(p.manifest.settings[1].default.as_deref(), Some("16"));
        assert_eq!((p.manifest.settings[1].min, p.manifest.settings[1].max), (Some(12.0), Some(24.0)));
        // 没存过的用 default，存过的用存的
        let saved = BTreeMap::from([("mode".to_string(), "input".to_string())]);
        let values = p.manifest.settings_with_defaults(Some(&saved));
        assert_eq!((values["mode"].as_str(), values["size"].as_str()), ("input", "16"));
        assert_eq!(p.manifest.settings_with_defaults(None)["mode"], "enter");

        let f = r#""features":[{"code":"a","cmds":["h"]}]"#;
        let opts = r#"[{"value":"a","label":"A"},{"value":"b","label":"B"}]"#;
        for bad in [
            // 只有一个选项；value 重复；default 不在选项里
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"radio","options":[{{"value":"a","label":"A"}}]}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"radio","options":[{{"value":"a","label":"A"}},{{"value":"a","label":"B"}}]}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"radio","default":"c","options":{opts}}}]}}"#),
            // select 同 radio：default 不在选项里
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"select","default":"c","options":{opts}}}]}}"#),
            // order：value 带逗号；default 里有不认识的项
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"order","options":[{{"value":"a,b","label":"A"}},{{"value":"c","label":"C"}}]}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"order","default":"b,z","options":{opts}}}]}}"#),
            // enabledBy 指向不存在的设置项
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"order","options":[{{"value":"a","label":"A","enabledBy":"nope"}},{{"value":"b","label":"B"}}]}}]}}"#),
            // min 比 max 大；default 超出范围；default 不是数字
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"number","min":5,"max":1}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"number","min":12,"max":24,"default":30}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"number","default":"大"}}]}}"#),
        ] {
            assert!(parse(&bad).is_err(), "应拒绝：{bad}");
        }
        // 干扰数据：和上面只差一点的合规写法
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"radio","default":"b","options":{opts}}}]}}"#)).is_ok());
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"select","default":"b","options":{opts}}}]}}"#)).is_ok());
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"number","min":12,"max":24,"default":24}}]}}"#)).is_ok());
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"order","default":"b,a","options":{opts}}}]}}"#)).is_ok());
        assert!(parse(&format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"aOn","label":"A","type":"checkbox"}},{{"key":"k","label":"1","type":"order","options":[{{"value":"a","label":"A","enabledBy":"aOn"}},{{"value":"b","label":"B"}}]}}]}}"#)).is_ok());

        for bad in [
            format!(r#"{{"id":"Hello","name":"x","main":"index.html",{f}}}"#),
            format!(r#"{{"id":"a/b","name":"x","main":"index.html",{f}}}"#),
            format!(r#"{{"id":"","name":"x","main":"index.html",{f}}}"#),
            format!(r#"{{"id":"-a","name":"x","main":"index.html",{f}}}"#),
            format!(r#"{{"id":"a-","name":"x","main":"index.html",{f}}}"#),
            format!(r#"{{"id":"{}","name":"x","main":"index.html",{f}}}"#, "a".repeat(64)),
            format!(r#"{{"id":"a","name":"x","main":"../index.html",{f}}}"#),
            format!(r#"{{"id":"a","name":"x","main":"/etc/passwd",{f}}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html","logo":"../a.png",{f}}}"#),
            format!(r#"{{"id":"a","name":"x",{f}}}"#),
            r#"{"id":"a","name":"x","main":"index.html","features":[]}"#.into(),
            r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":[]}]}"#.into(),
            r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":[" "]}]}"#.into(),
            r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":["x"]},{"code":"a","cmds":["y"]}]}"#.into(),
            r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":[{"type":"regex","label":"x","match":"("}]}]}"#.into(),
            r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":[{"type":"glob","label":"x","match":"*"}]}]}"#.into(),
            r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":[{"type":"over","label":"x","exclude":"("}]}]}"#.into(),
            r#"{"id":"a","name":"x","main":"index.html","features":[{"code":"a","cmds":[{"type":"over"}]}]}"#.into(),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1"}},{{"key":"k","label":"2"}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"key":"k","label":"1","type":"switch"}}]}}"#),
            // 干扰数据：普通设置项不写 key；分组 label 是空的；分组的 key 和设置项重复
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"label":"密钥"}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"type":"section","label":" "}}]}}"#),
            format!(r#"{{"id":"a","name":"x","main":"index.html",{f},"settings":[{{"type":"section","label":"A","key":"k"}},{{"key":"k","label":"1"}}]}}"#),
        ] {
            assert!(parse(&bad).is_err(), "应拒绝：{bad}");
        }
        // 只差一点的：63 个字、中间有 - 都可以
        assert!(valid_id(&"a".repeat(63)) && valid_id("a-1"));
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pluckr-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// 不看进度的导入
    fn imp(src: &Path, plugins_dir: &Path) -> Result<Manifest, String> {
        import(src, plugins_dir, &[], &mut |_| {})
    }

    const DEMO: &str = r#"{"id":"demo","name":"Demo","main":"index.html","features":[{"code":"d","cmds":["demo"]}]}"#;

    #[test]
    fn import_folder_replaces_old_version() {
        let root = temp_root("import");
        let src = root.join("src");
        let plugins_dir = root.join("plugins");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("plugin.json"), DEMO).unwrap();
        fs::write(src.join("index.html"), "v1").unwrap();
        fs::write(src.join("sub/a.js"), "a").unwrap();

        // 先放一个旧版本，里面有新版本没有的文件
        fs::create_dir_all(plugins_dir.join("demo")).unwrap();
        fs::write(plugins_dir.join("demo/stale.txt"), "old").unwrap();

        let m = imp(&src, &plugins_dir).unwrap();
        assert_eq!(m.id, "demo");
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "v1");
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/sub/a.js")).unwrap(), "a");
        assert!(!plugins_dir.join("demo/stale.txt").exists());
        let loaded = load_all(&root.join("no-builtin"), &plugins_dir, &BTreeMap::new());
        assert_eq!(loaded.iter().map(|p| &p.manifest).collect::<Vec<_>>(), vec![&m]);

        // 入口文件不存在时拒绝导入
        fs::remove_file(src.join("index.html")).unwrap();
        assert!(imp(&src, &plugins_dir).is_err());

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn failed_import_keeps_old_version() {
        let root = temp_root("keep-old");
        let plugins_dir = root.join("plugins");
        fs::create_dir_all(plugins_dir.join("demo")).unwrap();
        fs::write(plugins_dir.join("demo/plugin.json"), DEMO).unwrap();
        fs::write(plugins_dir.join("demo/index.html"), "old").unwrap();
        // 新版本缺入口文件：拒绝，旧版本原样
        let bad = root.join("bad.zip");
        make_zip(&bad, &[("plugin.json", DEMO)]);
        assert!(imp(&bad, &plugins_dir).is_err());
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "old");
        // 换上新版本那一步失败（暂存的不在）：旧版本挪回来
        assert!(install(&root.join("missing"), &plugins_dir.join("demo")).is_err());
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "old");
        // 上次中断留下的暂存文件夹，下次导入时清掉
        fs::create_dir_all(plugins_dir.join(".import-1/x")).unwrap();
        let good = root.join("good.zip");
        make_zip(&good, &[("plugin.json", DEMO), ("index.html", "new")]);
        imp(&good, &plugins_dir).unwrap();
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "new");
        // 换下来的旧版本在回收文件夹里，后台清空后什么都不留
        empty_trash(&plugins_dir);
        let left: Vec<_> = fs::read_dir(&plugins_dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, vec!["demo"]);
        fs::remove_dir_all(&root).unwrap();
    }

    /// 换新版本换到一半断电：旧版本已改名 .old-*、新版本还没就位
    fn interrupted(plugins_dir: &Path, name: &str, version: &str) {
        fs::create_dir_all(plugins_dir.join(name)).unwrap();
        fs::write(plugins_dir.join(name).join("plugin.json"), DEMO).unwrap();
        fs::write(plugins_dir.join(name).join("index.html"), version).unwrap();
    }

    #[test]
    fn old_version_left_by_an_interrupted_install_comes_back() {
        let root = temp_root("old-back");
        let plugins_dir = root.join("plugins");
        interrupted(&plugins_dir, ".old-1", "old");
        // 导入别的插件（这里是一次失败的导入）时先挪回来，不当残留删掉
        assert!(imp(&root.join("missing"), &plugins_dir).is_err());
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "old");
        assert!(!plugins_dir.join(".old-1").exists());
        // 反例：新版本已经就位，.old-* 是多余的，照常清掉、不盖回去
        interrupted(&plugins_dir, "demo", "new");
        interrupted(&plugins_dir, ".old-2", "old");
        assert!(imp(&root.join("missing"), &plugins_dir).is_err());
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "new");
        assert!(!plugins_dir.join(".old-2").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn importing_the_installed_folder_itself_keeps_it() {
        let root = temp_root("self-import");
        let plugins_dir = root.join("plugins");
        let dir = plugins_dir.join("demo");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("plugin.json"), DEMO).unwrap();
        fs::write(dir.join("index.html"), "v1").unwrap();
        imp(&dir, &plugins_dir).unwrap();
        assert_eq!(fs::read_to_string(dir.join("index.html")).unwrap(), "v1");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn load_all_skips_folder_whose_name_differs_from_id() {
        let root = temp_root("load");
        fs::create_dir_all(root.join("demo")).unwrap();
        fs::write(root.join("demo/plugin.json"), DEMO).unwrap();
        // 干扰数据：内容完全一样，只是文件夹名和 id 对不上
        fs::create_dir_all(root.join("demo-copy")).unwrap();
        fs::write(root.join("demo-copy/plugin.json"), DEMO).unwrap();
        let ids: Vec<_> = load_all(&root.join("none"), &root, &BTreeMap::new()).into_iter().map(|p| p.manifest.id).collect();
        assert_eq!(ids, vec!["demo"]);
        fs::remove_dir_all(&root).unwrap();
    }

    fn make_zip(path: &Path, files: &[(&str, &str)]) {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, body) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn import_zip_flat_and_single_folder() {
        let root = temp_root("zip");
        let plugins_dir = root.join("plugins");
        fs::create_dir_all(&plugins_dir).unwrap();

        let flat = root.join("flat.zip");
        make_zip(&flat, &[("plugin.json", DEMO), ("index.html", "flat")]);
        assert_eq!(imp(&flat, &plugins_dir).unwrap().id, "demo");
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "flat");

        let nested = root.join("nested.zip");
        make_zip(&nested, &[("demo-1.0/plugin.json", DEMO), ("demo-1.0/index.html", "nested")]);
        imp(&nested, &plugins_dir).unwrap();
        assert_eq!(fs::read_to_string(plugins_dir.join("demo/index.html")).unwrap(), "nested");
        // 暂存用的临时文件夹不留下；换下来的旧版本清空回收文件夹后也不留
        empty_trash(&plugins_dir);
        let left: Vec<_> = fs::read_dir(&plugins_dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, vec!["demo"]);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn import_zip_rejects_path_escape() {
        let root = temp_root("zipslip");
        let plugins_dir = root.join("plugins");
        fs::create_dir_all(&plugins_dir).unwrap();
        let evil = root.join("evil.zip");
        make_zip(
            &evil,
            &[("plugin.json", DEMO), ("index.html", "x"), ("../../escaped.txt", "pwned")],
        );
        let err = imp(&evil, &plugins_dir).unwrap_err();
        assert!(err.contains("解压失败"), "应因路径不安全被拒，实际：{err}");
        assert!(!root.join("escaped.txt").exists());
        assert!(!plugins_dir.join("escaped.txt").exists());
        assert!(!plugins_dir.join("demo").exists(), "坏包整个拒绝，不装一半");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn remove_deletes_plugin_and_its_data_only() {
        let root = temp_root("remove");
        let (plugins_dir, data_dir) = (root.join("plugins"), root.join("data"));
        for id in ["demo", "keep"] {
            fs::create_dir_all(plugins_dir.join(id)).unwrap();
            fs::create_dir_all(&data_dir).unwrap();
            fs::write(data_dir.join(format!("{id}.json")), "{}").unwrap();
            fs::create_dir_all(data_dir.join(id)).unwrap();
            fs::write(data_dir.join(id).join("a.md"), "x").unwrap();
        }
        remove("demo", &plugins_dir).unwrap();
        remove_data("demo", &data_dir).unwrap();
        assert!(!plugins_dir.join("demo").exists());
        empty_trash(&plugins_dir);
        let left: Vec<_> = fs::read_dir(&plugins_dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, vec!["keep"]);
        assert!(!data_dir.join("demo.json").exists());
        assert!(!data_dir.join("demo").exists());
        // 干扰数据：另一个插件不受影响
        assert!(plugins_dir.join("keep").exists());
        assert!(data_dir.join("keep.json").exists());
        assert!(data_dir.join("keep").join("a.md").exists());
        assert!(remove("../keep", &plugins_dir).is_err());
        assert!(remove_data("../keep", &data_dir).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn import_reports_progress_in_order_and_reaches_full() {
        let root = temp_root("progress");
        let plugins_dir = root.join("plugins");
        fs::create_dir_all(&plugins_dir).unwrap();
        let src = root.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("plugin.json"), DEMO).unwrap();
        fs::write(src.join("index.html"), "x").unwrap();
        fs::write(src.join("sub/a.js"), "a").unwrap();
        // 每一步的名字（去掉比例）按出现顺序、不重复
        let kinds = |steps: &[Step]| {
            let mut k: Vec<&str> = Vec::new();
            for s in steps {
                let name = match s { Step::Copy(_) => "copy", Step::Unzip(_) => "unzip", Step::Check => "check", Step::Install => "install" };
                if k.last() != Some(&name) {
                    k.push(name);
                }
            }
            k
        };
        let mut steps = Vec::new();
        import(&src, &plugins_dir, &[], &mut |s| steps.push(s)).unwrap();
        assert_eq!(kinds(&steps), ["copy", "check", "install"]);
        let copies: Vec<f32> = steps.iter().filter_map(|s| if let Step::Copy(d) = s { Some(*d) } else { None }).collect();
        assert_eq!(copies, [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0], "3 个文件，每复制一个报一次");

        let zip = root.join("p.zip");
        // 压不小的内容（伪随机的十六进制），解压时读的主要是它，不是文件末尾的目录
        let mut x: u64 = 1;
        let big: String = (0..200_000)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                char::from_digit((x >> 60) as u32, 16).unwrap()
            })
            .collect();
        make_zip(&zip, &[("plugin.json", DEMO), ("index.html", &big)]);
        let mut steps = Vec::new();
        import(&zip, &plugins_dir, &[], &mut |s| steps.push(s)).unwrap();
        assert_eq!(kinds(&steps), ["unzip", "check", "install"]);
        let unzips: Vec<f32> = steps.iter().filter_map(|s| if let Step::Unzip(d) = s { Some(*d) } else { None }).collect();
        assert!(unzips.len() > 2, "大文件解压时报了好几次：{unzips:?}");
        assert!(unzips.iter().all(|d| (0.0..=1.0).contains(d)));
        assert!(*unzips.last().unwrap() > 0.9, "解压完接近读完整个文件：{unzips:?}");

        // 失败的导入停在出错那一步，不报「换上」
        let bad = root.join("bad.zip");
        make_zip(&bad, &[("plugin.json", DEMO)]);
        let mut steps = Vec::new();
        assert!(import(&bad, &plugins_dir, &[], &mut |s| steps.push(s)).is_err());
        assert_eq!(kinds(&steps), ["unzip", "check"]);
        // 和自带插件同 id：检查后拒绝，已装的不动
        let mut steps = Vec::new();
        let err = import(&zip, &plugins_dir, &["demo".to_string()], &mut |s| steps.push(s)).unwrap_err();
        assert!(err.contains("与内置插件冲突"), "{err}");
        assert_eq!(kinds(&steps), ["unzip", "check"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn imported_copies_of_builtin_plugins_are_retired() {
        let root = temp_root("retire");
        let (builtin, imported) = (root.join("builtin"), root.join("plugins"));
        let put = |dir: &Path, id: &str| {
            fs::create_dir_all(dir.join(id)).unwrap();
            fs::write(dir.join(id).join("plugin.json"), DEMO.replace("\"demo\"", &format!("\"{id}\""))).unwrap();
        };
        put(&builtin, "calc");
        put(&imported, "calc");
        // 干扰数据：只有导入、没有自带的插件不动
        put(&imported, "mine");
        assert_eq!(load_dir(&imported, false).len(), 2, "两份都读得出来");
        assert_eq!(retire_shadowed(&builtin, &imported), 1);
        assert!(!imported.join("calc").exists());
        assert!(imported.join("mine").join("plugin.json").exists());
        assert!(builtin.join("calc").join("plugin.json").exists());
        let ids: Vec<_> = load_all(&builtin, &imported, &BTreeMap::new()).into_iter().map(|p| (p.manifest.id, p.builtin)).collect();
        assert_eq!(ids, [("calc".to_string(), true), ("mine".to_string(), false)]);
        // 回收文件夹里那份后台删掉；再调一次没有可清的
        empty_trash(&imported);
        assert_eq!(fs::read_dir(&imported).unwrap().count(), 1);
        assert_eq!(retire_shadowed(&builtin, &imported), 0);
        fs::remove_dir_all(&root).unwrap();
    }
}
