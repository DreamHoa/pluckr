//! 界面语言：中文或英文。
//! 当前语言存在设置文件的 language；没有这一项时按 Windows 的显示语言定（detect），中文（简繁都算）用中文、其它一律英文。
//! 宿主自己的文字（托盘、系统对话框、给界面的报错）用 tr!，中英两句写在一处；日志不翻译（给开发者看）。
//! 插件 plugin.json 里给人看的字段可以写 {"zh": "...", "en": "..."}，读插件时由 localize 换成当前语言的一句（见 plugins.rs 的 parse）。

use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static IS_EN: AtomicBool = AtomicBool::new(false);

pub const ZH: &str = "zh";
pub const EN: &str = "en";

pub fn set(lang: &str) {
    IS_EN.store(lang == EN, Relaxed);
}

pub fn is_en() -> bool {
    IS_EN.load(Relaxed)
}

/// 当前语言的代码："zh" 或 "en"
pub fn lang() -> &'static str {
    if is_en() { EN } else { ZH }
}

pub fn known(lang: &str) -> bool {
    lang == ZH || lang == EN
}

/// 启动时定界面语言（唯一的入口）：设置里存的认得就用它，没有或不认得（新装、旧版本升上来）就按系统定
pub fn init(saved: &str) {
    set(if known(saved) { saved } else { detect() });
}

/// 按 Windows 的显示语言定：主语言是中文就用中文，否则英文（安装程序 installer.nsi 的 PluckrPickLanguage 用同一条规则）
#[cfg(windows)]
fn detect() -> &'static str {
    // LANGID 的低 10 位是主语言，0x04 = 中文（简体、繁体、香港、新加坡都是）
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x04 { ZH } else { EN }
}

/// 开发机上按 LANG 环境变量
#[cfg(not(windows))]
fn detect() -> &'static str {
    if std::env::var("LANG").is_ok_and(|l| l.starts_with("zh")) { ZH } else { EN }
}

/// 按当前语言挑一句，参数照 format!：tr!("未找到插件：{id}", "Plugin not found: {id}")
#[macro_export]
macro_rules! tr {
    ($zh:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::i18n::is_en() { format!($en $(, $($arg)*)?) } else { format!($zh $(, $($arg)*)?) }
    };
}

/// plugin.json 里可以分语言写的字段（都是给人看的字，或跟语言走的默认值）
const LOCAL_FIELDS: [&str; 8] = ["name", "description", "explain", "label", "placeholder", "unit", "default", "help"];

/// 把 v 里 LOCAL_FIELDS 字段上的 {"zh": …, "en": …} 换成当前语言的那一个：缺当前语言先用 en、再用 zh、都没有用第一个
pub fn localize(v: &mut Value) {
    localize_in(v, lang());
}

fn localize_in(v: &mut Value, lang: &str) {
    match v {
        Value::Object(map) => {
            for (k, x) in map.iter_mut() {
                if LOCAL_FIELDS.contains(&k.as_str())
                    && let Value::Object(texts) = x
                {
                    let picked = [lang, EN, ZH].iter().find_map(|l| texts.get(*l)).or_else(|| texts.values().next());
                    *x = picked.cloned().unwrap_or(Value::String(String::new()));
                } else {
                    localize_in(x, lang);
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|x| localize_in(x, lang)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn localize_picks_language_then_falls_back() {
        let raw = json!({
            "name": { "zh": "翻译", "en": "Translate" },
            "description": "只有一种写法",
            "features": [{ "explain": { "en": "Only English" }, "cmds": ["fy", { "label": { "zh": "只有中文" } }] }],
            "settings": [
                { "key": "target", "default": { "zh": "zh", "en": "en" }, "options": [{ "value": "a", "label": { "fr": "Seul" } }] },
                { "key": "tip", "help": { "zh": "详细说明", "en": "Details" } }
            ]
        });
        let mut zh = raw.clone();
        localize_in(&mut zh, ZH);
        assert_eq!(zh["name"], "翻译");
        assert_eq!(zh["description"], "只有一种写法");
        assert_eq!(zh["features"][0]["explain"], "Only English", "缺中文用英文");
        assert_eq!(zh["features"][0]["cmds"][1]["label"], "只有中文");
        assert_eq!(zh["settings"][0]["default"], "zh");
        assert_eq!(zh["settings"][0]["options"][0]["label"], "Seul", "中英都没有用第一个");
        assert_eq!(zh["settings"][1]["help"], "详细说明", "设置项的详细说明也分语言");
        let mut en = raw.clone();
        localize_in(&mut en, EN);
        assert_eq!(en["name"], "Translate");
        assert_eq!(en["features"][0]["cmds"][1]["label"], "只有中文", "缺英文用中文");
        assert_eq!(en["settings"][0]["default"], "en");
        assert_eq!(en["settings"][1]["help"], "Details");
        // 关键字（cmds 里的纯文字）不分语言，原样留着
        assert_eq!(en["features"][0]["cmds"][0], "fy");
    }
}
