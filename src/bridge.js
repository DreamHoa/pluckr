// 插件 iframe ↔ 宿主接口，面板（Panel.svelte）和插件独立窗口（PluginWindow.svelte）共用。
// 插件里的 window.helper（src-tauri/src/protocol.rs 注入）用 postMessage 发来调用，这里转给 Rust：
// fetch、fetchStream 交给 host_fetch、host_fetch_stream（异步，后台线程等网络），其余交给 host_call（也在后台线程）；
// 只和所在页面有关的（outPlugin、setHeight、escape、detach）由页面自己在 local 里处理。
// host_call 在 Rust 那边是多个线程同时跑，所以这里排好队一个接一个发：插件先存的先落盘（fetch 不排队，免得等网络时存不了数据）
import { invoke, Channel } from "@tauri-apps/api/core";

// 插件页面加载完（或再次被打开）时告诉它：{ code 哪个功能, text 拿到什么文字, type 怎么打开的（plugins.rs 的 Hit.kind）,
// files 选中的文件（[{ path, name }]，没选文件就是空的）}，加上 where 在哪里（auto 自动运行区 / panel 面板 / window 独立窗口）
export function enter(frame, payload, where) {
  frame?.contentWindow?.postMessage({ __helper: 1, event: "enter", payload: { files: [], ...payload, where } }, "*");
}

// 插件页面要被卸掉（面板藏起、返回、分离、关独立窗口……）前先调这个：通知插件（helper.onPluginOut），
// 等它回「存好了」再卸，最多等 OUT_WAIT 毫秒（照 uTools 的 onPluginOut）。等的期间页面照常在、宿主接口照常能调。
// 同一个页面只通知一次，再调直接返回（例如分离时先通知过，随后面板藏起又调一次）
const OUT_WAIT = 500;
const waiting = new Map(); // 插件页面的 window → { promise, done }
const left = new WeakSet(); // 已经通知过、回过话（或等超时了）的
export function leave(frame) {
  const win = frame?.contentWindow;
  if (!win || left.has(win)) return Promise.resolve();
  if (!waiting.has(win)) {
    let done;
    const promise = new Promise((resolve) => {
      const timer = setTimeout(() => done(), OUT_WAIT);
      done = () => {
        clearTimeout(timer);
        waiting.delete(win);
        left.add(win);
        resolve();
      };
    });
    waiting.set(win, { promise, done });
    win.postMessage({ __helper: 1, event: "out" }, "*");
  }
  return waiting.get(win).promise;
}

// 插件设置窗口点「保存」时调这个：让插件自己的设置页存（helper.onSave 登记的，可以是 async）。插件报错（如有填错的）就 reject，
// 带着它的说明；页面没登记就马上回话。存的是用户的设置，等得久一些（SAVE_WAIT），页面坏了没回话才算失败
const SAVE_WAIT = 10000;
const saving = new Map(); // 插件页面的 window → 收到 saveDone 时调的
export function savePage(frame) {
  const win = frame?.contentWindow;
  if (!win) return Promise.resolve();
  return new Promise((resolve, reject) => {
    // 超时：error 里只标 timeout，给人看的话由显示它的页面写（这里是通道，不管界面语言）
    const timer = setTimeout(() => done({ timeout: true }), SAVE_WAIT);
    const done = (msg) => {
      clearTimeout(timer);
      saving.delete(win);
      if (msg.timeout) reject(Object.assign(new Error("timeout"), { timeout: true }));
      else if (msg.error) reject(new Error(msg.error));
      else resolve();
    };
    saving.set(win, done);
    win.postMessage({ __helper: 1, event: "save" }, "*");
  });
}

// 分离成独立窗口前调这个：问插件要带到新窗口的东西（helper.onDetach 登记的函数返回的），最多等 OUT_WAIT 毫秒，没登记、超时都是 null。
// 新窗口里插件重新加载，onEnter 的 state 就是它（只在内存里传，不写硬盘：翻译插件带走已经翻好的结果，不用再发一次请求）
const detaching = new Map(); // 插件页面的 window → resolve
export function detachState(frame) {
  const win = frame?.contentWindow;
  if (!win) return Promise.resolve(null);
  return new Promise((resolve) => {
    const timer = setTimeout(() => done(null), OUT_WAIT);
    const done = (state) => {
      clearTimeout(timer);
      detaching.delete(win);
      resolve(state);
    };
    detaching.set(win, done);
    win.postMessage({ __helper: 1, event: "detach" }, "*");
  });
}

