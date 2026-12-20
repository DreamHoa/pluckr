<script>
  // 没有系统标题栏的窗口（设置窗口：lib.rs 的 show_settings；插件独立窗口：plugin_window.rs）的外框：圆角细边框 + 标题栏（拖动、双击最大化、最小化 / 最大化 / 关闭），
  // 内容放在 children 里。窗口是透明的，只为了圆角：外框铺满窗口、四角外透明；不画阴影（阴影要在窗口四周留透明边，
  // 拉大小就得按在看不见的外沿上）。最大化时去掉圆角和边框。
  // 拉边改大小由 Tauri 处理，但角上能按的地方只有边框那几个像素见方，所以下面两个角各放一块 16 像素的拉手。
  // icon：标题前面的图标（可不传）；actions：最小化按钮前面多放的按钮（可不传，如插件独立窗口的「设置」）
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import Icon from "./Icon.svelte";
  import { L } from "./i18n.svelte.js";

  let { title, icon, actions, children } = $props();
  const appWindow = getCurrentWindow();
  let maximized = $state(false);
  const syncMaximized = async () => (maximized = await appWindow.isMaximized());
  syncMaximized();
  appWindow.onResized(syncMaximized);

  function grip(e, direction) {
    if (e.button !== 0) return;
    e.preventDefault();
    appWindow.startResizeDragging(direction);
  }
</script>

<div class="frame" class:maximized>
  <div class="titlebar" data-tauri-drag-region="deep">
    {#if icon}<span class="icon">{@render icon()}</span>{/if}
    <span class="title">{title}</span>
    {#if actions}{@render actions()}{/if}
    <button title={L("最小化", "Minimize")} onclick={() => appWindow.minimize()}><Icon name="minimize" size={14} /></button>
    <button title={maximized ? L("还原", "Restore") : L("最大化", "Maximize")} onclick={() => appWindow.toggleMaximize()}>
      <Icon name={maximized ? "restore" : "maximize"} size={13} />
    </button>
    <button id="win-close" class="close" title={L("关闭", "Close")} onclick={() => appWindow.close()}><Icon name="close" size={14} /></button>
  </div>
  {@render children()}
</div>
{#if !maximized}
  <div class="grip sw" onmousedown={(e) => grip(e, "SouthWest")}></div>
  <div class="grip se" onmousedown={(e) => grip(e, "SouthEast")}></div>
{/if}

<style>
  :global(html, body) {
    height: 100%;
    background: transparent;
  }
  .frame {
    position: fixed;
    inset: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    box-sizing: border-box;
    border: 1px solid var(--pk-edge);
    border-radius: var(--pk-radius-lg);
    background: var(--pk-bg-sunken);
  }
  .frame.maximized {
    border: none;
    border-radius: 0;
  }
  .titlebar {
    display: flex;
    align-items: center;
    height: 36px;
    flex: none;
    padding-left: 14px;
    background: var(--pk-bg);
    border-bottom: 1px solid var(--pk-line);
  }
  .icon {
    display: flex;
    margin-right: 8px;
  }
  .title {
    flex: 1;
    font-size: var(--pk-fs-caption);
    color: var(--pk-text-muted);
  }
  .titlebar :global(button) {
    display: grid;
    place-items: center;
    width: 46px;
    height: 36px;
    padding: 0;
    border: none;
    border-radius: 0;
    background: none;
    color: var(--pk-text-muted);
  }
  .titlebar :global(button:hover) {
    background: var(--pk-bg-soft);
    color: var(--pk-text);
  }
  .grip {
    position: fixed;
    bottom: 0;
    width: 16px;
    height: 16px;
    z-index: 10;
  }
  .sw {
    left: 0;
    cursor: nesw-resize;
  }
  .se {
    right: 0;
    cursor: nwse-resize;
  }
  button.close:hover {
    background: #e81123;
    color: #fff;
  }
</style>
