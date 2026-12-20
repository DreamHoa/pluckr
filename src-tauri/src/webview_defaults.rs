//! 让网页窗口像软件、不像浏览器。每个窗口页面开始加载时调一次（lib.rs 的 on_page_load），
//! 面板、设置窗口、插件独立窗口连同里面的插件 iframe 都管到（设置是整个 WebView2 的，不分框架）。
//! 1. 关掉浏览器专属快捷键：F5 / Ctrl+R 刷新、Ctrl+P 打印、Ctrl+F 查找、Ctrl+加减号缩放、F12 开发者工具等；
//!    剪切、复制、粘贴、全选、撤销这类编辑键照常（微软文档 ICoreWebView2Settings3::AreBrowserAcceleratorKeysEnabled）。
//! 2. 浏览器自带的右键菜单只在能编辑的地方（输入框）和选中了文字时出现，别处右键什么都不弹（不再出「返回、刷新、另存为、打印」）。
//!    页面自己做了右键菜单的（面板的移除、稿纸的改名）在页面里就拦下了，不会走到这里。
//!
//! 开发时（debug 包）不改，留着刷新和开发者工具。
//! 借鉴 tauri-plugin-prevent-default（Tauri 社区插件，同样是改 WebView2 的这两项设置）；只要这两样，没为它加依赖。

use tauri::{Runtime, Webview};
use webview2_com::ContextMenuRequestedEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_11, ICoreWebView2Settings3};
use windows::core::{Interface, BOOL};

pub fn apply<R: Runtime>(webview: &Webview<R>) {
    if cfg!(debug_assertions) {
        return;
    }
    let label = webview.label().to_string();
    crate::log!(Info, "页面开始加载：{label}");
    let _ = webview.with_webview(move |w| {
        let r = unsafe {
            w.controller().CoreWebView2().and_then(|core| {
                core.Settings()?.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
                let handler = ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let target = args.ContextMenuTarget()?;
                    let (mut editable, mut selected) = (BOOL(0), BOOL(0));
                    target.IsEditable(&mut editable)?;
                    target.HasSelection(&mut selected)?;
                    if !editable.as_bool() && !selected.as_bool() {
                        args.SetHandled(true)?; // 交给宿主处理 = 不弹默认菜单
                    }
                    Ok(())
                }));
                let mut token = 0;
                core.cast::<ICoreWebView2_11>()?.add_ContextMenuRequested(&handler, &mut token)
            })
        };
        if let Err(e) = r {
            crate::log!(Warn, "网页窗口 {label}：关浏览器快捷键 / 右键菜单失败：{e}");
        }
    });
}
