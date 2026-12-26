// 面板页面（src/panel/Panel.svelte）的行为：真的页面 + 假的 Rust，见 base.mjs。在仓库根目录跑：node --test 'src/test/*.test.mjs'
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { hit, openBase, panelOpen } from "./base.mjs";
import { closeBrowser, skip } from "./page.mjs";

after(closeBrowser);

const PAGE = { "index.html": "<!doctype html><html><head></head><body>插件页面</body></html>" };
const features = ["a", "b", "c", "d", "e", "f"].map((c) => hit(c));

async function openPanel(open, { commands, ...config } = {}) {
  const page = await openBase("index.html", {
    plugins: { demo: PAGE },
    ...config,
    commands: { focus_plugin_window: false, search_plugins: features.slice(0, 5), panel_features: features, ...commands },
  });
  await page.emit("panel-open", panelOpen(open));
  await page.waitFor("document.querySelector('main').childElementCount > 0", "面板有内容");
  return page;
}
// 打开的是哪个功能（标题栏上的名字）；没打开插件 = null
const opened = (page) => page.text("main header .label");
const highlighted = (page) =>
  page.eval("[...document.querySelectorAll('.tile')].filter((t) => t.matches('.active, :focus-visible')).map((t) => t.id)");
const inSearchBox = "document.activeElement?.matches('.search input')";
async function search(page) {
  await page.type("x");
  await page.waitFor("document.querySelectorAll('.in-search .tile').length === 5", "搜索结果");
}

test("文字面板：回车打开焦点所在的那一格；没动过焦点时是第一格", { skip }, async () => {
  let page = await openPanel({ text: "选中的字", features });
  await page.key("Tab", "Tab", "Tab");
  assert.deepEqual(await highlighted(page), ["tile-demo-c"], "只亮焦点那一格");
  await page.key("Enter");
  await page.waitFor("document.querySelector('main header .label')");
  assert.equal(await opened(page), "c");
  assert.deepEqual(await page.close(), []);

  page = await openPanel({ text: "选中的字", features });
  await page.key("Enter");
  await page.waitFor("document.querySelector('main header .label')");
  assert.equal(await opened(page), "a");
  assert.deepEqual(await page.close(), []);
});

test("文字面板：Tab 之后方向键从那一格接着走，焦点跟着，始终只亮一格", { skip }, async () => {
  const page = await openPanel({ text: "选中的字", features });
  await page.key("Tab", "Tab", "ArrowRight");
  await page.waitFor("document.activeElement.id === 'tile-demo-c'", "焦点跟到第三格");
  assert.deepEqual(await highlighted(page), ["tile-demo-c"]);
  await page.key("ArrowLeft", "ArrowLeft");
  await page.waitFor("document.activeElement.id === 'tile-demo-a'", "焦点跟到第一格");
  await page.key("ArrowDown");
  await page.waitFor("document.activeElement.id === 'tile-demo-e'", "往下走一排");
  await page.key("Enter");
  await page.waitFor("document.querySelector('main header .label')");
  assert.equal(await opened(page), "e");
  assert.deepEqual(await page.close(), []);
});

test("搜索框里：回车打开第一条，方向键选中时焦点留在搜索框", { skip }, async () => {
  const page = await openPanel();
  await page.waitFor(inSearchBox);
  await search(page);
  await page.key("ArrowDown");
  assert.equal(await page.eval(inSearchBox), true);
  assert.deepEqual(await highlighted(page), ["tile-demo-e"]);
  await page.key("ArrowUp", "Enter");
  await page.waitFor("document.querySelector('main header .label')");
  assert.equal(await opened(page), "a");
  assert.deepEqual(await page.close(), []);
});

