//! 全局快捷键：面板唤起键 + 插件功能快捷键，统一按设置设置（apply 是唯一入口）。
//! 一个快捷键只对应一个动作。普通快捷键走系统注册；勾了「强制接管」的交给键盘钩子（只在 Windows）。
//! 两条路按下后都按快捷键编号查动作（action_for）。唤起键是鼠标侧键时，也在 apply 里装上鼠标钩子。

use crate::keys;
use crate::plugins::{self, Plugin};
use crate::settings::{self, PluginShortcut, Settings};
use crate::AppState;
use serde::Serialize;
use std::collections::HashMap;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

/// 没设置上的快捷键
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    pub shortcut: String,
    pub reason: String,
    /// 被别的软件占用（可以改用强制接管）
    pub occupied: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Panel,
    Feature { plugin: String, code: String },
}

/// 用户写法 → 解析器认的写法：Win / Windows 当作 super
fn normalize(s: &str) -> String {
    s.split('+')
        .map(|t| match t.trim().to_ascii_lowercase().as_str() {
            "win" | "windows" => "super".to_string(),
            _ => t.trim().to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// 解析快捷键并检查：必须带 Ctrl / Alt / Win 之一（只带 Shift 会吃掉大写字母输入），F1–F24 例外
pub fn parse(s: &str) -> Result<Shortcut, String> {
    let sc: Shortcut = normalize(s).parse().map_err(|_| crate::tr!("快捷键「{s}」格式无效", "Shortcut \"{s}\" isn't valid"))?;
    let strong = sc.mods.intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER);
    if !strong && !is_function_key(sc.key) {
        return Err(crate::tr!("快捷键「{s}」须包含 Ctrl、Alt 或 Win（F1–F24 除外）", "Shortcut \"{s}\" needs Ctrl, Alt or Win (except F1–F24)"));
    }
    Ok(sc)
}

fn is_function_key(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12 | F13 | F14 | F15 | F16 | F17 | F18 | F19
            | F20 | F21 | F22 | F23 | F24
    )
}

/// 统一写法，存进设置的都用它（例如 "control+alt+KeyK"）
pub fn canonical(s: &str) -> Result<String, String> {
    parse(s).map(|sc| sc.into_string())
}

/// 键盘钩子查表用：(修饰键位, 虚拟键码)
pub fn hook_key(sc: &Shortcut) -> Option<(u8, u16)> {
    let pairs = [
        (Modifiers::CONTROL, keys::CTRL),
        (Modifiers::ALT, keys::ALT),
        (Modifiers::SHIFT, keys::SHIFT),
        (Modifiers::SUPER, keys::WIN),
    ];
    let mods = pairs.iter().filter(|(m, _)| sc.mods.contains(*m)).fold(0, |acc, (_, b)| acc | b);
    Some((mods, keys::code_to_vk(&sc.key.to_string())?))
}

/// 插件功能快捷键现在能不能用：插件停用了、或更新后没了这个功能，就不能用（设置里留着，不向系统注册）
pub fn usable(settings: &Settings, plugins: &[Plugin], p: &PluginShortcut) -> bool {
    plugins::find_feature(plugins, &settings.disabled_plugins, &p.plugin, &p.code).is_some()
}

/// 从设置算出要设置哪些快捷键：(快捷键, 动作, 是否强制接管)；写法不对、和前面重复的放进失败列表；
/// 暂时不能用的插件功能快捷键跳过，不占着这个组合键
pub fn plan(settings: &Settings, plugins: &[Plugin]) -> (Vec<(Shortcut, Action, bool)>, Vec<Failure>) {
    // 唤起键是鼠标侧键或被清除了，就不设键盘快捷键
    let panel = settings.keyboard_trigger().map(str::to_string);
    let wanted = panel.map(|s| (s, Action::Panel)).into_iter().chain(
        settings.plugin_shortcuts.iter().filter(|p| usable(settings, plugins, p)).map(|p| {
            (p.shortcut.clone(), Action::Feature { plugin: p.plugin.clone(), code: p.code.clone() })
        }),
    );
    let fail = |s: String, reason: String| Failure { shortcut: s, reason, occupied: false };
    let (mut ok, mut errors) = (Vec::<(Shortcut, Action, bool)>::new(), Vec::new());
    for (s, action) in wanted {
        match parse(&s) {
            Ok(sc) if ok.iter().any(|(o, _, _)| o.id() == sc.id()) => {
                errors.push(fail(s, crate::tr!("与其他快捷键重复", "Same as another shortcut")))
            }
            Ok(sc) => {
                let forced = settings.forced_shortcuts.contains(&sc.into_string());
                ok.push((sc, action, forced));
            }
            Err(e) => errors.push(fail(s, e)),
        }
    }
    (ok, errors)
}

/// 给人看的快捷键名：鼠标侧键在设置里存的是代号，换成设置页上的叫法；键盘快捷键原样
pub fn label(shortcut: &str) -> String {
    match shortcut {
        settings::MOUSE_BACK => crate::tr!("鼠标后退键", "Mouse back button"),
        settings::MOUSE_FORWARD => crate::tr!("鼠标前进键", "Mouse forward button"),
        s => s.to_string(),
    }
}

/// 钩子装不上：靠它的快捷键（鼠标侧键、勾了「强制接管」的）全都没设置上。
/// 名字用设置里存的写法：改快捷键失败要退回时按名字找（lib.rs 的 apply_or_rollback）
#[cfg_attr(not(windows), allow(dead_code))] // 钩子只在 Windows
fn hook_failures(shortcuts: impl IntoIterator<Item = String>, installed: Result<(), String>) -> Vec<Failure> {
    let Err(e) = installed else { return Vec::new() };
    let reason = crate::tr!("无法监听此按键，可能被安全软件拦截：{e}", "Can't listen for this key. Security software may be blocking it: {e}");
    shortcuts.into_iter().map(|shortcut| Failure { shortcut, reason: reason.clone(), occupied: false }).collect()
}

/// 按当前设置重新设置全部快捷键；返回没设置上的
pub fn apply(app: &AppHandle) -> Vec<Failure> {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().unwrap().clone();
    let (list, mut errors) = plan(&settings, &state.plugins.lock().unwrap());
    #[cfg(windows)]
    {
        crate::mouse_hook::set_ignore_fullscreen(settings.ignore_fullscreen);
        crate::mouse_hook::set_excluded(settings.excluded_apps.clone());
        let installed = crate::mouse_hook::set_button(settings.mouse_trigger());
        errors.extend(hook_failures([settings.panel_trigger.clone()], installed));
    }
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut actions = HashMap::new();
    #[cfg_attr(not(windows), allow(unused_mut))]
    let (mut forced_table, mut forced_names) = (Vec::new(), Vec::new());
    for (sc, action, forced) in list {
        crate::log!(Info, "设置快捷键 {} → {action:?}（强制接管 {forced}）", sc.into_string());
        if forced {
            match hook_key(&sc) {
                Some((mods, vk)) if cfg!(windows) => {
                    forced_table.push((mods, vk, sc.id()));
                    forced_names.push(sc.into_string());
                    actions.insert(sc.id(), action);
                }
                _ => errors.push(Failure {
                    shortcut: sc.into_string(),
                    reason: crate::tr!("此快捷键无法强制使用", "This shortcut can't be overridden"),
                    occupied: false,
                }),
            }
            continue;
        }
        match gs.register(sc) {
            Ok(()) => {
                actions.insert(sc.id(), action);
            }
            Err(e) => {
                crate::log!(Warn, "快捷键 {} 被占用：{e}", sc.into_string());
                errors.push(Failure {
                    shortcut: sc.into_string(),
                    reason: crate::tr!("已被其他应用占用。请更换快捷键，或开启「强制使用」", "Another app is using this shortcut. Choose a different one, or turn on Override"),
                    occupied: true,
                });
            }
        }
    }
    // 强制接管的装不上钩子也留在动作表里：之后哪次装上了（见 keyboard_hook::set_forced）按下就能用
    *state.shortcut_actions.lock().unwrap() = actions;
    #[cfg(windows)]
    errors.extend(hook_failures(forced_names, crate::keyboard_hook::set_forced(forced_table)));
    #[cfg(not(windows))]
    let _ = (forced_table, forced_names);
    for f in &errors {
        crate::log!(Warn, "快捷键没设置上：{} —— {}", f.shortcut, f.reason);
    }
    errors
}

/// 录入新快捷键时先全部停用，免得录入时触发已有的快捷键；录完调 apply 恢复。
/// 鼠标侧键的唤起也停：唤起键录入框能录侧键（设置页自己读），钩子开着会先把侧键吞掉去唤起面板
pub fn pause(app: &AppHandle) {
    let _ = app.global_shortcut().unregister_all();
    app.state::<AppState>().shortcut_actions.lock().unwrap().clear();
    #[cfg(windows)]
    {
        // 都是不要钩子，没有装不上的事
        let _ = crate::keyboard_hook::set_forced(Vec::new());
        let _ = crate::mouse_hook::set_button(None);
    }
}

pub fn action_for(app: &AppHandle, id: u32) -> Option<Action> {
    app.state::<AppState>().shortcut_actions.lock().unwrap().get(&id).cloned()
}

/// 钩子自检（win_hook.rs）：系统最后一次有输入的时间（last_input）比钩子最后一次被调用的时间（seen）晚这么多毫秒以上，
/// 就当钩子收不到事件了。两个都是开机以来的毫秒数（约 49.7 天绕回一圈，所以用绕回的减法）
const HOOK_SILENCE_MS: i32 = 5_000;

#[cfg_attr(not(windows), allow(dead_code))] // 钩子只在 Windows
pub fn hook_lost(seen: u32, last_input: u32) -> bool {
    last_input.wrapping_sub(seen) as i32 > HOOK_SILENCE_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PluginShortcut;

    #[test]
    fn hook_is_lost_only_when_system_input_is_well_ahead_of_it() {
        // 钩子刚收到过事件、和系统同步
        assert!(!hook_lost(100_000, 100_000));
        // 干扰数据：只差一点没到 5 秒
        assert!(!hook_lost(100_000, 105_000));
        assert!(hook_lost(100_000, 105_001));
        // 钩子收到的事件比系统记的还新（事件时间和查询之间差几毫秒）
        assert!(!hook_lost(100_010, 100_000));
        // 计时绕回一圈
        assert!(hook_lost(u32::MAX - 1_000, 6_000));
        assert!(!hook_lost(u32::MAX - 1_000, 2_000));
    }

    #[test]
    fn hook_failures_are_named_the_way_settings_store_them() {
        assert!(hook_failures([settings::MOUSE_BACK.to_string()], Ok(())).is_empty());
        let denied = || Err("拒绝访问（0x80070005）".to_string());
        // 鼠标侧键：set_panel_trigger 拿设置里存的 mouse:back 来找
        let f = hook_failures([settings::MOUSE_BACK.to_string()], denied());
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].shortcut, "mouse:back");
        assert!(f[0].reason.contains("拒绝访问（0x80070005）"));
        // 换「强制使用」也没用，不出那个按钮
        assert!(!f[0].occupied);
        // 强制接管的每个都报，名字是统一写法
        let names = ["Ctrl+Alt+K", "Win+J"].map(|s| parse(s).unwrap().into_string());
        let f = hook_failures(names, denied());
        assert_eq!(f.iter().map(|f| f.shortcut.as_str()).collect::<Vec<_>>(), ["control+alt+KeyK", "super+KeyJ"]);
        // 给人看时鼠标键不显示代号
        assert!(!label(settings::MOUSE_BACK).contains("mouse:"));
        assert_ne!(label(settings::MOUSE_BACK), label(settings::MOUSE_FORWARD));
        assert_eq!(label("alt+Space"), "alt+Space");
    }

    #[test]
    fn parse_accepts_and_canonicalizes() {
        assert_eq!(canonical("alt+space").unwrap(), "alt+Space");
        assert_eq!(canonical("Ctrl+Alt+K").unwrap(), "control+alt+KeyK");
        assert_eq!(canonical("control+alt+KeyK").unwrap(), "control+alt+KeyK");
        assert_eq!(canonical("super+Digit1").unwrap(), "super+Digit1");
        assert_eq!(canonical("Win+K").unwrap(), "super+KeyK");
        assert_eq!(canonical(" windows + k ").unwrap(), "super+KeyK");
        assert_eq!(canonical("F8").unwrap(), "F8");
        assert_eq!(canonical("shift+F8").unwrap(), "shift+F8");
    }

    #[test]
    fn parse_rejects_bad_or_typing_shortcuts() {
        // 干扰数据：和合法写法只差一个修饰键 / 一个字
        for bad in ["", "K", "shift+K", "shift+Space", "alt+", "alt+Nope", "alt+K+J", "winx+K"] {
            assert!(parse(bad).is_err(), "应拒绝：{bad}");
        }
        assert!(parse("alt+K").is_ok());
    }

    #[test]
    fn mouse_or_empty_trigger_registers_no_keyboard_shortcut() {
        for trigger in ["", crate::settings::MOUSE_BACK, crate::settings::MOUSE_FORWARD] {
            let s = Settings {
                panel_trigger: trigger.into(),
                plugin_shortcuts: vec![ps("alt+KeyK", "p")],
                ..Settings::default()
            };
            let (ok, errors) = plan(&s, &plugins(&["p"]));
            assert!(errors.is_empty(), "{trigger}");
            let actions: Vec<_> = ok.into_iter().map(|(_, a, _)| a).collect();
            assert_eq!(actions, vec![Action::Feature { plugin: "p".into(), code: "c".into() }], "{trigger}");
        }
    }

    #[test]
    fn hook_key_maps_modifiers_and_key() {
        let sc = parse("Ctrl+Win+K").unwrap();
        assert_eq!(hook_key(&sc), Some((keys::CTRL | keys::WIN, 0x4B)));
        assert_eq!(hook_key(&parse("alt+Space").unwrap()), Some((keys::ALT, 0x20)));
        // 干扰数据：只差 Shift 的组合，查表键不同
        assert_ne!(hook_key(&parse("alt+shift+Space").unwrap()), Some((keys::ALT, 0x20)));
    }

    fn ps(shortcut: &str, plugin: &str) -> PluginShortcut {
        PluginShortcut { shortcut: shortcut.into(), plugin: plugin.into(), code: "c".into() }
    }

    /// 每个插件一个功能 c
    fn plugins(ids: &[&str]) -> Vec<Plugin> {
        ids.iter()
            .map(|id| {
                plugins::parse(&format!(r#"{{"id":"{id}","name":"{id}","main":"index.html","features":[{{"code":"c","cmds":["{id}"]}}]}}"#))
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn plan_reports_duplicates_and_invalid_but_keeps_the_rest() {
        let s = Settings {
            panel_trigger: "alt+Space".into(),
            plugin_shortcuts: vec![
                ps("Alt+space", "dup"), // 和面板唤起键写法不同但是同一个键
                ps("K", "invalid"),     // 没有修饰键
                ps("alt+KeyK", "ok"),   // 只差修饰键的正常项
                ps("control+KeyK", "ok2"),
            ],
            forced_shortcuts: vec!["alt+Space".into()],
            ..Settings::default()
        };
        let (ok, errors) = plan(&s, &plugins(&["dup", "invalid", "ok", "ok2"]));
        let got: Vec<_> = ok.into_iter().map(|(_, a, f)| (a, f)).collect();
        assert_eq!(
            got,
            vec![
                (Action::Panel, true),
                (Action::Feature { plugin: "ok".into(), code: "c".into() }, false),
                (Action::Feature { plugin: "ok2".into(), code: "c".into() }, false),
            ]
        );
        let bad: Vec<_> = errors.iter().map(|f| f.shortcut.as_str()).collect();
        assert_eq!(bad, vec!["Alt+space", "K"]);
        assert!(errors.iter().all(|f| !f.occupied));
    }

    #[test]
    fn plan_skips_disabled_or_missing_features() {
        let mut s = Settings {
            panel_trigger: crate::settings::MOUSE_BACK.into(),
            plugin_shortcuts: vec![
                ps("alt+KeyA", "off"),  // 插件停用了
                ps("alt+KeyB", "gone"), // 插件不在了
                PluginShortcut { shortcut: "alt+KeyC".into(), plugin: "on".into(), code: "old".into() }, // 更新后没了这个功能
                ps("alt+KeyD", "on"),   // 只差上面这些条件的正常项
            ],
            ..Settings::default()
        };
        s.disabled_plugins.push("off".into());
        let (ok, errors) = plan(&s, &plugins(&["off", "on"]));
        assert!(errors.is_empty(), "跳过的不算没设置上：{errors:?}");
        let got: Vec<_> = ok.iter().map(|(sc, a, _)| (sc.into_string(), a.clone())).collect();
        assert_eq!(got, vec![("alt+KeyD".into(), Action::Feature { plugin: "on".into(), code: "c".into() })]);
        // 重新启用后又设置上
        s.disabled_plugins.clear();
        let (ok, _) = plan(&s, &plugins(&["off", "on"]));
        assert_eq!(ok.len(), 2);
    }
}
