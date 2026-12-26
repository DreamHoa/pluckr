// 备忘录页面的行为（无界面浏览器 + 假的宿主接口，见 src/test/page.mjs）：node --test 'plugins/memo/test/*.test.mjs'
// 编辑器要先打包：npm run build（生成 plugins/memo/lib/editor.js）。真 Windows 上的（文件真的落盘、回收站、独立窗口）要在 Windows 上另外验证

import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { after, test } from "node:test";
import { closeBrowser, openPage, skip } from "../../../src/test/page.mjs";

if (!existsSync(new URL("../lib/editor.js", import.meta.url))) throw new Error("先跑 npm run build（打包备忘录的编辑器）");
after(closeBrowser);

const NOW = Date.now();
const WEEKLY = "# 周报\n\n本周完成了 **备忘录**。\n\n- [ ] 写测试\n- 普通列表\n\n[链接](https://example.com)\n";
const seeded = () => ({
  "周报.md": { text: WEEKLY, modified: NOW - 60_000 },
  "买菜.md": { text: "买菜\n土豆 西红柿", modified: NOW - 3 * 86_400_000 },
  "Ideas.md": { text: "Ideas\nsome text", modified: NOW - 86_400_000 },
});

async function open(config = {}, enter = { code: "memo" }) {
  const page = await openPage("plugins/memo", { files: seeded(), ...config });
  await page.enter(enter);
  return page;
}
const current = (page) => page.text("li.current .name");
const done = async (page) => assert.deepEqual(await page.close(), [], "页面里不该有 JS 错误");

test("打开进入上次那条（不是最新的那条），光标回到上次的位置", { skip }, async () => {
  // 光标在第二行开头（第 3 个字的位置）：在那里打字不改标题，文件名不变
  const page = await open({ db: { last: { name: "买菜.md", cursor: 3, scroll: 0 } } });
  assert.equal(await current(page), "买菜");
  // 列表按修改时间：周报、Ideas、买菜
  assert.deepEqual(await page.eval("[...document.querySelectorAll('#list .name')].map((e) => e.textContent)"), ["周报", "Ideas", "买菜"]);
  await page.type("X");
  await page.waitFor("window.__testHost.files.get('买菜.md')?.text === '买菜\\nX土豆 西红柿'", "在上次的光标处接着写", 1500);
  await done(page);
});

test("没有上次的记录：打开最新的；一条都没有：空白的新备忘录", { skip }, async () => {
  let page = await open();
  assert.equal(await current(page), "周报");
  await done(page);
  page = await open({ files: {} });
  assert.equal(await current(page), "新备忘录");
  await page.waitFor("document.activeElement?.id === 'editor-content'", "光标在编辑区里");
  await done(page);
});

test("新建后停止打字 0.3 秒才存；文件名跟着标题，改标题就改名", { skip }, async () => {
  const page = await open();
  await page.key("Ctrl+N");
  assert.equal(await page.text("#note-0 .name"), "新备忘录");
  // 「停 0.3 秒才存」按页面自己的时钟判断：记下每次改动、每次写文件的时刻，看写文件离它前面最后一次改动有没有 0.3 秒。
  // 不在 Node 这边等一会儿再看「还没存」：机器忙时（全量测试并行跑）Node 和浏览器来回一趟能慢到几百毫秒，页面里早过了 0.3 秒
  await page.eval(`(() => {
    const t = (window.__times = { edits: [], saves: [] });
    document.addEventListener("input", () => t.edits.push(performance.now()), true);
    const f = window.__testHost.files, set = f.set.bind(f);
    f.set = (k, v) => (t.saves.push(performance.now()), set(k, v));
  })()`);
  await page.type("# 测试标题");
  await page.key("Enter");
  await page.type("内容");
  await page.waitFor("window.__testHost.files.get('测试标题.md')?.text === '# 测试标题\\n内容'", "停 0.3 秒后存成 测试标题.md");
  const { edits, saves } = await page.eval("window.__times");
  assert.ok(edits.length >= 2 && saves.length >= 1, `记到了改动和存盘：${JSON.stringify({ edits, saves })}`);
  for (const s of saves) {
    const last = Math.max(...edits.filter((e) => e <= s));
    assert.ok(s - last >= 299, `停顿不到 0.3 秒不存：最后一次改动后 ${Math.round(s - last)} 毫秒就存了`);
  }
  // 改第一行：选中整行重打
  await page.key("Ctrl+Home", "Shift+End");
  await page.type("# 改过的标题");
  await page.waitFor("window.__testHost.files.has('改过的标题.md') && !window.__testHost.files.has('测试标题.md')", "改标题后文件跟着改名", 1500);
  // 干扰数据：别的文件不动
  const files = await page.files();
  assert.equal(files["周报.md"], WEEKLY);
  assert.equal(Object.keys(files).length, 4);
  await done(page);
});

test("标题和已有的重了加序号", { skip }, async () => {
  const page = await open();
  await page.key("Ctrl+N");
  await page.type("买菜");
  await page.waitFor("window.__testHost.files.get('买菜 2.md')?.text === '买菜'", "存成 买菜 2.md", 1500);
  assert.equal((await page.files())["买菜.md"], "买菜\n土豆 西红柿");
  await done(page);
});

test("收起面板（onPluginOut）时没等到 0.3 秒的也马上存", { skip }, async () => {
  const page = await open({ db: { last: { name: "Ideas.md", cursor: 999, scroll: 0 } } });
  await page.type(" more");
  await page.out();
  assert.equal((await page.files())["Ideas.md"], "Ideas\nsome text more");
  assert.equal((await page.db("last")).name, "Ideas.md");
  await done(page);
});

