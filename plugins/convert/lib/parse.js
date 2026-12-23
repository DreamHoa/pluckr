// 认出选中的文字是什么量：「100 美元」「$1.5M」「5'10"」「20×30×40 cm」「3-5 kg」「1米75」。
// 单位和货币的写法只写在 units.js、currencies.js；plugin.json 里的正则由 matchSource() 生成（build-manifest.mjs），
// 这样面板认得的和这里算得出的是同一套。英尺英寸简写的认法参考 PowerToys 的 UnitConverter（InputInterpreter.cs）。

import { CURRENCIES } from "./currencies.js";
import { UNITS, convertUnit, strict } from "./units.js";

const esc = (s) => s.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&");
// 长的在前：「平方英尺」不能先认成「平方」；空格写几个都行
const alt = (list) => [...new Set(list)].sort((a, b) => b.length - a.length).map((s) => esc(s).replace(/ /g, "\\s*")).join("|");

const D = "[0-9０-９]";
const NUM = `(?:${D}{1,3}(?:[,，]${D}{3})+(?:[.．]${D}+)?|${D}+(?:[.．]${D}+)?|[.．]${D}+)`;
const FRAC = `(?:(?:${D}+\\s+)?${D}+/${D}+|(?:${D}+\\s*)?[½¼¾])`;
const RANGE = "[-–—~～至到]";
const BY = "[x×X*＊]";

// ───────── 钱 ─────────

// 金额后面的量级。单个字母只在有货币时才认（$20K）
const MAGS = { 千万: 1e7, 百万: 1e6, 万亿: 1e12, 万: 1e4, 亿: 1e8, 千: 1e3, thousand: 1e3, million: 1e6, billion: 1e9, trillion: 1e12, bn: 1e9, k: 1e3, m: 1e6, b: 1e9 };
const YEN = ["¥", "￥"];
const all = Object.entries(CURRENCIES);
const symbols = new Map(all.flatMap(([code, c]) => (c.sym ?? []).map((s) => [s, code])));
const prefixes = new Map([...symbols, ...all.filter(([, c]) => !c.noPrefix).map(([code]) => [code, code])]);
const suffixes = new Map(all.flatMap(([code, c]) => [code, ...c.names].map((s) => [s.toLowerCase(), code])));
const PRE = `(?:${alt([...YEN, ...prefixes.keys()])})`;
const MAG = `(?:${alt(Object.keys(MAGS))})`;
const SUF = `(?:${alt(all.flatMap(([code, c]) => [code, ...c.names]))})`;

// 前面有符号的后缀可有可无（$100、$100 CAD）；前面没有的必须有后缀（100 美元）
const amount = (g) => (g ? `(${NUM})\\s*(${MAG})?` : `${NUM}\\s*${MAG}?`);
const moneyPre = (g) => {
  const c = g ? (s) => `(${s})` : (s) => s;
  return `${c(PRE)}\\s*${amount(g)}(?:\\s*${RANGE}\\s*${PRE}?\\s*${amount(g)})?(?:\\s*${c(SUF)})?`;
};
const moneySuf = (g) => `${amount(g)}(?:\\s*${RANGE}\\s*${amount(g)})?\\s*${g ? `(${SUF})` : SUF}`;
const reMoneyPre = new RegExp(`^${moneyPre(true)}$`, "i");
const reMoneySuf = new RegExp(`^${moneySuf(true)}$`, "i");
// CAD 2024 是软件版本，不是钱
const NOT_MONEY = "CAD\\s*(?:19|20)[0-9]{2}";
const reNotMoney = new RegExp(`^${NOT_MONEY}$`, "i");

const half = (s) => s.replace(/[０-９，．]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0xfee0));
const number = (s) => Number(half(s).replace(/,/g, ""));

/** 前缀大小写：符号里的字母和代码都不分大小写 */
function prefixCode(p, lang) {
  if (YEN.includes(p)) return lang === "en" ? "JPY" : "CNY";
  return prefixes.get(p) ?? prefixes.get(p.toUpperCase());
}

function parseMoney(s, lang) {
  if (reNotMoney.test(s)) return null;
  let m = reMoneyPre.exec(s);
  let pre, a, am, b, bm, suf;
  if (m) [, pre, a, am, b, bm, suf] = m;
  else if ((m = reMoneySuf.exec(s))) [, a, am, b, bm, suf] = m;
  else return null;
  const mag = (x) => (x ? MAGS[x.toLowerCase()] : 1);
  const from = suf && suffixes.get(suf.toLowerCase().replace(/\s+/g, " "));
  const lead = pre && prefixCode(pre, lang);
  // 「$100 CAD」以后面的为准；前面已经写明是别的货币（€100 USD）就是认不出
  if (lead && from && lead !== from && !["$", "＄", ...YEN].includes(pre)) return null;
  // 「1-2 万美元」：量级写在后一个上，两个都算
  const values = b === undefined ? [number(a) * mag(am)] : [number(a) * mag(am ?? bm), number(b) * mag(bm)];
  return { kind: "currency", unit: from ?? lead, shape: b === undefined ? "single" : "range", values };
}

