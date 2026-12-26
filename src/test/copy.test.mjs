// 点一下就复制（src/copy.js 的 copyOnClick）用键盘操作：真的注入脚本 + 假的 Rust，见 base.mjs。
// 用鼠标点的在各插件自己的测试里。在仓库根目录跑：node --test 'src/test/*.test.mjs'
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { hit, openBase, panelOpen } from "./base.mjs";
import { closeBrowser, openPage, skip } from "./page.mjs";

after(closeBrowser);

const shot = (page, name) => process.env.SHOT_DIR && page.screenshot(`${process.env.SHOT_DIR}/${name}.png`);
const copies = async (page) => (await page.calls("copyText")).map((c) => c.args);
const outline = (page, selector) => page.eval(`getComputedStyle(document.querySelector(${JSON.stringify(selector)})).outlineStyle`);

test("span：Tab 能到，回车、空格都复制，别的键不复制；按住不放只复制一次；有焦点框", { skip }, async () => {
  const page = await openPage("plugins/calc", { width: 480, height: 60 });
  await page.enter({ code: "calc", text: "28*325+1231-213=", type: "regex", where: "auto" });
  const box = "JSON.stringify(document.querySelector('#bar .result').getBoundingClientRect())";
  const before = await page.eval(box);
  assert.equal(await outline(page, "#bar .result"), "none");
  await page.key("Tab");
  assert.equal(await page.eval("document.activeElement.matches('#bar .result[role=button]')"), true);
  assert.equal(await outline(page, "#bar .result"), "solid");
  assert.equal(await page.eval(box), before, "有没有焦点都一样大");
  await shot(page, "copy-calc-bar");
  await page.key("a", "ArrowDown");
  assert.deepEqual(await copies(page), []);
  await page.key("Enter");
  await page.waitFor("document.querySelector('.pk-copied')", "旁边提示已复制");
  await page.key("Space");
  assert.deepEqual(await copies(page), ["10118", "10118"]);
  await page.eval(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true }))`);
  assert.equal((await copies(page)).length, 2);
  assert.deepEqual(await page.close(), []);
});

test("计算稿纸：在稿纸里回车是换行，Tab 到结果上回车才复制", { skip }, async () => {
  const page = await openPage("plugins/calc");
  await page.enter({ code: "calc", where: "panel" });
  await page.type("1+2");
  await page.key("Enter");
  await page.type("2*4");
  assert.deepEqual(await copies(page), []);
  assert.equal(await page.eval("document.getElementById('editor').value"), "1 + 2\n2*4");
  await page.key("Tab", "Tab");
  await shot(page, "copy-calc-pad");
  await page.key("Enter");
  assert.deepEqual(await copies(page), ["8"]);
  assert.equal(await page.eval("document.getElementById('editor').value"), "1 + 2\n2*4", "没多出一行");
  assert.deepEqual(await page.close(), []);
});

test("button（换算页的数字）：回车、空格各复制一次，不会复制两遍；输入框里的方向键照旧换行", { skip }, async () => {
  const page = await openPage("plugins/convert");
  await page.enter({ code: "convert", text: "1 kg", type: "regex", where: "panel" });
  await page.waitFor("document.activeElement?.id === 'value-kg'", "输入框在 kg 那一行");
  await page.focus("#value-g");
  await shot(page, "copy-convert");
  await page.key("Enter");
  assert.deepEqual(await copies(page), ["1000"]);
  await page.key("Space");
  assert.deepEqual(await copies(page), ["1000", "1000"]);
  // 焦点在数字上时方向键不改选中的行；回到输入框里才换行
  await page.key("ArrowDown");
  assert.equal(await page.eval("document.querySelector('.row.on').id"), "row-kg");
  await page.focus("#value-kg");
  await page.key("ArrowDown");
  assert.notEqual(await page.eval("document.querySelector('.row.on').id"), "row-kg");
  assert.deepEqual(await page.close(), []);
});

test("面板的自动运行区：焦点在结果上回车是复制，不打开下面选中的功能；再 Tab 才到功能", { skip }, async () => {
  const page = await openBase("index.html", { width: 480, plugins: { calc: "plugins/calc" }, commands: { focus_plugin_window: false } });
  const auto = hit("calc", { plugin_id: "calc", plugin_name: "计算", kind: "regex" });
  await page.emit("panel-open", panelOpen({ text: "1+2=", auto, features: [hit("a"), hit("b")] }));
  await page.waitFor("document.querySelector('iframe.auto')?.contentDocument.querySelector('#bar .result')", "自动运行区出结果");
  await page.key("Tab");
  assert.equal(await page.frame("iframe.auto", "document.activeElement.className.includes('result')"), true);
  await page.key("Enter");
  await page.waitFor("window.__testHost.calls.some((c) => c.args.method === 'copyText')", "复制了");
  assert.equal((await page.calls("focus_plugin_window")).length, 0);
  await page.key("Tab");
  await page.waitFor("document.activeElement.id === 'tile-demo-a'", "接着到第一个功能");
  assert.deepEqual(await page.close(), []);
});
