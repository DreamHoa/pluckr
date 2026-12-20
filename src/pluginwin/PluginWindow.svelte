<script>
  // 插件独立窗口（src-tauri/src/plugin_window.rs 建）：标题栏 + 插件 iframe。点别处不消失，关掉就销毁。
  // 要打开哪个插件由 Rust 在页面加载前放进 window.__PLUGIN_WINDOW__ = { hit, enter: { code, text, type } }
  import { invoke } from "@tauri-apps/api/core";
  import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
  import Icon from "../Icon.svelte";
  import { L } from "../i18n.svelte.js";
  import TitleBar from "../TitleBar.svelte";
  import FeatureIcon, { pluginUrl } from "../FeatureIcon.svelte";
  import { enter, leave, listenPlugins } from "../bridge.js";

  const { hit, enter: first } = window.__PLUGIN_WINDOW__;
  const appWindow = getCurrentWebviewWindow();
  let frame = $state();
  // 最近一次要交给插件的：第一次是分离时带来的，之后是从面板再打开这个插件时带来的
  let last = first;

  // 只收发给本窗口的（每个插件一个窗口，事件名相同）
  appWindow.listen("plugin-enter", (e) => {
    last = e.payload;
    enter(frame, last, "window");
  });

  // 关窗口（×、插件调 outPlugin）先让插件存好再真关（Tauri 等这里跑完才销毁窗口）。
  // 插件被删除、停用、重新导入时 Rust 直接销毁窗口，不经过这里（文件都换了，不该再存）
  appWindow.onCloseRequested(() => leave(frame));

  // 只和窗口有关的接口：退出插件 = 关窗口；改高度、Esc、Ctrl+D 在窗口里不管（大小由用户拉，Esc 不关窗口防误触）
  listenPlugins((source) =>
    frame && source === frame.contentWindow
      ? {
          hit,
          local: {
            outPlugin: () => appWindow.close(),
            setHeight: () => {},
            escape: () => {},
            detach: () => {},
          },
        }
      : null,
  );
</script>

<!-- 不要网页自带的右键菜单（刷新、另存为……）；插件 iframe 里的右键由插件自己管 -->
<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<TitleBar title={hit.plugin_name}>
  {#snippet icon()}<FeatureIcon {hit} size={18} />{/snippet}
  {#snippet actions()}
    {#if hit.has_settings}
      <button title={L("设置", "Settings")} onclick={() => invoke("open_plugin_settings", { id: hit.plugin_id })}><Icon name="settings" size={15} /></button>
    {/if}
  {/snippet}
  <iframe
    bind:this={frame}
    title={hit.plugin_name}
    src={pluginUrl(hit.plugin_id, hit.main)}
    onload={() => enter(frame, last, "window")}
  ></iframe>
</TitleBar>

<style>
  iframe {
    flex: 1;
    width: 100%;
    min-height: 0;
    border: none;
    display: block;
    background: var(--pk-bg);
  }
</style>
