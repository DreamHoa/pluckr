// 翻译页面的行为（无界面浏览器 + 假的宿主接口和假的翻译服务，见 src/test/page.mjs）：node --test 'plugins/translate/test/*.test.mjs'
// 不碰词典（词典数据要另外生成）；真 Windows 上的（划词唤起、贴回、分离窗口）要在 Windows 上另外验证

import assert from "node:assert/strict";
import { after, test } from "node:test";
import { closeBrowser, openPage, skip } from "../../../src/test/page.mjs";

after(closeBrowser);

const done = async (page) => assert.deepEqual(await page.close(), [], "页面里不该有 JS 错误");
// 假的 OpenAI 兼容服务：流式回应，译文分两段到
const sse = (...parts) => [...parts.map((p) => `data: ${JSON.stringify({ choices: [{ delta: { content: p } }] })}\n\n`), "data: [DONE]\n\n"];
const OPENAI = { openaiOn: "true", openaiUrl: "https://llm.test/v1", openaiModel: "m", openaiKey: "k" };
// 干扰数据：Google 填了密钥但没启用，不该被调用
const SETTINGS = { ...OPENAI, googleOn: "false", googleKey: "should-not-be-used" };
const STREAM = [{ match: "llm.test", chunks: sse("你好", "，世界") }];

const requests = async (page) => [...(await page.calls("fetch")), ...(await page.calls("fetchStream"))].map((c) => c.args.url);

test("划词打开：文字填进输入框，只交给启用了的服务，译文逐段显示；复制按钮复制译文、面板不收起", { skip }, async () => {
  const page = await openPage("plugins/translate", { settings: SETTINGS, stream: STREAM });
  await page.enter({ code: "translate", text: " Hello, world ", type: "over", where: "panel" });
  assert.equal(await page.eval("document.getElementById('text').value"), "Hello, world");
  await page.waitFor("document.getElementById('results').textContent.includes('你好，世界')", "显示译文");
  assert.deepEqual(await requests(page), ["https://llm.test/v1/chat/completions"]);
  const body = JSON.parse((await page.calls("fetchStream"))[0].args.body);
  assert.equal(body.messages[1].content, "Hello, world");
  // 复制按钮在整段收完后才出现（只显示出部分译文时还没有）
  await page.waitFor("document.getElementById('copy-openai')", "翻译收完");
  await page.click("#copy-openai");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')");
  assert.equal((await page.calls("copyText"))[0].args, "你好，世界");
  await page.waitFor("document.getElementById('copy-openai').textContent === '已复制'", "按钮上提示已复制");
  assert.equal((await page.calls("hideMainWindow")).length, 0, "默认「仅复制」不收起面板");
  await done(page);
});

test("「复制后关闭面板」：复制后收起面板", { skip }, async () => {
  const page = await openPage("plugins/translate", { settings: { ...SETTINGS, copyAction: "hide" }, stream: STREAM });
  await page.enter({ code: "translate", text: "Hello", type: "over", where: "panel" });
  await page.waitFor("document.getElementById('copy-openai')");
  await page.click("#copy-openai");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'hideMainWindow')", "收起面板");
  await done(page);
});

test("翻译页里改文字：按 Enter 才翻（默认），不按不发", { skip }, async () => {
  const page = await openPage("plugins/translate", { settings: SETTINGS, stream: STREAM });
  await page.enter({ code: "translate", text: "翻译", type: "keyword", where: "panel" });
  assert.equal(await page.eval("document.getElementById('text').value"), "", "关键字打开的，打的字不当原文");
  await page.focus("#text");
  await page.type("Good morning");
  await page.sleep(500);
  assert.deepEqual(await requests(page), [], "没按 Enter 不发");
  await page.key("Enter");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fetchStream')");
  assert.equal(JSON.parse((await page.calls("fetchStream"))[0].args.body).messages[1].content, "Good morning");
  assert.equal(await page.text("#count"), "12 字");
  await done(page);
});

