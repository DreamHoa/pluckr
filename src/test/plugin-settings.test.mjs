// 插件设置窗口（src/pluginsettings/PluginSettings.svelte）的行为：真的页面 + 假的 Rust，见 base.mjs。
// 在仓库根目录跑：node --test 'src/test/*.test.mjs'
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { openBase } from "./base.mjs";
import { closeBrowser, skip } from "./page.mjs";

after(closeBrowser);

async function openSettings(manifest, values, { commands, ...config } = {}) {
  const page = await openBase("plugin-settings.html", {
    ...config,
    globals: { __PLUGIN_SETTINGS__: { manifest: { id: "demo", name: "示例", logo: null, settings: [], settingsPage: null, ...manifest } } },
    commands: { plugin_settings: values, ...commands },
  });
  await page.waitFor("document.querySelector('#save') && !document.querySelector('#save').disabled", "表单读好了");
  return page;
}
const savedValues = async (page) => (await page.calls("save_plugin_settings")).map((c) => c.args.values);
const name = [{ key: "name", label: "名字", type: "text" }];

// 插件自己的设置页：存要 60 毫秒，存的是点保存那一刻输入框里的字；几次存叠在一起会记下来
const SLOW_PAGE = `<!doctype html><html><head></head><body><input id="v"><script>
  window.saved = []; window.running = 0; window.overlap = false;
  helper.onSave(async () => {
    if (window.running++) window.overlap = true;
    const v = document.getElementById("v").value;
    await new Promise((ok) => setTimeout(ok, 60));
    window.running--;
    if (v === "错") throw new Error("填错了");
    window.saved.push(v);
  });
</script></body></html>`;
const withPage = { settingsPage: "settings.html", settings: name };
const plugins = { demo: { "settings.html": SLOW_PAGE } };

test("双击「保存」：存好了，不报失败，两次不叠在一起，只弹一次提示", { skip }, async () => {
  const page = await openSettings(withPage, { name: "a" }, { plugins });
  await page.waitFor("document.querySelector('iframe').contentWindow.saved", "设置页加载好了");
  await page.eval(`window.__toasts = []; new MutationObserver((list) => {
    for (const m of list) for (const n of m.addedNodes) if (n.id?.startsWith("toast-")) window.__toasts.push(n.id);
  }).observe(document.querySelector(".toasts"), { childList: true, subtree: true }); 0`);
  await page.click("#save");
  await page.click("#save");
  await page.waitFor("document.querySelector('#toast-ok')", "弹「已保存」");
  // 设置页等不到回话要 10 秒才算失败：看得出来的是还有没有在等的，以及存没存叠
  assert.equal(await page.frame("iframe", "window.running"), 0, "弹提示时都存完了");
  assert.equal(await page.frame("iframe", "window.overlap"), false);
  assert.deepEqual(await page.eval("window.__toasts"), ["toast-ok"]);
  assert.deepEqual(await page.close(), []);
});

test("正在存的时候又改了再点保存：最后存下的是改过的，设置页和表单都是", { skip }, async () => {
  const page = await openSettings(withPage, { name: "a" }, { plugins });
  await page.waitFor("document.querySelector('iframe').contentWindow.saved", "设置页加载好了");
  await page.eval(`(() => {
    const inner = document.querySelector("iframe").contentWindow.document.getElementById("v");
    const outer = document.querySelector("#opt-name");
    const fill = (v) => { inner.value = v; outer.value = v; outer.dispatchEvent(new Event("input", { bubbles: true })); };
    fill("第一次");
    document.querySelector("#save").click();
    setTimeout(() => { fill("第二次"); document.querySelector("#save").click(); }, 20);
  })()`);
  await page.waitFor("document.querySelector('#toast-ok')", "弹「已保存」");
  assert.equal(await page.frame("iframe", "window.saved.at(-1)"), "第二次");
  assert.deepEqual((await savedValues(page)).at(-1), { name: "第二次" });
  assert.deepEqual(await page.close(), []);
});