test("当前这条是空的，Ctrl+N 不再多建一条；从没写过字的离开不留文件；写过又删空的离开时删掉", { skip }, async () => {
  const page = await open({ db: { last: { name: "Ideas.md", cursor: 999, scroll: 0 } } });
  await page.key("Ctrl+N");
  await page.key("Ctrl+N");
  assert.equal(await page.eval("document.querySelectorAll('#list li').length"), 4, "只多一行「新备忘录」");
  await page.out();
  assert.equal(Object.keys(await page.files()).length, 3, "空白的新备忘录不存");
  // 把 Ideas 删空，换到别的条
  await page.click("#note-2"); // 新备忘录、周报、Ideas……列表里新备忘录还在最上面
  await page.waitFor("document.querySelector('li.current .name')?.textContent === 'Ideas'");
  await page.key("Ctrl+A", "Backspace");
  await page.sleep(400);
  assert.ok("Ideas.md" in (await page.files()), "删空了先不动文件");
  await page.click("#note-0");
  await page.waitFor("!window.__testHost.files.has('Ideas.md')", "离开删空的那条，删掉");
  assert.deepEqual((await page.calls("files.remove")).map((c) => c.args.name), ["Ideas.md"]);
  await done(page);
});

test("Ctrl+B 加粗、Ctrl+1 改成标题；Ctrl+D 不被编辑器拦下（留给分离窗口）", { skip }, async () => {
  const page = await open({ files: {} });
  await page.type("重要");
  await page.key("Shift+Home", "Ctrl+B");
  await page.key("Ctrl+1");
  await page.waitFor("window.__testHost.files.get('重要.md')?.text === '# **重要**'", "加粗后改成一级标题", 1500);
  await page.eval("addEventListener('keydown', (e) => setTimeout(() => e.code === 'KeyD' && (window.__ctrlD = e.defaultPrevented)))");
  await page.key("Ctrl+D");
  await page.waitFor("window.__ctrlD === false", "Ctrl+D 没被拦下");
  await done(page);
});

test("实时预览：光标不在的行不显示 ** 和 [ ]；点勾选框改成 [x]；Ctrl+点击链接用浏览器打开", { skip }, async () => {
  const page = await open({ db: { last: { name: "周报.md", cursor: 0, scroll: 0 } } });
  const lineText = (n) => page.eval(`document.querySelectorAll('.cm-line')[${n}].textContent`);
  assert.equal(await lineText(0), "# 周报", "光标所在的第一行露出 #");
  assert.equal(await lineText(2), "本周完成了 备忘录。", "别的行不显示 **");
  assert.equal(await page.eval("document.querySelectorAll('input.cm-task').length"), 1);
  await page.eval(`document.querySelector('input.cm-task').dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))`);
  await page.waitFor("window.__testHost.files.get('周报.md').text.includes('- [x] 写测试')", "勾上后存成 [x]", 1500);
  assert.equal(await lineText(7), "链接", "链接只显示文字");
  const box = await page.eval("(() => { const r = [...document.querySelectorAll('.cm-link')].pop().getBoundingClientRect(); return { x: r.x + 5, y: r.y + r.height / 2 }; })()");
  await page.eval(`(() => { const t = document.elementFromPoint(${box.x}, ${box.y}); t.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, ctrlKey: true, clientX: ${box.x}, clientY: ${box.y} })); })()`);
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'openUrl')", "Ctrl+点击打开链接");
  assert.equal((await page.calls("openUrl"))[0].args, "https://example.com");
  await done(page);
});

test("搜索看内容，Esc 先清空搜索；回车打开第一条", { skip }, async () => {
  const page = await open();
  await page.click("#search");
  await page.type("土豆");
  assert.deepEqual(await page.eval("[...document.querySelectorAll('#list .name')].map((e) => e.textContent)"), ["买菜"]);
  await page.type("没有这个");
  assert.equal(await page.eval("document.getElementById('empty').hidden"), false, "搜不到时有提示");
  await page.key("Escape");
  assert.equal(await page.eval("document.querySelectorAll('#list li').length"), 3, "Esc 清空搜索");
  assert.equal(await page.eval("document.getElementById('search').value"), "");
  await page.type("some");
  await page.key("Enter");
  await page.waitFor("document.querySelector('li.current .name')?.textContent === 'Ideas'", "回车打开第一条");
  await done(page);
});

test("列表里 Delete：不确认，挪进最近删除；删完选中下面一条；底部弹「撤销」", { skip }, async () => {
  const page = await open();
  await page.focus("#list");
  await page.key("Delete");
  await page.waitFor("!window.__testHost.files.has('周报.md')", "周报被删");
  assert.equal((await page.calls("confirm")).length, 0, "不确认");
  const files = Object.keys(await page.files());
  assert.equal(files.filter((f) => /^\.trash\/\d+-周报\.md$/.test(f)).length, 1, "挪进 .trash，前面带删除时间");
  assert.deepEqual(files.filter((f) => !f.startsWith(".trash/")).sort(), ["Ideas.md", "买菜.md"]);
  assert.equal(await current(page), "Ideas");
  assert.equal(await page.eval("document.getElementById('undo-bar').hidden"), false, "弹出撤销");
  assert.equal(await page.text("#trash-count"), "1");
  await done(page);
});

test("撤销：放回原来的名字并打开它", { skip }, async () => {
  const page = await open();
  await page.rightClick("#note-1"); // Ideas
  await page.click("#menu-delete");
  await page.waitFor("!window.__testHost.files.has('Ideas.md')");
  assert.equal(await current(page), "周报", "删的不是正在看的那条，当前那条不变");
  await page.click("#undo");
  await page.waitFor("window.__testHost.files.has('Ideas.md')", "放回 Ideas.md");
  assert.equal(await current(page), "Ideas");
  assert.equal(Object.keys(await page.files()).filter((f) => f.startsWith(".trash/")).length, 0);
  assert.equal(await page.eval("document.getElementById('undo-bar').hidden"), true);
  await done(page);
});

test("删的是正在写的那条：没等到 0.3 秒的改动也一起进最近删除", { skip }, async () => {
  const page = await open({ db: { last: { name: "Ideas.md", cursor: 999, scroll: 0 } } });
  await page.type(" 新加的");
  await page.click("#more");
  await page.click("#menu-delete");
  await page.waitFor("!window.__testHost.files.has('Ideas.md')");
  const [path] = Object.keys(await page.files()).filter((f) => f.startsWith(".trash/"));
  assert.equal((await page.files())[path], "Ideas\nsome text 新加的");
  await done(page);
});