test("「停止输入时」：停 0.3 秒翻一次，只发最后的整段", { skip }, async () => {
  const page = await openPage("plugins/translate", { settings: { ...SETTINGS, trigger: "input" }, stream: STREAM });
  await page.enter({ code: "translate", type: "keyword", where: "panel" });
  // 两段字在页面里打，中间隔 100 毫秒用页面自己的计时器：机器忙时（全量测试并行跑）Node 和浏览器来回一趟能慢到几百毫秒，
  // 在 Node 这边等 100 毫秒再打，页面里的间隔可能超过 0.3 秒，「Good」就被单独发出去，测试偶尔失败
  await page.eval(`new Promise((ok) => {
    const t = document.getElementById("text");
    const put = (s) => { t.value += s; t.dispatchEvent(new Event("input", { bubbles: true })); };
    put("Good");
    setTimeout(() => { put(" night"); ok(); }, 100);
  })`);
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fetchStream')", "停下后翻");
  await page.sleep(400);
  const sent = (await page.calls("fetchStream")).map((c) => JSON.parse(c.args.body).messages[1].content);
  assert.deepEqual(sent, ["Good night"]);
  await done(page);
});

test("一次一家：只问选中的那家；点别的卡片才问那家，换回来不重发；选中的记进 db", { skip }, async () => {
  const settings = { ...SETTINGS, layout: "tabs", deeplOn: "true", deeplKey: "x:fx", order: "openai,deepl" };
  const fetch = [{ match: "deepl.com", text: JSON.stringify({ translations: [{ text: "深度译文" }] }) }];
  const page = await openPage("plugins/translate", { settings, stream: STREAM, fetch });
  await page.enter({ code: "translate", text: "Hello", type: "over", where: "panel" });
  await page.waitFor("document.getElementById('results').textContent.includes('你好，世界')");
  const first = await requests(page);
  assert.equal(first.length, 1, "只问了一家");
  const other = first[0].includes("deepl") ? "openai" : "deepl";
  const back = other === "openai" ? "deepl" : "openai";
  await page.click(`#tab-${other}`);
  await page.waitFor(`document.getElementById('tab-${other}').className === 'on'`);
  await page.waitFor("(document.getElementById('results').textContent.match(/深度译文|你好，世界/g) ?? []).length === 1 && !document.getElementById('results').textContent.includes('翻译中')");
  assert.equal(await page.db("picked"), other);
  await page.click(`#tab-${back}`);
  await page.sleep(100);
  assert.equal((await requests(page)).length, 2, "每家只问一次");
  await done(page);
});

test("流式翻译中途服务报错：半截译文换成服务给的原因，没有复制按钮", { skip }, async () => {
  const chunks = [...sse("前半句").slice(0, 1), `data: ${JSON.stringify({ error: { message: "rate limit exceeded" } })}\n\n`];
  const page = await openPage("plugins/translate", { settings: SETTINGS, stream: [{ match: "llm.test", chunks }] });
  await page.enter({ code: "translate", text: "Hello", type: "over", where: "panel" });
  await page.waitFor("document.querySelector('#results .error')", "报错");
  assert.equal(await page.text("#results .error"), "HTTP 200：rate limit exceeded");
  assert.ok(!(await page.text("#results")).includes("前半句"));
  assert.equal(await page.eval("document.getElementById('copy-openai')"), null);
  await done(page);
});

test("到了输出长度上限：译文照给、能复制，下面说一声不完整；翻完的没有这句", { skip }, async () => {
  const stop = (finish_reason) => [...sse("前半句").slice(0, 1), `data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason }] })}\n\n`, "data: [DONE]\n\n"];
  for (const [reason, note] of [["length", "译文不完整：已达到模型的输出长度上限"], ["stop", null]]) {
    const page = await openPage("plugins/translate", { settings: SETTINGS, stream: [{ match: "llm.test", chunks: stop(reason) }] });
    await page.enter({ code: "translate", text: "Hello", type: "over", where: "panel" });
    await page.waitFor("document.querySelector('#copy-openai')", "翻完了");
    assert.equal(await page.text("#results .out"), "前半句");
    assert.equal(await page.text("#results .cut"), note);
    await done(page);
  }
});

