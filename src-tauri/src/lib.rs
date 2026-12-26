mod apps;
mod autostart;
mod clipboard;
mod everything;
mod files;
mod foreground;
mod fsutil;
mod http;
mod i18n;
mod keys;
mod lan;
#[cfg(any(windows, test))]
mod late_copy;
pub mod log;
mod panel;
mod phone;
mod plugin_settings_window;
mod plugin_window;
mod plugins;
mod protocol;
mod scroll;
mod settings;
mod shadow;
mod shortcuts;
mod tray_icon;
#[cfg(windows)]
mod elevation;
#[cfg(windows)]
mod keyboard_hook;
#[cfg(windows)]
mod mdns;
#[cfg(windows)]
mod mouse_hook;
#[cfg(windows)]
mod selection;
#[cfg(windows)]
mod shell_open;
#[cfg(windows)]
mod toast;
#[cfg(windows)]
mod webview_defaults;
#[cfg(windows)]
mod win_hook;

use plugins::{Hit, Manifest, Plugin};
use serde::Serialize;
use serde_json::{json, Value};
use settings::{Db, FeatureRef, PluginShortcut, Settings, Theme};
use shortcuts::Action;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_global_shortcut::ShortcutState;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

const SETTINGS_LABEL: &str = "settings";
/// 设置窗口最小大小（100% 时的逻辑像素）：再小说明文字就被挤成一列四五个字
const SETTINGS_MIN: (f64, f64) = (720.0, 480.0);

/// 设置窗口要记住的：大小、位置、是否最大化（不记显示 / 隐藏，窗口什么时候出现由本软件决定）
const WINDOW_STATE: StateFlags = StateFlags::SIZE.union(StateFlags::POSITION).union(StateFlags::MAXIMIZED);

pub struct AppState {
    /// 随安装包带的插件（安装目录下 builtin-plugins，见 tauri.conf.json 的 resources）
    builtin_dir: PathBuf,
    plugins_dir: PathBuf,
    data_dir: PathBuf,
    settings_path: PathBuf,
    /// 启动时设置文件读出来了没有。false = 文件在但读不了，内存里的是默认值：这次运行一律不写回，免得盖掉用户原来的设置
    settings_readable: bool,
    plugins: Mutex<Vec<Plugin>>,
    settings: Mutex<Settings>,
    /// 已注册的快捷键编号 → 动作（shortcuts::apply 维护）
    shortcut_actions: Mutex<HashMap<u32, Action>>,
    /// 本机应用清单（面板搜索框搜得到、能钉到我的面板）
    apps: apps::Apps,
    /// 本机文件搜索（藏在后台的 Everything）
    file_search: everything::Engine,
    /// 手机互传的 HTTP 服务（phone.rs）
    phone: phone::Engine,
}

impl AppState {
    /// 存设置只走这里
    fn save_settings(&self) -> Result<(), String> {
        // 之后文件又能读了也不写：内存里是默认值加这次的改动，不是用户原来的那份。重新启动就读回来
        if !self.settings_readable {
            crate::log!(Warn, "启动时没读到设置文件，这次的改动不保存");
            return Err(crate::tr!("设置文件无法读取，更改未保存。请重新启动 Pluckr", "The settings file couldn't be read, so your changes weren't saved. Restart Pluckr"));
        }
        // 各插件 plugin.json 里 password 类型的设置项是密钥，落盘时加密（见 settings.rs 开头）；可以加多个的组里，副本的同名项（原名#n）也是。
        // 先取完放开插件列表的锁，再锁设置
        let secrets: Vec<(String, String, bool)> = self
            .plugins
            .lock()
            .unwrap()
            .iter()
            .flat_map(|p| {
                let m = &p.manifest;
                let passwords = m.settings.iter().filter(|f| f.kind == plugins::FieldKind::Password);
                passwords.map(move |f| (m.id.clone(), f.key.clone(), m.repeatable(&f.key)))
            })
            .collect();
        let mut s = self.settings.lock().unwrap();
        for (id, key, repeatable) in secrets {
            if repeatable {
                let saved = s.plugin_settings.get(&id).into_iter().flat_map(|v| v.keys());
                let copies: Vec<String> = saved.filter(|k| plugins::copy_of(k).is_some_and(|(base, _)| base == key)).cloned().collect();
                s.secret_keys.extend(copies.into_iter().map(|k| (id.clone(), k)));
            }
            s.secret_keys.insert((id, key));
        }
        settings::save(&self.settings_path, &s)
    }

    fn reload_plugins(&self) {
        let features = self.settings.lock().unwrap().plugin_features.clone();
        *self.plugins.lock().unwrap() = plugins::load_all(&self.builtin_dir, &self.plugins_dir, &features);
    }

    /// 插件文件夹已经挪走：删它的数据，清掉设置里和它有关的，重读插件列表。中间哪样失败都做完，再报第一个错
    fn forget_plugin(&self, id: &str) -> Result<(), String> {
        let data = plugins::remove_data(id, &self.data_dir);
        self.settings.lock().unwrap().forget_plugin(id);
        self.reload_plugins();
        let saved = self.save_settings();
        data.and(saved)
    }

    /// 按插件 id 和功能 code 找一个没停用的功能（打开、固定、绑快捷键前都用它核对）。先取停用列表、放开设置锁，再锁插件列表
    fn find_feature(&self, plugin: &str, code: &str) -> Option<Hit> {
        let disabled = self.settings.lock().unwrap().disabled_plugins.clone();
        plugins::find_feature(&self.plugins.lock().unwrap(), &disabled, plugin, code)
    }

    /// 面板上的一个条目（我的面板的图标、要钉上去的那项）：插件功能，或本机应用（plugin = apps::PLUGIN）。
    /// 「这是哪种条目」只在这里分，钉住、显示我的面板都走它
    fn find_entry(&self, plugin: &str, code: &str) -> Option<Hit> {
        if plugin == apps::PLUGIN {
            self.apps.get(code).map(|a| apps::hit(&a))
        } else {
            self.find_feature(plugin, code)
        }
    }

    /// 自带插件的 id（导入同 id 的会被拒）
    fn builtin_ids(&self) -> Vec<String> {
        self.plugins.lock().unwrap().iter().filter(|p| p.builtin).map(|p| p.manifest.id.clone()).collect()
    }

    /// 插件文件所在的文件夹（插件文件协议用）。不是已装的插件返回 None
    fn plugin_dir(&self, id: &str) -> Option<PathBuf> {
        self.plugins.lock().unwrap().iter().find(|p| p.manifest.id == id).map(|p| p.dir.clone())
    }

    /// 开机自启用任务计划（以管理员身份运行时）还是注册表启动项
    fn autostart_uses_task(&self) -> bool {
        self.settings.lock().unwrap().run_as_admin && elevated()
    }

    /// 显示比例的倍数：网页里的 CSS 像素 × 它 = 窗口的逻辑像素
    pub(crate) fn zoom(&self) -> f64 {
        self.settings.lock().unwrap().zoom_factor()
    }

    fn manifest(&self, id: &str) -> Result<Manifest, String> {
        self.plugins
            .lock()
            .unwrap()
            .iter()
            .find(|p| p.manifest.id == id)
            .map(|p| p.manifest.clone())
            .ok_or_else(|| crate::tr!("未找到插件：{id}", "Plugin not found: {id}"))
    }
}

fn elevated() -> bool {
    #[cfg(windows)]
    return elevation::is_elevated();
    #[cfg(not(windows))]
    false
}

// ───────────── 面板用的命令 ─────────────

/// 面板搜索框：插件功能、本机应用、文件（文件搜索插件设置里勾了「在面板搜索中显示文件」才查）合成一个列表（见 rank_search）。
/// 在后台线程跑（async）：问 Everything 要文件不卡界面；它正在启停时这次先不出文件（见 Engine::search_in_panel）
#[tauri::command(async)]
fn search_plugins(state: tauri::State<AppState>, query: String) -> Vec<Hit> {
    let (disabled, counts, show_files) = {
        let s = state.settings.lock().unwrap();
        (s.disabled_plugins.clone(), s.launch_counts.clone(), files_in_panel(&s))
    };
    let mut found = plugins::search(&state.plugins.lock().unwrap(), &disabled, &query);
    found.extend(state.apps.search(&query));
    if show_files
        && query.trim().chars().count() >= everything::PANEL_MIN_CHARS
        && let Some(files) = state.file_search.search_in_panel(&query)
    {
        merge_files(&mut found, &files);
    }
    rank_search(found, &counts)
}

/// 面板搜索框要不要出文件：文件搜索插件没停用，并且设置里勾了「在面板搜索中显示文件」（默认不勾）
fn files_in_panel(s: &Settings) -> bool {
    !s.disabled_plugins.iter().any(|p| p == everything::PLUGIN)
        && s.plugin_settings.get(everything::PLUGIN).and_then(|m| m.get(everything::SHOW_IN_PANEL)).is_some_and(|v| v == "true")
}

/// 文件放进搜索结果：排在所有应用和插件功能后面（面板上功能是图标格、文件在下面）；
/// 有文件时，文件搜索插件那条「搜索文件」挪到文件后面，写成「显示所有结果（N）」（照 Windows 11 设置的搜索下拉框：
/// 一行蓝字、左对齐），点了带着这段字打开插件
fn merge_files(found: &mut Vec<(u8, Hit)>, files: &everything::Found) {
    if files.items.is_empty() {
        return;
    }
    found.extend(files.items.iter().map(|f| (plugins::TIER_FILE, everything::hit(f))));
    for (tier, h) in found.iter_mut() {
        if h.plugin_id == everything::PLUGIN && h.kind == "over" {
            *tier = plugins::TIER_FILE_ALL;
            h.label = crate::tr!("显示所有结果（{}）", "Show all results ({})", files.total);
            h.show_all = true;
        }
    }
}

/// 打开次数的键（settings 的 launch_counts）：插件 id/功能 code，应用是 @app/解析名
fn launch_key(plugin: &str, code: &str) -> String {
    format!("{plugin}/{code}")
}

/// 搜索框结果排序只在这里（应用和功能混在一个列表里）：各来源报档位（plugins::search、apps::Apps::search），
/// 这里按「档位 → 从搜索框打开的次数」排（照 PowerToys Run 的 Selected item weight、uTools 的常用优先），同档同次数保持来源给的先后；
/// 排完应用最多留 apps::MAX_RESULTS 个（先排后截，常用的不会被截掉）
fn rank_search(mut found: Vec<(u8, Hit)>, counts: &BTreeMap<String, u32>) -> Vec<Hit> {
    let count = |h: &Hit| counts.get(&launch_key(&h.plugin_id, &h.code)).copied().unwrap_or(0);
    found.sort_by_key(|(tier, h)| (*tier, std::cmp::Reverse(count(h))));
    let mut apps_kept = 0;
    found
        .into_iter()
        .map(|(_, h)| h)
        .filter(|h| {
            if h.plugin_id == apps::PLUGIN {
                apps_kept += 1;
                return apps_kept <= apps::MAX_RESULTS;
            }
            true
        })
        .collect()
}