test("最近删除：列出删掉的，恢复回去；立即删除先确认；超过 30 天的打开时清掉", { skip }, async () => {
  const old = NOW - 31 * 86_400_000;
  const recent = NOW - 2 * 86_400_000;
  const page = await open({
    files: { ...seeded(), [`.trash/${recent}-旧想法.md`]: { text: "旧想法\n还想要", modified: 1 }, [`.trash/${old}-过期的.md`]: { text: "过期的", modified: 1 } },
  });
  await page.waitFor(`!window.__testHost.files.has('.trash/${old}-过期的.md')`, "超过 30 天的被删掉");
  assert.equal(await page.text("#trash-count"), "1");
  await page.click("#trash-entry");
  assert.equal(await page.eval("document.getElementById('editor').hidden"), true, "右边换成只读内容");
  assert.equal(await page.text("#trash-0 .name"), "旧想法");
  assert.equal(await page.text("#trash-text"), "旧想法\n还想要");
  await page.click("#trash-restore");
  await page.waitFor("window.__testHost.files.get('旧想法.md')?.text === '旧想法\\n还想要'", "恢复成 旧想法.md");
  assert.equal(await page.eval("document.getElementById('editor').hidden"), false, "恢复后回到编辑");
  assert.equal(await current(page), "旧想法");
  // 再删一次，进最近删除里立即删除：先确认（这里假的确认直接同意）
  await page.click("#more");
  await page.click("#menu-delete");
  await page.click("#trash-entry");
  await page.click("#trash-purge");
  await page.waitFor("![...window.__testHost.files.keys()].some((f) => f.startsWith('.trash/'))", "立即删除");
  assert.equal((await page.calls("confirm"))[0].args.danger, true);
  assert.equal(await page.eval("document.getElementById('empty').hidden"), false, "空了有提示");
  await page.key("Escape");
  assert.equal(await page.eval("document.getElementById('trash-view').hidden"), true, "Esc 回到备忘录");
  await done(page);
});

test("立即删除时在确认气泡里取消：什么都不删", { skip }, async () => {
  const page = await open({ confirm: null, files: { ...seeded(), [`.trash/${NOW}-留着.md`]: "留着" } });
  await page.click("#trash-entry");
  await page.click("#trash-purge");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'confirm')");
  await page.sleep(100);
  assert.ok(`.trash/${NOW}-留着.md` in (await page.files()));
  await done(page);
});

test("清空：先确认，最近删除里的全部永久删掉，备忘录不动；空了不显示「清空」", { skip }, async () => {
  const page = await open({ files: { ...seeded(), [`.trash/${NOW}-甲.md`]: "甲", [`.trash/${NOW - 1}-乙.md`]: "乙" } });
  await page.click("#trash-entry");
  assert.equal(await page.eval("document.getElementById('trash-empty').hidden"), false);
  await page.click("#trash-empty");
  await page.waitFor("![...window.__testHost.files.keys()].some((f) => f.startsWith('.trash/'))", "两条都删掉");
  const [ask] = await page.calls("confirm");
  assert.equal(ask.args.danger, true);
  assert.match(ask.args.description, /2 条/);
  assert.deepEqual(Object.keys(await page.files()).sort(), ["Ideas.md", "买菜.md", "周报.md"]);
  assert.equal(await page.eval("document.getElementById('trash-empty').hidden"), true, "空了不显示");
  assert.equal(await page.eval("document.getElementById('empty').hidden"), false, "空了有提示");
  await done(page);
});

test("清空时在确认气泡里取消：什么都不删", { skip }, async () => {
  const page = await open({ confirm: null, files: { ...seeded(), [`.trash/${NOW}-留着.md`]: "留着" } });
  await page.click("#trash-entry");
  await page.click("#trash-empty");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'confirm')");
  await page.sleep(100);
  assert.ok(`.trash/${NOW}-留着.md` in (await page.files()));
  await done(page);
});

test("「…」菜单：导出交给系统的另存为（默认文件名是这条的文件名），打开文件所在的位置", { skip }, async () => {
  const page = await open();
  await page.click("#more");
  assert.equal(await page.eval("document.getElementById('menu').hidden"), false);
  await page.click("#menu-export");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'saveFile')");
  const [save] = await page.calls("saveFile");
  assert.equal(save.args.name, "周报.md");
  assert.equal(save.args.text, WEEKLY);
  // 列表里右键另一条 → 打开文件所在的位置：选中的是被右键的那条
  await page.rightClick("#note-2");
  await page.click("#menu-reveal");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'files.reveal')");
  assert.deepEqual((await page.calls("files.reveal"))[0].args, { name: "买菜.md" });
  assert.equal(await page.eval("document.getElementById('menu').hidden"), true, "点完菜单收起");
  await done(page);
});

test("记到备忘录：新建一条，内容是选中的文字（换行统一成 \\n），原来的不变", { skip }, async () => {
  const page = await open({}, { code: "capture", text: "选中的一段文字\r\n第二行", type: "over" });
  await page.waitFor("window.__testHost.files.get('选中的一段文字.md')?.text === '选中的一段文字\\n第二行'", "新建了一条");
  assert.equal(Object.keys(await page.files()).length, 4);
  assert.equal(await current(page), "选中的一段文字");
  await done(page);
});

test("分离成独立窗口：带走这一条和光标位置，窗口里接着写同一条（不按 capture 再建一条）", { skip }, async () => {
  const panel = await open({}, { code: "capture", text: "窗口测试", type: "over" });
  await panel.waitFor("window.__testHost.files.has('窗口测试.md')");
  const state = await panel.detach();
  assert.equal(state.name, "窗口测试.md");
  const files = await panel.files();
  await done(panel);
  // 独立窗口里重新加载的页面：同一个 onEnter（code、text 还是 capture 那次的）带着 state
  const win = await openPage("plugins/memo", { files });
  await win.enter({ code: "capture", text: "窗口测试", type: "over", where: "window", state });
  assert.equal(await current(win), "窗口测试");
  await win.type("2");
  await win.waitFor("window.__testHost.files.get('窗口测试2.md')?.text === '窗口测试2'", "接着写同一条", 1500);
  assert.equal(Object.keys(await win.files()).length, 4, "没多建一条");
  await done(win);
});

