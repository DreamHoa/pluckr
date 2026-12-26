// 汇率：三个来源的解析、合并、更新时机、出错时怎么办。样本是 2026-12-23 实际回应的节选

import assert from "node:assert/strict";
import { test } from "node:test";
import { createRates, lastUpdate, parseCfets, parseEcb, parseFrankfurter, quote } from "../lib/rates.js";

const rec = (vrtEName, price) => ({ vrtEName, price });
const CFETS = JSON.stringify({
  data: { lastDate: "2026-12-23 9:15" },
  records: [rec("USD/CNY", "6.7081"), rec("EUR/CNY", "7.1768"), rec("100JPY/CNY", "4.1493"), rec("HKD/CNY", "0.85629"), rec("CNY/KRW", "199.42"), rec("CNY/RUB", "12.3218"), rec("CNY/XXX", "---")],
});
const ECB = `<Cube><Cube time='2026-12-22'><Cube currency='USD' rate='1.0690'/><Cube currency='JPY' rate='172.84'/><Cube currency='CNY' rate='7.1692'/>
<Cube currency='INR' rate='99.1975'/><Cube currency='GBP' rate='0.83609'/></Cube></Cube>`;
const FF = [["CNY", 6.7012], ["TWD", 33.107], ["EUR", 0.93469], ["JPY", 161.73], ["VND", 26310]].map(([quote, rate]) => ({ date: "2026-12-23", base: "USD", quote, rate }));

const near = (a, b) => assert.ok(Math.abs(a / b - 1) < 1e-9, `${a} ≠ ${b}`);
const tables = { cfets: parseCfets(CFETS), ecb: parseEcb(ECB), frankfurter: parseFrankfurter(JSON.stringify(FF)) };

test("解析：100 日元、反着写的货币对、没有报价的跳过", () => {
  assert.equal(tables.cfets.date, "2026-12-23");
  near(1 / tables.cfets.per.USD, 6.7081);
  near(1 / tables.cfets.per.JPY, 0.041493);
  assert.equal(tables.cfets.per.KRW, 199.42);
  assert.equal(tables.cfets.per.XXX, undefined);
  assert.equal(tables.ecb.date, "2026-12-22");
  assert.equal(tables.ecb.per.EUR, 1);
});

test("Frankfurter：JSON 和一行一条的格式都认", () => {
  assert.deepEqual(parseFrankfurter(FF.map((r) => JSON.stringify(r)).join("\n")), tables.frankfurter);
});

test("内容不对（改版、错误页）就报错，不当成汇率", () => {
  assert.throws(() => parseCfets("<html>"));
  assert.throws(() => parseCfets('{"data":{"lastDate":"2026-12-23 9:15"},"records":[]}'));
  assert.throws(() => parseEcb("<html></html>"));
  assert.throws(() => parseFrankfurter("[]"));
});

test("先用选的那家；它没有这种货币才用别家", () => {
  const q = (a, b, prefer) => quote(tables, a, b, prefer);
  near(q("USD", "CNY", "cfets").rate, 6.7081);
  near(q("USD", "CNY", "ecb").rate, 7.1692 / 1.069);
  near(q("USD", "CNY", "frankfurter").rate, 6.7012);
  for (const s of ["cfets", "ecb", "frankfurter"]) assert.equal(q("USD", "CNY", s).source, s);
  near(q("USD", "JPY", "cfets").rate, 6.7081 / 0.041493);
  assert.deepEqual(q("TWD", "CNY", "cfets"), { rate: 6.7012 / 33.107, date: "2026-12-23", source: "frankfurter" });
  assert.equal(q("USD", "INR", "cfets").source, "ecb", "这份 Frankfurter 样本里没有印度卢比");
  assert.equal(q("USD", "KZT", "cfets"), null);
});

test("长假停更：选的那家比别家旧 3 天以上就用新的，差 3 天以内不换", () => {
  const old = (date) => ({ ...tables, frankfurter: undefined, cfets: { ...tables.cfets, date } });
  assert.equal(quote(old("2026-12-19"), "USD", "CNY", "cfets").source, "cfets");
  assert.equal(quote(old("2026-12-18"), "USD", "CNY", "cfets").source, "ecb");
});

