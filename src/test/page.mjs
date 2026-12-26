// 页面测试的共用部分：在无界面浏览器里打开插件页面，配一个假的 window.helper（宿主接口），模拟打字、按键、点击，检查页面行为。
// 页面逻辑（保存、搜索、菜单、快捷键、请求发了几次）在这一层测：开发机上就能跑，几秒出结果；
// 必须真 Windows 才测得了的（面板唤起、焦点、剪贴板、独立窗口、回收站）要在 Windows 上另外验证。
// 不加依赖：用 Node 自带的 WebSocket 走 Chrome 调试协议（CDP）。浏览器按顺序找：环境变量 PLUCKR_BROWSER →
// Chrome / Chromium → Playwright 下载过的 headless shell → Edge（放最后：在 Linux CI 上它有时不交出调试端口）。
// 一个也没有：本机跳过（提示一句），CI 上（环境变量 CI）算失败。
// 假 helper 的行为由 config 决定（见 openPage），它记下的调用在 page.calls() 里。
// 测「停 N 毫秒才做」（防抖、自动保存）不要在 Node 这边 sleep 再看页面：全量测试并行跑时 Node 和浏览器来回一趟能慢到几百毫秒，
// 页面里实际过的时间对不上。要么几步操作放进一次 page.eval、用页面自己的 setTimeout 隔开，要么在页面里记下时刻（performance.now）比时刻差
// （例子：plugins/translate 的「停止输入时」、plugins/memo 的「停止打字 0.3 秒才存」）。

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir, homedir } from "node:os";
import { extname, join, normalize, resolve } from "node:path";

const ROOT = resolve(import.meta.dirname, "../..");
const THEME = readFileSync(join(ROOT, "src/theme.css"), "utf8");
// 复制按钮用真的那份（和 src-tauri/src/protocol.rs 一样去掉 export 塞进页面）
const COPY = readFileSync(join(ROOT, "src/copy.js"), "utf8").replaceAll("export function ", "function ");

function findBrowser() {
  if (process.env.PLUCKR_BROWSER) return process.env.PLUCKR_BROWSER;
  // Windows：Chrome、Edge 的默认安装位置
  if (process.platform === "win32") {
    const dirs = [process.env.PROGRAMFILES, process.env["PROGRAMFILES(X86)"], process.env.LOCALAPPDATA].filter(Boolean);
    for (const rel of ["Google/Chrome/Application/chrome.exe", "Microsoft/Edge/Application/msedge.exe"]) {
      for (const d of dirs) {
        if (existsSync(join(d, rel))) return join(d, rel);
      }
    }
    return null;
  }
  for (const name of ["google-chrome", "chromium", "chromium-browser"]) {
    try {
      return execFileSync("which", [name], { encoding: "utf8" }).trim();
    } catch {}
  }
  const cache = join(homedir(), ".cache/ms-playwright");
  for (const d of existsSync(cache) ? readdirSync(cache) : []) {
    if (!d.startsWith("chromium_headless_shell-")) continue;
    for (const sub of readdirSync(join(cache, d))) {
      const exe = join(cache, d, sub, "chrome-headless-shell");
      if (existsSync(exe)) return exe;
    }
  }
  try {
    return execFileSync("which", ["microsoft-edge"], { encoding: "utf8" }).trim();
  } catch {}
  return null;
}

export const BROWSER = findBrowser();
// node:test 的 skip 选项：没有浏览器时本机跳过，CI 上不许跳过
export const skip = BROWSER ? false : process.env.CI ? false : "没找到 Chrome 或 Edge（可用环境变量 PLUCKR_BROWSER 指定），跳过页面测试";
if (!BROWSER && process.env.CI) throw new Error("CI 上没找到浏览器，页面测试不能跳过");

// ───────── 假的 window.helper（塞进页面最前面） ─────────

