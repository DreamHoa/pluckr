// 计算稿纸页面的行为（无界面浏览器 + 假的宿主接口，见 src/test/page.mjs）：node --test 'plugins/calc/test/*.test.mjs'
// 划词时认不认算式（plugin.json 的正则）在 Rust 单元测试；真 Windows 上的（面板里点结果、Ctrl+D 分离）要在 Windows 上另外验证

import assert from "node:assert/strict";
import { after, test } from "node:test";
import { closeBrowser, openPage, skip } from "../../../src/test/page.mjs";

after(closeBrowser);

const done = async (page) => assert.deepEqual(await page.close(), [], "页面里不该有 JS 错误");
const draft = (page) => page.db("draft");

test("自动运行区：算式 = 结果，点结果复制（不带千分位），高度跟着内容报给面板", { skip }, async () => {
  const page = await openPage("plugins/calc");
  await page.enter({ code: "calc", text: "28*325+1231-213=", type: "regex", where: "auto" });
  assert.equal(await page.text("#bar .result"), "10,118");
  assert.equal(await page.eval("document.getElementById('pad').hidden"), true, "自动运行区里没有稿纸");
  assert.ok((await page.calls("setHeight")).length > 0);
  await page.click("#bar .result");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')");
  assert.equal((await page.calls("copyText"))[0].args, "10118");
  await page.waitFor("document.querySelector('.pk-copied')?.textContent === '已复制'", "旁边提示已复制");
  assert.equal(await page.eval("new Set(['.expr', '.result'].map((s) => getComputedStyle(document.querySelector('#bar ' + s)).fontSize)).size"), 1, "算式和结果同一个字号");
  await done(page);
});

test("稿纸：一行一个算式出结果，回车后那行排版；草稿停 0.3 秒存进 db", { skip }, async () => {
  const page = await openPage("plugins/calc");
  await page.enter({ code: "calc", where: "panel" });
  await page.type("1+2");
  await page.key("Enter");
  await page.type("3200/3");
  await page.waitFor("document.getElementById('results').textContent.includes('= 1,066.6666666667')");
  assert.ok((await page.text("#results")).includes("= 3"));
  assert.equal(await page.eval("document.getElementById('dirty').hidden"), false, "显示未保存");
  await page.waitFor("window.__db.get('draft')?.text === '1 + 2\\n3200/3'", "回车后那行排版，草稿存进 db", 1500);
  await done(page);
});

test("第一次 Ctrl+S 先起名（第一行填好），回车后存进右栏；回车不会多打一个空行", { skip }, async () => {
  const page = await openPage("plugins/calc");
  await page.enter({ code: "calc", where: "panel" });
  await page.type("5*5");
  await page.key("Ctrl+S");
  await page.waitFor("document.getElementById('title-input')?.value === '5*5'", "起名的输入框，先填第一行");
  await page.key("Enter");
  await page.waitFor("window.__db.get('sheets')?.[0]?.title === '5*5'", "存进右栏");
  assert.equal(await page.text("#sheet-0 .name"), "5*5");
  assert.equal(await page.eval("document.getElementById('editor').value"), "5*5", "确认名字的回车没打进稿纸");
  assert.equal(await page.eval("document.getElementById('dirty').hidden"), true);
  await done(page);
});

test("存过、没再改的：下次打开是空白稿纸；改了没存的：下次打开还是那张", { skip }, async () => {
  const sheet = { id: "a", title: "旧的", text: "1+1", updated: 1 };
  let page = await openPage("plugins/calc", { db: { sheets: [sheet], draft: { id: "a", text: "1+1" } } });
  await page.enter({ code: "calc", where: "panel" });
  assert.equal(await page.eval("document.getElementById('editor').value"), "");
  assert.equal(await page.text("#sheet-0 .name"), "旧的");
  await done(page);
  page = await openPage("plugins/calc", { db: { sheets: [sheet], draft: { id: "a", text: "1+1\n2*2" } } });
  await page.enter({ code: "calc", where: "panel" });
  assert.equal(await page.eval("document.getElementById('editor').value"), "1+1\n2*2");
  assert.equal(await page.eval("document.getElementById('dirty').hidden"), false);
  await done(page);
});

test("有没保存的改动时 Ctrl+N 先问；选「不保存」换成空白稿纸，右栏那张不动", { skip }, async () => {
  const sheet = { id: "a", title: "旧的", text: "1+1", updated: 1 };
  const page = await openPage("plugins/calc", { db: { sheets: [sheet], draft: { id: "a", text: "1+1\n2*2" } }, confirm: "discard" });
  await page.enter({ code: "calc", where: "panel" });
  await page.focus("#editor");
  await page.key("Ctrl+N");
  await page.waitFor("window.__db.get('draft')?.text === ''", "换成空白稿纸");
  const [ask] = await page.calls("confirm");
  assert.deepEqual(ask.args.buttons.map((b) => b.value), ["discard", "save"]);
  assert.deepEqual((await page.db("sheets")).map((s) => s.text), ["1+1"]);
  await done(page);
});

test("清空：确认气泡里取消什么都不动，确认了只清当前内容", { skip }, async () => {
  const page = await openPage("plugins/calc", { confirm: null, db: { draft: { id: null, text: "7*6" } } });
  await page.enter({ code: "calc", where: "panel" });
  await page.click("#clear");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'confirm')");
  await page.sleep(50);
  assert.equal(await page.eval("document.getElementById('editor').value"), "7*6");
  await page.eval("window.__testConfig.confirm = true");
  await page.click("#clear");
  await page.waitFor("document.getElementById('editor').value === ''", "确认后清空");
  await page.waitFor("window.__db.get('draft')?.text === ''", "草稿也清空", 1500);
  await done(page);
});