// ───────── 单位 ─────────

const exact = new Map();
const loose = new Map();
for (const [id, u] of Object.entries(UNITS))
  for (const n of u.names) {
    exact.set(n, id);
    if (!strict(n)) loose.set(n.toLowerCase(), id);
  }
const names = [...exact.keys()];
const STRICT = `(?:${alt(names.filter(strict))})`;
const LOOSE = `(?:${alt(names.filter((n) => !strict(n)))})`;

const reNum = new RegExp(`(?:${FRAC}|${NUM})`, "y");
const reLoose = new RegExp(LOOSE, "iy");
const reStrict = new RegExp(STRICT, "y");
const reRange = new RegExp(RANGE, "y");
const reBy = new RegExp(BY, "y");

function value(s) {
  const t = half(s).trim();
  const v = { "½": 0.5, "¼": 0.25, "¾": 0.75 }[t.at(-1)];
  if (v) return Number(t.slice(0, -1).trim() || 0) + v;
  const m = /^(?:(\d+)\s+)?(\d+)\/(\d+)$/.exec(t);
  return m ? Number(m[1] ?? 0) + Number(m[2]) / Number(m[3]) : number(t);
}

/** 切成 { n: 数 } { u: 单位 } { s: "range" / "by" }，有不认识的返回 null */
function tokenize(s) {
  const out = [];
  let i = 0;
  const eat = (re) => {
    re.lastIndex = i;
    const m = re.exec(s);
    if (m) i = re.lastIndex;
    return m?.[0];
  };
  // 两种都试、取长的：mm 不能认成 m
  const eatUnit = () => {
    const start = i;
    const a = eat(reLoose) ?? "";
    i = start;
    const b = eat(reStrict) ?? "";
    i = start + Math.max(a.length, b.length);
    return (b.length > a.length ? b : a) || undefined;
  };
  while (i < s.length) {
    if (/\s/.test(s[i])) {
      i++;
      continue;
    }
    const prev = out.at(-1);
    let t;
    // 开头、「×」「到」后面的减号是负号；两个数之间的是「到」
    if ((!prev || prev.s) && /[-−－]/.test(s[i])) {
      i++;
      t = eat(reNum);
      if (t === undefined) return null;
      out.push({ n: -value(t) });
    } else if ((t = eat(reNum)) !== undefined) out.push({ n: value(t) });
    else if (prev?.n !== undefined && (t = eatUnit()) !== undefined) {
      const k = t.replace(/\s+/g, " ");
      const id = exact.get(k) ?? loose.get(k.toLowerCase()) ?? loose.get(spaced(k));
      if (!id) return null;
      out.push({ u: id, name: k });
    } else if (prev && eat(reBy)) out.push({ s: "by" });
    else if (prev && eat(reRange)) out.push({ s: "range" });
    else return null;
  }
  return out;
}

// 正则里空格可有可无（sqft、sq ft），查表时按去掉空格的比
const packed = new Map([...loose].map(([n, id]) => [n.replace(/ /g, ""), n]));
const spaced = (k) => packed.get(k.toLowerCase().replace(/ /g, ""));