test("记事本存的 \\r\\n 文件：自动打开、点开、收起都不改它；接着写才存", { skip }, async () => {
  const crlf = "# 外来\r\n正文\r\n";
  const page = await open({ files: { "外来.md": { text: crlf, modified: NOW }, "甲.md": { text: "甲", modified: NOW - 1000 } } });
  assert.equal(await current(page), "外来");
  await page.click("#note-1");
  await page.waitFor("document.querySelector('li.current .name')?.textContent === '甲'");
  await page.click("#note-0");
  await page.waitFor("document.querySelector('li.current .name')?.textContent === '外来'");
  await page.out();
  assert.deepEqual(await page.files(), { "外来.md": crlf, "甲.md": "甲" });
  assert.deepEqual(await page.calls("files.write"), []);
  // 光标在末尾
  await page.type("加一行");
  await page.out();
  assert.equal((await page.files())["外来.md"], "# 外来\n正文\n加一行");
  await done(page);
});

test("保存失败：点「新建」、点别的条、删除、进最近删除都停在这一条，红字留着；导出的是新写的；好了以后存得下", { skip }, async () => {
  const page = await open({ files: { "乙.md": { text: "乙", modified: NOW }, "甲.md": { text: "甲", modified: NOW - 1000 } }, saveFileResult: null });
  await page.eval("window.__testHost.fail['files.write'] = '磁盘已满'");
  await page.type("新写的");
  await page.waitFor("!document.querySelector('#error').hidden");
  assert.ok(await page.eval("document.querySelector('#error').getBoundingClientRect().width > 100"), "红字看得见，没被工具栏挤没");
  for (const button of ["#new", "#note-1", "#trash-entry"]) {
    await page.click(button);
    await page.sleep(100);
    assert.equal(await page.text(".cm-content"), "乙新写的", `点 ${button} 后还是这一条`);
    assert.match(await page.text("#error"), /磁盘已满/);
  }
  await page.click("#more");
  await page.click("#menu-export");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'saveFile')");
  assert.equal((await page.calls("saveFile"))[0].args.text, "乙新写的");
  await page.click("#more");
  await page.click("#menu-delete");
  await page.sleep(100);
  assert.equal(await page.text(".cm-content"), "乙新写的", "存不成就不删");
  await page.eval("delete window.__testHost.fail['files.write']");
  await page.click("#new");
  await page.waitFor("document.querySelector('li.current .name')?.textContent === '新备忘录'", "好了以后点新建就换");
  assert.deepEqual(await page.files(), { "乙新写的.md": "乙新写的", "甲.md": "甲" });
  assert.equal(await page.eval("document.querySelector('#error').hidden"), true);
  await done(page);
});

test("记到备忘录后马上收起面板：答复时文字已经存好", { skip }, async () => {
  const page = await openPage("plugins/memo", { files: seeded() });
  await page.eval("(window.__testHost.enter({ code: 'capture', text: '要记下的', type: 'over' }), window.__testHost.out().then(() => true))");
  assert.equal((await page.files())["要记下的.md"], "要记下的");
  assert.equal(Object.keys(await page.files()).length, 4);
  await done(page);
});

test("看着最近删除时记到备忘录：回到备忘录，打开新记的", { skip }, async () => {
  const page = await open({ files: { ...seeded(), [`.trash/${NOW}-删.md`]: "删" } });
  await page.click("#trash-entry");
  await page.waitFor("!document.querySelector('#trash-view').hidden");
  await page.enter({ code: "capture", text: "新记的", type: "over" });
  assert.equal(await page.eval("document.querySelector('#trash-view').hidden && !document.querySelector('#editor').hidden"), true);
  assert.equal(await current(page), "新记的");
  await done(page);
});

test("粘贴图片还没存好就换了条：图片进原来那条，现在这条不动", { skip }, async () => {
  const page = await open({ files: { "乙.md": { text: "乙", modified: NOW }, "甲.md": { text: "甲", modified: NOW - 1000 } } });
  await page.eval(`(() => { const w = helper.files.writeBytes; helper.files.writeBytes = async (...a) => { await new Promise((ok) => (window.__go = ok)); return w(...a); }; })()`);
  await paste(page, [["猫.png", "image/png"]]);
  await page.waitFor("!!window.__go");
  await page.click("#note-1");
  await page.waitFor("document.querySelector('li.current .name')?.textContent === '甲'");
  await page.eval("window.__go()");
  await page.waitFor("window.__testHost.files.get('乙.md')?.text === '乙\\n![](assets/猫.png)'", "图片接在原来那条末尾");
  assert.equal(await page.text(".cm-content"), "甲");
  await done(page);
});

test("英文界面", { skip }, async () => {
  const page = await open({ lang: "en", files: {} });
  assert.equal(await page.eval("document.getElementById('search').placeholder"), "Search");
  assert.equal(await current(page), "New note");
  assert.equal(await page.eval("document.getElementById('new').title"), "New note (Ctrl+N)");
  await done(page);
});

test("工具栏：按钮改选中的字，焦点留在编辑区；列表按钮再点一次去掉", { skip }, async () => {
  const page = await open({ files: {} });
  await page.type("重要");
  await page.key("Shift+Home");
  await page.click("#fmt-bold");
  assert.equal(await page.eval("document.activeElement?.id"), "editor-content", "点按钮不抢焦点");
  await page.key("End", "Enter");
  await page.type("甲");
  await page.key("Enter");
  await page.type("乙");
  // 选中「甲」「乙」两行
  await page.key("ArrowUp", "Home", "Shift+ArrowDown", "Shift+End");
  await page.click("#fmt-bullet");
  await page.waitFor("window.__testHost.files.get('重要.md')?.text === '**重要**\\n- 甲\\n- 乙'", "两行变成无序列表", 1500);
  await page.click("#fmt-ordered");
  await page.waitFor("window.__testHost.files.get('重要.md')?.text === '**重要**\\n1. 甲\\n2. 乙'", "换成有序列表", 1500);
  await page.click("#fmt-ordered");
  await page.waitFor("window.__testHost.files.get('重要.md')?.text === '**重要**\\n甲\\n乙'", "再点一次去掉", 1500);
  await page.click("#fmt-task");
  await page.waitFor("window.__testHost.files.get('重要.md')?.text === '**重要**\\n- [ ] 甲\\n- [ ] 乙'", "任务列表", 1500);
  await done(page);
});