// helper.fetch：内容在 Rust 那边按字节收发，和这里之间用 base64 传（src-tauri/src/http.rs）。
// 请求体是 ArrayBuffer / Uint8Array 等就转成 bodyBase64；回应按 responseType 给 ArrayBuffer，
// 或按 Content-Type 里的 charset 解成文字（网页自带的 TextDecoder 认 GBK、Shift_JIS 等，不认识的按 UTF-8）
const toBase64 = (u8) => {
  let s = "";
  for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode(...u8.subarray(i, i + 0x8000));
  return btoa(s);
};
const fromBase64 = (b64) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
function decoderFor(contentType = "") {
  const label = /charset\s*=\s*"?([^";\s]+)/i.exec(contentType)?.[1] ?? "utf-8";
  try {
    return new TextDecoder(label);
  } catch {
    return new TextDecoder();
  }
}
// 请求体转成 Rust 那边认的样子
function withBody({ body, ...args }) {
  if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) {
    args.bodyBase64 = toBase64(new Uint8Array(body.buffer ?? body, body.byteOffset ?? 0, body.byteLength));
  } else {
    args.body = body;
  }
  return args;
}
// helper.files.writeBytes：内容（ArrayBuffer / Uint8Array）同样转成 base64 交给 Rust
function bytesArgs({ name, data }) {
  if (!(data instanceof ArrayBuffer || ArrayBuffer.isView(data))) throw new Error("writeBytes 的内容必须是 ArrayBuffer 或 Uint8Array");
  return { name, dataBase64: toBase64(new Uint8Array(data.buffer ?? data, data.byteOffset ?? 0, data.byteLength)) };
}
async function hostFetch(plugin, { responseType, ...args }) {
  const r = await invoke("host_fetch", { plugin, args: withBody(args) });
  const bytes = fromBase64(r.body);
  return responseType === "arraybuffer"
    ? { status: r.status, headers: r.headers, body: bytes.buffer }
    : { status: r.status, headers: r.headers, text: decoderFor(r.headers["content-type"]).decode(bytes) };
}

// helper.fetchStream：回应到一段就把那段文字交给 onChunk，收完才返回 { status, headers }。
// Rust 从通道里先发开头 { status, headers }，再一段一段发内容（base64），收完发 null；连不上、中途断了从 invoke 报出来。
// 一段的结尾可能正好切在一个字的中间（一个汉字 3 个字节）：TextDecoder 的 stream 模式会留着半个字，等下一段来了拼上
export async function hostFetchStream(plugin, args, onChunk) {
  const parts = new Channel();
  let head, decoder;
  const finished = new Promise((resolve) => {
    parts.onmessage = (part) => {
      if (part === null) return resolve();
      if (typeof part !== "string") {
        head = part;
        decoder = decoderFor(head.headers["content-type"]);
        return;
      }
      const text = decoder.decode(fromBase64(part), { stream: true });
      if (text) onChunk(text);
    };
  });
  await invoke("host_fetch_stream", { plugin, args: withBody(args), onPart: parts });
  await finished;
  return head;
}

// resolve(source)：消息来自哪个 iframe 的 window → { hit, local } 或 null（不认识的来源一律不理）
export function listenPlugins(resolve) {
  let queue = Promise.resolve();
  const hostCall = (plugin, method, args) => {
    const r = queue.then(() => invoke("host_call", { plugin, method, args }));
    queue = r.catch(() => {});
    return r;
  };
  window.addEventListener("message", async (e) => {
    const msg = e.data;
    if (msg?.__helper === 1 && msg.event === "outDone") return waiting.get(e.source)?.done();
    if (msg?.__helper === 1 && msg.event === "detachDone") return detaching.get(e.source)?.(msg.state ?? null);
    if (msg?.__helper === 1 && msg.event === "saveDone") return saving.get(e.source)?.(msg);
    if (!msg || msg.__helper !== 1 || !msg.method) return;
    const found = resolve(e.source);
    if (!found) return;
    const { hit, local } = found;
    const reply = { __helper: 1, id: msg.id };
    const args = msg.args ?? {};
    try {
      // 只认 local 自己写的那几个（Object.hasOwn）：constructor、toString 这类对象自带的名字不算
      reply.result = Object.hasOwn(local, msg.method)
        ? ((await local[msg.method](args)) ?? null)
        : msg.method === "fetch"
          ? await hostFetch(hit.plugin_id, args)
          : msg.method === "fetchStream"
            ? // 每一段先于最后的答复发给插件，用同一个 id 认是哪一次调用
              await hostFetchStream(hit.plugin_id, args, (chunk) => e.source.postMessage({ __helper: 1, id: msg.id, chunk }, e.origin))
            : await hostCall(hit.plugin_id, msg.method, msg.method === "filesWriteBytes" ? bytesArgs(args) : args);
      reply.ok = true;
    } catch (err) {
      reply.ok = false;
      reply.error = String(err);
    }
    e.source.postMessage(reply, e.origin);
  });
}

// setHeight 的范围
export const clampHeight = (height) => Math.min(Math.max(Math.round(Number(height) || 0), 40), 900);