const FAKE = `(() => {
const c = window.__testConfig;
const calls = [];
const errors = [];
addEventListener("error", (e) => errors.push(String(e.message)));
addEventListener("unhandledrejection", (e) => errors.push(String(e.reason?.message ?? e.reason)));
const rec = (method, args) => calls.push({ method, args: JSON.parse(JSON.stringify(args ?? null)) });
const db = new Map(Object.entries(c.db));
const files = new Map(Object.entries(c.files).map(([n, f]) => [n, typeof f === "string" ? { text: f, modified: Date.now() } : f]));
let enterCb = null, detachCb = null, lastEnter = null;
const outCbs = [], saveCbs = [];
const rule = (list, url) => list.find((r) => url.includes(r.match));
const noFile = (n) => { throw new Error("「" + n + "」不存在"); };
// Windows 的文件名不分大小写：同名的不管大小写都算同一个，返回它现在的写法
const fileKey = (n) => [...files.keys()].find((k) => k.toLowerCase() === n.toLowerCase());
const put = (n, f) => { files.delete(fileKey(n)); files.set(n, f); };
// 测试里写 window.__testHost.fail["files.write"] = "磁盘已满"，这个接口就一直报这个错，删掉就好了
const fail = {};
const mayFail = (method) => { if (fail[method]) throw new Error(fail[method]); };
const call = (method) => async (args) => { rec(method, args); return null; };
window.__testHost = {
  calls, errors, files, fail,
  // 和真的一样：插件登记得晚，登记时补发最近一次（见 src-tauri/src/protocol.rs 的 SDK）
  enter: (payload) => { lastEnter = { code: "", text: "", type: "direct", files: [], where: "panel", ...payload }; return enterCb?.(lastEnter); },
  out: () => Promise.allSettled(outCbs.map(async (cb) => cb())),
  detach: async () => (detachCb ? detachCb() : null),
  save: () => Promise.all(saveCbs.map(async (cb) => cb())),
};
window.helper = {
  lang: c.lang,
  onEnter: (cb) => { enterCb = cb; if (lastEnter) cb(lastEnter); },
  onPluginOut: (cb) => outCbs.push(cb),
  onDetach: (cb) => { detachCb = cb; },
  onSave: (cb) => saveCbs.push(cb),
  confirm: async (anchor, opts) => { rec("confirm", opts); return c.confirm; },
  copyText: call("copyText"), pasteText: call("pasteText"), openUrl: call("openUrl"), openPath: call("openPath"),
  phoneStatus: async () => { rec("phoneStatus"); return structuredClone(c.phoneStatus); },
  hideMainWindow: call("hideMainWindow"), outPlugin: call("outPlugin"), setHeight: call("setHeight"), openSettings: call("openSettings"), scrollMode: call("scrollMode"),
  setFeatures: call("setFeatures"),
  readClipboard: async () => c.clipboard,
  getSettings: async () => ({ ...c.defaults, ...c.settings }),
  getFeatures: async () => c.features,
  saveFile: async (o) => { rec("saveFile", o); return c.saveFileResult; },
  openFile: async (o) => { rec("openFile", o); return c.openFileResult; },
  fetch: async (url, opts = {}) => {
    rec("fetch", { url, ...opts });
    const r = rule(c.fetch, url);
    if (!r) throw new Error("没有假回应：" + url);
    return { status: r.status ?? 200, headers: {}, text: r.text ?? "" };
  },
  fetchStream: async (url, opts, onChunk) => {
    rec("fetchStream", { url, ...opts });
    const r = rule(c.stream, url);
    if (!r) throw new Error("没有假回应：" + url);
    for (const chunk of r.chunks) { await new Promise((ok) => setTimeout(ok, 5)); onChunk(chunk); }
    return { status: r.status ?? 200, headers: {} };
  },
  db: {
    get: async (k) => (db.has(k) ? structuredClone(db.get(k)) : null),
    set: async (k, v) => { mayFail("db.set"); db.set(k, structuredClone(v)); },
    remove: async (k) => { db.delete(k); },
  },
  files: {
    // 名字是相对路径（"a.md"、".trash/1-a.md"）；list 只列 dir 这一层的文件，name 不带 dir。
    // text 是 null 的 = 太大，读不出内容
    list: async (o = {}) => {
      const prefix = o.dir ? o.dir + "/" : "";
      return [...files]
        .filter(([path]) => path.startsWith(prefix) && !path.slice(prefix.length).includes("/"))
        .map(([path, f]) => ({ name: path.slice(prefix.length), size: f.text?.length ?? 5e6, modified: f.modified, ...(o.withText ? { text: f.text } : {}) }));
    },
    read: async (n) => {
      if (!fileKey(n)) noFile(n);
      const { text } = files.get(fileKey(n));
      if (text == null) throw new Error("「" + n + "」不是 UTF-8 编码");
      return text;
    },
    // create：已有同名的就不写，返回 false；写成了返回 true
    write: async (n, text, o = {}) => {
      rec("files.write", { name: n, ...(o.create ? { create: true } : {}) });
      mayFail("files.write");
      if (o.create && fileKey(n)) return false;
      put(n, { text, modified: Date.now() });
      return o.create ? true : null;
    },
    // 二进制文件的 text 记成「bytes:长度」，测试用它认出写进去的是图片
    writeBytes: async (n, data) => {
      const bytes = new Uint8Array(data.buffer ?? data, data.byteOffset ?? 0, data.byteLength);
      rec("files.writeBytes", { name: n, size: bytes.length });
      put(n, { text: "bytes:" + bytes.length, modified: Date.now() });
    },
    copyIn: async (path, n) => { rec("files.copyIn", { path, name: n }); put(n, { text: "copied:" + path, modified: Date.now() }); },
    copyOut: async (n, path) => { rec("files.copyOut", { name: n, path }); if (!fileKey(n)) noFile(n); },
    url: (n) => "/__data__/" + n.split("/").map(encodeURIComponent).join("/"),
    rename: async (a, b) => {
      mayFail("files.rename");
      if (!fileKey(a)) noFile(a);
      if (fileKey(b) && a.toLowerCase() !== b.toLowerCase()) throw new Error("「" + b + "」已存在");
      rec("files.rename", { from: a, to: b });
      const f = files.get(fileKey(a)); files.delete(fileKey(a)); files.set(b, f);
    },
    remove: async (n) => { rec("files.remove", { name: n }); mayFail("files.remove"); if (!files.delete(fileKey(n))) noFile(n); },
    trash: async (n) => { rec("files.trash", { name: n }); if (!files.delete(fileKey(n))) noFile(n); },
    reveal: async (n = "") => { rec("files.reveal", { name: n }); },
  },
  // 文件搜索：c.fileSearch = { status, results: [{ match: 搜索文字里含的字, items, total }] }，对不上的回空列表；修复后状态变成 ready。
  // 和宿主一样一次最多给 200 条，从 offset 起
  fileSearch: {
    search: async (o) => {
      rec("fileSearch.search", o);
      const f = c.fileSearch;
      const r = f.status === "ready" ? f.results.find((r) => o.query.includes(r.match)) : null;
      const from = o.offset ?? 0;
      return { status: f.status, total: r ? (r.total ?? r.items.length) : 0, items: r ? r.items.slice(from, from + 200) : [] };
    },
    status: async () => { rec("fileSearch.status"); return c.fileSearch.status; },
    repair: async () => { rec("fileSearch.repair"); c.fileSearch.status = "ready"; },
    open: async (path, how = "open") => { rec("fileSearch.open", { path, how }); },
    iconUrl: (path) => "/no-icon?" + encodeURIComponent(path),
  },
};
window.__db = db;
})();
Object.assign(window.helper, (() => {${COPY}
return { copyButton, copyOnClick }; })());`;