/// 打开本机应用（name：面板上显示的名字，找不到时说给用户；how：open 打开 / admin 以管理员身份运行 / locate 打开文件所在的位置），然后收起面板。
/// 在后台线程跑（async）：打开所在的位置要等资源管理器，它慢、或路径在连不上的网络盘上时不卡界面
#[tauri::command(async)]
fn open_app(app: AppHandle, id: String, name: String, how: apps::How) -> Result<(), String> {
    let found = app.state::<AppState>().apps.get(&id);
    let a = found.ok_or_else(|| crate::tr!("未找到「{name}」，可能已卸载", "Can't find \"{name}\". It may have been uninstalled"))?;
    crate::log!(Info, "打开应用「{}」（{how:?}）", a.name);
    apps::launch(&a, how)?;
    panel::hide(&app);
    Ok(())
}

/// 面板搜索结果里的文件：how = open 打开 / admin 以管理员身份运行 / locate 打开文件所在的位置 / copy 复制路径，然后收起面板
/// （照小工具的「复制路径」：点完收起）。在后台线程跑（async）：同 open_app，复制还要等 clipboard::exclusive
#[tauri::command(async)]
fn open_file_hit(app: AppHandle, path: String, how: String) -> Result<(), String> {
    if how == "copy" {
        clipboard::write_text(&app, &path)?;
    } else {
        let how = serde_json::from_value(json!(how)).map_err(|e| e.to_string())?;
        everything::act(&path, how)?;
    }
    panel::hide(&app);
    Ok(())
}

/// 第一次运行：安装时没勾「文件搜索」的，插件先停用（以后在设置里启用、插件里点「安装」装上服务）。
/// 只定一次，之后以设置里的开关为准
fn init_file_search(state: &AppState) {
    let mut s = state.settings.lock().unwrap();
    if s.file_search_initialized {
        return;
    }
    s.file_search_initialized = true;
    if everything::chosen_at_install() == Some(false) && !s.disabled_plugins.iter().any(|p| p == everything::PLUGIN) {
        crate::log!(Info, "安装时没选文件搜索：插件先停用");
        s.disabled_plugins.push(everything::PLUGIN.into());
    }
    drop(s);
    let _ = state.save_settings();
}

/// 插件启用 / 停用、本软件启动时、文件搜索插件的设置保存后：按插件是否启用拉起或关掉后台的 Everything，
/// 带上插件设置里的选项（排除的文件夹、搜索选项等，见 everything::Options）。要起进程、等退出，放后台线程。
/// 设置在引擎拿到锁以后才读（Engine::sync）：连着改几次，最后执行的那次读到的一定是最新的
fn sync_file_search(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        state.file_search.sync(|| file_search_settings(&state));
    });
}

/// 文件搜索插件现在启没启用、设置里的选项。先取清单（锁插件列表）、放开，再锁设置
fn file_search_settings(state: &AppState) -> (bool, everything::Options) {
    let manifest = state.manifest(everything::PLUGIN).ok();
    let s = state.settings.lock().unwrap();
    let on = manifest.is_some() && !s.disabled_plugins.iter().any(|p| p == everything::PLUGIN);
    let values = manifest.map(|m| m.settings_with_defaults(s.plugin_settings.get(everything::PLUGIN))).unwrap_or_default();
    (on, everything::Options::from_settings(&values))
}

/// 插件启用 / 停用、手机互传插件的设置保存后、本软件启动时：按设置开、关或重开手机互传的服务（phone.rs）。
/// 开监听、宣告电脑名要一点时间，放后台线程；设置在引擎拿到锁以后才读（Engine::sync）
fn sync_phone(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        state.phone.sync(|| {
            let mut opts = phone_options(&state);
            // 开着但还没有密钥：生成 8 位随机密钥存回设置（用户在插件页面里看得到）
            if opts.enabled && opts.key.is_empty() {
                match phone::new_key() {
                    Ok(key) => {
                        state.settings.lock().unwrap().plugin_settings.entry(phone::PLUGIN.into()).or_default().insert(phone::KEY.into(), key.clone());
                        if let Err(e) = state.save_settings() {
                            crate::log!(Warn, "手机互传：存密钥失败：{e}");
                        }
                        opts.key = key;
                    }
                    Err(e) => crate::log!(Error, "手机互传：生成密钥失败：{e}"),
                }
            }
            opts
        });
    });
}

/// 手机互传插件现在的设置（插件停用算关）。先取清单（锁插件列表）、放开，再锁设置
fn phone_options(state: &AppState) -> phone::Options {
    let manifest = state.manifest(phone::PLUGIN).ok();
    let s = state.settings.lock().unwrap();
    let on = manifest.is_some() && !s.disabled_plugins.iter().any(|p| p == phone::PLUGIN);
    let values = manifest.map(|m| m.settings_with_defaults(s.plugin_settings.get(phone::PLUGIN))).unwrap_or_default();
    phone::Options::from_settings(on, &values)
}

/// 从搜索框打开了一次（应用或功能）：记下次数，下次同一档里排前面（rank_search）
#[tauri::command]
fn count_launch(state: tauri::State<AppState>, plugin: String, code: String) -> Result<(), String> {
    *state.settings.lock().unwrap().launch_counts.entry(launch_key(&plugin, &code)).or_default() += 1;
    state.save_settings()
}

/// 宿主接口的入口：插件页面 → postMessage → 面板页面 → 这里。
/// 只和面板有关的（outPlugin、setHeight）面板页面自己处理，不到这里；fetch、fetchStream 走 host_fetch、host_fetch_stream。
/// 在后台线程跑（async），读写插件数据不卡界面；同一页面发来的按顺序一个接一个（src/bridge.js 排队），
/// 面板和独立窗口同时写同一插件靠 Db 里的锁
#[tauri::command(async)]
fn host_call(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<AppState>,
    plugin: String,
    method: String,
    args: Value,
) -> Result<Value, String> {
    // 先确认是已装的插件，后面拼数据文件路径才安全
    state.manifest(&plugin)?;
    crate::log!(Debug, "宿主接口：插件 {plugin} 调 {method}");
    let arg = |name: &str| args.get(name).cloned().unwrap_or(Value::Null);
    let key = || arg("key").as_str().map(str::to_string).ok_or_else(|| crate::tr!("key 必须是字符串", "key must be a string"));
    let db = || Db::new(&state.data_dir, &plugin);
    let files = || files::Files::new(&state.data_dir, &plugin);
    let text = |name: &str| arg(name).as_str().map(str::to_string).ok_or_else(|| crate::tr!("{name} 必须是字符串", "{name} must be a string"));
    match method.as_str() {
        "readClipboard" => clipboard::read_text(&app).map(Value::String),
        "copyText" => {
            let text = arg("text").as_str().unwrap_or_default().to_string();
            clipboard::write_text(&app, &text).map(|_| Value::Null)
        }
        "hideMainWindow" => {
            panel::hide(&app);
            Ok(Value::Null)
        }
        // 把文字贴进用户原来的窗口：收起面板，贴完把剪贴板放回（见 selection::paste）
        "pasteText" => {
            let text = arg("text").as_str().unwrap_or_default().to_string();
            #[cfg(windows)]
            {
                let source = selection::take_source();
                panel::hide(&app);
                selection::paste(&app, source, &text).map(|_| Value::Null)
            }
            #[cfg(not(windows))]
            {
                let _ = text;
                Err(crate::tr!("pasteText 仅支持 Windows", "pasteText only works on Windows"))
            }
        }
        "openUrl" => {
            let url = arg("url").as_str().unwrap_or_default().to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err(crate::tr!("openUrl 只接受 http:// 或 https:// 开头的网址", "openUrl only accepts http:// or https:// URLs"));
            }
            system_open(url).map(|_| Value::Null)
        }
        "openPath" => {
            let path = arg("path").as_str().unwrap_or_default().to_string();
            if path.trim().is_empty() {
                return Err(crate::tr!("openPath 需要路径或程序名", "openPath needs a path or program name"));
            }
            system_open(path).map(|_| Value::Null)
        }
        "getSettings" => {
            let m = state.manifest(&plugin)?;
            let s = state.settings.lock().unwrap();
            Ok(json!(m.settings_with_defaults(s.plugin_settings.get(&plugin))))
        }
        "dbGet" => db().get(&key()?),
        "dbSet" => db().set(&key()?, arg("value")).map(|_| Value::Null),
        "dbRemove" => db().remove(&key()?).map(|_| Value::Null),
        "filesList" => files().list(arg("dir").as_str().unwrap_or_default(), arg("withText").as_bool().unwrap_or(false)),
        "filesRead" => files().read(&text("name")?).map(Value::String),
        // create：只新建，已有同名的不写、返回 false
        "filesWrite" if arg("create") == true => files().create(&text("name")?, &text("text")?).map(Value::Bool),
        "filesWrite" => files().write(&text("name")?, &text("text")?).map(|_| Value::Null),
        // 二进制由 bridge.js 转成 base64 送来（同 helper.fetch 的请求体）
        "filesWriteBytes" => {
            use base64::{engine::general_purpose::STANDARD, Engine};
            let bytes = STANDARD.decode(text("dataBase64")?).map_err(|e| crate::tr!("dataBase64 不是有效的 base64：{e}", "dataBase64 is not valid base64: {e}"))?;
            files().write_bytes(&text("name")?, &bytes).map(|_| Value::Null)
        }
        "filesCopyIn" => files().copy_in(std::path::Path::new(&text("path")?), &text("name")?).map(|_| Value::Null),
        "filesCopyOut" => files().copy_out(&text("name")?, std::path::Path::new(&text("path")?)).map(|_| Value::Null),
        "filesRename" => files().rename(&text("from")?, &text("to")?).map(|_| Value::Null),
        "filesTrash" => files().trash(&text("name")?).map(|_| Value::Null),
        "filesRemove" => files().remove(&text("name")?).map(|_| Value::Null),
        "filesReveal" => files().reveal(arg("name").as_str().unwrap_or_default()).map(|_| Value::Null),
        "saveFile" => save_file(&window, &text("name")?, &text("text")?, &arg("filters")),
        "openFile" => open_file(&window, &arg("filters"), arg("multiple").as_bool().unwrap_or(false)),
        // 本机文件搜索（everything.rs）：helper.fileSearch
        "fileSearch" => {
            let kind = serde_json::from_value(arg("type")).unwrap_or_default();
            let sort = serde_json::from_value(arg("sort")).unwrap_or_default();
            let query = arg("query").as_str().unwrap_or_default().to_string();
            let offset = arg("offset").as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
            state.file_search.search(&query, kind, sort, offset, everything::PAGE_MAX).map(|f| json!(f))
        }
        "fileSearchStatus" => Ok(json!(state.file_search.status())),
        "fileSearchRepair" => state.file_search.repair().map(|_| Value::Null),
        "fileSearchOpen" => {
            let how = serde_json::from_value(arg("how")).map_err(|_| crate::tr!("how 只能是 open、admin、locate", "how must be open, admin or locate"))?;
            everything::act(&text("path")?, how).map(|_| Value::Null)
        }
        // 手机互传（phone.rs）：helper.phoneStatus
        "phoneStatus" => Ok(json!(state.phone.status(&phone_options(&state)))),
        "getFeatures" => Ok(json!(state.manifest(&plugin)?.features)),
        "setFeatures" => set_features(&app, &state, &plugin, arg("features")).map(|_| Value::Null),
        "openSettings" => {
            show_settings(&app, None);
            panel::hide(&app);
            Ok(Value::Null)
        }
        "scrollMode" => {
            panel::hide(&app);
            scroll::toggle(&app);
            Ok(Value::Null)
        }
        _ => Err(crate::tr!("未知的宿主接口：{method}", "Unknown host API: {method}")),
    }
}

