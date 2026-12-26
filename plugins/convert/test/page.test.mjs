// 换算插件页面的行为（无界面浏览器 + 假的宿主接口，见 src/test/page.mjs）：node --test 'plugins/convert/test/*.test.mjs'

import assert from "node:assert/strict";
import { after, test } from "node:test";
import { closeBrowser, openPage, skip } from "../../../src/test/page.mjs";

after(closeBrowser);

// 假回应的日期用今天：「汇率旧了才写日期」按真实时钟算
const day = (back = 0) => new Date(Date.now() - back * 864e5).toISOString().slice(0, 10);
const cfets = (usd = "6.7081", date = day()) =>
  JSON.stringify({
    data: { lastDate: `${date} 9:15` },
    records: Object.entries({ "USD/CNY": usd, "EUR/CNY": "7.1768", "100JPY/CNY": "4.1493", "HKD/CNY": "0.85629", "GBP/CNY": "8.5807", "SGD/CNY": "5.1557", "CNY/KRW": "199.42" }).map(([vrtEName, price]) => ({ vrtEName, price })),
  });
const ecb = `<Cube time='${day()}'>${Object.entries({ USD: 1.069, JPY: 172.84, GBP: 0.83609, CNY: 7.1692, HKD: 8.3749, KRW: 1431.26, SGD: 1.3909 }).map(([c, r]) => `<Cube currency='${c}' rate='${r}'/>`).join("")}</Cube>`;
const frankfurter = JSON.stringify(Object.entries({ CNY: 6.7012, TWD: 33.107, EUR: 0.93469, JPY: 161.73, HKD: 7.8389 }).map(([quote, rate]) => ({ date: day(), base: "USD", quote, rate })));
const NET = [{ match: "chinamoney", text: cfets() }, { match: "ecb.europa", text: ecb }, { match: "frankfurter", text: frankfurter }];
const DOWN = NET.map((r) => ({ match: r.match, status: 503, text: "" }));

const open = (config = {}) => openPage("plugins/convert", { fetch: NET, ...config });
const done = async (page) => assert.deepEqual(await page.close(), [], "页面里不该有 JS 错误");
const auto = (page, text) => page.enter({ code: "convert", text, type: "regex", where: "auto" });
const bar = (page) => page.eval("document.getElementById('bar').innerText.replace(/\\s+/g, ' ').trim()");
// 一行显示的数：输入框那一行读 value，其余是点了就复制的结果
const value = (page, u) => page.eval(`(() => { const e = document.getElementById('value-${u}'); return e.tagName === 'INPUT' ? e.value : e.textContent; })()`);
const asked = async (page) => (await page.calls("fetch")).map((c) => JSON.stringify(c.args));

test("划词条：只有一行，原文 = 结果；点结果复制不带千分位的数字；不联网", { skip }, async () => {
  const page = await open({ width: 320 });
  await auto(page, "2000 kg");
  assert.equal(await bar(page), "2,000 公斤 = 4,409.2 磅");
  assert.equal(await page.eval("document.getElementById('page').hidden"), true);
  const height = (await page.calls("setHeight")).at(-1).args;
  assert.ok(JSON.stringify(height).match(/\d+/)[0] < 70, `一行的高度：${JSON.stringify(height)}`);
  await page.click("#bar .result");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')");
  assert.equal((await page.calls("copyText"))[0].args, "4409.2");
  await page.waitFor("document.querySelector('.pk-copied')?.textContent === '已复制'", "提示已复制");
  assert.ok(await page.eval("document.querySelector('.pk-copied').getBoundingClientRect().right <= document.querySelector('#bar .result').getBoundingClientRect().left"), "提示不挡结果");
  assert.equal(await page.eval("new Set(['.main', '.result'].map((s) => getComputedStyle(document.querySelector('#bar ' + s)).fontSize)).size"), 1, "两边同一个字号");
  assert.deepEqual(await asked(page), []);
  await done(page);
});