test("设置页说有填错的：报它的说明，表单也不存；改对了再存就好", { skip }, async () => {
  const page = await openSettings(withPage, { name: "a" }, { plugins });
  await page.waitFor("document.querySelector('iframe').contentWindow.saved", "设置页加载好了");
  await page.frame("iframe", "document.getElementById('v').value = '错'");
  await page.click("#save");
  await page.waitFor("document.querySelector('#toast-error')", "报错");
  assert.ok((await page.text("#toast-error")).includes("保存失败：填错了"));
  assert.deepEqual(await savedValues(page), []);
  await page.frame("iframe", "document.getElementById('v').value = '对'");
  await page.click("#save");
  await page.waitFor("document.querySelector('#toast-ok')", "弹「已保存」");
  assert.deepEqual(await savedValues(page), [{ name: "a" }]);
  assert.deepEqual(await page.close(), []);
});

// 可以加多个的组里放一个排序项（plugin.json 允许这样写）
const repeated = {
  settings: [
    { key: "on", label: "服务", type: "section", repeat: true, nameKey: "title" },
    { key: "title", label: "名称", type: "text" },
    { key: "order", label: "顺序", type: "order", options: ["x", "y", "z"].map((v) => ({ value: v, label: v.toUpperCase() })) },
  ],
};
const twoCopies = { on: "true", title: "", order: "x,y,z", "on#2": "true", "title#2": "", "order#2": "z,y,x" };
const listed = (page, key) => page.eval(`[...document.querySelectorAll('[data-key="${key}"]')].map((e) => e.dataset.value).join()`);

test("可以加多个的组里的排序：各排各的，改第 2 份不动第 1 份", { skip }, async () => {
  const page = await openSettings(repeated, twoCopies);
  assert.deepEqual([await listed(page, "order"), await listed(page, "order#2")], ["x,y,z", "z,y,x"]);
  await page.focus("[id='order-order#2-z']");
  await page.key("Alt+ArrowDown");
  await page.waitFor("document.activeElement.id === 'order-order#2-z'", "焦点留在挪动的那一项上");
  assert.deepEqual([await listed(page, "order"), await listed(page, "order#2")], ["x,y,z", "y,z,x"]);
  // 干扰：改第 1 份，不动第 2 份
  await page.focus("#order-order-x");
  await page.key("Alt+ArrowDown");
  await page.click("#save");
  await page.waitFor("document.querySelector('#toast-ok')");
  assert.deepEqual(await savedValues(page), [{ ...twoCopies, order: "y,x,z", "order#2": "y,z,x" }]);
  assert.deepEqual(await page.close(), []);
});

test("拖动排序：拖着的那一项有拖动的样子（只有它），松手就没了，顺序换好", { skip }, async () => {
  const page = await openSettings(repeated, twoCopies);
  const pointer = (type, target, y) => `${target}.dispatchEvent(new PointerEvent("${type}", { button: 0, clientX: 100, clientY: ${y}, bubbles: true, cancelable: true }))`;
  const middle = (id) => `(() => { const r = document.getElementById("${id}").getBoundingClientRect(); return r.y + r.height / 2; })()`;
  await page.eval(pointer("pointerdown", "document.getElementById('order-order-x')", middle("order-order-x")));
  await page.eval(pointer("pointermove", "window", middle("order-order-z")));
  await page.waitFor("document.querySelectorAll('.order .dragging').length === 1", "有拖动的样子");
  assert.equal(await page.eval("document.querySelector('.order .dragging').id"), "order-order-x");
  assert.notEqual(await page.eval("getComputedStyle(document.querySelector('.order .dragging')).boxShadow"), "none");
  if (process.env.SHOT_DIR) {
    await page.sleep(250);
    await page.screenshot(`${process.env.SHOT_DIR}/dragging.png`);
  }
  await page.eval(pointer("pointerup", "window", 0));
  await page.waitFor("!document.querySelector('.order .dragging')", "松手后没有了");
  assert.deepEqual([await listed(page, "order"), await listed(page, "order#2")], ["y,z,x", "z,y,x"]);
  assert.deepEqual(await page.close(), []);
});
