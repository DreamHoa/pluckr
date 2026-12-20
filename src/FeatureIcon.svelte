<script module>
  import { convertFileSrc } from "@tauri-apps/api/core";

  // 插件文件的地址：每个插件一个主机名（一个源，浏览器存储互不相通，见 src-tauri/src/protocol.rs）。
  // 系统给的前缀 Windows 上是 http://plugin.localhost/，其它系统是 plugin://localhost/，把插件 id 插到 localhost 前面
  const BASE = convertFileSrc("", "plugin");
  export const pluginUrl = (id, file) => BASE.replace("localhost/", `${id}.localhost/`) + file;
  // 本机应用的图标（src-tauri/src/apps.rs，lib.rs 的 appicon 地址）、文件的图标（everything.rs，fileicon 地址，code 是完整路径）：用到才取
  const iconUrl = (hit) => convertFileSrc(hit.code, hit.kind === "file" ? "fileicon" : "appicon");
  // 没有图标的插件：名字首字放在圆角方块里，底色按插件 id 固定挑一个（第一个是强调色）
  const COLORS = ["#2563eb", "#13a3b3", "#f08a3c", "#8a63e6", "#29b37a", "#ef5b5b", "#7a8291"];
  const colorOf = (s) => COLORS[[...s].reduce((n, c) => (n * 31 + c.codePointAt(0)) >>> 0, 7) % COLORS.length];
</script>

<script>
  // hit：plugins.rs 的 Hit（设置页传 { plugin_id, logo, plugin_name } 也行）
  // gloss：图标格里的大图标（面板）加投影和顶部高光；应用、文件的图标是系统给的，不加
  let { hit, size = 34, gloss = false } = $props();
  const app = $derived(hit.kind === "app" || hit.kind === "file");
  // 应用的图标取不到（系统没给）：退回首字方块
  let failed = $state(false);
  const logo = $derived(hit.logo && !app ? pluginUrl(hit.plugin_id, hit.logo) : null);
</script>

{#if app && !failed}
  <img class="fi" style:width={`${size}px`} style:height={`${size}px`} src={iconUrl(hit)} alt="" onerror={() => (failed = true)} />
{:else if logo}
  <!-- 高光用图标自己当蒙版：别人导入的圆形、异形图标也只亮在图标上，四角不发白 -->
  <span class="fi" class:gloss style:width={`${size}px`} style:height={`${size}px`} style:--mask={gloss ? `url("${logo}")` : null}>
    <img src={logo} alt="" />
  </span>
{:else}
  <span
    class="fi letter"
    class:gloss
    style:width={`${size}px`}
    style:height={`${size}px`}
    style:font-size={`${Math.round(size * 0.45)}px`}
    style:background={colorOf(app ? hit.code : hit.plugin_id)}
  >
    {[...(app ? hit.label : hit.plugin_name)][0] ?? "?"}
  </span>
{/if}

<style>
  .fi {
    flex: none;
    position: relative;
    display: grid;
    place-items: center;
  }
  /* 插件图标、首字方块切成统一的形状（theme.css 的 --pk-icon-radius、--pk-icon-corner）；应用、文件的图标（img.fi）原样显示 */
  span.fi {
    overflow: hidden;
    border-radius: var(--pk-icon-radius);
    corner-shape: var(--pk-icon-corner);
  }
  /* 没有图标的：首字放在方块里 */
  .letter {
    color: #fff;
    font-weight: 600;
  }
  /* 图片铺满：插件图标由上面的 span.fi 切形状，应用图标原样 */
  img.fi,
  .fi img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  /* 投影跟着图标的形状走（drop-shadow，不是方框的 box-shadow） */
  .gloss {
    filter: drop-shadow(var(--pk-shadow-icon));
  }
  .gloss::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
    background: linear-gradient(180deg, rgba(255, 255, 255, 0.32), rgba(255, 255, 255, 0) 55%);
    mask: var(--mask, none) center / contain no-repeat;
    pointer-events: none;
  }
</style>