test("更新时间：北京时间 9:30", () => {
  const at = (s) => new Date(lastUpdate(Date.parse(s))).toISOString();
  assert.equal(at("2026-12-23T09:29:00+08:00"), "2026-12-22T01:30:00.000Z");
  assert.equal(at("2026-12-23T09:30:00+08:00"), "2026-12-23T01:30:00.000Z");
});

/** 假的网络和存储；down = 连不上的网址片段；wait = { 网址片段: Promise }，等它完成才回应 */
function setup({ down = [], wait = {}, clock = "2026-12-23T10:00:00+08:00" } = {}) {
  const s = { now: Date.parse(clock), down, asked: [], db: {} };
  const body = { chinamoney: CFETS, ecb: ECB, frankfurter: JSON.stringify(FF) };
  s.rates = createRates({
    now: () => s.now,
    get: async (k) => structuredClone(s.db[k] ?? null),
    set: async (k, v) => void (s.db[k] = structuredClone(v)),
    fetch: async (url) => {
      const name = Object.keys(body).find((k) => url.includes(k));
      s.asked.push(name);
      await wait[name];
      if (s.down.includes(name)) throw new Error("连不上");
      return { status: 200, text: body[name] };
    },
  });
  s.refresh = async (a, b, prefer = "cfets") => quote(await s.rates.update([[a, b]], prefer), a, b, prefer);
  return s;
}

test("取一次存一天：只问选的那家，当天不再问，第二天 9:30 后再问", async () => {
  const s = setup();
  assert.equal(await s.rates.stale("USD", "CNY", "cfets"), true);
  near((await s.refresh("USD", "CNY")).rate, 6.7081);
  assert.deepEqual(s.asked, ["chinamoney"]);
  assert.equal(await s.rates.stale("USD", "CNY", "cfets"), false);
  await s.refresh("EUR", "USD");
  assert.equal(s.asked.length, 1, "当天不再请求");
  s.now = Date.parse("2026-12-24T09:29:00+08:00");
  assert.equal(await s.rates.stale("USD", "CNY", "cfets"), false);
  s.now = Date.parse("2026-12-24T09:31:00+08:00");
  assert.equal(await s.rates.stale("USD", "CNY", "cfets"), true);
  await s.refresh("USD", "CNY");
  assert.deepEqual(s.asked, ["chinamoney", "chinamoney"]);
});

test("切换来源：只问新选的那家；切回来当天不用再问", async () => {
  const s = setup();
  await s.refresh("USD", "CNY", "cfets");
  assert.equal((await s.refresh("USD", "CNY", "ecb")).source, "ecb");
  assert.equal((await s.refresh("USD", "CNY", "frankfurter")).source, "frankfurter");
  assert.equal((await s.refresh("USD", "CNY", "cfets")).source, "cfets");
  assert.deepEqual(s.asked, ["chinamoney", "ecb", "frankfurter"]);
});

test("选的那家连不上、或没有这种货币：往下问，问到为止", async () => {
  const one = setup({ down: ["chinamoney"] });
  assert.equal((await one.refresh("USD", "CNY")).source, "frankfurter");
  assert.deepEqual(one.asked, ["chinamoney", "frankfurter"]);
  const two = setup({ down: ["chinamoney", "frankfurter"] });
  assert.equal((await two.refresh("USD", "CNY")).source, "ecb");
  const twd = setup();
  assert.equal((await twd.refresh("TWD", "CNY")).source, "frankfurter");
  await twd.refresh("TWD", "USD");
  assert.deepEqual(twd.asked, ["chinamoney", "frankfurter"]);
});