/// 对话框加上插件给的筛选（[{ name, extensions }]，不合规矩的项跳过）
fn with_filters(
    mut dialog: tauri_plugin_dialog::FileDialogBuilder<tauri::Wry>,
    filters: &Value,
) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
    for f in filters.as_array().into_iter().flatten() {
        let exts: Vec<&str> = f["extensions"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if let (Some(label), false) = (f["name"].as_str(), exts.is_empty()) {
            dialog = dialog.add_filter(label, &exts);
        }
    }
    dialog
}

/// 宿主接口 saveFile：弹出系统的「另存为」，把 text 写进用户选的文件，返回路径；取消返回 null。
/// 对话框开着时面板失去焦点也不收起（panel::dialog_open），关掉后焦点回到面板
fn save_file(window: &tauri::WebviewWindow, name: &str, text: &str, filters: &Value) -> Result<Value, String> {
    let dialog = with_filters(window.dialog().file().set_parent(window).set_title(crate::tr!("另存为", "Save as")).set_file_name(name), filters);
    let picked = {
        let _open = panel::hold_dialog();
        dialog.blocking_save_file()
    };
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(Value::Null);
    };
    std::fs::write(&path, text).map_err(|e| crate::tr!("无法保存到「{}」：{e}", "Couldn't save to \"{}\": {e}", path.display()))?;
    Ok(json!(path.to_string_lossy()))
}

/// 宿主接口 openFile：弹出系统的「打开」，返回选中的 [{ path, name }]；取消返回空数组。对话框开着时面板不收起（同 saveFile）
fn open_file(window: &tauri::WebviewWindow, filters: &Value, multiple: bool) -> Result<Value, String> {
    let dialog = with_filters(window.dialog().file().set_parent(window).set_title(crate::tr!("打开", "Open")), filters);
    let picked = {
        let _open = panel::hold_dialog();
        if multiple { dialog.blocking_pick_files().unwrap_or_default() } else { dialog.blocking_pick_file().into_iter().collect() }
    };
    let files: Vec<Value> = picked
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .map(|p| json!({ "path": p.to_string_lossy(), "name": p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }))
        .collect();
    Ok(Value::Array(files))
}

/// 宿主接口 setFeatures：插件换掉自己的功能列表（照 uTools 的 setFeature），存进设置，匹配时照样不用运行插件。
/// 规则和 plugin.json 里的一样，不合规矩的整个拒绝；换完快捷键按新列表重新设置（没了的功能不再占着）
fn set_features(app: &AppHandle, state: &AppState, plugin: &str, features: Value) -> Result<(), String> {
    let count = {
        let list = state.plugins.lock().unwrap();
        let p = list.iter().find(|p| p.manifest.id == plugin).ok_or_else(|| crate::tr!("未找到插件：{plugin}", "Plugin not found: {plugin}"))?;
        p.with_features(&features)?.manifest.features.len()
    };
    crate::log!(Info, "插件 {plugin} 改了功能列表：{count} 个");
    state.settings.lock().unwrap().plugin_features.insert(plugin.to_string(), features);
    state.save_settings()?;
    state.reload_plugins();
    shortcuts::apply(app);
    // 设置窗口的插件列表里显示关键字：开着就让它刷新（插件常在自己的设置页里改功能列表）
    let _ = app.emit_to(SETTINGS_LABEL, "plugins-changed", ());
    Ok(())
}

/// 宿主接口 fetch：要等网络，单独做成异步命令，在专门等阻塞操作的线程里发，不占着 host_call 用的线程
#[tauri::command]
async fn host_fetch(state: tauri::State<'_, AppState>, plugin: String, args: Value) -> Result<Value, String> {
    state.manifest(&plugin)?;
    let req = http::parse(&args)?;
    let log = fetch_log(&plugin, &req, "");
    let r = tauri::async_runtime::spawn_blocking(move || http::send(&req))
        .await
        .map_err(|e| e.to_string())?;
    log(r.as_ref().map(|resp| (resp.status, resp.body.len())));
    r.map(|resp| resp.to_json())
}

/// 宿主接口 fetchStream：同 host_fetch，只是回应到一段就从 on_part 交给网页一段（http::Part::to_json），收完交一个 null；
/// 出错照常从返回值报。网页那边见 src/bridge.js 的 hostFetchStream
#[tauri::command]
async fn host_fetch_stream(
    state: tauri::State<'_, AppState>,
    plugin: String,
    args: Value,
    on_part: Channel<Value>,
) -> Result<(), String> {
    state.manifest(&plugin)?;
    let req = http::parse(&args)?;
    let log = fetch_log(&plugin, &req, "（流式）");
    let r = tauri::async_runtime::spawn_blocking(move || {
        let (mut status, mut received, mut parts) = (0u16, 0usize, 0u32);
        http::send_parts(&req, true, &mut |part| {
            match &part {
                http::Part::Head(s, _) => status = *s,
                http::Part::Data(bytes) => (received, parts) = (received + bytes.len(), parts + 1),
            }
            let _ = on_part.send(part.to_json());
        })?;
        let _ = on_part.send(Value::Null);
        crate::log!(Debug, "流式回应分 {parts} 段收到");
        Ok((status, received))
    })
    .await
    .map_err(|e| e.to_string())?;
    log(r.as_ref().copied());
    r.map(|_| ())
}

/// 请求发出前调，返回「记一笔日志」的函数，请求回来后把结果（状态码, 收到的字节数）交给它。
/// 只记主机名、大小、用时：网址参数、请求头、内容里可能有要翻译的文字和密钥
fn fetch_log(plugin: &str, req: &http::Request, kind: &'static str) -> impl FnOnce(Result<(u16, usize), &String>) + use<> {
    let (plugin, host, sent) = (plugin.to_string(), http::host_of(&req.url).to_string(), req.body.len());
    let started = std::time::Instant::now();
    move |r| {
        let ms = started.elapsed().as_millis();
        match r {
            Ok((status, received)) => crate::log!(
                Info,
                "插件 {plugin} 请求 {host}{kind}：状态 {status}，发 {sent} 字节、收 {received} 字节，{ms} 毫秒"
            ),
            Err(e) => crate::log!(Warn, "插件 {plugin} 请求 {host}{kind} 失败（{ms} 毫秒）：{e}"),
        }
    }
}

/// 网页排好版后调，见 panel::layout。width、height 是逻辑像素；dark = 面板此刻是深色（投影跟着换）；返回摆没摆（面板已藏起就没摆）
#[tauri::command]
fn panel_layout(app: AppHandle, width: f64, height: f64, show: bool, center: bool, dark: bool) -> bool {
    panel::layout(&app, width, height, show, center, dark)
}

/// Esc、打开设置后藏起面板
#[tauri::command]
fn panel_hide(app: AppHandle) {
    panel::hide(&app);
}

/// 面板里打开插件前先问：这个插件已经开成独立窗口了，就交给那个窗口（带上这次的文字）、面板收起，返回 true
#[tauri::command]
fn focus_plugin_window(
    app: AppHandle,
    plugin: String,
    code: String,
    text: String,
    kind: String,
    files: Vec<Value>,
) -> bool {
    let found = plugin_window::focus(&app, &plugin, &plugin_window::Enter { code, text, kind, files, state: None });
    if found {
        panel::hide(&app);
    }
    found
}

/// 面板里打开的插件分离成独立窗口（Ctrl+D 或「分离」按钮），面板收起
#[tauri::command]
fn open_plugin_window(
    app: AppHandle,
    state: tauri::State<AppState>,
    plugin: String,
    mut enter: plugin_window::Enter,
    width: f64,
) -> Result<(), String> {
    let code = &enter.code;
    let hit = state
        .find_feature(&plugin, code)
        .filter(|h| !h.plugin_id.is_empty())
        .ok_or_else(|| crate::tr!("未找到功能，插件可能已停用：{plugin}/{code}", "Feature not found. The plugin may be turned off: {plugin}/{code}"))?;
    enter.state = enter.state.filter(|s| !s.is_null());
    plugin_window::open(&app, hit, enter, width);
    panel::hide(&app);
    Ok(())
}

/// 我的面板「＋」里列出的功能
#[tauri::command]
fn panel_features(state: tauri::State<AppState>) -> Vec<Hit> {
    let disabled = state.settings.lock().unwrap().disabled_plugins.clone();
    plugins::all_features(&state.plugins.lock().unwrap(), &disabled)
}

/// 固定到我的面板（放在最后）；返回新的图标列表
#[tauri::command]
fn pin_feature(app: AppHandle, plugin: String, code: String) -> Result<Vec<Hit>, String> {
    let state = app.state::<AppState>();
    if state.find_entry(&plugin, &code).is_none() {
        return Err(crate::tr!("未找到功能：{plugin}/{code}", "Feature not found: {plugin}/{code}"));
    }
    if panel::pins(&app).len() >= settings::MAX_PINS {
        return Err(crate::tr!("我的面板已满（最多 {} 个），请先移除一项", "My panel is full ({} max). Remove one first", settings::MAX_PINS));
    }
    {
        let mut s = state.settings.lock().unwrap();
        let f = FeatureRef { plugin, code };
        if !s.panel_pins.contains(&f) {
            s.panel_pins.push(f);
        }
    }
    state.save_settings()?;
    Ok(panel::pins(&app))
}

#[tauri::command]
fn unpin_feature(app: AppHandle, plugin: String, code: String) -> Result<Vec<Hit>, String> {
    let state = app.state::<AppState>();
    state.settings.lock().unwrap().panel_pins.retain(|f| f.plugin != plugin || f.code != code);
    state.save_settings()?;
    Ok(panel::pins(&app))
}

/// 我的面板拖动排序：order = 面板上图标的新顺序
#[tauri::command]
fn reorder_pins(app: AppHandle, order: Vec<FeatureRef>) -> Result<Vec<Hit>, String> {
    let state = app.state::<AppState>();
    settings::reorder_pins(&mut state.settings.lock().unwrap().panel_pins, &order);
    state.save_settings()?;
    Ok(panel::pins(&app))
}

/// 选中文字后的功能拖动排序：order = 这次面板上显示的功能的新顺序（没显示的位置不动，见 settings::reorder_within）
#[tauri::command]
fn reorder_text_features(app: AppHandle, order: Vec<FeatureRef>) -> Result<(), String> {
    let state = app.state::<AppState>();
    {
        let mut s = state.settings.lock().unwrap();
        let mut full = plugins::text_order(&state.plugins.lock().unwrap(), &s.text_order);
        settings::reorder_within(&mut full, &order);
        s.text_order = full;
    }
    state.save_settings()
}

// ───────────── 设置窗口用的命令 ─────────────

