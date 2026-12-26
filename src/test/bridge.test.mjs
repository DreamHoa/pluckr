// src/bridge.js 的测试：插件 iframe 和宿主接口之间的那一层。在仓库根目录跑：node --test 'src/test/*.test.mjs'
// 不起浏览器：window 只造 bridge 用到的两样（收消息的 addEventListener、Tauri 的 invoke），插件页面用一个记下收到什么的假窗口代替。
import assert from "node:assert/strict";
import { mock, test } from "node:test";

const listeners = [];
// 记下每次调 Rust：{ cmd, args, resolve, reject }，由测试决定什么时候回、回什么
const invokes = [];
// Tauri 的通道（Channel）登记的回调：Rust 往通道里发消息 = 调 callbacks[通道 id - 1]({ index 第几条, message })
const callbacks = [];
globalThis.window = {
  addEventListener: (type, fn) => type === "message" && listeners.push(fn),
  __TAURI_INTERNALS__: {
    invoke: (cmd, args) => new Promise((resolve, reject) => invokes.push({ cmd, args, resolve, reject })),
    transformCallback: (fn) => callbacks.push(fn),
    unregisterCallback: () => {},
  },
};

const { clampHeight, detachState, enter, leave, listenPlugins, savePage } = await import("../bridge.js");

const ORIGIN = "http://plugin.demo.localhost";
// 假的插件页面：sent 里是宿主发给它的消息
const page = () => ({
  sent: [],
  postMessage(message) {
    this.sent.push(message);
  },
});
// 加载好的插件页面：发过 enter 的（sent 从 enter 之后记起）
const loaded = () => {
  const p = page();
  enter({ contentWindow: p }, { code: "a" }, "panel");
  p.sent.length = 0;
  return p;
};
// 插件页面发消息给宿主
const post = (source, data) => Promise.all(listeners.map((fn) => fn({ data, source, origin: ORIGIN })));
// 让排着的 Promise 都往前走一步
const settle = () => new Promise((resolve) => setImmediate(resolve));

const known = page();
const hidden = page();
const closed = [];
listenPlugins((source) =>
  source === known
    ? { hit: { plugin_id: "demo" }, local: { outPlugin: () => closed.push("out"), setHeight: ({ height }) => clampHeight(height) } }
    : null,
);

test("只认自己打开的插件页面，插件 id 由宿主定", async () => {
  invokes.length = 0;
  // 干扰数据：一样的消息，从不认识的页面发来
  await post(hidden, { __helper: 1, id: 1, method: "dbGet", args: { key: "k" } });
  await settle();
  assert.equal(invokes.length, 0);
  assert.deepEqual(hidden.sent, []);

  // 消息里自称别的插件也没用：交给 Rust 的 id 是宿主自己记的那个
  post(known, { __helper: 1, id: 2, method: "dbGet", args: { key: "k" }, plugin: "other" });
  await settle();
  assert.deepEqual(invokes.map((i) => [i.cmd, i.args]), [["host_call", { plugin: "demo", method: "dbGet", args: { key: "k" } }]]);
  invokes[0].resolve("v");
  await settle();
  assert.deepEqual(known.sent.at(-1), { __helper: 1, id: 2, result: "v", ok: true });

  // 干扰数据：没带 __helper 标记的消息不理
  await post(known, { id: 3, method: "dbGet", args: {} });
  await settle();
  assert.equal(invokes.length, 1);
});

test("writeBytes：内容转成 base64 交给 Rust；别的接口的参数原样", async () => {
  invokes.length = 0;
  post(known, { __helper: 1, id: 30, method: "filesWriteBytes", args: { name: "assets/a.png", data: new Uint8Array([0, 255, 1, 2, 3]).subarray(1, 4) } });
  await settle();
  assert.deepEqual(invokes[0].args, { plugin: "demo", method: "filesWriteBytes", args: { name: "assets/a.png", dataBase64: "/wEC" } });
  invokes[0].resolve(null);
  await settle();
  // 干扰数据：内容不是二进制，不发给 Rust、直接回错
  post(known, { __helper: 1, id: 31, method: "filesWriteBytes", args: { name: "a.png", data: "abc" } });
  await settle();
  assert.equal(invokes.length, 1);
  assert.equal(known.sent.at(-1).ok, false);
  post(known, { __helper: 1, id: 32, method: "filesWrite", args: { name: "a.md", text: "x" } });
  await settle();
  assert.deepEqual(invokes[1].args.args, { name: "a.md", text: "x" });
  invokes[1].resolve(null);
  await settle();
});