test("划词条：金额换成目标货币，已经是目标货币的换成第二目标；请求里没有选中的内容；不列其他币种", { skip }, async () => {
  let page = await open({ width: 320 });
  await auto(page, "$123");
  assert.equal(await bar(page), "123 USD = 美元 825.10 CNY 人民币");
  assert.ok((await page.eval("document.querySelector('#bar .result').title")).includes(`中国外汇交易中心 ${day()}`));
  const urls = await asked(page);
  assert.equal(urls.length, 1, "只问选的那家");
  assert.ok(!urls.join().includes("123"));
  await done(page);
  page = await open();
  await auto(page, "100元");
  assert.equal(await bar(page), "100 CNY = 人民币 14.91 USD 美元");
  await done(page);
  page = await open({ settings: { home: "JPY", second: "EUR" } });
  await auto(page, "100元");
  assert.equal(await bar(page), "100 CNY = 人民币 2,410 JPY 日元");
  await done(page);
});

test("划词条：用换算页选的来源；长金额换行后只占两行", { skip }, async () => {
  const page = await open({ width: 320, db: { source: "ecb" } });
  await auto(page, "US$1,234,567.89");
  assert.equal(await page.eval("document.querySelector('#bar .result').textContent"), "8,279,573.54");
  assert.ok((await page.eval("document.querySelector('#bar .result').title")).includes("欧洲央行"));
  assert.ok((await page.eval("document.getElementById('bar').offsetHeight")) < 90);
  await done(page);
});

test("划词条：先用存下的，取到新的再换上；连不上时照旧显示，太旧的写出日期；没有存下的写原因", { skip }, async () => {
  const table = (rate, date) => ({ tables: { cfets: { date, base: "CNY", per: { CNY: 1, USD: 1 / rate } } }, at: { cfets: 0, ecb: 0 }, tried: {} });
  let page = await open({ db: { rates: table(5, day(1)) } });
  await auto(page, "100美元");
  assert.equal(await bar(page), "100 USD = 美元 670.81 CNY 人民币");
  await done(page);
  page = await open({ fetch: DOWN, db: { rates: table(5, day(1)) } });
  await auto(page, "100美元");
  assert.equal(await bar(page), "100 USD = 美元 500 CNY 人民币", "昨天的不写日期");
  await done(page);
  page = await open({ fetch: DOWN, db: { rates: table(5, day(9)) } });
  await auto(page, "100美元");
  assert.equal(await bar(page), `100 USD = 美元 500 CNY 人民币 ${day(9)} 的汇率`);
  await done(page);
  page = await open({ fetch: DOWN });
  await auto(page, "100美元");
  assert.equal(await bar(page), "100 USD = 美元 无法获取汇率，请检查网络");
  await done(page);
});

test("划词条：正则认了但换算不了的收起", { skip }, async () => {
  const page = await open();
  await auto(page, "5 kg 3 cm");
  assert.equal((await page.calls("outPlugin")).length, 1);
  assert.equal(await page.eval("document.getElementById('bar').hidden"), true);
  await done(page);
});

test("换算页：带着选中的内容打开；改任意一行，其余跟着变；默认的货币只问选的那家", { skip }, async () => {
  const page = await open({ width: 680, height: 424 });
  await page.enter({ code: "convert", text: "100美元", type: "regex", where: "panel" });
  assert.equal(await value(page, "USD"), "100");
  assert.equal(await value(page, "CNY"), "670.81");
  assert.equal(await value(page, "JPY"), "16,167");
  assert.equal((await asked(page)).length, 1);
  assert.equal(await page.text("#note"), day());
  await page.click("#unit-CNY"); // 点单位：换到这一行输入
  assert.equal(await page.eval("document.activeElement.id"), "value-CNY");
  assert.equal(await value(page, "USD"), "100", "只是换过去，数值不变");
  await page.type("1000"); // 点进去就全选，直接打是换掉
  assert.equal(await value(page, "CNY"), "1000");
  assert.equal(await value(page, "USD"), "149.07");
  await page.type("x");
  assert.equal(await value(page, "USD"), "", "认不出的数不出结果");
  await page.click("#kind-length");
  assert.equal(await value(page, "cm"), "2.54");
  assert.equal(await page.eval("document.getElementById('foot').hidden"), true, "长度没有货币那一行");
  await page.key("ArrowDown");
  assert.equal(await page.eval("document.activeElement.id"), "value-ft", "上下键换行");
  await done(page);
});