#[derive(Serialize)]
struct PluginInfo {
    manifest: Manifest,
    enabled: bool,
    /// 随安装包带的：不能删除
    builtin: bool,
    /// 不在插件列表里显示、不能停用（自带插件 system：打开设置）
    hidden: bool,
}

#[derive(Serialize)]
struct ShortcutRow {
    #[serde(flatten)]
    shortcut: PluginShortcut,
    /// 插件停用了、或没了这个功能：设置留着，暂不生效
    usable: bool,
}

#[derive(Serialize)]
struct Overview {
    plugins: Vec<PluginInfo>,
    panel_trigger: String,
    /// 「划词后直接显示结果」总开关
    auto_run: bool,
    /// 会直接显示结果的功能名字（设置页的说明里列出来）
    auto_features: Vec<String>,
    plugin_shortcuts: Vec<ShortcutRow>,
    forced_shortcuts: Vec<String>,
    ignore_fullscreen: bool,
    excluded_apps: Vec<String>,
    scroll_speed: settings::ScrollSpeed,
    zoom: u16,
    zooms: [u16; 8],
    log_level: log::Level,
    theme: Theme,
    autostart: bool,
    run_as_admin: bool,
    /// 当前是否以管理员身份运行
    elevated: bool,
    version: String,
    data_dir: String,
}

/// async：查开机自启要问任务计划程序，不占界面线程
#[tauri::command]
async fn overview(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<Overview, String> {
    let s = state.settings.lock().unwrap().clone();
    let list = state.plugins.lock().unwrap();
    let plugins = list
        .iter()
        .map(|p| PluginInfo {
            manifest: p.manifest.clone(),
            enabled: !s.disabled_plugins.contains(&p.manifest.id),
            builtin: p.builtin,
            hidden: p.manifest.id == settings::SYSTEM,
        })
        .collect();
    let auto_features = plugins::auto_features(&list, &s.disabled_plugins, &s.plugin_settings).into_iter().map(|h| h.label).collect();
    let plugin_shortcuts = s
        .plugin_shortcuts
        .iter()
        .map(|p| ShortcutRow { usable: shortcuts::usable(&s, &list, p), shortcut: p.clone() })
        .collect();
    drop(list);
    Ok(Overview {
        plugins,
        panel_trigger: s.panel_trigger,
        auto_run: s.auto_run,
        auto_features,
        plugin_shortcuts,
        forced_shortcuts: s.forced_shortcuts,
        ignore_fullscreen: s.ignore_fullscreen,
        scroll_speed: s.scroll_speed,
        excluded_apps: s.excluded_apps.clone(),
        zoom: s.zoom,
        zooms: settings::ZOOMS,
        log_level: s.log_level,
        theme: s.theme,
        autostart: autostart::is_enabled(),
        run_as_admin: s.run_as_admin,
        elevated: elevated(),
        version: app.package_info().version.to_string(),
        data_dir: app.path().app_data_dir().map(|p| p.display().to_string()).unwrap_or_default(),
    })
}

/// 设置页显示的导入进度：第几个（从 1 数）、共几个、文件名、做到哪一步
#[derive(Clone, Serialize)]
struct ImportProgress {
    index: usize,
    total: usize,
    name: String,
    #[serde(flatten)]
    step: plugins::Step,
}

/// 进度最多这么久报一次（换步骤时立刻报）
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// 逐个导入，全部导完再刷新一次插件列表。每一项的结果按顺序返回（失败的带上文件名，方便提示）。
/// report 收节流后的进度；换下来的旧版本导完后在后台删
fn import_many(
    state: &AppState,
    paths: Vec<PathBuf>,
    report: impl Fn(ImportProgress),
) -> Vec<Result<Manifest, String>> {
    let total = paths.len();
    let reserved = state.builtin_ids();
    let results: Vec<_> = paths
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
            let mut last: Option<(std::mem::Discriminant<plugins::Step>, std::time::Instant)> = None;
            let r = plugins::import(path, &state.plugins_dir, &reserved, &mut |step| {
                let kind = std::mem::discriminant(&step);
                let changed = last.is_none_or(|(k, _)| k != kind);
                if changed {
                    crate::log!(Debug, "导入 {name}（{}/{total}）：{step:?}", i + 1);
                }
                if changed || last.is_some_and(|(_, t)| t.elapsed() >= PROGRESS_EVERY) {
                    last = Some((kind, std::time::Instant::now()));
                    report(ImportProgress { index: i + 1, total, name: name.clone(), step });
                }
            });
            match &r {
                Ok(m) => crate::log!(Info, "导入插件 {} {}（{}）", m.id, m.version, path.display()),
                Err(e) => crate::log!(Warn, "导入插件失败（{}）：{e}", path.display()),
            }
            r.map_err(|e| format!("{name}：{e}"))
        })
        .collect();
    if results.iter().any(Result::is_ok) {
        state.reload_plugins();
        let dir = state.plugins_dir.clone();
        std::thread::spawn(move || plugins::empty_trash(&dir));
    }
    results
}

/// 导入进度交给发起这次导入的页面：用 Tauri 的通道（官方推荐的流式进度做法，只送给调用方、保证先后），
/// 不用广播事件。https://v2.tauri.app/develop/calling-frontend/#channels
fn send_progress(channel: &Channel<ImportProgress>) -> impl Fn(ImportProgress) + '_ {
    move |p| {
        let _ = channel.send(p);
    }
}

/// 导入成功的插件文件换成了新版本：开着的独立窗口关掉，下次打开是新的；
/// 快捷键按新版本重新设置（新版本去掉了的功能不再占着快捷键）
fn after_import(app: &AppHandle, results: &[Result<Manifest, String>]) {
    for m in results.iter().flatten() {
        close_plugin_windows(app, &m.id);
    }
    if results.iter().any(Result::is_ok) {
        shortcuts::apply(app);
    }
}

/// paths 是插件文件夹或 .zip，可以多个（拖进窗口时用）。async：复制文件不占界面线程
#[tauri::command]
async fn import_plugins(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    paths: Vec<PathBuf>,
    on_progress: Channel<ImportProgress>,
) -> Result<Vec<Result<Manifest, String>>, String> {
    let results = import_many(&state, paths, send_progress(&on_progress));
    after_import(&app, &results);
    Ok(results)
}

/// 弹出选择框（可多选）再导入；kind = "folder" 或 "zip"。没选就返回空列表
#[tauri::command]
async fn pick_and_import(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    kind: String,
    on_progress: Channel<ImportProgress>,
) -> Result<Vec<Result<Manifest, String>>, String> {
    let dialog = window.dialog().file().set_parent(&window);
    let picked = if kind == "zip" {
        dialog.set_title(crate::tr!("选择插件压缩包", "Choose plugin .zip files")).add_filter(crate::tr!("插件压缩包", "Plugin .zip"), &["zip"]).blocking_pick_files()
    } else {
        dialog.set_title(crate::tr!("选择插件文件夹", "Choose plugin folders")).blocking_pick_folders()
    };
    let paths = picked.unwrap_or_default().into_iter().filter_map(|f| f.into_path().ok()).collect();
    let results = import_many(&state, paths, send_progress(&on_progress));
    after_import(&app, &results);
    Ok(results)
}

#[tauri::command]
fn set_plugin_enabled(app: AppHandle, state: tauri::State<AppState>, id: String, enabled: bool) -> Result<(), String> {
    if id == settings::SYSTEM {
        return Err(crate::tr!("无法停用「系统」", "\"System\" can't be turned off"));
    }
    if !enabled {
        close_plugin_windows(&app, &id);
    }
    let file_search = id == everything::PLUGIN;
    let is_phone = id == phone::PLUGIN;
    {
        let mut s = state.settings.lock().unwrap();
        s.disabled_plugins.retain(|p| p != &id);
        if !enabled {
            s.disabled_plugins.push(id);
        }
    }
    // 停用的插件不占着快捷键，重新启用再设置上
    shortcuts::apply(&app);
    let saved = state.save_settings();
    if file_search {
        sync_file_search(&app);
    }
    if is_phone {
        sync_phone(&app);
    }
    saved
}

/// 删除插件（设置页已经在删除按钮旁的确认气泡里问过了）
#[tauri::command]
async fn remove_plugin(app: AppHandle, state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    if state.builtin_ids().contains(&id) {
        return Err(crate::tr!("内置插件不能删除，只能停用", "Built-in plugins can't be removed, only turned off"));
    }
    close_plugin_windows(&app, &id);
    plugins::remove(&id, &state.plugins_dir)?;
    // 插件文件已经没了：数据删不掉、设置存不下也照样往下做完，最后再报错，不然列表里留着一个打不开的插件
    let forgotten = state.forget_plugin(&id);
    let dir = state.plugins_dir.clone();
    std::thread::spawn(move || plugins::empty_trash(&dir));
    #[cfg(windows)]
    clear_plugin_storage(&app, &id);
    crate::log!(Info, "删除插件 {id}：{forgotten:?}");
    shortcuts::apply(&app);
    forgotten
}

/// 删插件时清掉它网页的浏览器存储（localStorage、IndexedDB 等），同 id 再装是干净的。
/// 每个插件一个源（见 protocol.rs）；WebView2 没有按源清的正式接口，用 Chromium 调试协议。
/// 插件页面总是嵌在本软件页面（tauri.localhost）里的跨站 iframe，Chromium 把这种存储按「嵌在哪个站点里」另存
/// （存储分区，键是「插件源/^0顶层站点」，https://developers.google.com/privacy-sandbox/cookies/storage-partitioning ），
/// 所以按这个键清；按源清（Storage.clearDataForOrigin）清不到（test_23 试过）。各窗口共用一份浏览数据，借常驻的面板发
#[cfg(windows)]
fn clear_plugin_storage(app: &AppHandle, id: &str) {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::HSTRING;
    let Some(panel) = app.get_webview_window(panel::LABEL) else {
        return;
    };
    let top = panel.url().map(|u| u.origin().ascii_serialization()).unwrap_or_default();
    let params = json!({ "storageKey": format!("http://plugin.{id}.localhost/^0{top}"), "storageTypes": "all" }).to_string();
    let id = id.to_string();
    let _ = panel.with_webview(move |w| {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |r, _| {
            match r {
                Ok(()) => crate::log!(Info, "已清掉插件 {id} 的浏览器存储"),
                Err(e) => crate::log!(Warn, "清插件 {id} 的浏览器存储失败：{e}"),
            }
            Ok(())
        }));
        let r = unsafe {
            w.controller().CoreWebView2().and_then(|core| {
                core.CallDevToolsProtocolMethod(&HSTRING::from("Storage.clearDataForStorageKey"), &HSTRING::from(params), &done)
            })
        };
        if let Err(e) = r {
            crate::log!(Warn, "清插件浏览器存储失败：{e}");
        }
    });
}

#[tauri::command]
fn plugin_settings(state: tauri::State<AppState>, id: String) -> Result<BTreeMap<String, String>, String> {
    let m = state.manifest(&id)?;
    Ok(m.settings_with_defaults(state.settings.lock().unwrap().plugin_settings.get(&id)))
}

/// 打开插件的设置窗口（设置窗口插件列表的「设置」、面板和独立窗口标题栏上的齿轮）
#[tauri::command]
fn open_plugin_settings(app: AppHandle, state: tauri::State<AppState>, id: String) -> Result<(), String> {
    plugin_settings_window::open(&app, &state.manifest(&id)?);
    Ok(())
}