test("宿主接口一个接一个发，fetch 不排队；出错回给插件", async () => {
  invokes.length = 0;
  known.sent.length = 0;
  post(known, { __helper: 1, id: 10, method: "dbSet", args: { key: "a", value: 1 } });
  post(known, { __helper: 1, id: 11, method: "dbSet", args: { key: "a", value: 2 } });
  post(known, { __helper: 1, id: 12, method: "fetch", args: { url: "https://example.com", body: new Uint8Array([0, 255]) } });
  await settle();
  const calls = () => invokes.filter((i) => i.cmd === "host_call");
  const fetches = () => invokes.filter((i) => i.cmd === "host_fetch");
  // 第二次存要等第一次存完才发；fetch 不等（请求体是字节，转成 base64 交给 Rust）
  assert.deepEqual(calls().map((i) => i.args.args.value), [1]);
  assert.deepEqual(fetches().map((i) => i.args.args.bodyBase64), ["AP8="]);
  calls()[0].reject("磁盘满了");
  await settle();
  assert.deepEqual(known.sent[0], { __helper: 1, id: 10, ok: false, error: "磁盘满了" });
  // 前一个出错不耽误后一个
  assert.deepEqual(calls().map((i) => i.args.args.value), [1, 2]);
  calls()[1].resolve(null);

  // fetch 的回应：字节用 base64 传回来，按 Content-Type 里的 charset 解成文字（这里是 GBK 的「中文」）
  fetches()[0].resolve({ status: 200, headers: { "content-type": "text/plain; charset=gbk" }, body: "1tDOxA==" });
  await settle();
  const reply = known.sent.find((m) => m.id === 12);
  assert.deepEqual([reply.ok, reply.result.status, reply.result.text], [true, 200, "中文"]);
});

test("fetchStream：内容一段一段交给插件，切在半个字上的等下一段拼上，收完才答复", async () => {
  invokes.length = 0;
  known.sent.length = 0;
  post(known, { __helper: 1, id: 20, method: "fetchStream", args: { url: "https://example.com", method: "POST", body: "{}" } });
  await settle();
  const call = invokes.find((i) => i.cmd === "host_fetch_stream");
  assert.deepEqual([call.args.plugin, call.args.args], ["demo", { url: "https://example.com", method: "POST", body: "{}" }]);
  let index = 0;
  const fromRust = (message) => callbacks[call.args.onPart.id - 1]({ index: index++, message });
  const head = { status: 200, headers: { "content-type": "text/event-stream" } };
  // 「你好」是 6 个字节，切成 4 + 2：第二个字切在中间
  const bytes = Buffer.from("你好");
  fromRust(head);
  fromRust(bytes.subarray(0, 4).toString("base64"));
  assert.deepEqual(known.sent, [{ __helper: 1, id: 20, chunk: "你" }]);
  fromRust(bytes.subarray(4).toString("base64"));
  fromRust(null);
  await settle();
  // 干扰数据：通道里收完了，但 Rust 那次调用还没回来，不能先答复
  assert.deepEqual(known.sent, [{ __helper: 1, id: 20, chunk: "你" }, { __helper: 1, id: 20, chunk: "好" }]);
  call.resolve(null);
  await settle();
  assert.deepEqual(known.sent.at(-1), { __helper: 1, id: 20, result: head, ok: true });

  // 连不上：照常报错给插件
  post(known, { __helper: 1, id: 21, method: "fetchStream", args: { url: "https://example.com" } });
  await settle();
  invokes.at(-1).reject("连不上");
  await settle();
  assert.deepEqual(known.sent.at(-1), { __helper: 1, id: 21, ok: false, error: "连不上" });
});

test("只和页面有关的接口页面自己处理，不到 Rust", async () => {
  invokes.length = 0;
  known.sent.length = 0;
  await post(known, { __helper: 1, id: 20, method: "setHeight", args: { height: 5000 } });
  await post(known, { __helper: 1, id: 21, method: "outPlugin" });
  await settle();
  assert.equal(invokes.length, 0);
  assert.deepEqual(known.sent, [
    { __helper: 1, id: 20, result: 900, ok: true },
    { __helper: 1, id: 21, result: 1, ok: true },
  ]);
  assert.deepEqual(closed, ["out"]);
  // 干扰数据：对象自带的名字（constructor）不是页面处理的接口，照常交给 Rust（那边会说没有这个接口）
  post(known, { __helper: 1, id: 22, method: "constructor" });
  await settle();
  assert.deepEqual(invokes.map((i) => i.args.method), ["constructor"]);
  invokes[0].reject("未知的宿主接口：constructor");
  await settle();
});

