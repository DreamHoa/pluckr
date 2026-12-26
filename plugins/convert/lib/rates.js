// 汇率。三个来源由用户选（换算页底部）：中国外汇交易中心的人民币中间价（25 种货币对人民币）、
// 欧洲央行的每日参考汇率（29 种货币对欧元）、Frankfurter（汇总一百多家央行，货币最全）。
// 选的那家没有这种货币、或者连不上，才用别家补上，页面写明用的是谁。
// 请求的都是固定网址，下载整张表，不带选中的文字、金额和币种。用到汇率时才请求，一天最多一轮，没有定时任务。

const CFETS = "https://www.chinamoney.com.cn/r/cms/www/chinamoney/data/fx/ccpr.json";
const ECB = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const FRANKFURTER = "https://api.frankfurter.dev/v2/rates?base=USD";
const TIMEOUT = 6000;
const RETRY = 5 * 60e3; // 请求失败、手里有旧汇率时，隔这么久再试
const DAY = 864e5;

// 三个来源都整理成 { date, base, per: { 货币: 1 个 base 合多少 } }

/** 外汇交易中心：「100日元/人民币 4.1493」是 100 日元合多少人民币，「人民币/韩元 199.42」是 1 元人民币合多少韩元 */
export function parseCfets(text) {
  const d = JSON.parse(text);
  const per = { CNY: 1 };
  for (const r of d.records) {
    const [, n, a, b] = /^(\d*)([A-Z]{3})\/([A-Z]{3})$/.exec(r.vrtEName) ?? [];
    const price = Number(r.price);
    if (!(price > 0)) continue;
    if (b === "CNY") per[a] = Number(n || 1) / price;
    else if (a === "CNY") per[b] = price / Number(n || 1);
  }
  return check({ date: d.data.lastDate.slice(0, 10), base: "CNY", per });
}

export function parseEcb(xml) {
  const per = { EUR: 1 };
  for (const [, code, rate] of xml.matchAll(/currency=['"]([A-Z]{3})['"]\s+rate=['"]([\d.]+)['"]/g)) per[code] = Number(rate);
  return check({ date: /time=['"](\d{4}-\d\d-\d\d)['"]/.exec(xml)?.[1], base: "EUR", per });
}

/** Frankfurter 偶尔把一行一条的格式（NDJSON）发给要 JSON 的（它的 issue 877），两种都认 */
export function parseFrankfurter(text) {
  const t = text.trim();
  const list = t.startsWith("[") ? JSON.parse(t) : t.split("\n").map((l) => JSON.parse(l));
  const per = { USD: 1 };
  let date = "";
  for (const r of list) {
    if (r.base !== "USD" || !(r.rate > 0)) continue;
    per[r.quote] = r.rate;
    if (r.date > date) date = r.date;
  }
  return check({ date, base: "USD", per });
}

function check(t) {
  if (!/^\d{4}-\d\d-\d\d$/.test(t.date ?? "") || Object.keys(t.per).length < 5) throw new Error("汇率内容不对");
  return t;
}

// 选了哪家时，别家按什么先后补。Frankfurter 货币最全，排在另一家前面
const ORDER = {
  cfets: ["cfets", "frankfurter", "ecb"],
  ecb: ["ecb", "frankfurter", "cfets"],
  frankfurter: ["frankfurter", "cfets", "ecb"],
};
export const SOURCES = Object.keys(ORDER);

/**
 * 从存下的几张表里找一个汇率：{ rate, date, source }，没有返回 null。
 * 先用 prefer（用户选的来源）；它比别家旧 3 天以上（春节、国庆停更，或一直连不上）就用新的
 */
export function quote(tables, from, to, prefer) {
  if (from === to) return { rate: 1, date: "", source: "" };
  const found = ORDER[prefer].filter((s) => tables[s]?.per[from] && tables[s].per[to]).map((source) => {
    const { per, date } = tables[source];
    return { rate: per[to] / per[from], date, source };
  });
  const newest = Math.max(...found.map((q) => Date.parse(q.date)));
  return found.find((q) => newest - Date.parse(q.date) <= 3 * DAY) ?? null;
}

/** 最近一次北京时间 9:30（中间价 9:15 公布）：在它之前取的就该更新了 */
export function lastUpdate(now) {
  const shift = 1.5 * 3600e3; // 北京 9:30 = UTC 1:30
  return Math.floor((now - shift) / DAY) * DAY + shift;
}

/** 两份存下的合成一份：每家取后取的那次。先后差不多时间的几次请求、几个页面各取各的，谁后写完都不会丢掉别家的 */
function merge(a, b) {
  const out = { tables: { ...a.tables }, at: { ...a.at }, tried: { ...a.tried } };
  for (const s of Object.keys(b.tables)) if (!(out.at[s] > b.at[s])) [out.tables[s], out.at[s]] = [b.tables[s], b.at[s]];
  for (const s of Object.keys(b.tried)) out.tried[s] = Math.max(out.tried[s] ?? 0, b.tried[s]);
  return out;
}

const FEEDS = { cfets: [CFETS, parseCfets], ecb: [ECB, parseEcb], frankfurter: [FRANKFURTER, parseFrankfurter] };

/**
 * fetch、get、set 就是 helper.fetch、helper.db.get、helper.db.set。
 * tables()：存下的几张表，给 quote 用，不请求；
 * stale(from, to, prefer)：该更新了，或者存下的里没有这一对；
 * update(pairs, prefer)：该更新的去取，返回最新的几张表（取不到的留着旧的）。pairs = [[从, 到], …]：
 * 先问选的那家，还有哪一对没有、或者那家没取到新的，才往下问。可以同时调几次（没等回来又换了来源），取到的合在一起
 */
export function createRates({ fetch, get, set, now = Date.now }) {
  const mine = { tables: {}, at: {}, tried: {} }; // 这个页面取到的。读、写存下的那份时都合上它
  const load = async () => merge((await get("rates")) ?? { tables: {}, at: {}, tried: {} }, mine);
  const due = (d, s) => !(d.at[s] >= lastUpdate(now()));

  async function pull(source) {
    const [url, parse] = FEEDS[source];
    mine.tried[source] = now();
    try {
      const r = await fetch(url, { timeout: TIMEOUT });
      if (r.status !== 200) throw new Error(`HTTP ${r.status}`);
      mine.tables[source] = parse(r.text);
      mine.at[source] = now();
    } catch (e) {
      console.warn(`汇率 ${source}：${e.message}`); // 留着旧的，下次再试
    }
  }

  async function stale(from, to, prefer) {
    const d = await load();
    const q = quote(d.tables, from, to, prefer);
    return !q || due(d, prefer) || due(d, q.source);
  }

  async function update(pairs, prefer) {
    let d = await load();
    const complete = () => pairs.every(([a, b]) => quote(d.tables, a, b, prefer));
    let changed = false;
    const asked = [];
    for (const s of ORDER[prefer]) {
      asked.push(s);
      if (due(d, s) && !(complete() && now() - (d.tried[s] ?? 0) < RETRY)) {
        await pull(s);
        d = merge(d, mine);
        changed = true;
      }
      const has = ([a, b]) => a === b || asked.some((x) => d.tables[x]?.per[a] && d.tables[x].per[b]);
      if (pairs.every(has) && asked.some((x) => !due(d, x))) break;
    }
    // 写之前重新读一遍：等网络的时候，别的请求、别的页面可能已经存过了
    if (changed) await set("rates", await load()).catch(() => {}); // 存不下不影响这次的结果
    return merge(d, mine).tables;
  }

  return { tables: async () => (await load()).tables, stale, update };
}