/// 插件被删除、停用、重新导入时：它的独立窗口和设置窗口都关掉（文件换了或没了，留着的窗口就是坏的）
fn close_plugin_windows(app: &AppHandle, id: &str) {
    plugin_window::close(app, id);
    plugin_settings_window::close(app, id);
}

/// 只保存插件在 plugin.json 里声明过的设置项（可以加多个的组里，副本的项是原名#n）
#[tauri::command]
fn save_plugin_settings(
    app: AppHandle,
    state: tauri::State<AppState>,
    id: String,
    mut values: BTreeMap<String, String>,
) -> Result<(), String> {
    let m = state.manifest(&id)?;
    values.retain(|k, _| m.declares(k).is_some());
    m.check_single_lines(&values)?;
    let file_search = id == everything::PLUGIN;
    let is_phone = id == phone::PLUGIN;
    state.settings.lock().unwrap().plugin_settings.insert(id, values);
    let saved = state.save_settings();
    // 文件搜索的排除、搜索选项：马上交给后台的 Everything（排除这类改了会重启它）
    if file_search {
        sync_file_search(&app);
    }
    // 手机互传的开关、端口、设备名、密钥、保存文件夹：马上按新设置开、关或重开服务
    if is_phone {
        sync_phone(&app);
    }
    saved
}

/// 插件设置表单里 folder 类型的「选择…」：在设置窗口上弹系统的选文件夹对话框，返回选中的路径；取消返回 null
#[tauri::command]
async fn pick_folder(window: tauri::WebviewWindow, title: String) -> Result<Option<String>, String> {
    let picked = window.dialog().file().set_parent(&window).set_title(title).blocking_pick_folder();
    Ok(picked.and_then(|f| f.into_path().ok()).map(|p| p.to_string_lossy().into_owned()))
}

/// 改快捷键出错时给设置页的信息；occupied = 被别的软件占用，设置页据此显示「强制接管」按钮
#[derive(Serialize)]
struct ShortcutError {
    message: String,
    occupied: bool,
}

impl From<String> for ShortcutError {
    fn from(message: String) -> Self {
        ShortcutError { message, occupied: false }
    }
}

/// 改快捷键的统一做法：先查重 → 改设置 → 重新设置全部快捷键；新快捷键设置不上就退回旧设置
fn change_shortcuts(
    app: &AppHandle,
    target: &str,
    replacing: Option<&str>,
    force: bool,
    edit: impl FnOnce(&mut Settings, String),
) -> Result<String, ShortcutError> {
    let state = app.state::<AppState>();
    let canonical = shortcuts::canonical(target)?;
    let old = state.settings.lock().unwrap().clone();
    let taken = old
        .keyboard_trigger()
        .into_iter()
        .chain(old.plugin_shortcuts.iter().map(|p| p.shortcut.as_str()))
        .filter(|s| Some(*s) != replacing)
        .any(|s| shortcuts::canonical(s).ok().as_deref() == Some(canonical.as_str()));
    if taken {
        return Err(crate::tr!("此快捷键已在 Pluckr 中使用", "This shortcut is already used in Pluckr").into());
    }
    {
        let mut s = state.settings.lock().unwrap();
        edit(&mut s, canonical.clone());
        if force && !s.forced_shortcuts.contains(&canonical) {
            s.forced_shortcuts.push(canonical.clone());
        }
        s.prune_forced();
    }
    apply_or_rollback(app, old, &canonical)?;
    crate::log!(Info, "快捷键改为 {canonical}（强制接管 {force}）");
    Ok(canonical)
}

/// 设置已经改好：按新设置装快捷键，key 装不上就把快捷键这几项退回 old 再装一遍；装上了才存盘。改快捷键的命令都走这里
fn apply_or_rollback(app: &AppHandle, old: Settings, key: &str) -> Result<(), ShortcutError> {
    let state = app.state::<AppState>();
    if let Some(f) = shortcuts::apply(app).into_iter().find(|f| f.shortcut == key) {
        crate::log!(Warn, "快捷键 {key} 装不上，退回原设置：{}", f.reason);
        state.settings.lock().unwrap().restore_shortcuts(old);
        shortcuts::apply(app);
        return Err(ShortcutError { message: f.reason, occupied: f.occupied });
    }
    Ok(state.save_settings()?)
}

/// 改面板唤起键：鼠标侧键（settings::MOUSE_BACK / MOUSE_FORWARD）、空（不用，只从托盘打开）或键盘快捷键。
/// 只有一个唤起键，换成哪种另一种就自动不再生效（鼠标钩子、键盘快捷键都在 shortcuts::apply 里按设置装卸）
#[tauri::command]
fn set_panel_trigger(app: AppHandle, trigger: String, force: bool) -> Result<String, ShortcutError> {
    let state = app.state::<AppState>();
    let old = state.settings.lock().unwrap().clone();
    if [settings::MOUSE_BACK, settings::MOUSE_FORWARD, ""].contains(&trigger.as_str()) {
        {
            let mut s = state.settings.lock().unwrap();
            s.panel_trigger = trigger.clone();
            s.prune_forced();
        }
        apply_or_rollback(&app, old, &trigger)?;
        crate::log!(Info, "面板唤起键改为 {trigger:?}");
        return Ok(trigger);
    }
    change_shortcuts(&app, &trigger, Some(&old.panel_trigger), force, |s, canonical| s.panel_trigger = canonical)
}

/// 「划词后直接显示结果」总开关
#[tauri::command]
fn set_auto_run(state: tauri::State<AppState>, on: bool) -> Result<(), String> {
    crate::log!(Info, "划词后直接显示结果：{on}");
    state.settings.lock().unwrap().auto_run = on;
    state.save_settings()
}

#[tauri::command]
fn add_plugin_shortcut(
    app: AppHandle,
    shortcut: String,
    plugin: String,
    code: String,
    force: bool,
) -> Result<String, ShortcutError> {
    let state = app.state::<AppState>();
    if state.find_feature(&plugin, &code).is_none() {
        return Err(crate::tr!("未找到功能，插件可能已停用：{plugin}/{code}", "Feature not found. The plugin may be turned off: {plugin}/{code}").into());
    }
    change_shortcuts(&app, &shortcut, None, force, |s, canonical| {
        s.plugin_shortcuts.push(PluginShortcut { shortcut: canonical, plugin, code });
    })
}

/// 打开 / 关掉某个快捷键的「强制接管」；shortcut 是设置里存的统一写法
#[tauri::command]
fn set_shortcut_forced(app: AppHandle, shortcut: String, forced: bool) -> Result<(), ShortcutError> {
    let state = app.state::<AppState>();
    let old = state.settings.lock().unwrap().clone();
    {
        let mut s = state.settings.lock().unwrap();
        s.forced_shortcuts.retain(|f| f != &shortcut);
        if forced {
            s.forced_shortcuts.push(shortcut.clone());
        }
        s.prune_forced();
    }
    apply_or_rollback(&app, old, &shortcut)
}

#[tauri::command]
fn remove_plugin_shortcut(app: AppHandle, state: tauri::State<AppState>, shortcut: String) -> Result<(), String> {
    {
        let mut s = state.settings.lock().unwrap();
        s.plugin_shortcuts.retain(|p| p.shortcut != shortcut);
        s.prune_forced();
    }
    shortcuts::apply(&app);
    state.save_settings()
}

/// 开始录入快捷键：先停用全部快捷键，再装键盘钩子（结果走 shortcut-recorded 事件）。
/// 网页自己也一直听按键当后备；钩子装不上时返回原因给设置页显示。
#[tauri::command]
fn start_recording(app: AppHandle) -> Result<(), String> {
    crate::log!(Debug, "设置页请求开始录入");
    shortcuts::pause(&app);
    #[cfg(windows)]
    {
        keyboard_hook::start_recording()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

#[tauri::command]
fn set_log_level(state: tauri::State<AppState>, level: log::Level) -> Result<(), String> {
    crate::log!(Info, "日志级别改为 {level:?}");
    log::set_level(level);
    state.settings.lock().unwrap().log_level = level;
    state.save_settings()
}

#[tauri::command]
fn set_ignore_fullscreen(app: AppHandle, state: tauri::State<AppState>, on: bool) -> Result<(), String> {
    state.settings.lock().unwrap().ignore_fullscreen = on;
    shortcuts::apply(&app);
    state.save_settings()
}

/// 滚动模式的速度：下次进入滚动模式时生效
#[tauri::command]
fn set_scroll_speed(state: tauri::State<AppState>, speed: settings::ScrollSpeed) -> Result<(), String> {
    state.settings.lock().unwrap().scroll_speed = speed;
    state.save_settings()
}

/// 「在这些程序里不生效」：apps 是用户填的一行一个程序名，整理后存下并马上生效
#[tauri::command]
fn set_excluded_apps(app: AppHandle, state: tauri::State<AppState>, apps: Vec<String>) -> Result<(), String> {
    state.settings.lock().unwrap().excluded_apps = settings::normalize_apps(&apps);
    shortcuts::apply(&app);
    state.save_settings()
}

/// 改显示比例：开着的窗口马上跟着变；设置窗口的最小大小跟着放大，比新的最小还小就撑开
#[tauri::command]
fn set_zoom(app: AppHandle, state: tauri::State<AppState>, percent: u16) -> Result<(), String> {
    if !settings::ZOOMS.contains(&percent) {
        return Err(crate::tr!("缩放 {percent}% 不在可选范围内", "Scale {percent}% isn't a valid option"));
    }
    crate::log!(Info, "显示比例改为 {percent}%");
    state.settings.lock().unwrap().zoom = percent;
    let z = state.zoom();
    for w in app.webview_windows().values() {
        let _ = w.set_zoom(z);
    }
    if let Some(w) = app.get_webview_window(SETTINGS_LABEL) {
        let (min_w, min_h) = (SETTINGS_MIN.0 * z, SETTINGS_MIN.1 * z);
        let _ = w.set_min_size(Some(tauri::LogicalSize::new(min_w, min_h)));
        if let (Ok(size), Ok(scale)) = (w.inner_size(), w.scale_factor()) {
            let now = size.to_logical::<f64>(scale);
            if now.width < min_w || now.height < min_h {
                let _ = w.set_size(tauri::LogicalSize::new(now.width.max(min_w), now.height.max(min_h)));
            }
        }
    }
    state.save_settings()
}

#[tauri::command]
fn set_theme(app: AppHandle, state: tauri::State<AppState>, theme: Theme) -> Result<(), String> {
    crate::log!(Info, "深浅色改为 {theme:?}");
    apply_theme(&app, theme);
    state.settings.lock().unwrap().theme = theme;
    state.save_settings()
}

/// 当前界面语言 "zh" / "en"：每个页面挂载前先取一次（src/i18n.svelte.js）
#[tauri::command]
fn get_language() -> &'static str {
    i18n::lang()
}

/// 换界面语言，马上生效：托盘菜单换字、插件重新读一遍（名字、功能名换成新语言）、设置窗口标题换掉，
/// 再通知所有窗口（基座页面当场换字；已经打开的插件页面下次打开才换）
#[tauri::command]
fn set_language(app: AppHandle, state: tauri::State<AppState>, lang: String) -> Result<(), String> {
    if !i18n::known(&lang) {
        return Err(format!("unknown language: {lang}"));
    }
    crate::log!(Info, "界面语言改为 {lang}");
    i18n::set(&lang);
    state.settings.lock().unwrap().language = lang.clone();
    state.reload_plugins();
    if let Some(items) = app.try_state::<TrayItems>() {
        items.retext();
    }
    if let Some(w) = app.get_webview_window(SETTINGS_LABEL) {
        let _ = w.set_title(&crate::tr!("Pluckr 设置", "Pluckr Settings"));
    }
    let _ = app.emit("language-changed", &lang);
    state.save_settings()
}

/// 固定浅色 / 深色时整个程序（窗口标题栏、网页，含插件 iframe）都切过去；跟随系统 = None。
/// 网页里的颜色跟着 prefers-color-scheme 走（src/theme.css），Tauri 改的正是 WebView2 的这个偏好
fn apply_theme(app: &AppHandle, theme: Theme) {
    app.set_theme(match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    });
}