// ───────── 静态文件 ─────────

export const MIME = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png" };

// 开着的网页服务（含 base.mjs 自己建的）：测试中途失败没走到 page.close 的，closeBrowser 一起关
const servers = new Set();
const stop = (server) => {
  servers.delete(server);
  server.close();
  server.closeAllConnections();
};

function serve(dir, config) {
  const head = `<style>${THEME}</style><script>window.__testConfig=${JSON.stringify(config).replace(/</g, "\\u003c")};${FAKE}</script>`;
  const server = createServer((req, res) => {
    const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^[/\\]+/, "");
    const file = join(dir, path);
    if (!file.startsWith(dir) || !existsSync(file)) {
      res.writeHead(404).end();
      return;
    }
    let body = readFileSync(file);
    if (extname(file) === ".html") body = body.toString("utf8").replace("<head>", `<head>${head}`);
    res.writeHead(200, { "Content-Type": MIME[extname(file)] ?? "application/octet-stream" }).end(body);
  });
  servers.add(server);
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

// ───────── 浏览器（每个测试文件一个，用完 closeBrowser） ─────────

// 存的是启动的 Promise：启动失败一次，这个文件里后面的测试直接报同一个错，不再各等一遍
let browser = null;

async function startBrowser() {
  const profile = mkdtempSync(join(tmpdir(), "pluckr-page-"));
  // 启动参数照 Puppeteer 的默认：不碰系统钥匙串（--password-store=basic、--use-mock-keychain，否则 Linux 上会经 dbus 去等）、
  // 不装扩展、不在后台联网和更新组件、不同步：几个浏览器同时冷启动时，在 Linux CI 上可能 10 秒内起不来（日志里全是 dbus 报错）
  const proc = spawn(
    BROWSER,
    [
      "--headless=new",
      "--no-sandbox",
      "--disable-gpu",
      "--no-first-run",
      "--no-default-browser-check",
      "--password-store=basic",
      "--use-mock-keychain",
      "--disable-extensions",
      "--disable-background-networking",
      "--disable-component-update",
      "--disable-default-apps",
      "--disable-sync",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  // 浏览器自己的报错留最后一段，启动失败时带出来
  let stderr = "";
  proc.stderr.on("data", (d) => (stderr = (stderr + d).slice(-2000)));
  // 启动不了、连不上：先把浏览器关掉再报错。不关的话测试进程会一直等着它，直到被 CI 的总时限强制结束
  // （浏览器不交出调试端口时不至于一直空等）
  // 等浏览器真退出了再删它的临时配置文件夹；它的子进程可能还在往里写，删不干净就留着（临时文件夹，无害），不报错
  // （一边结束一边删会报 ENOTEMPTY）
  const kill = async () => {
    if (proc.exitCode === null && proc.signalCode === null) {
      const exited = new Promise((ok) => proc.once("exit", ok));
      proc.kill("SIGKILL");
      await exited;
    }
    try {
      rmSync(profile, { recursive: true, force: true, maxRetries: 3 });
    } catch {}
  };
  let ws;
  try {
    const portFile = join(profile, "DevToolsActivePort");
    for (let i = 0; !existsSync(portFile) || !readFileSync(portFile, "utf8").includes("\n"); i++) {
      // 上限 30 秒：新机器上第一次启动要建字体缓存，几个测试文件同时冷启动会慢
      if (proc.exitCode !== null || i > 600) throw new Error(`浏览器${proc.exitCode !== null ? "退出了" : " 30 秒内没交出调试端口"}：${BROWSER}\n${stderr}`);
      await new Promise((ok) => setTimeout(ok, 50));
    }
    const [port, path] = readFileSync(portFile, "utf8").trim().split("\n");
    ws = new WebSocket(`ws://127.0.0.1:${port}${path}`);
    await new Promise((ok, fail) => {
      const timer = setTimeout(() => fail(new Error(`连不上浏览器的调试端口：${BROWSER}`)), 5000);
      ws.onopen = () => (clearTimeout(timer), ok());
      ws.onerror = () => (clearTimeout(timer), fail(new Error(`连不上浏览器的调试端口：${BROWSER}`)));
    });
  } catch (e) {
    await kill();
    throw e;
  }
  let seq = 0;
  const pending = new Map();
  const listeners = new Set();
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      const { ok, fail } = pending.get(msg.id);
      pending.delete(msg.id);
      msg.error ? fail(new Error(`${msg.error.message}`)) : ok(msg.result);
    } else for (const l of listeners) l(msg);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((ok, fail) => {
      const id = ++seq;
      pending.set(id, { ok, fail });
      ws.send(JSON.stringify({ id, method, params, sessionId }));
    });
  const close = () => {
    ws.close();
    return kill();
  };
  return { send, listeners, close };
}

// 测试文件最后调（node:test 的 after）：不关的话浏览器和连接让测试进程一直不退出
export function closeBrowser() {
  for (const server of [...servers]) stop(server);
  const starting = browser;
  browser = null;
  return starting?.then((b) => b.close(), () => {});
}

// 插件 plugin.json 里设置项的默认值（真的宿主 getSettings 也会补上）。没有 plugin.json 的（做设计时的网页样稿，见 shot.mjs）按空清单
function defaultsOf(dir, lang) {
  const file = join(dir, "plugin.json");
  const m = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {};
  const out = {};
  // 分中英文的默认值（{ zh, en }）取界面语言那个，和宿主一样
  for (const f of m.settings ?? []) if (f.key && f.default !== undefined) out[f.key] = String(f.default?.[lang] ?? f.default);
  return { manifest: m, defaults: out };
}

const MODS = { Alt: 1, Ctrl: 2, Meta: 4, Shift: 8 };
const NAMED = {
  Enter: [13, "\r"], Escape: [27], Delete: [46], Backspace: [8], Tab: [9], Home: [36], End: [35],
  ArrowUp: [38], ArrowDown: [40], ArrowLeft: [37], ArrowRight: [39], Backslash: [220, "\\"], F10: [121], ContextMenu: [93], Space: [32, " "],
};

// 「Ctrl+Shift+F」「Enter」「Escape」这类写法 → 按下、抬起
function keyEvents(combo) {
  const parts = combo.split("+");
  const name = parts.pop();
  const modifiers = parts.reduce((m, p) => m | MODS[p], 0);
  let key, code, vk, text;
  if (NAMED[name]) {
    [vk, text] = NAMED[name];
    key = name === "Backslash" ? "\\" : name === "Space" ? " " : name;
    code = name;
  } else if (/^[A-Za-z]$/.test(name)) {
    key = modifiers & MODS.Shift ? name.toUpperCase() : name.toLowerCase();
    code = `Key${name.toUpperCase()}`;
    vk = name.toUpperCase().charCodeAt(0);
    text = key;
  } else if (/^\d$/.test(name)) {
    key = name;
    code = `Digit${name}`;
    vk = 48 + Number(name);
    text = name;
  } else throw new Error(`不认识的键：${combo}`);
  if (modifiers & (MODS.Ctrl | MODS.Alt | MODS.Meta)) text = undefined;
  const base = { key, code, windowsVirtualKeyCode: vk, modifiers };
  return [{ type: text ? "keyDown" : "rawKeyDown", text, ...base }, { type: "keyUp", ...base }];
}

/**
 * 打开一个插件页面。dir：插件文件夹（相对仓库根目录，如 "plugins/memo"）。
 * config：lang（"zh" / "en"，默认 zh）、settings（插件设置，没写的用 plugin.json 的默认值）、db（{ 键: 值 }）、
 *   files（helper.files 里的文件 { 名字: 文字 或 { text, modified } }）、confirm（helper.confirm 返回什么，默认 true）、
 *   fetch / stream（假回应 [{ match: 网址里含的字, status, text }] / [{ match, chunks: [每段文字] }]）、
 *   clipboard、saveFileResult、openFileResult（helper.openFile 返回的 [{ path, name }]）、dark（深色）、width / height（默认 760×496）、file（默认 index.html）、
 *   fileSearch（helper.fileSearch：{ status: "ready" 等, results: [{ match, items, total }] }，见 FAKE）、
 *   phoneStatus（helper.phoneStatus 返回的整个对象，默认是已开启、有网络、带安卓 App；页面里改 window.__testConfig.phoneStatus 可换状态）
 */
export async function openPage(dir, config = {}) {
  browser ??= startBrowser();
  const { send, listeners } = await browser;
  const abs = resolve(ROOT, dir);
  const { manifest, defaults } = defaultsOf(abs, config.lang ?? "zh");
  const full = {
    lang: "zh", settings: {}, db: {}, files: {}, confirm: true, fetch: [], stream: [], clipboard: "", saveFileResult: null, openFileResult: [],
    fileSearch: { status: "ready", results: [] },
    phoneStatus: { enabled: true, running: true, error: null, name: "DESKTOP-7K2M", host: "desktop-7k2m.local", ip: "192.168.1.23", port: 53320, key: "k7Rm2xQp", saveDir: "C:\\Users\\me\\Downloads", apk: true },
    features: manifest.features, defaults, ...config,
  };
  // 基座页面的测试（base.mjs）自己带网页服务来
  const server = config.server ?? (await serve(abs, full));
  servers.add(server);
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const s = (method, params) => send(method, params, sessionId);
  await s("Page.enable");
  await s("Page.setLifecycleEventsEnabled", { enabled: true });
  await s("Emulation.setDeviceMetricsOverride", { width: config.width ?? 760, height: config.height ?? 496, deviceScaleFactor: 1, mobile: false });
  await s("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: config.dark ? "dark" : "light" }] });
  // 只认这次跳转（Page.navigate 给的 loaderId）的 load：新标签页先有个 about:blank，Page.loadEventFired 不带是哪个页面的，
  // 机器忙时空白页的那次晚到，就会被当成插件页面加载完，接着在空白页上调假宿主接口（window.__testHost 不存在）。
  // 跳转的回应可能比 load 事件晚到，先收着所有 load 的 loaderId
  const loads = new Set();
  let want, done;
  const loaded = new Promise((ok) => (done = ok));
  const l = (m) => {
    if (m.sessionId !== sessionId || m.method !== "Page.lifecycleEvent" || m.params.name !== "load") return;
    loads.add(m.params.loaderId);
    if (loads.has(want)) listeners.delete(l), done();
  };
  listeners.add(l);
  ({ loaderId: want } = await s("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/${config.file ?? "index.html"}` }));
  if (loads.has(want)) listeners.delete(l), done();
  await loaded;

  const evaluate = async (expression) => {
    const r = await s("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(`页面里出错：${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}`);
    return r.result.value;
  };
  const center = async (selector) => {
    const box = await evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null;
      e.scrollIntoView({ block: "nearest" }); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    if (!box) throw new Error(`页面里没有 ${selector}`);
    return box;
  };
  const mouse = async (selector, button) => {
    const { x, y } = await center(selector);
    await s("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    await s("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button, clickCount: 1 });
    await s("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button, clickCount: 1 });
  };

  const page = {
    /** 在页面里算一个表达式（可以是 Promise），返回能转成 JSON 的结果 */
    eval: evaluate,
    /** 等到表达式为真（默认最多 3 秒），返回它的值 */
    async waitFor(expression, what = expression, timeout = 3000) {
      const end = Date.now() + timeout;
      for (;;) {
        const v = await evaluate(expression).catch(() => null);
        if (v) return v;
        if (Date.now() > end) throw new Error(`${timeout} 毫秒内没等到：${what}`);
        await new Promise((ok) => setTimeout(ok, 30));
      }
    },
    sleep: (ms) => new Promise((ok) => setTimeout(ok, ms)),
    /** 宿主打开插件：调插件的 onEnter（payload 同 docs/plugin-format.md，没写的项给默认值），等它跑完 */
    enter: (payload = {}) => evaluate(`Promise.resolve(window.__testHost.enter(${JSON.stringify(payload)}))`),
    /** 宿主要关掉页面：调 onPluginOut 登记的，等它们跑完 */
    out: () => evaluate("window.__testHost.out().then(() => true)"),
    /** 分离成独立窗口：调 onDetach，返回它给的 state */
    detach: () => evaluate("window.__testHost.detach()"),
    async key(...combos) {
      for (const combo of combos) for (const e of keyEvents(combo)) await s("Input.dispatchKeyEvent", e);
    },
    /** 像输入法上屏一样插入文字 */
    type: (text) => s("Input.insertText", { text }),
    click: (selector) => mouse(selector, "left"),
    rightClick: (selector) => mouse(selector, "right"),
    focus: (selector) => evaluate(`document.querySelector(${JSON.stringify(selector)}).focus()`),
    text: (selector) => evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent ?? null`),
    /** 假 helper 记下的调用（method 不写 = 全部）：[{ method, args }] */
    calls: (method) => evaluate(`window.__testHost.calls.filter((c) => ${JSON.stringify(method ?? null)} === null || c.method === ${JSON.stringify(method ?? null)})`),
    /** helper.files 里现在的 { 名字: 文字 } */
    files: () => evaluate("Object.fromEntries([...window.__testHost.files].map(([n, f]) => [n, f.text]))"),
    db: (key) => evaluate(`window.__db.has(${JSON.stringify(key)}) ? window.__db.get(${JSON.stringify(key)}) : null`),
    async screenshot(path) {
      const { data } = await s("Page.captureScreenshot", { format: "png" });
      writeFileSync(path, Buffer.from(data, "base64"));
    },
    /** 关掉页面，返回页面里出过的 JS 错误（测试最后断言它是空的） */
    async close() {
      const errors = await evaluate("window.__testHost.errors").catch((e) => [String(e)]);
      await send("Target.closeTarget", { targetId });
      stop(server);
      return errors;
    },
  };
  return page;
}