test("换算页：长宽高一起换；复制不带千分位；下次打开还是上次那类和数值", { skip }, async () => {
  const page = await open();
  await page.enter({ code: "convert", text: "20×30×4000 cm", type: "regex", where: "panel" });
  assert.equal(await value(page, "cm"), "20 × 30 × 4000");
  assert.equal(await value(page, "in"), "7.87 × 11.81 × 1,574.8");
  await page.click("#value-in"); // 和计算稿纸一样，点数字就复制
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'copyText')");
  assert.equal((await page.calls("copyText"))[0].args, "7.87 × 11.81 × 1574.8");
  assert.equal(await page.eval("document.querySelector('.row.on').id"), "row-cm", "复制不换行");
  await page.out();
  const last = await page.db("last");
  await done(page);
  const again = await open({ db: { last } });
  await again.enter({ code: "convert", where: "panel" });
  assert.equal(await value(again, "in"), "7.87 × 11.81 × 1,574.8");
  await done(again);
});

test("换算页：添加新台币才问 Frankfurter；移除正在改的那一行接着用下一行；存进 db", { skip }, async () => {
  const page = await open();
  await page.enter({ code: "convert", text: "100美元", where: "panel" });
  await page.eval("(() => { const s = document.getElementById('add'); s.value = 'TWD'; s.dispatchEvent(new Event('change')); })()");
  await page.waitFor("document.getElementById('value-TWD')?.textContent === '3,310.70'", "新台币出结果");
  assert.equal(await page.text("#note"), `${day()}，TWD：Frankfurter ${day()}`, "写明哪一行是别家的");
  await page.rightClick("#unit-USD");
  await page.click("#menu-remove");
  assert.equal(await page.eval("document.getElementById('row-USD')"), null);
  assert.equal(await page.eval("document.querySelector('.row.on').id"), "row-CNY");
  assert.equal(await value(page, "CNY"), "670.81");
  assert.deepEqual(await page.db("currencies"), ["CNY", "EUR", "JPY", "HKD", "GBP", "KRW", "SGD", "TWD"]);
  await done(page);
});

test("换算页：切换汇率来源，数值马上换，记住选择", { skip }, async () => {
  const page = await open();
  await page.enter({ code: "convert", text: "100美元", where: "panel" });
  assert.equal(await page.eval("document.querySelectorAll('#source option').length"), 3);
  const pick = (s) => page.eval(`(() => { const e = document.getElementById('source'); e.value = '${s}'; e.dispatchEvent(new Event('change')); })()`);
  await pick("ecb");
  await page.waitFor("document.getElementById('value-CNY').textContent === '670.65'", "欧洲央行的");
  await pick("frankfurter");
  await page.waitFor("document.getElementById('value-CNY').textContent === '670.12'", "Frankfurter 的");
  assert.equal(await page.db("source"), "frankfurter");
  await done(page);
});

test("换算页：前一家还没回来就换来源，晚到的不盖掉新选的", { skip }, async () => {
  const page = await open();
  // 外汇交易中心的回应扣着，等放行。app.js 加载时就把 helper.fetch 拿走了，换掉之后再加载一份
  await page.eval(`(() => { const real = helper.fetch; window.__held = new Promise((ok) => (window.__release = ok));
    helper.fetch = async (url, o) => { const r = await real(url, o); if (url.includes("chinamoney")) await window.__held; return r; }; return import("/app.js?held").then(() => true); })()`);
  await page.eval("void window.__testHost.enter({ code: 'convert', text: '100美元', where: 'window' })");
  await page.waitFor("window.__testHost.calls.some((c) => c.method === 'fetch')", "在问外汇交易中心");
  await page.eval("(() => { const e = document.getElementById('source'); e.value = 'ecb'; e.dispatchEvent(new Event('change')); })()");
  await page.waitFor("document.getElementById('value-CNY').textContent === '670.65'", "欧洲央行的");
  await page.eval("window.__release()");
  await page.waitFor("window.__db.get('rates')?.tables.cfets", "晚到的也存下");
  await page.sleep(50);
  assert.equal(await value(page, "CNY"), "670.65", "还是欧洲央行的");
  assert.equal(await page.text("#note"), day());
  assert.deepEqual(Object.keys((await page.db("rates")).tables).sort(), ["cfets", "ecb"]);
  assert.equal(await page.db("source"), "ecb");
  await done(page);
});