test("「正文 / 标题」下拉：选标题 2 改光标所在行，按钮上的字跟着光标变", { skip }, async () => {
  const page = await open({ files: {} });
  await page.type("标题行");
  assert.equal(await page.text("#style-name"), "正文");
  await page.click("#style");
  assert.equal(await page.eval("document.getElementById('style-menu').hidden"), false);
  await page.click("#style-h2");
  await page.waitFor("window.__testHost.files.get('标题行.md')?.text === '## 标题行'", "改成二级标题", 1500);
  assert.equal(await page.text("#style-name"), "标题 2");
  assert.equal(await page.eval("document.getElementById('style-menu').hidden"), true, "选完收起");
  await page.key("End", "Enter");
  assert.equal(await page.text("#style-name"), "正文", "换到下一行变回正文");
  await done(page);
});

test("插件设置里的字号：整个编辑区跟着变", { skip }, async () => {
  const page = await open({ settings: { fontSize: "20" } });
  assert.equal(await page.eval("getComputedStyle(document.querySelector('.cm-content')).fontSize"), "20px");
  await done(page);
});

// ───────── 表格、图片、分隔线 ─────────

const IMG = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200"><rect width="400" height="200" fill="#9cf"/></svg>')}`;
const TABLE_NOTE = "表格\n\n| 物品 | 数量 |\n| --- | ---: |\n| 充电器 | 2 |\n\n最后一行";
// 编辑器里的全文：先让页面存好（onPluginOut），再读那条备忘录的文件（每条测试只有一条备忘录）
async function doc(page) {
  await page.out();
  return Object.entries(await page.files()).find(([n]) => n.endsWith(".md") && !n.includes("/"))?.[1];
}
// 把光标放在屏幕上 needle 那几个字之后 offset 处（和用户点在那里一样，CodeMirror 从网页的选区读光标）
const caret = (page, needle, offset = needle.length) =>
  page.eval(`(() => { const c = document.querySelector(".cm-content"); c.focus();
    const w = document.createTreeWalker(c, NodeFilter.SHOW_TEXT);
    for (let n; (n = w.nextNode()); ) { const i = n.data.indexOf(${JSON.stringify(needle)}); if (i >= 0) return getSelection().collapse(n, i + ${offset}); }
    throw new Error("页面上没有：" + ${JSON.stringify(needle)}); })()`).then(() => page.sleep(50));
const openWith = (text, config = {}) => open({ files: { "a.md": text }, ...config });
// 合成粘贴、拖放（Chrome 认带 DataTransfer 的合成事件）：files = [[名字, 类型]]，text = 同时带的文字
const dataTransfer = (files, text = "") => `(() => { const dt = new DataTransfer();
  for (const [n, t] of ${JSON.stringify(files)}) dt.items.add(new File([new Uint8Array([1, 2, 3])], n, { type: t }));
  if (${JSON.stringify(text)}) dt.setData("text/plain", ${JSON.stringify(text)}); return dt; })()`;
const paste = (page, files, text) =>
  page.eval(`document.querySelector(".cm-content").dispatchEvent(new ClipboardEvent("paste", { clipboardData: ${dataTransfer(files, text)}, bubbles: true, cancelable: true }))`);

test("插入 → 表格：格子划出几行几列，点一下插入；光标在第一格，离开后画成格子", { skip }, async () => {
  const page = await openWith("开头");
  assert.equal(await page.eval("!!document.querySelector('.cm-table')"), false, "插入前没有表格");
  await page.click("#insert");
  await page.eval(`document.getElementById("insert-table").dispatchEvent(new MouseEvent("mouseenter"))`);
  await page.eval(`document.querySelector('#table-cells [data-row="2"][data-col="4"]').dispatchEvent(new MouseEvent("mouseover", { bubbles: true }))`);
  assert.equal(await page.text("#table-size"), "4 列 × 2 行");
  await page.click('#table-cells [data-row="2"][data-col="4"]');
  await page.type("名");
  assert.equal(await doc(page), "开头\n\n| 名    |     |     |     |\n| --- | --- | --- | --- |\n|     |     |     |     |", "还在表格里：没排");
  assert.equal(await page.eval("!!document.querySelector('.cm-table-src')"), true, "光标在表格里显示原文");
  await caret(page, "开头", 0);
  assert.equal(await page.eval("document.querySelectorAll('.cm-table th').length"), 4, "离开后画成格子");
  await done(page);
});

test("表格里 Tab 到下一格、Shift+Tab 回上一格（第一格回到上一行的最后一格），换格子时排好", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  await page.click(".cm-table td");
  await page.key("Tab");
  await page.type("中文");
  await page.key("Shift+Tab", "Shift+Tab");
  await page.type("!");
  assert.equal(await doc(page), "表格\n\n| 物品   |  数量! |\n| ------ | ----: |\n| 充电器 | 2中文 |\n\n最后一行");
  await done(page);
});

test("表格：Enter 到下一行同一列，最后一行加一行，空行再按 Enter 离开（隔一个空行）；离开时排好竖线", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  await page.click(".cm-table td:nth-child(2)");
  await page.key("Enter");
  await page.type("5");
  await page.key("Enter", "Enter");
  await page.type("在外面");
  assert.equal(await doc(page), "表格\n\n| 物品   | 数量 |\n| ------ | ---: |\n| 充电器 |    2 |\n|        |    5 |\n\n在外面\n\n最后一行");
  // 离开后打的字不能算进表格（紧跟在表格下面就会），表格要画成格子、只有两行内容
  assert.equal(await page.eval("document.querySelectorAll('.cm-table td').length"), 4, "表格画成格子，「在外面」不在里面");
  await done(page);
});