/// 用系统默认程序打开文件夹、网址，或启动程序（宿主接口 openPath）。Windows 上见 shell_open
/// （以管理员身份运行时，打开的浏览器、文件夹、程序仍是普通权限）
fn system_open(target: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    #[cfg(windows)]
    {
        shell_open::open(target.as_ref());
        Ok(())
    }
    #[cfg(not(windows))]
    std::process::Command::new("xdg-open").arg(target).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_log_dir(app: AppHandle) -> Result<(), String> {
    system_open(log::log_dir(&app.path().app_data_dir().map_err(|e| e.to_string())?))
}

/// 网页（面板、设置窗口）里的出错也写进同一个日志
#[tauri::command]
fn log_frontend(window: tauri::WebviewWindow, level: log::Level, message: String) {
    if log::enabled(level) {
        log::write(level, &format!("page:{}", window.label()), &message);
    }
}

#[tauri::command]
fn stop_recording(app: AppHandle) {
    #[cfg(windows)]
    keyboard_hook::stop_recording();
    shortcuts::apply(&app);
}

#[tauri::command]
async fn set_autostart(state: tauri::State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let use_task = state.autostart_uses_task();
    let r = autostart::set(enabled, use_task);
    crate::log!(Info, "设置开机自启 {enabled}（任务计划 {use_task}）：{r:?}");
    r
}

/// 改「以管理员身份运行」：重启后生效；开机自启开着的话，顺带换成对应的方式
#[tauri::command]
async fn set_run_as_admin(state: tauri::State<'_, AppState>, enabled: bool) -> Result<(), String> {
    crate::log!(Info, "设置：以管理员身份运行 {enabled}");
    state.settings.lock().unwrap().run_as_admin = enabled;
    state.save_settings()?;
    if cfg!(windows) && autostart::is_enabled() {
        autostart::set(true, state.autostart_uses_task())?;
    }
    Ok(())
}

#[tauri::command]
fn restart_app(app: AppHandle, state: tauri::State<AppState>) -> Result<(), String> {
    #[cfg(windows)]
    {
        elevation::spawn_restart(state.settings.lock().unwrap().run_as_admin)?;
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = state;
        app.restart()
    }
}

#[tauri::command]
fn open_data_dir(app: AppHandle) -> Result<(), String> {
    system_open(app.path().app_data_dir().map_err(|e| e.to_string())?)
}

// ───────────── 窗口 ─────────────

pub(crate) fn is_foreground(window: &tauri::Window) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        window.hwnd().is_ok_and(|h| unsafe { GetForegroundWindow() } == h)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        false
    }
}

/// 日志用：现在前台窗口的类名（只是窗口种类，如 Progman = 桌面，不含窗口内容）
fn foreground_class() -> String {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
        let mut buf = [0u16; 64];
        let n = GetClassNameW(GetForegroundWindow(), &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
    #[cfg(not(windows))]
    String::new()
}

/// 快捷键按下后的统一入口（系统注册的和键盘钩子强制接管的都走这里）
pub(crate) fn run_shortcut(app: &AppHandle, id: u32) {
    let Some(action) = shortcuts::action_for(app, id) else {
        return;
    };
    // 暂停了、「全屏时忽略本软件」开着且全屏程序在前台（同 Flow Launcher 的选项）、前台程序在排除名单里：唤起键和插件功能快捷键都不响应
    #[cfg(windows)]
    if let Some(why) = mouse_hook::ignoring() {
        crate::log!(Info, "{why}，快捷键不响应（{action:?}）");
        return;
    }
    // 滚动模式直接切换，不经过面板（不用等面板网页）；按了别的快捷键先退出滚动模式（不然指针动不了）
    let is_scroll = matches!(&action, Action::Feature { plugin, code } if plugin == settings::SYSTEM && code == scroll::CODE);
    if !is_scroll {
        scroll::stop("按了别的快捷键");
    }
    match action {
        _ if is_scroll => scroll::toggle(app),
        Action::Panel => panel::request(true),
        Action::Feature { plugin, code } => open_feature(app, &plugin, &code),
    }
}

/// 托盘菜单里的「暂停」：打了勾时唤起键、插件功能快捷键都不响应（见 mouse_hook::ignoring）。不存，重启后恢复
static PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg_attr(not(windows), allow(dead_code))] // 只有 Windows 上的钩子问
pub(crate) fn paused() -> bool {
    PAUSED.load(std::sync::atomic::Ordering::Relaxed)
}

/// 插件功能快捷键：在鼠标处打开面板并直接进入那个功能（插件开着独立窗口就拿到前面；
/// 不显示页面的功能（mainHide，如打开设置）面板不弹出来，见 Panel.svelte）
fn open_feature(app: &AppHandle, plugin: &str, code: &str) {
    let state = app.state::<AppState>();
    let hit = state.find_feature(plugin, code);
    if let Some(hit) = hit {
        // 已经开成独立窗口的插件直接拿到前面
        let enter = plugin_window::Enter {
            code: code.into(),
            text: String::new(),
            kind: hit.kind.into(),
            files: Vec::new(),
            state: None,
        };
        if !plugin_window::focus(app, plugin, &enter) {
            panel::open(app, Default::default(), Some(hit));
        }
    }
}

/// 设置窗口用到才建，关掉就销毁。tab = 打开到哪一页（设置页的 TABS），None = 第一页 / 不换页。
/// 不要系统标题栏，标题栏由网页画；窗口透明只为了圆角（Windows 10 不给窗口画圆角），不画阴影，
/// 看得见的边就是窗口的边，拉大小按在边上
/// 在 Windows 上从同步命令 / 事件处理函数里直接建窗口会卡死（WebView2 的限制），所以换个线程建
fn show_settings(app: &AppHandle, tab: Option<&str>) {
    crate::log!(Debug, "打开设置窗口");
    if let Some(w) = app.get_webview_window(SETTINGS_LABEL) {
        if let Some(tab) = tab {
            let _ = w.emit("settings-tab", tab);
        }
        let _ = w.unminimize();
        let _ = w.show();
        crate::foreground::bring_to_front(&w);
        return;
    }
    let app = app.clone();
    let url = format!("settings.html{}", tab.map(|t| format!("#{t}")).unwrap_or_default());
    // 默认和最小大小随显示比例放大（页面整页缩放了，窗口不跟着大就挤）
    let z = app.state::<AppState>().zoom();
    std::thread::spawn(move || {
        let w = WebviewWindowBuilder::new(&app, SETTINGS_LABEL, WebviewUrl::App(url.into()))
            .title(crate::tr!("Pluckr 设置", "Pluckr Settings"))
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .inner_size(760.0 * z, 540.0 * z)
            .min_inner_size(SETTINGS_MIN.0 * z, SETTINGS_MIN.1 * z)
            .center()
            .build();
        // 建好就设显示比例，页面一出来就是这个大小（页面加载完成时 on_page_load 还会再设一次）
        match w {
            Ok(w) => {
                let _ = w.set_zoom(z);
            }
            Err(e) => crate::log!(Error, "建设置窗口失败：{e}"),
        }
    });
}

const TRAY: &str = "main";

/// 托盘菜单的几项：换语言时换字（set_language）
struct TrayItems {
    panel: MenuItem<tauri::Wry>,
    pause: CheckMenuItem<tauri::Wry>,
    settings: MenuItem<tauri::Wry>,
    import: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

impl TrayItems {
    fn retext(&self) {
        let _ = self.panel.set_text(crate::tr!("打开面板", "Open panel"));
        let _ = self.pause.set_text(crate::tr!("暂停", "Pause"));
        let _ = self.settings.set_text(crate::tr!("设置", "Settings"));
        let _ = self.import.set_text(crate::tr!("导入插件…", "Import plugins…"));
        let _ = self.quit.set_text(crate::tr!("退出", "Exit"));
        if let Some(tray) = self.panel.app_handle().tray_by_id(TRAY) {
            let _ = tray.set_tooltip(Some(tray_tip(paused())));
        }
    }
}

fn tray_tip(paused: bool) -> String {
    if paused { crate::tr!("Pluckr（已暂停）", "Pluckr (paused)") } else { "Pluckr".into() }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    // 字在 TrayItems::retext 里填（一份文字，换语言时也用它）
    let panel = MenuItem::with_id(app, "panel", "", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "", true, None::<&str>)?;
    let import = MenuItem::with_id(app, "import", "", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "", true, None::<&str>)?;
    // 暂停：打勾 = 唤起键、插件功能快捷键都不响应（托盘的「打开面板」和左键点图标照常能用）
    let pause = CheckMenuItem::with_id(app, "pause", "", true, false, None::<&str>)?;
    let menu = Menu::with_items(app, &[&panel, &pause, &settings, &import, &quit])?;
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("Pluckr")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                panel::open(tray.app_handle(), Default::default(), None);
            }
        })
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "panel" => panel::open(app, Default::default(), None),
            "pause" => {
                // 自己记状态、自己打勾（不依赖菜单点了以后会不会自动换勾），鼠标停在图标上也看得出暂停着
                let on = !PAUSED.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                crate::log!(Info, "托盘：{}", if on { "暂停" } else { "恢复" });
                if let Some(items) = app.try_state::<TrayItems>() {
                    let _ = items.pause.set_checked(on);
                }
                if let Some(tray) = app.tray_by_id(TRAY) {
                    let _ = tray.set_tooltip(Some(tray_tip(on)));
                }
            }
            // 导入按钮（文件夹 / zip）都在设置窗口的「插件」页
            "settings" => show_settings(app, None),
            "import" => show_settings(app, Some("plugins")),
            "quit" => app.exit(0),
            _ => {}
        });
    // 托盘用单独的图（按屏幕缩放挑），不用窗口图标：窗口图标是大图，Windows 缩成托盘大小会糊
    tray = tray.icon(tray_icon::current());
    tray.build(app)?;
    let items = TrayItems { panel, pause, settings, import, quit };
    items.retext();
    app.manage(items);
    Ok(())
}