test("leave：通知插件要关了，等它回话或等到超时，只通知一次", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const a = loaded();
    let done = false;
    const waitA = leave({ contentWindow: a }).then(() => (done = true));
    assert.deepEqual(a.sent, [{ __helper: 1, event: "out" }]);
    // 干扰数据：别的页面回的「存好了」不算
    await post(page(), { __helper: 1, event: "outDone" });
    await settle();
    assert.equal(done, false);
    await post(a, { __helper: 1, event: "outDone" });
    await waitA;
    // 通知过的再调直接返回，不再通知
    await leave({ contentWindow: a });
    assert.equal(a.sent.length, 1);

    // 插件一直不回：等 0.5 秒就不等了
    const b = loaded();
    done = false;
    const waitB = leave({ contentWindow: b }).then(() => (done = true));
    mock.timers.tick(499);
    await settle();
    assert.equal(done, false);
    mock.timers.tick(1);
    await waitB;
    // 没有页面（iframe 已经卸掉）不用等
    await leave(undefined);
  } finally {
    mock.timers.reset();
  }
});

test("leave、detachState：还没加载好的页面不通知、不等；调过宿主接口的算加载好了", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const blank = page();
    await leave({ contentWindow: blank });
    assert.equal(await detachState({ contentWindow: blank }), null);
    assert.deepEqual(blank.sent, []);
    // 干扰：没等到 enter，但脚本已经在跑、调过宿主接口的，照常通知
    await post(known, { __helper: 1, id: 40, method: "setHeight", args: { height: 100 } });
    known.sent.length = 0;
    const wait = leave({ contentWindow: known });
    assert.deepEqual(known.sent, [{ __helper: 1, event: "out" }]);
    await post(known, { __helper: 1, event: "outDone" });
    await wait;
  } finally {
    mock.timers.reset();
  }
});

test("savePage：正在存的时候又调，等存完再存一次，这期间多次调只多存一次；上一次出错不连累下一次", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const a = loaded();
    const frame = { contentWindow: a };
    const save = { __helper: 1, event: "save" };
    const results = [];
    const call = (name) => savePage(frame).then(() => results.push(`${name} 好`), (e) => results.push(`${name} ${e.timeout ? "超时" : e.message}`));
    const all = [call(1), call(2), call(3)];
    assert.deepEqual(a.sent, [save]);
    await post(a, { __helper: 1, event: "saveDone", error: "填错了" });
    await settle();
    assert.deepEqual(results, ["1 填错了"]);
    assert.deepEqual(a.sent, [save, save]);
    await post(a, { __helper: 1, event: "saveDone" });
    await Promise.all(all);
    assert.deepEqual(results, ["1 填错了", "2 好", "3 好"]);
    // 都存完了：再过很久也没有谁还在等、报超时；再调是新的一次
    mock.timers.tick(20000);
    await settle();
    assert.equal(results.length, 3);
    const again = call(4);
    assert.equal(a.sent.length, 3);
    mock.timers.tick(10000);
    await again;
    assert.equal(results.at(-1), "4 超时");
  } finally {
    mock.timers.reset();
  }
});

test("detachState：拿到插件要带到新窗口的东西，超时就是 null", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const a = loaded();
    const got = detachState({ contentWindow: a });
    const same = detachState({ contentWindow: a }); // 还没回话又调：合用同一次
    assert.deepEqual(a.sent, [{ __helper: 1, event: "detach" }]);
    await post(a, { __helper: 1, event: "detachDone", state: { text: "hi" } });
    assert.deepEqual([await got, await same], [{ text: "hi" }, { text: "hi" }]);

    const b = loaded();
    const none = detachState({ contentWindow: b });
    mock.timers.tick(500);
    assert.equal(await none, null);
    assert.equal(await detachState(undefined), null);
  } finally {
    mock.timers.reset();
  }
});

test("clampHeight 把插件报的高度收在 40～900", () => {
  assert.deepEqual([clampHeight(10), clampHeight(40), clampHeight(123.6), clampHeight(900), clampHeight(901), clampHeight("x")], [40, 40, 124, 900, 900, 40]);
});