test("换算页：窗口开着时再打开，改过的数值、类别都留着；带着新的内容才换成新的", { skip }, async () => {
  const last = { kind: "length", inputs: { length: { unit: "in", text: "1" } } };
  const page = await open({ db: { last } });
  await page.enter({ code: "convert", where: "window" });
  await page.click("#kind-weight");
  await page.type("7");
  await page.click("#unit-lb"); // 换到别的行，还没打字
  for (const payload of [{ text: "", type: "direct" }, { text: "换算", type: "keyword" }]) {
    await page.enter({ code: "convert", where: "window", ...payload });
    assert.equal(await value(page, "kg"), "7", payload.type);
    assert.equal(await page.eval("document.activeElement.id"), "value-lb", "输入框还在那一行");
  }
  await page.enter({ code: "convert", text: "3 英寸", type: "regex", where: "window" });
  assert.equal(await value(page, "in"), "3");
  assert.equal(await value(page, "cm"), "7.62");
  await page.click("#kind-weight");
  assert.equal(await value(page, "kg"), "7", "别的类别不动");
  await done(page);
});

test("换算页：带着打开的小数照原样填进输入框", { skip }, async () => {
  const page = await open();
  await page.enter({ code: "convert", text: "5 ft 10 in", type: "regex", where: "panel" });
  assert.equal(await value(page, "ft"), "5.83333333333");
  assert.equal(await value(page, "cm"), "177.8");
  await done(page);
});

test("换算页：没有一行一个的复制按钮；临时加的货币在别的行打字后照样跟着变", { skip }, async () => {
  const page = await open({ width: 680, height: 424 });
  await page.enter({ code: "convert", text: "100台币", where: "panel" });
  assert.equal(await page.eval("document.querySelectorAll('.pk-copy').length"), 0);
  assert.equal(await page.eval("document.querySelectorAll('#rows input').length"), 1, "只有一行是输入框");
  await page.click("#unit-USD");
  await page.type("100");
  assert.equal(await value(page, "TWD"), "3,310.70");
  await page.rightClick("#unit-TWD");
  await page.key("Escape");
  assert.equal(await page.eval("document.getElementById('menu').hidden"), true, "Esc 只关菜单");
  await done(page);
});

test("换算页：以前版本存下的单位现在没有了，用默认的", { skip }, async () => {
  const page = await open({ db: { last: { kind: "length", inputs: { length: { unit: "nmi", text: "3" }, data: { unit: "gb", text: "1" } } } } });
  await page.enter({ code: "convert", where: "panel" });
  assert.equal(await value(page, "cm"), "2.54");
  await done(page);
});

test("换算页：断网时写原因，单位照样能换；分离成窗口带走数值", { skip }, async () => {
  const page = await open({ fetch: DOWN });
  await page.enter({ code: "convert", text: "100美元", where: "panel" });
  assert.equal(await page.text("#note"), "无法获取汇率，请检查网络");
  assert.equal(await value(page, "CNY"), "");
  await page.click("#kind-weight");
  await page.type("5");
  assert.equal(await value(page, "lb"), "11.02");
  const state = await page.detach();
  assert.deepEqual([state.kind, state.inputs.weight], ["weight", { unit: "kg", text: "5" }]);
  await done(page);
});
