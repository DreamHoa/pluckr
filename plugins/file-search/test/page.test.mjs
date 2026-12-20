// 文件搜索页面的行为（无界面浏览器 + 假的宿主接口，见 src/test/page.mjs）：node --test 'plugins/file-search/test/*.test.mjs'
// 真 Everything 上搜到文件、面板里出文件、后台进程跟着启停要在 Windows 上另外验证

import assert from "node:assert/strict";
import { after, test } from "node:test";
import { closeBrowser, openPage, skip } from "../../../src/test/page.mjs";

after(closeBrowser);

const done = async (page) => assert.deepEqual(await page.close(), [], "页面里不该有 JS 错误");

const DOCX = {
  path: "D:\\工作\\报告\\季度报告.docx", name: "季度报告.docx", dir: "D:\\工作\\报告", folder: false,
  size: 1258291, modified: Date.UTC(2026, 10, 23, 10, 40), highlight: "季度*报告*.docx", runnable: false,
};
const EXE = {
  path: "D:\\tools\\报告工具.exe", name: "报告工具.exe", dir: "D:\\tools", folder: false,
  size: 2048, modified: Date.UTC(2026, 10, 20), highlight: "*报告*工具.exe", runnable: true,
};
const FOLDER = { path: "D:\\工作\\报告", name: "报告", dir: "D:\\工作", folder: true, size: null, modified: null, highlight: "*报告*", runnable: false };
const config = (extra = {}) => ({ fileSearch: { status: "ready", results: [{ match: "报告", items: [DOCX, EXE, FOLDER], total: 8 }] }, ...extra });
const rows = (page) => page.eval("[...document.querySelectorAll('#fs-list .row .name')].map((n) => n.textContent)");

test("打字后交给 Everything 搜，列出文件名（命中的字高亮）、路径、日期和大小，底部显示总数", { skip }, async () => {
  const page = await openPage("plugins/file-search", config());
  await page.enter({ code: "search", type: "keyword", text: "文件" });
  assert.equal(await page.eval("document.getElementById('fs-query').value"), "", "关键字打开时不拿关键字当搜索内容");
  await page.type("报告");
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 3");
  assert.deepEqual(await rows(page), ["季度报告.docx", "报告工具.exe", "报告"]);
  assert.equal(await page.text("#fs-list .row .name mark"), "报告", "Everything 标的 * … * 变成高亮");
  assert.equal(await page.text("#fs-list .row .path"), "D:\\工作\\报告");
  assert.equal(await page.text("#fs-list .row .meta"), "2026/11/231.2 MB");
  assert.equal(await page.text("#fs-count"), "8 个");
  const last = (await page.calls("fileSearch.search")).at(-1).args;
  assert.deepEqual(last, { query: "报告", type: "all", sort: "modified" });
  await done(page);
});

test("类型标签和排序交给 Everything，排序记下来下次照用", { skip }, async () => {
  const page = await openPage("plugins/file-search", config());
  await page.enter({ code: "search", type: "over", text: "  报告 " });
  assert.equal(await page.eval("document.getElementById('fs-query').value"), "报告", "选中文字打开：带着这段字搜");
  await page.click("#fs-type-doc");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fileSearch.search' && c.args.type === 'doc')");
  assert.equal(await page.eval("document.getElementById('fs-type-doc').getAttribute('aria-pressed')"), "true");
  await page.eval("const s = document.getElementById('fs-sort'); s.value = 'size'; s.dispatchEvent(new Event('change'))");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fileSearch.search' && c.args.sort === 'size' && c.args.type === 'doc')");
  assert.equal(await page.db("sort"), "size");
  await done(page);
});