function parseUnits(s) {
  // 「华氏 72 度」「摄氏 20 度」
  let m = new RegExp(`^(华氏|摄氏)\\s*([-−－]?)(${NUM})\\s*度?$`).exec(s);
  if (m) return { kind: "temperature", unit: m[1] === "华氏" ? "f" : "c", shape: "single", values: [number(m[3]) * (m[2] ? -1 : 1)] };
  // 「1米75」「1米8」：米后面的是小数
  m = /^(\d)\s*米\s*(\d{1,2})$/.exec(half(s));
  if (m) return { kind: "length", unit: "m", shape: "single", values: [Number(`${m[1]}.${m[2]}`)], raw: s };

  const tokens = tokenize(s);
  if (!tokens) return null;
  // 按「×」「到」分开；每一份是「数 单位」、「数 单位 数 单位」（5 ft 10 in）或只有数（单位写在最后）
  const shape = tokens.find((t) => t.s)?.s ?? "single";
  const parts = [[]];
  for (const t of tokens) {
    if (!t.s) parts.at(-1).push(t);
    else if (t.s !== shape) return null;
    else parts.push([]);
  }
  if (shape === "range" && parts.length !== 2) return null;
  if (parts.length > 3) return null;
  const read = parts.map(part);
  if (read.some((p) => !p)) return null;
  const last = read.at(-1).unit;
  if (!last) return null;
  const { kind } = UNITS[last];
  // 只有长度能写成「长 × 宽 × 高」
  if (shape === "by" && kind !== "length") return null;
  if (read.some((p) => p.unit && UNITS[p.unit].kind !== kind)) return null;
  if (kind !== "temperature" && read.some((p) => p.value < 0)) return null;
  const q = { kind, unit: last, shape, values: read.map((p) => (p.unit ? convertUnit(p.value, p.unit, last) : p.value)) };
  // 几个单位连着写的（5 ft 10 in）换成一个单位反而看不懂，显示时用原文
  return parts.some((p) => p.length > 2) ? { ...q, raw: s } : q;
}

/** 一份：{ value, unit }，没写单位的 unit 是空的 */
function part(list) {
  if (list.length === 1) return list[0].n === undefined ? null : { value: list[0].n };
  if (list.length % 2 || list.some((t, i) => (i % 2 ? !t.u : t.n === undefined))) return null;
  const qs = [];
  for (let i = 0; i < list.length; i += 2) qs.push({ v: list[i].n, u: list[i + 1].u, name: list[i + 1].name });
  // 单独的「寸」按英寸（27 寸显示器）；跟在尺、丈后面的是市寸（2 尺 1 寸）
  for (let i = 1; i < qs.length; i++) if (qs[i].name === "寸") qs[i].u = "cun";
  const unit = qs[0].u;
  let sum = qs[0].v;
  for (let i = 1; i < qs.length; i++) {
    const [a, b] = [UNITS[qs[i - 1].u], UNITS[qs[i].u]];
    // 几个单位连着写：只有长度、重量，而且一个比一个小（5 lb 3 oz、1 斤 2 两）
    if (a.kind !== b.kind || !["length", "weight"].includes(a.kind) || b.f >= a.f) return null;
    sum += convertUnit(qs[i].v, qs[i].u, unit);
  }
  return { value: sum, unit };
}

/**
 * 认出来返回 { kind, unit, shape, values }，认不出返回 null。
 * kind = 哪一类（length、weight…、currency）；unit = UNITS 的键或货币代码；
 * shape = "single"、"range"（3-5 kg）、"by"（20×30×40 cm）；values 都按 unit 算；raw = 显示时照原文写的（5 ft 10 in、1米75）
 */
export function parse(text, lang = "zh") {
  const s = String(text).trim();
  if (!s || s.length > 60) return null;
  const r = parseMoney(s, lang) ?? parseUnits(s);
  return r && r.values.every(Number.isFinite) ? r : null;
}

/** 换算页的输入框：一个数，或「20 × 30 × 40」「3-5」。认不出返回 null */
export function parseNumbers(text) {
  const s = String(text).trim().replace(/−|－/g, "-");
  const one = (t) => (new RegExp(`^-?(?:${FRAC}|${NUM})$`).test(t) ? (t[0] === "-" ? -value(t.slice(1)) : value(t)) : NaN);
  for (const [shape, list] of [["single", [s]], ["by", s.split(/\s*[x×X*＊]\s*/)], ["range", s.split(/\s*[-–—~～]\s*/)]]) {
    const ok = shape === "single" || (list.length > 1 && list.length <= (shape === "by" ? 3 : 2));
    const values = list.map(one);
    if (ok && values.every(Number.isFinite)) return { shape, values };
  }
  return null;
}

/** plugin.json 里 regex 的 match 和 exclude（Rust 的 regex 语法，没有环视） */
export function matchSource() {
  const n = `(?:${FRAC}|${NUM})`;
  const unit = `(?:(?i:${LOOSE})|${STRICT})`;
  const q = `${n}\\s*${unit}`;
  const units = `[-−－]?${n}(?:\\s*(?:${BY}|${RANGE})\\s*${n})*\\s*${unit}(?:(?:\\s*(?:${BY}|${RANGE}))?\\s*${q})*`;
  const others = `(?:华氏|摄氏)\\s*[-−－]?${NUM}\\s*度?|${D}\\s*米\\s*${D}{1,2}`;
  return {
    match: `^(?:(?i:${moneyPre(false)})|(?i:${moneySuf(false)})|${units}|${others})$`,
    exclude: `^(?i:${NOT_MONEY})$`,
  };
}