test("断网：有存下的用存下的、5 分钟内不反复试；没有存下的返回 null、下次马上再试", async () => {
  const s = setup();
  await s.refresh("USD", "CNY");
  s.now += 864e5;
  s.down = ["chinamoney", "ecb", "frankfurter"];
  assert.equal((await s.refresh("USD", "CNY")).date, "2026-12-23");
  const n = s.asked.length;
  s.now += 60e3;
  await s.refresh("USD", "CNY");
  assert.equal(s.asked.length, n);
  s.now += 5 * 60e3;
  s.down = [];
  await s.refresh("USD", "CNY");
  assert.equal(await s.rates.stale("USD", "CNY", "cfets"), false);

  const empty = setup({ down: ["chinamoney", "ecb", "frankfurter"] });
  assert.equal(await empty.refresh("USD", "CNY"), null);
  empty.down = [];
  near((await empty.refresh("USD", "CNY")).rate, 6.7081);
});

/** 先选外汇交易中心（回得慢），没等它回来就换成欧洲央行（马上回）：返回两次 update 的结果 */
async function switchWhileWaiting({ failLate = false } = {}) {
  let release;
  const s = setup({ wait: { chinamoney: new Promise((ok) => (release = ok)) } });
  const late = s.rates.update([["USD", "CNY"]], "cfets");
  while (!s.asked.length) await new Promise((ok) => setImmediate(ok));
  const early = await s.rates.update([["USD", "CNY"]], "ecb");
  if (failLate) s.down = ["chinamoney", "frankfurter", "ecb"];
  release();
  return { s, early, late: await late };
}

test("上一家还没回来就换来源：晚到的那家只补进去，不盖掉新选的", async () => {
  const { s, early, late } = await switchWhileWaiting();
  assert.equal(quote(early, "USD", "CNY", "ecb").source, "ecb");
  assert.equal(quote(late, "USD", "CNY", "ecb").source, "ecb", "晚到的结果里也有新选的那家");
  assert.deepEqual(Object.keys(s.db.rates.tables).sort(), ["cfets", "ecb"], "两家都存下");
  assert.deepEqual(Object.keys(s.db.rates.at).sort(), ["cfets", "ecb"]);
  assert.equal(quote(await s.rates.tables(), "USD", "CNY", "ecb").source, "ecb");
  // 两家都有了：再换来换去不用再问
  const n = s.asked.length;
  assert.equal((await s.refresh("USD", "CNY", "cfets")).source, "cfets");
  assert.equal((await s.refresh("USD", "CNY", "ecb")).source, "ecb");
  assert.equal(s.asked.length, n);
});

test("上一家还没回来就换来源：晚到的那家失败了，新选的还在", async () => {
  const { s, late } = await switchWhileWaiting({ failLate: true });
  assert.equal(quote(late, "USD", "CNY", "ecb").source, "ecb");
  assert.deepEqual(Object.keys(s.db.rates.tables), ["ecb"]);
});

test("存不下（硬盘满）也不影响显示；另一个页面存得更新的不会被旧的盖掉", async () => {
  const s = setup();
  const rates = createRates({ now: () => s.now, get: async () => null, set: async () => { throw new Error("存不下"); }, fetch: async () => ({ status: 200, text: ECB }) });
  await rates.update([["USD", "CNY"]], "ecb");
  assert.equal(quote(await rates.tables(), "USD", "CNY", "ecb").source, "ecb");
  // 本页取过一次之后，另一个页面（面板、独立窗口各一份）存了更晚取的
  await s.refresh("USD", "CNY", "cfets");
  const newer = { ...s.db.rates.tables.cfets, date: "2026-12-24" };
  s.db.rates = { ...s.db.rates, tables: { cfets: newer }, at: { cfets: s.now + 1000 } };
  assert.equal((await s.rates.tables()).cfets.date, "2026-12-24");
  await s.refresh("USD", "CNY", "ecb");
  assert.equal(s.db.rates.tables.cfets.date, "2026-12-24");
});

test("一次问几对：断网又没有存下的，每家只试一次", async () => {
  const s = setup({ down: ["chinamoney", "ecb", "frankfurter"] });
  assert.deepEqual(await s.rates.update([["USD", "CNY"], ["USD", "EUR"], ["USD", "TWD"]], "ecb"), {});
  assert.equal(s.asked.length, 3);
});