test("搜索框里：输入法选字时的回车不打开结果，选完字再按才打开", { skip }, async () => {
  const page = await openPanel();
  await page.waitFor(inSearchBox);
  await search(page);
  const enter = (isComposing) =>
    page.eval(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: ${isComposing}, bubbles: true, cancelable: true }))`);
  assert.equal(await enter(true), true, "没拦下，留给输入法");
  assert.equal((await page.calls("count_launch")).length, 0);
  await enter(false);
  await page.waitFor("document.querySelector('main header .label')");
  assert.equal((await page.calls("count_launch")).length, 1);
  assert.deepEqual(await page.close(), []);
});

test("结果还没回来时按了回车、又按 Esc 清空：那次回车作废，再搜索不会自己打开", { skip }, async () => {
  // 第一次搜索一直没回来
  const search_plugins = `(args) => (args.query === "a" ? new Promise(() => {}) : [])`;
  const page = await openPanel({}, { commands: { search_plugins: new Function("return " + search_plugins)() } });
  await page.type("a");
  await page.key("Enter");
  await page.key("Escape");
  await page.eval(`window.__testConfig.commands.search_plugins = () => ${JSON.stringify(features.slice(0, 5))}`);
  await search(page);
  await page.eval("new Promise((ok) => setTimeout(ok, 100))");
  assert.equal(await opened(page), null);
  assert.deepEqual(await page.close(), []);
});

test("焦点在「清空」上按回车只清空，不打开第一条；清空后接着打字还在搜索框", { skip }, async () => {
  const page = await openPanel({ pins: features.slice(0, 2) });
  await page.waitFor(inSearchBox);
  await search(page);
  await page.key("Tab", "Enter");
  await page.waitFor("document.querySelector('.search input').value === ''", "清空了");
  assert.equal((await page.calls("count_launch")).length, 0);
  assert.equal((await page.calls("focus_plugin_window")).length, 0);
  await page.waitFor(inSearchBox, "焦点回到搜索框");
  assert.deepEqual(await page.close(), []);
});

test("焦点在「全部」上按回车打开全部功能页，不打开方向键选中的图标", { skip }, async () => {
  const page = await openPanel({ pins: features.slice(0, 2) });
  await page.waitFor(inSearchBox);
  await page.key("ArrowDown");
  assert.deepEqual(await highlighted(page), ["tile-demo-a"]);
  await page.key("Tab", "Enter");
  await page.waitFor("document.querySelector('.all')", "全部功能页");
  assert.equal((await page.calls("focus_plugin_window")).length, 0);
  assert.deepEqual(await page.close(), []);
});

test("右键菜单：Tab 到一项按回车执行这一项", { skip }, async () => {
  const page = await openPanel({ pins: features.slice(0, 2) }, { commands: { unpin_feature: features.slice(1, 2) } });
  await page.rightClick("#tile-demo-a");
  await page.waitFor("document.querySelector('#menu-unpin')");
  await page.focus("#menu-unpin");
  await page.key("Enter");
  await page.waitFor("!document.querySelector('#tile-demo-a')", "移除了");
  assert.deepEqual((await page.calls("unpin_feature")).map((c) => c.args), [{ plugin: "demo", code: "a" }]);
  await page.waitFor(inSearchBox, "焦点回到搜索框");
  assert.deepEqual(await page.close(), []);
});

test("「添加」页：添加后、按 Esc 返回后，直接打字就进搜索框，搜索框只重新出现一次", { skip }, async () => {
  const page = await openPanel({ pins: features.slice(0, 1) }, { commands: { pin_feature: features.slice(0, 2) } });
  await page.eval(`window.__inputs = 0; new MutationObserver((list) => {
    for (const m of list) for (const n of m.addedNodes) if (n.querySelector?.(".search input") || n.matches?.(".search")) window.__inputs++;
  }).observe(document.querySelector("main"), { childList: true, subtree: true })`);
  for (const leave of [() => page.click("#tile-demo-b"), () => page.key("Escape")]) {
    await page.click("#pin-add");
    await page.waitFor("document.querySelector('main ul')", "「添加」页");
    await page.eval("window.__inputs = 0");
    await leave();
    await page.waitFor(inSearchBox, "焦点在搜索框");
    assert.equal(await page.eval("window.__inputs"), 1);
  }
  await page.type("字");
  assert.equal(await page.eval("document.querySelector('.search input').value"), "字");
  assert.deepEqual(await page.close(), []);
});

test("「添加」还没存完面板就藏起来了：不会把我的面板又打开", { skip }, async () => {
  const page = await openPanel(
    {},
    { commands: { pin_feature: () => new Promise((ok) => (window.__pinned = () => ok([]))) } },
  );
  await page.click("#pin-add");
  await page.waitFor("document.querySelector('main ul')", "「添加」页");
  await page.click("#tile-demo-b");
  await page.waitFor("window.__pinned");
  await page.emit("panel-hidden");
  await page.waitFor("document.querySelector('main').childElementCount === 0", "清空了");
  await page.eval("window.__pinned(); new Promise((ok) => setTimeout(ok, 50))");
  assert.equal(await page.eval("document.querySelector('main').childElementCount"), 0);
  assert.deepEqual(await page.close(), []);
});

// 按下 Esc 到插件页面卸掉过了多少毫秒，时刻都在页面里记
const watchLeave = `(() => {
  addEventListener("keydown", (e) => e.key === "Escape" && (window.__esc = performance.now()), true);
  new MutationObserver(() => {
    if (window.__esc && !window.__gone && !document.querySelector("main iframe")) window.__gone = performance.now();
  }).observe(document.querySelector("main"), { childList: true, subtree: true });
})()`;

test("插件页面还没加载完就返回：马上返回，不等", { skip }, async () => {
  const page = await openPanel({ pins: features }, { hold: ["index.html"] });
  await page.click("#tile-demo-a");
  await page.waitFor("document.querySelector('main iframe')");
  await page.eval(watchLeave);
  await page.key("Escape");
  await page.waitFor("window.__gone", "返回了");
  const ms = await page.eval("window.__gone - window.__esc");
  assert.ok(ms < 250, `等了 ${ms} 毫秒`);
  assert.deepEqual(await page.close(), []);
});

test("带着选中文字打开、插件页面还没加载完就收起：等内容送到、存好再卸；一直加载不完也不会一直等", { skip }, async () => {
  const saves = `<!doctype html><html><head></head><body><script>
    let entered;
    helper.onEnter(({ text }) => (entered = helper.db.set("text", text)));
    helper.onPluginOut(() => entered);
  </script></body></html>`;
  // 返回（Esc）和面板藏起（点别处）两条路
  for (const close of [(page) => page.key("Escape"), (page) => page.emit("panel-hidden")]) {
    const page = await openPanel({ text: "要存的字", features }, { plugins: { demo: { "index.html": saves } }, delay: { "index.html": 200 } });
    await page.click("#tile-demo-a");
    await page.waitFor("document.querySelector('main iframe')");
    await close(page);
    await page.waitFor("!document.querySelector('main iframe')", "插件卸掉了");
    assert.equal(await page.eval("window.__testHost.db.get('text')"), "要存的字");
    assert.deepEqual(await page.close(), []);
  }
  const stuck = await openPanel({ text: "要存的字", features }, { hold: ["index.html"] });
  await stuck.click("#tile-demo-a");
  await stuck.waitFor("document.querySelector('main iframe')");
  await stuck.eval(watchLeave);
  await stuck.key("Escape");
  await stuck.waitFor("window.__gone", "返回了");
  assert.ok((await stuck.eval("window.__gone - window.__esc")) < 1000);
  assert.deepEqual(await stuck.close(), []);
});

test("插件页面正在处理 onEnter 时返回：等它存好再卸掉", { skip }, async () => {
  const slow = `<!doctype html><html><head></head><body><script>
    let entered;
    helper.onEnter(({ text }) => { entered = new Promise((ok) => setTimeout(ok, 200)).then(() => helper.db.set("text", text)); });
    helper.onPluginOut(() => entered);
  </script></body></html>`;
  const page = await openPanel({ text: "要存的字", features }, { plugins: { demo: { "index.html": slow } } });
  await page.eval(watchLeave);
  // 加载完、刚收到 enter 就按 Esc（面板在 iframe 的 load 里发 enter，等它处理完这个事件）
  await page.eval(`new Promise((ok) => {
    document.addEventListener("load", (e) => e.target.tagName === "IFRAME" && setTimeout(ok), true);
    document.querySelector("#tile-demo-a").click();
  }).then(() => { dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })); })`);
  await page.waitFor("window.__gone", "返回了");
  assert.equal(await page.eval("window.__testHost.db.get('text')"), "要存的字");
  assert.deepEqual(await page.close(), []);
});

test("连按两次 Ctrl+D：只开一个窗口，插件要带过去的东西不丢", { skip }, async () => {
  const keeps = `<!doctype html><html><head></head><body><script>
    helper.onDetach(() => new Promise((ok) => setTimeout(() => ok({ keep: 1 }), 50)));
  </script></body></html>`;
  const page = await openPanel({ text: "字", features }, { plugins: { demo: { "index.html": keeps } } });
  await page.eval(`new Promise((ok) => {
    document.addEventListener("load", (e) => e.target.tagName === "IFRAME" && setTimeout(ok), true);
    document.querySelector("#tile-demo-a").click();
  }).then(() => { for (let i = 0; i < 2; i++) dispatchEvent(new KeyboardEvent("keydown", { code: "KeyD", ctrlKey: true })); })`);
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'open_plugin_window')");
  // 比等不到回话的上限（0.5 秒）再长一点，第二次要是还在等也该有结果了
  await page.eval("new Promise((ok) => setTimeout(ok, 700))");
  assert.deepEqual((await page.calls("open_plugin_window")).map((c) => c.args.enter.state), [{ keep: 1 }]);
  assert.deepEqual(await page.close(), []);
});

const card = (page) => page.text("#toast-error .msg");
const app = hit("app-id", { plugin_id: "@app", kind: "app", label: "Visual Studio" });
const MISSING = "未找到「Visual Studio」，可能已卸载";
const failing = { search_plugins: [app], open_app: () => { throw "未找到「Visual Studio」，可能已卸载"; } };

test("应用打不开：底部说明原因，面板和选中项不动；下一次按键、点击、点 × 都收掉", { skip }, async () => {
  const page = await openPanel({}, { commands: failing });
  await page.type("vis");
  await page.waitFor("document.querySelector('.in-search .tile')", "搜索结果");
  const waysToClose = [() => page.key("ArrowRight"), () => page.click(".search"), () => page.click("#toast-error button")];
  for (const close of waysToClose) {
    await page.key("Enter");
    await page.waitFor("document.querySelector('#toast-error')", "提示");
    assert.equal(await card(page), MISSING);
    assert.equal(await page.eval("document.querySelectorAll('.in-search .tile').length"), 1, "搜索结果还在");
    // 对照：只按 Ctrl 这类修饰键不算操作
    await page.eval(`dispatchEvent(new KeyboardEvent("keydown", { key: "Control" }))`);
    assert.equal(await card(page), MISSING);
    await close();
    assert.equal(await card(page), null);
    await page.eval("document.querySelector('.search input').focus()");
  }
  assert.deepEqual((await page.calls("open_app"))[0].args, { id: "app-id", name: "Visual Studio", how: "open" });
  assert.deepEqual(await page.close(), []);
});

test("操作成功的没有提示；还没回话面板就藏起来的，下次打开也不冒出来", { skip }, async () => {
  const page = await openPanel({}, { commands: { ...failing, open_app: () => new Promise((_, no) => (window.__no = no)) } });
  await page.type("vis");
  await page.waitFor("document.querySelector('.in-search .tile')", "搜索结果");
  await page.key("Enter");
  await page.emit("panel-hidden");
  await page.eval("new Promise((ok) => setTimeout(ok, 50))");
  await page.eval("window.__no('晚到的错误')");
  await page.emit("panel-open", panelOpen({}));
  await page.eval("new Promise((ok) => setTimeout(ok, 50))");
  assert.equal(await card(page), null);
  assert.deepEqual(await page.close(), []);
});

test("移除没存上：图标还在，说明原因；很长的原因最多四行，面板够高、不裁掉", { skip }, async () => {
  const why = "设置文件无法读取，更改未保存。" + "C:\\很长的路径".repeat(40);
  const page = await openPanel({ pins: features.slice(0, 1) }, { commands: { unpin_feature: new Function(`throw ${JSON.stringify(why)}`) } });
  await page.eval(`document.querySelector("#tile-demo-a").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, clientX: 40, clientY: 90 }))`);
  await page.waitFor("document.querySelector('#menu-unpin')");
  await page.click("#menu-unpin");
  await page.waitFor("document.querySelector('#toast-error')", "提示");
  assert.equal(await card(page), why);
  assert.ok(await page.eval("!!document.querySelector('#tile-demo-a')"), "图标还在");
  const fits = await page.eval(`(() => {
    const box = document.querySelector("#toast-error").getBoundingClientRect(), main = document.querySelector("main").getBoundingClientRect();
    const msg = document.querySelector("#toast-error .msg");
    return { inside: box.top >= main.top && box.bottom <= main.bottom && box.left >= main.left && box.right <= main.right, lines: Math.round(msg.clientHeight / parseFloat(getComputedStyle(msg).lineHeight)) };
  })()`);
  assert.deepEqual(fits, { inside: true, lines: 4 });
  assert.deepEqual(await page.close(), []);
});

test("不显示页面的功能（网页搜索）打不开浏览器：由面板说；它读设置这类内部调用失败不说", { skip }, async () => {
  const engine = hit("bing", { plugin_id: "web-search", label: "Bing 搜索", main_hide: true });
  for (const [method, shown] of [["openUrl", "打不开"], ["dbGet", null]]) {
    const host_call = new Function("a", "builtin", `if (a.method === ${JSON.stringify(method)}) throw "打不开"; return builtin.host_call(a);`);
    const page = await openPanel({ text: "你好", features: [engine] }, { plugins: { "web-search": "builtin-plugins/web-search" }, commands: { host_call } });
    await page.click("#tile-web-search-bing");
    await page.waitFor(`window.__testHost.calls.some((c) => c.method === "host_call" && c.args.method === ${JSON.stringify(method)})`);
    await page.eval("new Promise((ok) => setTimeout(ok, 100))");
    assert.equal(await card(page), shown);
    await page.close();
  }
});
