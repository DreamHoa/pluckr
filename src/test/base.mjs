// 基座页面（面板、插件设置窗口……）的页面测试：真的页面（vite 打包，不写硬盘）、真的 src/bridge.js、插件页面里真的注入脚本
// （从 src-tauri/src/protocol.rs 取），只有 Rust 是假的：invoke 按 config.commands 回话，Rust 发的事件由测试用 page.emit 发。
// 浏览器、打字、点击、截图都用 page.mjs 的 openPage，页面对象多两样，见 openBase。
// 测不了的（要在 Windows 上验证）：窗口大小和位置、面板唤起和失焦、剪贴板、本软件的快捷键。

import { existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize, resolve } from "node:path";
import { build } from "vite";
import { MIME, openPage } from "./page.mjs";

const ROOT = resolve(import.meta.dirname, "../..");
const read = (path) => readFileSync(join(ROOT, path), "utf8");

/** protocol.rs 注入插件页面的那段（SDK 常量是几段文字和 include_str! 拼起来的，照它拼） */
export function sdk(lang = "zh") {
  const parts = /const SDK: &str = concat!\(([\s\S]*?)\n\);/.exec(read("src-tauri/src/protocol.rs"))?.[1];
  if (!parts) throw new Error("protocol.rs 里没找到 SDK 常量");
  return [...parts.matchAll(/include_str!\("\.\.\/\.\.\/([^"]+)"\)|r#"([\s\S]*?)"#|"((?:[^"\\]|\\.)*)"/g)]
    .map(([, file, raw, text]) => (file ? read(file) : (raw ?? JSON.parse(`"${text}"`))))
    .join("")
    .replaceAll("__PLUCKR_LANG__", lang)
    .replaceAll("export function ", "function ");
}

// ───────── 假的 Rust（塞进基座页面最前面） ─────────

const FAKE = `(() => {
const { lang, plugins, commands } = window.__testConfig;
const calls = [], errors = [], db = new Map();
addEventListener("error", (e) => errors.push(String(e.message)));
addEventListener("unhandledrejection", (e) => errors.push(String(e.reason?.message ?? e.reason)));
const callbacks = new Map(), events = new Map();
let seq = 0;
const builtin = {
  get_language: () => lang,
  panel_layout: () => true,
  // 宿主接口：存取数据是真的，其余只记下、返回 null
  host_call: ({ method, args }) => {
    if (method === "dbGet") return db.get(args.key) ?? null;
    if (method === "dbSet") db.set(args.key, args.value);
    return null;
  },
  "plugin:event|listen": ({ event, handler }) => {
    events.set(event, [...(events.get(event) ?? []), handler]);
    return handler;
  },
};
window.__testHost = {
  calls, errors, db,
  emit: (event, payload) => { for (const id of events.get(event) ?? []) callbacks.get(id)({ event, id, payload }); },
};
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
  // 插件文件：FeatureIcon.svelte 把插件 id 插到 localhost 前面 → /plugin/<id>.localhost/<文件>
  convertFileSrc: (path, protocol) => location.origin + "/" + protocol + "/localhost/" + encodeURIComponent(path),
  transformCallback: (fn) => { callbacks.set(++seq, fn); return seq; },
  unregisterCallback: (id) => callbacks.delete(id),
  invoke: async (cmd, args = {}) => {
    if (!cmd.startsWith("plugin:")) calls.push({ method: cmd, args: JSON.parse(JSON.stringify(args)) });
    const answer = Object.hasOwn(commands, cmd) ? commands[cmd] : builtin[cmd];
    const r = typeof answer === "function" ? await answer(args, builtin) : answer;
    return r === undefined ? null : structuredClone(r);
  },
};
})();`;

// ───────── 打包、网页服务 ─────────

// 一个测试文件里只打包一次。存的是 Promise，理由同 page.mjs 的 browser
let bundle = null;
async function buildPages() {
  const { output } = await build({ root: ROOT, logLevel: "error", build: { write: false } });
  return new Map(output.map((f) => [f.fileName, f.type === "chunk" ? f.code : f.source]));
}

// 命令的回应写成页面里的代码：函数原样搬过去（所以不能用函数外面的变量），其余转成 JSON
const source = (v) => (typeof v === "function" ? `(${v})` : JSON.stringify(v));

const inject = (html, head) => html.replace(/<head[^>]*>/, (tag) => tag + head);

/**
 * 打开一个基座页面。file：index.html（面板）、plugin-settings.html（插件设置窗口）……
 * config：lang、width / height、dark 同 openPage；
 *   commands：Rust 命令怎么回 { 命令名: 返回值 或 (args, builtin) => 返回值 }，没写的返回 null（builtin 见 FAKE）。函数在页面里跑，不能用外面的变量；
 *   plugins：插件的文件 { 插件 id: "builtin-plugins/web-search" 这样的文件夹 或 { 文件名: 内容 } }，网页都会插入真的宿主接口脚本；
 *   globals：Rust 在页面加载前放进 window 的 { __PLUGIN_SETTINGS__: { manifest } }；
 *   hold：[文件名…] 这些插件文件一直不回（插件页面停在加载中）；delay：{ 文件名: 毫秒 } 晚这么久才回
 * 返回的 page 同 openPage，calls(命令名) 是调 Rust 的记录，多出：
 *   emit(事件, 内容)：Rust 发来的事件，如 panel-open；frame(选择器, 表达式)：在 iframe 里算一个表达式（里面的 window、document 是 iframe 的）
 */
export async function openBase(file, { lang = "zh", commands = {}, plugins = {}, globals = {}, hold = [], delay = {}, ...view } = {}) {
  bundle ??= buildPages();
  const pages = await bundle;
  const setup = [
    `window.__testConfig={lang:${JSON.stringify(lang)},commands:{${Object.entries(commands).map(([k, v]) => `${JSON.stringify(k)}:${source(v)}`)}}};`,
    FAKE,
    ...Object.entries(globals).map(([k, v]) => `window[${JSON.stringify(k)}]=${JSON.stringify(v)};`),
  ].join("\n");
  const pluginFile = (id, name) => {
    const from = plugins[id];
    if (typeof from !== "string") return from?.[name] ?? null;
    const dir = join(ROOT, from);
    const path = join(dir, name);
    return path.startsWith(dir) && existsSync(path) ? readFileSync(path) : null;
  };
  const server = createServer(async (req, res) => {
    const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replaceAll("\\", "/").replace(/^\/+/, "");
    const [, id, name] = /^plugin\/([^/]+)\.localhost\/(.*)$/.exec(path) ?? [];
    if (id && hold.includes(name)) return;
    if (id && delay[name]) await new Promise((ok) => setTimeout(ok, delay[name]));
    let body = id ? pluginFile(id, name) : pages.get(path);
    if (body == null) return void res.writeHead(404).end();
    if (extname(path) === ".html") body = inject(String(body), id ? sdk(lang) : `<script>${setup.replaceAll("</", "<\\/")}</script>`);
    res.writeHead(200, { "Content-Type": MIME[extname(path)] ?? "application/octet-stream" }).end(body);
  });
  await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
  const page = await openPage("src/test", { ...view, lang, file, server });
  await page.waitFor(`document.querySelector("#app")?.childElementCount > 0`, "基座页面画出来了", 10000);
  return Object.assign(page, {
    emit: (event, payload) => page.eval(`window.__testHost.emit(${JSON.stringify(event)}, ${JSON.stringify(payload ?? null)})`),
    frame: (selector, expression) => page.eval(`document.querySelector(${JSON.stringify(selector)}).contentWindow.eval(${JSON.stringify(expression)})`),
  });
}

/** 一条 Hit（src-tauri/src/plugins.rs），没写的项给常用值 */
export const hit = (code, more = {}) => ({
  plugin_id: "demo", plugin_name: "示例", logo: null, main: "index.html", height: 300, width: 480, code, label: code, explain: code,
  auto_run: false, main_hide: false, kind: "direct", has_settings: false, has_path: false, show_all: false, ...more,
});

/** Rust 唤起面板时发的 panel-open（src-tauri/src/panel.rs 的 Open），没写的项是空的 */
export const panelOpen = (more = {}) => ({ text: "", files: [], features: [], auto: null, pins: [], feature: null, ...more });