test("表格：↑↓ 到上下一行的同一格（跳过分隔行）；点在分隔行上、在下一行开头退格都改不到它，离开后照样画成格子", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  await page.click(".cm-table th:nth-child(2)");
  await page.key("ArrowDown");
  await page.type("0");
  await page.key("ArrowUp");
  await page.type("!");
  // 点进分隔行打字。点在那一行正中
  await page.click(".cm-table-src:nth-child(4)");
  await page.type("X");
  await page.key("Home", "Backspace");
  await caret(page, "最后一行", 0);
  assert.equal(await page.eval("document.querySelectorAll('.cm-table th').length"), 2, "离开后画成格子");
  // 点在分隔行上落到下一行第一格文字的末尾；分隔行没被改（只按列宽重排）
  assert.equal(await doc(page), "表格\n\n| 物品    | 数量! |\n| ------- | ----: |\n| 充电器X |    20 |\n\n最后一行");
  await done(page);
});

test("表格：在表头最后一个竖线后打字，分隔行跟着补一格，离开后仍是表格", { skip }, async () => {
  const page = await openWith("开头\n\n| a | b |\n| --- | :-: |\n| c | d |\n\n结尾");
  await page.click(".cm-table th:nth-child(2)");
  await page.key("End");
  await page.type("新");
  await caret(page, "开头", 0);
  assert.equal(await page.eval("document.querySelectorAll('.cm-table th').length"), 3, "三列的表格");
  assert.equal(await doc(page), "开头\n\n| a   |  b  | 新  |\n| --- | :-: | --- |\n| c   |  d  |     |\n\n结尾");
  await done(page);
});

test("表格：往格子里粘贴多行文字，换行变成空格，表格不被拆开；表格外面粘贴照常换行", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  await page.click(".cm-table th");
  await paste(page, [], "甲\n乙");
  await caret(page, "最后一行");
  await paste(page, [], "\n丙\n丁");
  assert.equal(await page.eval("document.querySelectorAll('.cm-table th').length"), 2, "还是两列的表格");
  assert.equal(await doc(page), "表格\n\n| 物品甲 乙 | 数量 |\n| --------- | ---: |\n| 充电器    |    2 |\n\n最后一行\n丙\n丁");
  await done(page);
});

test("表格：从表头中间选到表格外面删掉，表头前半截一起删，不留半截表头", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  await page.click(".cm-table th");
  await page.key("Ctrl+Shift+End", "Backspace");
  assert.equal(await doc(page), "表格\n\n");
  await done(page);
});

test("表格的右键菜单：在格子上右键插入列、删除行；表头上的「在上方插入行」「删除行」灰掉；表格外面不弹", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  const disabled = () => page.eval("[...document.querySelectorAll('#table-menu button:disabled')].map((b) => b.id)");
  await page.rightClick(".cm-table th");
  assert.equal(await page.eval("document.getElementById('table-menu').hidden"), false);
  assert.deepEqual(await disabled(), ["table-row-above", "table-row-delete"]);
  await page.key("Escape");
  // 干扰数据：只差点的是内容行
  await page.rightClick(".cm-table td");
  assert.deepEqual(await disabled(), []);
  await page.click("#table-col-right");
  assert.equal(await page.eval("document.getElementById('table-menu').hidden"), true);
  await page.type("新");
  assert.equal(await doc(page), "表格\n\n| 物品   |     | 数量 |\n| ------ | --- | ---: |\n| 充电器 | 新    |    2 |\n\n最后一行", "光标在新的那一格；格子里打字时不排");
  // 光标在表格里（露原文）时右键：按点的位置算哪一行。Enter 在最后加一行，再右键删掉它
  await page.key("Enter");
  await page.rightClick(".cm-table-src:nth-child(6)"); // 第 3 行起是表格：表头、分隔行、充电器、新加的空行
  await page.click("#table-row-delete");
  assert.equal(await doc(page), "表格\n\n| 物品   |     | 数量 |\n| ------ | --- | ---: |\n| 充电器 | 新  |    2 |\n\n最后一行");
  await page.rightClick(".cm-line:last-child");
  assert.equal(await page.eval("document.getElementById('table-menu').hidden"), true, "表格外面不弹");
  await done(page);
});

test("表格的右键菜单：打开后方向键选菜单项、不挪正文的光标；开着时在表格外面右键，旧菜单收起", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  await page.click(".cm-table td");
  await page.rightClick(".cm-table-src:nth-child(3)"); // 露原文的表头：前两项灰掉
  assert.equal(await page.eval("document.activeElement.id"), "table-row-below", "焦点在第一个能点的项上");
  await page.key("ArrowDown");
  assert.equal(await page.eval("document.activeElement.id"), "table-col-left");
  await page.key("Enter");
  // 点在那一行正中（最后一格的右边）= 第 2 列：新列插在「数量」左边
  assert.equal(await doc(page), "表格\n\n| 物品   |     | 数量 |\n| ------ | --- | ---: |\n| 充电器 |     |    2 |\n\n最后一行", "回车选中「在左侧插入列」");
  await page.rightClick(".cm-table-src:nth-child(5)");
  assert.equal(await page.eval("document.getElementById('table-menu').hidden"), false);
  await page.rightClick(".cm-line:last-child");
  assert.equal(await page.eval("document.getElementById('table-menu').hidden"), true, "旧菜单收起");
  await done(page);
});

test("点画成格子的表格：光标进到那一格文字的末尾", { skip }, async () => {
  const page = await openWith(TABLE_NOTE);
  await page.click(".cm-table td:nth-child(2)");
  await page.type("0");
  assert.match(await doc(page), /\| 充电器 \| 20 \|/);
  await done(page);
});

test("粘贴截图：存进 assets/（按时间起名）、插入 ![](…)，显示的地址指向插件数据文件夹；带文字的照常贴文字", { skip }, async () => {
  const page = await openWith("开头");
  await caret(page, "开头");
  await paste(page, [["image.png", "image/png"]]);
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'files.writeBytes')");
  const [w] = await page.calls("files.writeBytes");
  assert.match(w.args.name, /^assets\/image-\d{14}\.png$/);
  assert.equal(w.args.size, 3);
  assert.equal(await doc(page), `开头![](${w.args.name})`);
  assert.equal(await page.eval("document.querySelector('.cm-image img').getAttribute('src')"), `/__data__/${w.args.name}`);
  // 干扰数据：从 Word、Excel 复制的（同时带文字）不当图片
  await paste(page, [["image.png", "image/png"]], "表格里的字");
  await page.sleep(100);
  assert.equal((await page.calls("files.writeBytes")).length, 1);
  await done(page);
});

