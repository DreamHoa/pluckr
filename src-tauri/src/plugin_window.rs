//! 插件独立窗口：面板里打开插件后按 Ctrl+D（或点「分离」）变成常规窗口，点别处不消失（照 uTools 的「分离为独立窗口」）。
//! 每个插件最多一个，标签 plugin-<id>；用到才建、关掉就销毁。
//! 页面是 plugin-window.html（src/pluginwin/）：标题栏 + 插件 iframe，宿主接口和面板共用 src/bridge.js。
//! Tauri 不能把 iframe 挪到别的窗口，所以分离 = 在新窗口里重新打开这个插件（插件要留的东西自己先存进 db）。

use crate::plugins::Hit;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, WebviewUrl, WebviewWindowBuilder};

/// 标题栏高度 + 上下边框（和 src/TitleBar.svelte 一致），窗口高度 = 插件高度 + 它
const CHROME: f64 = 38.0;

/// 交给窗口里插件的「打开」：哪个功能、带什么文字、怎么打开的（onEnter 的 type，见 plugins.rs 的 Hit.kind）；
/// files = 选中的文件（面板发来什么就原样带过去，见 panel.rs 的 PickedFile），没选文件时不带；
/// state = 分离时插件交出来要带到窗口里的（helper.onDetach），别的打开方式没有
#[derive(Serialize, Deserialize, Clone)]
pub struct Enter {
    pub code: String,
    pub text: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<serde_json::Value>,
}

fn label(plugin: &str) -> String {
    format!("plugin-{plugin}")
}

/// 这个插件已经有窗口：拿到前面，并把这次的功能和文字交给它。没有窗口返回 false
pub fn focus(app: &AppHandle, plugin: &str, enter: &Enter) -> bool {
    let label = label(plugin);
    let Some(w) = app.get_webview_window(&label) else {
        return false;
    };
    crate::log!(Debug, "插件 {plugin} 已有独立窗口，拿到前面");
    let _ = app.emit_to(&label, "plugin-enter", enter);
    let _ = w.unminimize();
    let _ = w.show();
    crate::foreground::bring_to_front(&w);
    true
}

/// 建窗口（已有就拿到前面）。放在面板所在屏幕的正中，大小 = 插件在面板里的大小；width = 面板宽（网页里的 CSS 像素，由面板量好传来）
pub fn open(app: &AppHandle, hit: Hit, enter: Enter, width: f64) {
    if focus(app, &hit.plugin_id, &enter) {
        return;
    }
    crate::log!(Info, "插件 {} 分离成独立窗口", hit.plugin_id);
    // 显示比例：页面整页缩放了，窗口跟着放大
    let z = app.state::<crate::AppState>().zoom();
    let height = (hit.height as f64 + CHROME) * z;
    let at = crate::panel::centered(app, (width * z, height));
    let init = serde_json::json!({ "hit": hit, "enter": enter });
    let app = app.clone();
    // 在界面线程里同步建窗口会卡死（Windows 上 WebView2 要回到界面线程才建得完），和设置窗口一样放到别的线程
    std::thread::spawn(move || {
        let mut b = WebviewWindowBuilder::new(&app, label(&hit.plugin_id), WebviewUrl::App("plugin-window.html".into()))
            .title(&hit.plugin_name)
            .initialization_script(format!("window.__PLUGIN_WINDOW__ = {init};"))
            // 和设置窗口一样：不要系统标题栏，圆角和边框由网页画
            .decorations(false)
            .transparent(true)
            .shadow(false)
            // 拖进来的文件交给网页（插件页面收 HTML5 拖放，如备忘录拖入图片）；Tauri 接管的话网页收不到。面板同样关着（tauri.conf.json）
            .disable_drag_drop_handler()
            .inner_size(width * z, height)
            .min_inner_size(360.0 * z, 200.0 * z);
        b = match at {
            Some(LogicalPosition { x, y }) => b.position(x, y),
            None => b.center(),
        };
        match b.build() {
            // 建好就设显示比例（页面加载完成时 on_page_load 还会再设一次）
            Ok(w) => {
                let _ = w.set_zoom(z);
            }
            Err(e) => crate::log!(Warn, "建插件窗口失败：{e}"),
        }
    });
}

/// 插件被删除、停用、重新导入时关掉它的窗口（文件换了或没了，留着的窗口就是坏的）。
/// 直接销毁、不通知插件存（onPluginOut）：这时再存会在删掉的插件后面留下数据文件
pub fn close(app: &AppHandle, plugin: &str) {
    if let Some(w) = app.get_webview_window(&label(plugin)) {
        let _ = w.destroy();
    }
}