test("独立窗口开着时再打开：没有新文字就留着输入和译文，有新文字才换", { skip }, async () => {
  for (const layout of ["all", "tabs"]) {
    const page = await openPage("plugins/translate", { settings: { ...SETTINGS, layout }, stream: STREAM });
    await page.enter({ code: "translate", text: "Hello", type: "over", where: "window" });
    await page.waitFor("document.getElementById('copy-openai')", "翻译收完");
    await page.focus("#text");
    await page.type(" again"); // 改了还没翻
    for (const payload of [{ text: "翻译", type: "keyword" }, { text: "", type: "direct" }]) {
      await page.enter({ code: "translate", where: "window", ...payload });
      assert.equal(await page.eval("document.getElementById('text').value"), "Hello again", payload.type);
      assert.ok((await page.text("#results")).includes("你好，世界"), "译文还在");
      assert.ok(await page.eval("!!document.getElementById('copy-openai')"), "复制按钮还在");
      assert.equal((await requests(page)).length, 1, "不重发");
    }
    await page.enter({ code: "translate", text: "Good night", type: "over", where: "window" });
    assert.equal(await page.eval("document.getElementById('text').value"), "Good night");
    await page.waitFor("window.__testHost.calls.filter((c) => c.method === 'fetchStream').length === 2", "新文字照常翻");
    await done(page);
  }
});

test("独立窗口开着时从翻译换成查词典：输入留着，译文和服务卡片收掉", { skip }, async () => {
  const page = await openPage("plugins/translate", { settings: { ...SETTINGS, layout: "tabs" }, stream: STREAM });
  await page.enter({ code: "translate", text: "Hello", type: "over", where: "window" });
  await page.waitFor("document.getElementById('copy-openai')", "翻译收完");
  await page.enter({ code: "dict", text: "词典", type: "keyword", where: "window" });
  assert.equal(await page.eval("document.getElementById('text').value"), "Hello");
  assert.equal(await page.text("#results"), "");
  assert.equal(await page.eval("document.getElementById('tabs').hidden"), true);
  assert.equal((await requests(page)).length, 1);
  await done(page);
});

test("没启用任何服务：提示去设置里启用，不发请求", { skip }, async () => {
  const page = await openPage("plugins/translate", { settings: { openaiOn: "false" } });
  await page.enter({ code: "translate", text: "Hello", type: "over", where: "panel" });
  await page.waitFor("document.getElementById('results').textContent.includes('未启用翻译服务')");
  assert.deepEqual(await requests(page), []);
  await done(page);
});

test("分离成独立窗口：带走输入框和翻好的结果，窗口里不再发请求", { skip }, async () => {
  const panel = await openPage("plugins/translate", { settings: SETTINGS, stream: STREAM });
  await panel.enter({ code: "translate", text: "Hello", type: "over", where: "panel" });
  // 等这次翻译整个收完（复制按钮出现）：只显示出了部分译文时还没翻完，分离时不算翻好的
  await panel.waitFor("document.getElementById('copy-openai')", "翻译收完");
  const state = await panel.detach();
  await done(panel);
  const win = await openPage("plugins/translate", { settings: SETTINGS, stream: STREAM });
  await win.enter({ code: "translate", text: "Hello", type: "over", where: "window", state });
  await win.waitFor("document.getElementById('results').textContent.includes('你好，世界')");
  assert.deepEqual(await requests(win), [], "窗口里没再发");
  assert.equal(await win.eval("document.getElementById('paste-openai')"), null, "独立窗口里没有「贴回」");
  await done(win);
});