test("拖进图片：保留原名，重名加 -1，放在松手的地方；不支持的类型提示、不存", { skip }, async () => {
  const page = await openWith("开头", { files: { "a.md": "开头", "assets/猫.png": "x" } });
  await page.eval(`(() => { const r = document.querySelector(".cm-line").getBoundingClientRect();
    document.querySelector(".cm-content").dispatchEvent(new DragEvent("drop", { dataTransfer: ${dataTransfer([["猫.png", "image/png"]])}, clientX: r.left + 1, clientY: r.top + 5, bubbles: true, cancelable: true })); })()`);
  await page.waitFor("window.__testHost.files.has('assets/猫-1.png')");
  assert.equal(await doc(page), "![](assets/猫-1.png)开头");
  await paste(page, [["a.bmp", "image/bmp"]]);
  await page.sleep(100);
  assert.match(await page.text("#error"), /不支持的图片格式/);
  assert.equal((await page.calls("files.writeBytes")).length, 1);
  await done(page);
});

test("插入 → 图片…：系统的「打开」，宿主把文件复制进 assets/；分隔线前一行有字先空一行", { skip }, async () => {
  const page = await openWith("开头", { openFileResult: [{ path: "C:\\pics\\a b.png", name: "a b.png" }] });
  await caret(page, "开头");
  await page.click("#insert");
  await page.click("#insert-image");
  await page.waitFor("window.__testHost.files.has('assets/a b.png')");
  assert.deepEqual((await page.calls("files.copyIn"))[0].args, { path: "C:\\pics\\a b.png", name: "assets/a b.png" });
  assert.equal(await doc(page), "开头![](assets/a%20b.png)");
  assert.deepEqual((await page.calls("openFile"))[0].args.multiple, true);
  await page.click("#insert");
  await page.click("#insert-hr");
  assert.equal(await doc(page), "开头![](assets/a%20b.png)\n\n---\n");
  await done(page);
});

test("图片：点一下选中，拖右下角改宽度写进 |宽度；选中按 Delete 删掉那一行", { skip }, async () => {
  const page = await openWith(`开头\n![猫](${IMG})\n结尾`);
  await page.waitFor("document.querySelector('.cm-image img')?.naturalWidth > 0");
  await page.click(".cm-image img");
  assert.equal(await page.eval("document.activeElement.className"), "cm-image");
  await page.eval(`(() => { const h = document.querySelector(".cm-image-handle"); const r = h.getBoundingClientRect();
    const ev = (t, x) => h.dispatchEvent(new PointerEvent(t, { pointerId: 1, clientX: x, clientY: r.top, bubbles: true }));
    ev("pointerdown", r.left); ev("pointermove", r.left - 150); ev("pointerup", r.left - 150); })()`);
  assert.match(await doc(page), /^开头\n!\[猫\|\d+\]\(data:/);
  const w = Number(/\|(\d+)\]/.exec(await doc(page))[1]);
  assert.ok(w > 200 && w < 300, `宽度 ${w}`);
  await page.click(".cm-image img");
  await page.key("Delete");
  assert.equal(await doc(page), "开头\n结尾");
  await done(page);
});

const imageLoaded = (page) => page.waitFor("document.querySelector('.cm-image img')?.naturalWidth > 0");
// 按住图片拖到 needle 那一行的上半截（upper）或下半截松手；dy = 只往下挪几像素（测「点一下不算拖」），esc = 松手前按 Esc
const dragImage = (page, needle, { upper = false, dy = null, esc = false } = {}) =>
  page.eval(`(() => {
    const img = document.querySelector(".cm-image img"); const a = img.getBoundingClientRect();
    const line = [...document.querySelectorAll(".cm-line")].find((l) => l.textContent === ${JSON.stringify(needle)}).getBoundingClientRect();
    const [x, y0] = [a.left + 20, a.top + 20];
    const y = ${dy} === null ? line.top + line.height * (${upper} ? 0.25 : 0.75) : y0 + ${dy};
    const ev = (t, yy) => new PointerEvent(t, { pointerId: 1, button: 0, clientX: x, clientY: yy, bubbles: true });
    img.dispatchEvent(ev("pointerdown", y0));
    window.dispatchEvent(ev("pointermove", (y0 + y) / 2));
    window.dispatchEvent(ev("pointermove", y));
    const shown = !!document.querySelector(".cm-image-drop");
    if (${esc}) window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    window.dispatchEvent(ev("pointerup", y));
    return shown && !document.querySelector(".cm-image-drop, .cm-image-ghost");
  })()`);

test("图片：按住拖到别的行前后，松手挪过去、单独占一行；只挪 2 像素是点选、Esc 取消，都不挪", { skip }, async () => {
  const page = await openWith(`开头\n![猫](${IMG})\n中间\n结尾`);
  await imageLoaded(page);
  assert.equal(await dragImage(page, "中间", { upper: false }), true, "拖的时候有蓝线，松手后收起");
  assert.equal(await doc(page), `开头\n中间\n![猫](${IMG})\n结尾`);
  await dragImage(page, "开头", { upper: true });
  assert.equal(await doc(page), `![猫](${IMG})\n开头\n中间\n结尾`);
  // 干扰数据：只差移动距离（2 像素，不到 4）；只差松手前按了 Esc
  assert.equal(await dragImage(page, "结尾", { dy: 2 }), false, "没开始拖，不出蓝线");
  await dragImage(page, "结尾", { esc: true });
  assert.equal(await doc(page), `![猫](${IMG})\n开头\n中间\n结尾`);
  await done(page);
});