test("Enter 打开、Ctrl+Shift+E 打开所在位置、Ctrl+Shift+C 复制路径，做完收起面板", { skip }, async () => {
  const page = await openPage("plugins/file-search", config());
  await page.enter({ code: "search", type: "over", text: "报告" });
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 3");
  await page.key("ArrowDown", "Enter");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'hideMainWindow')");
  assert.deepEqual((await page.calls("fileSearch.open")).map((c) => c.args), [{ path: EXE.path, how: "open" }], "↓ 选到第二个再打开");
  await page.key("Ctrl+Shift+E", "Ctrl+Shift+C");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')");
  assert.deepEqual((await page.calls("fileSearch.open")).map((c) => c.args.how), ["open", "locate"]);
  assert.equal((await page.calls("copyText"))[0].args, EXE.path);
  await done(page);
});

test("右键菜单：程序有「以管理员身份运行」，文档没有；Ctrl+Shift+Enter 对文档不起作用", { skip }, async () => {
  const page = await openPage("plugins/file-search", config());
  await page.enter({ code: "search", type: "over", text: "报告" });
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 3");
  const menuIds = () => page.eval("[...document.querySelectorAll('#fs-menu button')].map((b) => b.id)");
  await page.rightClick("#fs-list .row[data-i='0']");
  assert.deepEqual(await menuIds(), ["fs-menu-open", "fs-menu-locate", "fs-menu-copy"]);
  // 宿主注入的脚本只转告没被拦下的 Esc（protocol.rs 的 SDK）：菜单开着时要拦下，面板才不会退回上一页
  const esc = "(() => { const e = new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }); dispatchEvent(e); return e.defaultPrevented; })()";
  assert.equal(await page.eval(esc), true, "Esc 只关菜单");
  assert.equal(await page.eval("document.getElementById('fs-menu').hidden"), true);
  assert.equal(await page.eval(esc), false, "菜单关了以后的 Esc 照常交给面板");
  await page.key("Ctrl+Shift+Enter");
  await page.rightClick("#fs-list .row[data-i='1']");
  assert.deepEqual(await menuIds(), ["fs-menu-open", "fs-menu-admin", "fs-menu-locate", "fs-menu-copy"]);
  await page.click("#fs-menu-admin");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fileSearch.open')");
  assert.deepEqual((await page.calls("fileSearch.open")).map((c) => c.args), [{ path: EXE.path, how: "admin" }], "文档上按的 Ctrl+Shift+Enter 没调");
  await done(page);
});

test("菜单键打开选中那条的菜单，↓ Enter 执行", { skip }, async () => {
  const page = await openPage("plugins/file-search", config());
  await page.enter({ code: "search", type: "over", text: "报告" });
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 3");
  await page.key("Shift+F10");
  assert.equal(await page.eval("document.querySelector('#fs-menu button.sel')?.id"), "fs-menu-open");
  await page.key("ArrowDown", "Enter");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fileSearch.open')");
  assert.deepEqual((await page.calls("fileSearch.open"))[0].args, { path: DOCX.path, how: "locate" });
  await done(page);
});

test("没有结果、没打字时各有一句提示", { skip }, async () => {
  const page = await openPage("plugins/file-search", config());
  await page.enter({ code: "search", type: "direct" });
  assert.equal(await page.text("#fs-state-text"), "输入名称搜索本机的文件和文件夹");
  await page.type("找不到的名字");
  await page.waitFor("document.getElementById('fs-state-text').textContent === '未找到匹配的文件'");
  assert.equal(await page.eval("document.getElementById('fs-list').hidden"), true);
  await done(page);
});

test("服务没在运行：打开就给「修复」，修好后照常搜", { skip }, async () => {
  const page = await openPage("plugins/file-search", config({ fileSearch: { status: "noService", results: [{ match: "报告", items: [DOCX] }] } }));
  await page.enter({ code: "search", type: "direct" });
  await page.waitFor("!document.getElementById('fs-repair').hidden", "没打字就显示修复按钮");
  await page.focus("#fs-query");
  await page.type("报告");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fileSearch.search')");
  assert.equal(await page.eval("document.querySelectorAll('#fs-list .row').length"), 0, "没修好之前没有结果");
  await page.click("#fs-repair");
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 1", "修好后重新搜");
  assert.equal((await page.calls("fileSearch.repair")).length, 1);
  assert.equal(await page.eval("document.getElementById('fs-repair').hidden"), true);
  await done(page);
});