/// 第一次运行默认打开开机自启；之后以用户的选择为准。已打开时顺手刷新程序路径和方式
/// （重装到别处、改了「以管理员身份运行」都能对上）。要问任务计划程序，放到后台线程，不拖慢启动
#[cfg(windows)]
fn init_autostart(app: AppHandle) {
    if cfg!(debug_assertions) {
        return; // 开发版不往系统里写
    }
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let first = !state.settings.lock().unwrap().autostart_initialized;
        if first || autostart::is_enabled() {
            let use_task = state.autostart_uses_task();
            let r = autostart::set(true, use_task);
            crate::log!(Info, "启动时刷新开机自启（第一次运行 {first}，任务计划 {use_task}）：{r:?}");
        } else {
            crate::log!(Info, "开机自启是关着的");
        }
        if first {
            state.settings.lock().unwrap().autostart_initialized = true;
            let _ = state.save_settings();
        }
    });
}

pub fn run() {
    let context = tauri::generate_context!();
    // 和 Tauri 的 app_data_dir 一致：Windows 上 %APPDATA%\<identifier>。Tauri 起来之前就要读设置、开日志
    let id = context.config().identifier.clone();
    let base = if cfg!(windows) { std::env::var_os("APPDATA") } else { std::env::var_os("XDG_DATA_HOME") }
        .map(PathBuf::from)
        .map(|d| d.join(&id));
    // 读不了就先按默认值，不写回；setup 里会再读一次
    let early = base.as_ref().map_or_else(|| Ok(Settings::default()), |b| settings::load(&b.join("settings.json")));
    let early_error = early.as_ref().err().cloned();
    let early = early.unwrap_or_default();
    i18n::init(&early.language);
    if let Some(b) = &base {
        log::init(b, early.log_level);
    }
    crate::log!(
        Info,
        "===== 启动 Pluckr {}，管理员 {}，参数 {:?}",
        context.package_info().version,
        elevated(),
        std::env::args().skip(1).collect::<Vec<_>>()
    );
    if let Some(e) = early_error {
        crate::log!(Warn, "第一次读设置失败，先按默认值：{e}");
    }
    #[cfg(windows)]
    if elevation::early_exit(&id, early.run_as_admin) {
        log::flush();
        return;
    }
    tauri::Builder::default()
        // 必须第一个注册：再次启动时只在鼠标处打开已有的面板
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| panel::open(app, Default::default(), None)))
        // 不让窗口库登记原始键盘鼠标输入（本软件不用）：同一进程登记了原始键盘输入，自己窗口在前台时
        // Windows 会跳过本进程的低级键盘钩子，快捷键录入就收不到按键。顺带省掉前台时每次鼠标移动的处理
        .device_event_filter(tauri::DeviceEventFilter::Always)
        // 显示比例：每个窗口页面加载完成（NavigationCompleted）时设一次。用户自己缩放的一导航就回到默认（微软文档 ZoomFactor、
        // WebView2Feedback #3459），宿主设的会成为默认值；建窗口时也先设一次（show_settings、plugin_window），这里兜底。
        // 本软件的页面加载后不再导航，插件 iframe 的导航不触发这里
        .on_page_load(|webview, payload| {
            // 浏览器快捷键、右键菜单（webview_defaults.rs）：开始加载就关，页面一出来 F5 就不灵
            #[cfg(windows)]
            if payload.event() == tauri::webview::PageLoadEvent::Started {
                webview_defaults::apply(webview);
            }
            if payload.event() == tauri::webview::PageLoadEvent::Finished
                && let Some(state) = webview.try_state::<AppState>()
            {
                let _ = webview.set_zoom(state.zoom());
            }
        })
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        // 只有设置窗口记住大小、位置、是否最大化（Tauri 官方插件，存在数据文件夹的 .window-state.json）。
        // 面板每次在鼠标旁出现；插件独立窗口照面板里的大小分离出来、不记（面板里和分离后大小统一）
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_filter(|label| label == SETTINGS_LABEL)
                .with_state_flags(WINDOW_STATE)
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        run_shortcut(app, shortcut.id());
                    }
                })
                .build(),
        )
        // 读插件文件放在后台线程，不卡界面（翻译插件的词典文件也走这里）
        .register_asynchronous_uri_scheme_protocol("plugin", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let state = app.state::<AppState>();
                responder.respond(protocol::serve(|id| state.plugin_dir(id), &state.data_dir, &request))
            });
        })
        // 本机应用的图标（apps.rs）：地址 appicon://localhost/<百分号编码的解析名>，Windows 上是 http://appicon.localhost/…
        // （网页里用 convertFileSrc 拼，见 src/FeatureIcon.svelte）。取图标要调系统接口，放在后台线程
        .register_asynchronous_uri_scheme_protocol("appicon", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let id = protocol::percent_decode(request.uri().path().trim_start_matches('/'));
                let response = match app.state::<AppState>().apps.icon(&id) {
                    Some(png) => tauri::http::Response::builder().header("Content-Type", "image/png").body(png),
                    None => tauri::http::Response::builder().status(404).body(Vec::new()),
                };
                responder.respond(response.unwrap())
            });
        })
        // 文件搜索结果的图标（everything.rs）：地址 fileicon://localhost/<百分号编码的路径>，Windows 上是 http://fileicon.localhost/…
        // （面板用 src/FeatureIcon.svelte 拼，插件页面用 helper.fileSearch.iconUrl）
        .register_asynchronous_uri_scheme_protocol("fileicon", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let path = protocol::percent_decode(request.uri().path().trim_start_matches('/'));
                let response = match app.state::<AppState>().file_search.icon(&path) {
                    Some(png) => tauri::http::Response::builder().header("Content-Type", "image/png").body(png),
                    None => tauri::http::Response::builder().status(404).body(Vec::new()),
                };
                responder.respond(response.unwrap())
            });
        })
        .invoke_handler(tauri::generate_handler![
            search_plugins,
            open_app,
            open_file_hit,
            count_launch,
            host_call,
            host_fetch,
            host_fetch_stream,
            panel_layout,
            panel_hide,
            focus_plugin_window,
            open_plugin_window,
            panel_features,
            pin_feature,
            unpin_feature,
            reorder_pins,
            reorder_text_features,
            overview,
            import_plugins,
            pick_and_import,
            set_plugin_enabled,
            remove_plugin,
            plugin_settings,
            save_plugin_settings,
            pick_folder,
            open_plugin_settings,
            set_panel_trigger,
            set_auto_run,
            set_ignore_fullscreen,
            set_scroll_speed,
            set_excluded_apps,
            set_zoom,
            add_plugin_shortcut,
            set_shortcut_forced,
            remove_plugin_shortcut,
            start_recording,
            stop_recording,
            set_log_level,
            set_theme,
            set_language,
            get_language,
            open_log_dir,
            log_frontend,
            set_autostart,
            set_run_as_admin,
            restart_app,
            open_data_dir,
        ])
        .on_window_event(|window, event| {
            if window.label() != panel::LABEL {
                // 官方插件只在软件正常退出时写文件；设置窗口一关就写一次，软件被直接结束（如关机）也不丢
                if window.label() == SETTINGS_LABEL && matches!(event, WindowEvent::Destroyed) {
                    let _ = window.app_handle().save_window_state(WINDOW_STATE);
                }
                return;
            }
            match event {
                // 窗口不在前台了（点别处、Esc、再按唤起键、插件让它藏）就藏起来，并让网页清空。
                // 网页失焦但窗口仍在前台（例如焦点进了插件页面）不算，
                // 和 Flow Launcher、PowerToys Run 一样只认「窗口被切到后台」
                WindowEvent::Focused(focused) => {
                    let fg = is_foreground(window);
                    crate::log!(Debug, "面板焦点 {focused}，仍是前台窗口 {fg}，前台窗口类 {}", foreground_class());
                    if *focused || fg || panel::dialog_open() {
                        return;
                    }
                    panel::hide(window.app_handle());
                }
                // 面板只藏不关，免得程序跟着退出
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                    shadow::hide(window.app_handle());
                }
                // 用户拖着面板（打开插件后）走：投影跟过去
                WindowEvent::Moved(_) => shadow::follow(window.app_handle()),
                _ => {}
            }
        })
        .setup(|app| {
            let base = app.path().app_data_dir()?;
            let (plugins_dir, data_dir) = (base.join("plugins"), base.join("data"));
            std::fs::create_dir_all(&plugins_dir)?;
            std::fs::create_dir_all(&data_dir)?;
            let settings_path = base.join("settings.json");
            let loaded = settings::load(&settings_path);
            let settings_readable = loaded.is_ok();
            let mut s = loaded.unwrap_or_else(|e| {
                crate::log!(Error, "读设置失败，这次按默认值运行、不保存设置：{e}");
                Settings::default()
            });
            // 第一次没读到、这次读到了：语言和日志级别换成用户存的，不然下面会把按系统定的语言写回去
            if settings_readable {
                log::set_level(s.log_level);
                if i18n::known(&s.language) {
                    i18n::set(&s.language);
                }
            }
            // 界面语言启动时已经定了（i18n::init）；设置里还没有（新装、旧版本升上来）就写进去，下面存一次
            let detected = s.language != i18n::lang();
            if detected {
                crate::log!(Info, "按系统定界面语言：{}", i18n::lang());
                s.language = i18n::lang().into();
            }
            apply_theme(app.handle(), s.theme);
            let resources = app.path().resource_dir()?;
            let builtin_dir = resources.join("builtin-plugins");
            plugins::restore_interrupted(&plugins_dir);
            // 以前导入过、现在随软件自带的插件：数据文件夹里那份旧的清掉（后台删，不拖慢启动）
            if plugins::retire_shadowed(&builtin_dir, &plugins_dir) > 0 {
                let dir = plugins_dir.clone();
                std::thread::spawn(move || plugins::empty_trash(&dir));
            }
            app.manage(AppState {
                plugins: Mutex::new(plugins::load_all(&builtin_dir, &plugins_dir, &s.plugin_features)),
                builtin_dir,
                plugins_dir,
                data_dir,
                settings_path,
                settings_readable,
                settings: Mutex::new(s),
                shortcut_actions: Mutex::new(HashMap::new()),
                apps: apps::Apps::new(base.join("apps")),
                // 随安装包带的 Everything（tauri.windows.conf.json 映射到安装目录 everything/）
                file_search: everything::Engine::new(resources.join("everything").join("everything.exe"), base.join("everything"), {
                    let app = app.handle().clone();
                    Box::new(move || sync_file_search(&app))
                }),
                // 安卓 App 的安装包（GET /app 给手机下载）：源文件 src-tauri/phone/pluckr.apk（android/build.sh 生成），打包时映射到 phone/（tauri.conf.json）
                phone: phone::Engine::new(std::sync::Arc::new(phone::AppHost(app.handle().clone())), resources.join("phone").join("pluckr.apk")),
            });
            init_file_search(&app.state::<AppState>());
            sync_file_search(app.handle());
            {
                let app = app.handle().clone();
                std::thread::spawn(move || app.state::<AppState>().file_search.prune_icons());
            }
            // 不知道用户关没关手机互传，就先不监听端口
            if settings_readable {
                sync_phone(app.handle());
            }
            // 本机地址变了（连上 Wi-Fi、换网、睡眠唤醒）就按新地址重新宣告电脑名；系统通知，不轮询
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                lan::watch(move || handle.state::<AppState>().phone.refresh_network());
            }
            shadow::prepare(app.handle());
            // 唤起键（快捷键、鼠标钩子）在下面的 shortcuts::apply 里设置，处理线程要先起来
            panel::start(app.handle().clone());
            #[cfg(windows)]
            keyboard_hook::start(app.handle().clone());
            let errors = shortcuts::apply(app.handle());
            if !errors.is_empty() {
                let list: Vec<String> =
                    errors.into_iter().map(|f| format!("{}：{}", shortcuts::label(&f.shortcut), f.reason)).collect();
                app.dialog()
                    .message(crate::tr!("以下快捷键无法使用，可在「设置 → 快捷键」中更换：\n{}", "The following shortcuts can't be used. Change them in Settings → Shortcuts:\n{}", list.join("\n")))
                    .kind(MessageDialogKind::Warning)
                    .show(|_| {});
            }
            if !settings_readable {
                app.dialog()
                    .message(crate::tr!(
                        "无法读取设置文件，本次使用默认设置，更改不会保存。请关闭占用该文件的程序，然后重新启动 Pluckr。",
                        "Pluckr couldn't read its settings file. Default settings are in use and changes won't be saved. Close any program using the file, then restart Pluckr."
                    ))
                    .kind(MessageDialogKind::Warning)
                    .show(|_| {});
            }
            build_tray(app)?;
            if detected {
                let _ = app.state::<AppState>().save_settings();
            }
            // 读不到设置时「第一次运行」「以管理员身份运行」都不可信，不动系统里的开机自启
            #[cfg(windows)]
            if settings_readable {
                init_autostart(app.handle().clone());
            }
            Ok(())
        })
        .build(context)
        .expect("启动失败")
        .run(|app, event| {
            // 托盘「退出」、重启都走到这里：关掉后台的 Everything（我们自己的实例），让它存好索引
            if let tauri::RunEvent::Exit = event {
                app.state::<AppState>().file_search.shutdown();
                app.state::<AppState>().phone.shutdown();
                log::flush();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_hit(name: &str) -> Hit {
        apps::hit(&apps::App { id: format!("id-{name}"), name: name.into(), path: None })
    }

    fn feature_hit(label: &str, kind: &'static str) -> Hit {
        Hit { plugin_id: "p".into(), code: label.into(), kind, ..app_hit(label) }
    }

    fn labels(v: Vec<Hit>) -> Vec<String> {
        v.into_iter().map(|h| h.label).collect()
    }

    #[test]
    fn search_ranks_by_tier_then_launch_count_and_keeps_over_last() {
        let found = || {
            vec![
                (1, feature_hit("wxkw", "keyword")),
                (plugins::TIER_REGEX, feature_hit("计算", "regex")),
                (plugins::TIER_OVER, feature_hit("翻译", "over")),
                (2, app_hit("微信")),
                (2, app_hit("微信开发者工具")),
            ]
        };
        // 没打开过：关键字开头命中（1 档）在拼音命中的应用（2 档）前；正则、任意文字排在所有应用后
        assert_eq!(labels(rank_search(found(), &BTreeMap::new())), ["wxkw", "微信", "微信开发者工具", "计算", "翻译"]);
        // 同一档里打开多的在前；不同档不越过
        let counts = BTreeMap::from([(launch_key(apps::PLUGIN, "id-微信开发者工具"), 3), (launch_key("p", "翻译"), 9)]);
        assert_eq!(labels(rank_search(found(), &counts)), ["wxkw", "微信开发者工具", "微信", "计算", "翻译"]);
    }

    fn file(name: &str) -> everything::FileItem {
        everything::FileItem {
            path: format!(r"D:\docs\{name}"),
            name: name.into(),
            dir: r"D:\docs".into(),
            folder: false,
            size: Some(1),
            modified: None,
            highlight: name.into(),
            runnable: false,
        }
    }

    #[test]
    fn files_go_after_features_before_catch_all_with_show_all_row() {
        let found = || {
            vec![
                (plugins::TIER_REGEX, feature_hit("计算", "regex")),
                (plugins::TIER_OVER, feature_hit("翻译", "over")),
                (plugins::TIER_OVER, Hit { plugin_id: everything::PLUGIN.into(), ..feature_hit("搜索文件", "over") }),
                (2, app_hit("报告工具")),
            ]
        };
        let files = everything::Found { status: everything::Status::Ready, total: 8, items: vec![file("报告.docx"), file("报告.pdf")] };
        let mut with_files = found();
        merge_files(&mut with_files, &files);
        let marked: Vec<&str> = with_files.iter().filter(|(_, h)| h.show_all).map(|(_, h)| h.plugin_id.as_str()).collect();
        assert_eq!(marked, [everything::PLUGIN], "只有文件搜索那一条标成「显示所有结果」");
        // 先应用和功能、后文件（面板上功能是图标格，文件在下面）；「搜索文件」挪到文件后面，写上一共几个
        let counts = BTreeMap::from([(launch_key("p", "翻译"), 9), (launch_key(everything::PLUGIN, "搜索文件"), 9)]);
        let total = crate::tr!("显示所有结果（{}）", "Show all results ({})", 8);
        assert_eq!(labels(rank_search(with_files, &counts)), ["报告工具", "计算", "翻译", "报告.docx", "报告.pdf", total.as_str()]);
        // 对照：没有文件时什么都不动，「搜索文件」照旧和别的任意文字功能一起在最后
        let mut without = found();
        merge_files(&mut without, &everything::Found { items: Vec::new(), ..files });
        assert!(!without.iter().any(|(_, h)| h.show_all));
        assert_eq!(labels(rank_search(without, &BTreeMap::new())), ["报告工具", "计算", "翻译", "搜索文件"]);
    }

    #[test]
    fn files_in_panel_needs_plugin_enabled_and_checkbox() {
        let mut s = Settings::default();
        assert!(!files_in_panel(&s), "默认不勾");
        s.plugin_settings.insert(everything::PLUGIN.into(), BTreeMap::from([(everything::SHOW_IN_PANEL.into(), "true".into())]));
        assert!(files_in_panel(&s));
        s.disabled_plugins.push(everything::PLUGIN.into());
        assert!(!files_in_panel(&s), "插件停用了就不查");
        s.disabled_plugins.clear();
        s.plugin_settings.insert(everything::PLUGIN.into(), BTreeMap::from([(everything::SHOW_IN_PANEL.into(), "false".into())]));
        assert!(!files_in_panel(&s));
    }

    #[test]
    fn search_caps_apps_after_sorting_by_launch_count() {
        // 同一档的应用比上限多：最常打开的那个排在最后给出，也不能被截掉
        let mut found: Vec<(u8, Hit)> = (0..apps::MAX_RESULTS + 5).map(|i| (2, app_hit(&format!("a{i:02}")))).collect();
        found.push((plugins::TIER_OVER, feature_hit("翻译", "over")));
        let last = format!("a{:02}", apps::MAX_RESULTS + 4);
        let counts = BTreeMap::from([(launch_key(apps::PLUGIN, &format!("id-{last}")), 1)]);
        let out = rank_search(found, &counts);
        assert_eq!(out[0].label, last);
        assert_eq!(out.iter().filter(|h| h.plugin_id == apps::PLUGIN).count(), apps::MAX_RESULTS);
        assert_eq!(out.last().unwrap().label, "翻译", "功能不算在应用的上限里");
    }

    fn state_in(root: &std::path::Path) -> AppState {
        AppState {
            builtin_dir: root.join("builtin"),
            plugins_dir: root.join("plugins"),
            data_dir: root.to_path_buf(),
            settings_path: root.join("settings.json"),
            settings_readable: true,
            plugins: Mutex::default(),
            settings: Mutex::default(),
            shortcut_actions: Mutex::default(),
            apps: apps::Apps::new(root.join("apps")),
            file_search: everything::Engine::new(root.join("everything.exe"), root.join("everything"), Box::new(|| {})),
            phone: phone::Engine::new(std::sync::Arc::new(phone::fake::Fake::default()), root.join("phone.apk")),
        }
    }

    #[test]
    fn settings_that_could_not_be_read_are_never_written_back() {
        let root = std::env::temp_dir().join(format!("pluckr-unreadable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut state = state_in(&root);
        std::fs::write(&state.settings_path, "用户原来的").unwrap();
        // 启动时没读到：各个改设置的命令最后都走 save_settings，一律报错、文件不动
        state.settings_readable = false;
        state.settings.lock().unwrap().auto_run = false;
        assert!(state.save_settings().is_err());
        assert_eq!(std::fs::read_to_string(&state.settings_path).unwrap(), "用户原来的");
        // 对照：读到了就照常写
        state.settings_readable = true;
        state.save_settings().unwrap();
        assert!(!settings::load(&state.settings_path).unwrap().auto_run);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn removing_a_plugin_finishes_even_when_its_data_cannot_be_deleted() {
        let root = std::env::temp_dir().join(format!("pluckr-forget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let state = state_in(&root);
        let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
        import_many(&state, vec![examples.join("hello-plugin")], |_| {});
        assert!(state.plugin_dir("hello").is_some());
        state.settings.lock().unwrap().panel_pins.push(FeatureRef { plugin: "hello".into(), code: "x".into() });
        // hello.json 是个文件夹，按文件删会失败；hello/ 是正常的数据文件夹
        std::fs::create_dir_all(root.join("hello.json")).unwrap();
        std::fs::create_dir_all(root.join("hello")).unwrap();
        plugins::remove("hello", &state.plugins_dir).unwrap();
        assert!(state.forget_plugin("hello").is_err(), "数据没删掉要报错");
        assert!(state.plugin_dir("hello").is_none(), "插件列表里没有它了");
        let pinned = |s: &Settings| s.panel_pins.iter().any(|f| f.plugin == "hello");
        assert!(!pinned(&state.settings.lock().unwrap()));
        assert!(!pinned(&settings::load(&state.settings_path).unwrap()), "也存盘了");
        assert!(!root.join("hello").exists(), "另一份数据照删");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn import_many_reports_each_and_keeps_going_after_a_failure() {
        let root = std::env::temp_dir().join(format!("pluckr-import-many-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
        // 干扰数据：夹在中间、没有 plugin.json 的文件夹
        let bad = root.join("not-a-plugin");
        std::fs::create_dir_all(&bad).unwrap();
        let state = state_in(&root);
        let results = import_many(&state, vec![examples.join("hello-plugin"), bad, examples.join("../builtin-plugins/web-search")], |_| {});
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].as_ref().unwrap().id, "hello");
        assert!(results[1].as_ref().unwrap_err().starts_with("not-a-plugin："), "{:?}", results[1]);
        assert_eq!(results[2].as_ref().unwrap().id, "web-search");
        // 导完刷新了插件列表：两个都在
        let mut ids: Vec<_> = state.plugins.lock().unwrap().iter().map(|p| p.manifest.id.clone()).collect();
        ids.sort();
        assert_eq!(ids, ["hello", "web-search"]);
        assert!(import_many(&state, vec![], |_| {}).is_empty(), "没选东西就什么都不做");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