test("图片：拖到表格正下方那个空行的上半截，也和表格隔一个空行（不被算进表格）", { skip }, async () => {
  const page = await openWith(`![](${IMG})\n\n| a | b |\n| --- | --- |\n| c | d |\n\n结尾`);
  await imageLoaded(page);
  await page.eval(`(() => {
    const img = document.querySelector(".cm-image img"); const a = img.getBoundingClientRect();
    const blank = document.querySelector(".cm-table-wrap").nextElementSibling.getBoundingClientRect();
    const ev = (t, y) => new PointerEvent(t, { pointerId: 1, button: 0, clientX: a.left + 20, clientY: y, bubbles: true });
    img.dispatchEvent(ev("pointerdown", a.top + 20)); window.dispatchEvent(ev("pointermove", blank.top + 2)); window.dispatchEvent(ev("pointerup", blank.top + 2));
  })()`);
  assert.equal(await doc(page), `\n| a | b |\n| --- | --- |\n| c | d |\n\n![](${IMG})\n\n结尾`);
  assert.equal(await page.eval("document.querySelectorAll('.cm-table td').length"), 2, "表格还是只有一行内容");
  await done(page);
});

test("图片：同一行紧挨着两张、光标在这一行时，拖第一张挪的是第一张", { skip }, async () => {
  const page = await openWith(`开头\n![甲](${IMG})![乙](${IMG})\n结尾`);
  await caret(page, "开头");
  await page.key("ArrowDown");
  await page.waitFor("document.querySelectorAll('.cm-image img').length === 2 && document.querySelector('.cm-image img').naturalWidth > 0");
  await dragImage(page, "结尾");
  assert.equal(await doc(page), `开头\n![乙](${IMG})\n结尾\n![甲](${IMG})`);
  await done(page);
});

test("图片：拖到一半被系统打断（只来了取消），蓝线和小图收起，之后松手也不挪", { skip }, async () => {
  const text = `开头\n![](${IMG})\n结尾`;
  const page = await openWith(text);
  await imageLoaded(page);
  const left = await page.eval(`(() => {
    const img = document.querySelector(".cm-image img"); const a = img.getBoundingClientRect();
    const end = [...document.querySelectorAll(".cm-line")].find((l) => l.textContent === "结尾").getBoundingClientRect();
    const ev = (t, y) => new PointerEvent(t, { pointerId: 1, button: 0, clientX: a.left + 20, clientY: y, bubbles: true });
    img.dispatchEvent(ev("pointerdown", a.top + 20)); window.dispatchEvent(ev("pointermove", end.bottom - 2));
    const shown = !!document.querySelector(".cm-image-drop");
    window.dispatchEvent(ev("pointercancel", end.bottom - 2)); window.dispatchEvent(ev("pointerup", end.bottom - 2));
    return shown && document.querySelectorAll(".cm-image-drop, .cm-image-ghost, .cm-image-dragging").length;
  })()`);
  assert.equal(left, 0, "开始拖过、打断后什么都没留下");
  assert.equal(await doc(page), text);
  await done(page);
});

test("图片：夹在字里的拖出来单独占一行；表格整张算一块，放在它后面时隔一个空行（不然算表格的一行）", { skip }, async () => {
  const page = await openWith(`前面![](${IMG})后面\n\n| a | b |\n| --- | --- |\n| c | d |\n\n结尾`);
  await imageLoaded(page);
  // 拖到表格上（整张表的下半截）：放在表格后面
  await page.eval(`(() => {
    const img = document.querySelector(".cm-image img"); const a = img.getBoundingClientRect(); const t = document.querySelector(".cm-table").getBoundingClientRect();
    const ev = (ty, y) => new PointerEvent(ty, { pointerId: 1, button: 0, clientX: a.left + 20, clientY: y, bubbles: true });
    img.dispatchEvent(ev("pointerdown", a.top + 20)); window.dispatchEvent(ev("pointermove", t.top + t.height * 0.6)); window.dispatchEvent(ev("pointerup", t.top + t.height * 0.6));
  })()`);
  assert.equal(await doc(page), `前面后面\n\n| a | b |\n| --- | --- |\n| c | d |\n\n![](${IMG})\n\n结尾`);
  await done(page);
});

test("永久删除：这条独用的图片一起删，别的备忘录也在用的留着", { skip }, async () => {
  const page = await open({
    files: {
      "b.md": "B\n![](assets/shared.png)",
      [`.trash/${NOW}-a.md`]: "A\n![](assets/mine.png) ![](assets/shared.png)",
      "assets/mine.png": "x",
      "assets/shared.png": "x",
      "assets/other.png": "x",
    },
  });
  await page.click("#trash-entry");
  await page.click("#trash-purge");
  await page.waitFor("!window.__testHost.files.has('assets/mine.png')");
  assert.ok(await page.eval("window.__testHost.files.has('assets/shared.png') && window.__testHost.files.has('assets/other.png')"), "别人在用的、本来就没人用的都不动");
  await done(page);
});

test("导出：图片复制到 .md 旁边的 assets/", { skip }, async () => {
  const page = await open({ files: { "a.md": "A\n![](assets/x.png) ![](https://e.com/y.png)", "assets/x.png": "x" }, saveFileResult: "C:\\out\\A.md" });
  await page.click("#more");
  await page.click("#menu-export");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'files.copyOut')");
  assert.deepEqual((await page.calls("files.copyOut")).map((c) => c.args), [{ name: "assets/x.png", path: "C:\\out\\assets\\x.png" }]);
  await done(page);
});

test("读不出内容的文件：不列出，列表底下说有几个；在最近删除里不显示这句", { skip }, async () => {
  const page = await open({ files: { "a.md": "A", "gbk.md": { text: null, modified: NOW }, "big.md": { text: null, modified: NOW } } });
  const shown = `(() => { const e = document.querySelector("#unreadable"); return e.offsetHeight ? e.textContent : null; })()`;
  assert.equal(await page.eval(shown), "有 2 个文件过大或无法读取，未显示");
  assert.equal(await page.eval("document.querySelectorAll('#list li').length"), 1);
  await page.click("#trash-entry");
  assert.equal(await page.eval(shown), null);
  await done(page);
  // 对照：都读得出来
  const fine = await open({ files: { "a.md": "A" } });
  assert.equal(await fine.eval(shown), null);
  await done(fine);
});