test("安装时没选文件搜索：按钮叫「安装」，点了装上后照常搜；装了但没在运行的才叫「修复」", { skip }, async () => {
  const page = await openPage("plugins/file-search", config({ fileSearch: { status: "notInstalled", results: [{ match: "报告", items: [DOCX] }] } }));
  await page.enter({ code: "search", type: "direct" });
  await page.waitFor("!document.getElementById('fs-repair').hidden");
  assert.equal(await page.text("#fs-state-text"), "文件搜索未安装");
  assert.equal(await page.text("#fs-repair"), "安装");
  await page.click("#fs-repair");
  await page.waitFor("document.getElementById('fs-repair').hidden", "装上后按钮消失");
  assert.equal((await page.calls("fileSearch.repair")).length, 1);
  await done(page);
  // 对照：服务装了但没在运行
  const other = await openPage("plugins/file-search", config({ fileSearch: { status: "noService", results: [] } }));
  await other.enter({ code: "search", type: "direct" });
  await other.waitFor("!document.getElementById('fs-repair').hidden");
  assert.equal(await other.text("#fs-repair"), "修复");
  await done(other);
});

test("改了搜索内容、新结果还没回来时按 Enter：等新结果回来打开它的第一个，不打开旧结果", { skip }, async () => {
  const page = await openPage("plugins/file-search", config({ fileSearch: { status: "ready", results: [{ match: "工具", items: [EXE] }, { match: "报告", items: [DOCX, EXE, FOLDER] }] } }));
  await page.enter({ code: "search", type: "over", text: "报告" });
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 3");
  await page.key("Ctrl+A");
  await page.type("工具");
  await page.key("Enter", "Ctrl+Shift+E"); // 防抖还没到：都是旧结果
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fileSearch.open')");
  assert.deepEqual((await page.calls("fileSearch.open")).map((c) => c.args), [{ path: EXE.path, how: "open" }], "旧结果第一个是 DOCX；打开所在位置没作用在旧结果上");
  await done(page);
});

test("结果多于一页：滚到底接着加载，直到全部", { skip }, async () => {
  const many = Array.from({ length: 450 }, (_, i) => ({ ...DOCX, path: `D:\\多\\f${i}.txt`, name: `f${i}.txt`, highlight: `f${i}.txt` }));
  const page = await openPage("plugins/file-search", config({ fileSearch: { status: "ready", results: [{ match: "多", items: many }] } }));
  await page.enter({ code: "search", type: "over", text: "多" });
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 200");
  assert.equal(await page.text("#fs-count"), "450 个");
  for (const n of [400, 450]) {
    await page.eval("(() => { const l = document.getElementById('fs-list'); l.scrollTop = l.scrollHeight; l.dispatchEvent(new Event('scroll')); })()");
    await page.waitFor(`document.querySelectorAll('#fs-list .row').length === ${n}`);
  }
  assert.deepEqual((await page.calls("fileSearch.search")).map((c) => c.args.offset ?? 0), [0, 200, 400]);
  assert.equal(await page.text("#fs-list .row:last-child .name"), "f449.txt");
  await done(page);
});

test("引擎起不来：说明一句，不再自动重试", { skip }, async () => {
  const page = await openPage("plugins/file-search", config({ fileSearch: { status: "failed", results: [] } }));
  await page.enter({ code: "search", type: "direct" });
  await page.waitFor("document.getElementById('fs-state-text').textContent === '文件搜索引擎无法启动'");
  await page.sleep(700);
  assert.equal((await page.calls("fileSearch.status")).length, 1, "不每半秒重试");
  await done(page);
});

test("英文界面", { skip }, async () => {
  const page = await openPage("plugins/file-search", config({ lang: "en" }));
  await page.enter({ code: "search", type: "over", text: "报告" });
  await page.waitFor("document.querySelectorAll('#fs-list .row').length === 3");
  assert.equal(await page.text("#fs-count"), "8 items");
  assert.equal(await page.text("#fs-type-zip"), "Compressed");
  await done(page);
});
