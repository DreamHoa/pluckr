//! 插件的设置窗口（照 uTools：插件设置是单独的窗口，不在本软件的设置窗口里）。每个插件最多一个，已有就拿到前面；
//! 用到才建、关掉就销毁；插件被删除、停用、重新导入时跟着关（lib.rs 的 close_plugin_windows）。
//! 页面是 plugin-settings.html（src/pluginsettings/）：按 plugin.json 的 settings 生成的表单 + 插件自己的设置页（settingsPage）。

use crate::plugins::Manifest;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

/// 插件设置窗口的标签。不用 plugin- 开头：插件 id 能带 -，plugin-settings-x 会和 id 为 settings-x 的插件独立窗口撞名
fn label(plugin: &str) -> String {
    format!("pluginsettings-{plugin}")
}

/// 打开（已有就拿到前面）
pub fn open(app: &AppHandle, manifest: &Manifest) {
    let label = label(&manifest.id);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.show();
        crate::foreground::bring_to_front(&w);
        return;
    }
    crate::log!(Info, "打开插件 {} 的设置窗口", manifest.id);
    let z = app.state::<crate::AppState>().zoom();
    let init = serde_json::json!({ "manifest": manifest });
    let title = crate::tr!("{} 设置", "{} settings", manifest.name);
    let app = app.clone();
    // 和设置窗口一样换个线程建（Windows 上在界面线程里同步建会卡死），不要系统标题栏
    std::thread::spawn(move || {
        let w = WebviewWindowBuilder::new(&app, label, WebviewUrl::App("plugin-settings.html".into()))
            .title(&title)
            .initialization_script(format!("window.__PLUGIN_SETTINGS__ = {init};"))
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .inner_size(560.0 * z, 620.0 * z)
            .min_inner_size(420.0 * z, 320.0 * z)
            .center()
            .build();
        match w {
            Ok(w) => {
                let _ = w.set_zoom(z);
            }
            Err(e) => crate::log!(Warn, "建插件设置窗口失败：{e}"),
        }
    });
}

/// 关掉（直接销毁，没保存的不存）
pub fn close(app: &AppHandle, plugin: &str) {
    if let Some(w) = app.get_webview_window(&label(plugin)) {
        let _ = w.destroy();
    }
}
