// 换算插件的页面，两种样子：
// - 自动运行区（where = "auto"，划到「100 美元」「5 kg」时面板顶部一条）：只给一个结果，点一下复制，和计算稿纸那条一样；
// - 换算页（面板里或独立窗口）：左边选类别，右边这一类的单位全部列出（参考 Xe 的多货币列表）。
//   一行是输入框，其余是结果，点数字就复制（和计算稿纸一样）；点左边的单位换到那一行输入。货币右键移除。
// 数据（helper.db）：rates = 存下的汇率（lib/rates.js），currencies = 换算页列出的货币，
// source = 用户选的汇率来源（换算页底部的下拉框；划词条也用它），last = { kind: 上次看的类别, inputs: { 类别: { unit, text } } }。

import { CURRENCIES } from "./lib/currencies.js";
import { exact, label, mainResult, names, result, source } from "./lib/format.js";
import { L } from "./lib/lang.js";
import { parse, parseNumbers } from "./lib/parse.js";
import { SOURCES, createRates, quote } from "./lib/rates.js";
import { UNITS } from "./lib/units.js";

const $ = (id) => document.getElementById(id);
const lang = helper.lang;
const rates = createRates({ fetch: helper.fetch, get: helper.db.get, set: helper.db.set });

helper.onEnter(({ text, where, state }) => (where === "auto" ? showBar(text) : showPage(text, state)));

const SOURCE_NAMES = {
  cfets: L("中国外汇交易中心", "CFETS (China)"),
  ecb: L("欧洲央行", "European Central Bank"),
  frankfurter: "Frankfurter",
};
const rateSource = async () => {
  const s = await helper.db.get("source");
  return SOURCES.includes(s) ? s : L("cfets", "ecb");
};
const NO_RATES = L("无法获取汇率，请检查网络", "Couldn't get exchange rates. Check your connection.");

// ───────── 自动运行区 ─────────

async function showBar(text) {
  const q = parse(text, lang);
  // 正则认了但换算不了（如「5 kg 3 cm」）：收起，不占地方
  if (!q) return helper.outPlugin();
  if (q.kind !== "currency") return drawBar(q, mainResult(q));

  const [{ home, second }, prefer] = await Promise.all([helper.getSettings(), rateSource()]);
  const to = q.unit === home ? second : home;
  // 两个目标货币设成了一样的，又正好选中它：没有可换的
  if (q.unit === to) return helper.outPlugin();
  const show = (tables) => {
    const r = quote(tables, q.unit, to, prefer);
    if (r) drawBar(q, result(q, to, r.rate), r);
    return r;
  };
  // 先用存下的马上显示，该更新的取到后再换上
  const shown = show(await rates.tables());
  if (!shown) drawBar(q);
  if (await rates.stale(q.unit, to, prefer)) {
    if (!show(await rates.update([[q.unit, to]], prefer))) drawBar(q, { error: NO_RATES });
  }
}

const OLD = 4 * 864e5; // 汇率比今天早这么多天才写出日期（周末两天不公布，不算旧）

/** r 没有 = 还在取汇率；rate = 用的汇率，悬停时显示日期和来源 */
function drawBar(q, r, rate) {
  const from = side("from", q.unit, source(q, lang), span("eq", " ="));
  const out = [from];
  if (r?.error) out.push(span("error", r.error));
  else if (r) {
    const value = span("result", r.text);
    helper.copyOnClick(value, r.copy);
    if (rate) value.title += `\n${SOURCE_NAMES[rate.source]} ${rate.date}`;
    const to = side("to", r.unit, value, ` ${label(r.unit, lang)}`);
    out.push(to);
    if (rate && Date.now() - Date.parse(rate.date) > OLD) out.push(span("old", L(`${rate.date} 的汇率`, `Rate from ${rate.date}`)));
  }
  const bar = $("bar");
  bar.replaceChildren(...out);
  bar.hidden = false;
  // 一行放不下、结果换到第二行时，货币名称跟在代码后面，仍只占两行
  bar.className = "";
  const to = bar.querySelector(".to");
  if (q.kind === "currency" && to && to.offsetTop >= from.offsetTop + from.offsetHeight) bar.className = "wrapped";
  helper.setHeight(Math.ceil(bar.getBoundingClientRect().height));
}

/** 划词条的一边：上面数字，货币的话下面小字写名称 */
function side(cls, unit, ...main) {
  const el = document.createElement("div");
  el.className = cls;
  const line = document.createElement("div");
  line.className = "main";
  line.append(...main);
  el.append(line);
  if (CURRENCIES[unit]) el.append(div("name", names(unit, lang)[1]));
  return el;
}

// ───────── 换算页 ─────────

const KINDS = {
  currency: L("货币", "Currency"),
  length: L("长度", "Length"),
  weight: L("重量", "Weight"),
  temperature: L("温度", "Temperature"),
  area: L("面积", "Area"),
  volume: L("体积", "Volume"),
  speed: L("速度", "Speed"),
};
// 每一类第一次打开时：哪一行、填什么
const FIRST = {
  currency: { unit: L("USD", "EUR"), text: "100" },
  length: { unit: "in", text: "1" },
  weight: { unit: "kg", text: "1" },
  temperature: { unit: "c", text: "25" },
  area: { unit: "m2", text: "1" },
  volume: { unit: "l", text: "1" },
  speed: { unit: "kmh", text: "100" },
};
// 默认列出的三个来源都有，打开时只问选的那一家
const COMMON = ["CNY", "USD", "EUR", "JPY", "HKD", "GBP", "KRW", "SGD"];

let kind = "currency";
let inputs = structuredClone(FIRST); // 每一类正在改的那一行：{ unit, text }
let active; // 输入框在哪一行。刚换过去还没打字时，数值仍按 inputs 里那一行算
let currencies = COMMON;
let extra = null; // 带着打开的货币不在列出的里面：这次临时加在最前
let prefer; // 选的汇率来源
let tables = {};
let failed = false; // 有货币没取到汇率
let loading = null; // 存下的只在第一次打开时读

/** 独立窗口开着时从面板再打开，会再调一次：正在改的数值照旧，只有带着新的内容才换 */
async function showPage(text, state) {
  // 读失败就下次打开再读
  loading ??= load(state).catch((e) => {
    loading = null;
    throw e;
  });
  await loading;
  // 带着「100 美元」打开：到那一类，填好那一行。分离出来的窗口第一次打开时照分离前的来
  const q = !state && text && parse(text, lang);
  if (q) {
    kind = q.kind;
    inputs[kind] = { unit: q.unit, text: exact(q) };
    active = q.unit;
  }
  if (!currencies.includes(inputs.currency.unit)) extra = inputs.currency.unit;
  $("page").hidden = false;
  renderKinds();
  activate(active);
  await updateRates();
}

async function load(state) {
  const [last, list, saved, chosen] = await Promise.all([helper.db.get("last"), helper.db.get("currencies"), rates.tables(), rateSource()]);
  prefer = chosen;
  if (last && KINDS[last.kind]) {
    kind = last.kind;
    // 存的单位可能是以前的版本才有的，跳过
    for (const [k, v] of Object.entries(last.inputs)) if (KINDS[k] && known(k, v.unit)) inputs[k] = v;
  }
  if (list) currencies = list.filter((c) => CURRENCIES[c]);
  tables = saved;
  if (state) ({ kind, inputs } = state);
  active = inputs[kind].unit;
}

helper.onDetach(() => ({ kind, inputs }));
helper.onPluginOut(() => $("page").hidden || helper.db.set("last", { kind, inputs }));

const known = (k, unit) => (k === "currency" ? !!CURRENCIES[unit] : UNITS[unit]?.kind === k && !UNITS[unit].hidden);

/** 这一类列出哪些：货币是用户选的，单位是全部 */
function units() {
  if (kind !== "currency") return Object.keys(UNITS).filter((u) => known(kind, u));
  return extra && !currencies.includes(extra) ? [extra, ...currencies] : currencies;
}

function renderKinds() {
  $("kinds").replaceChildren(
    ...Object.entries(KINDS).map(([k, name]) => {
      const b = button(`kind-${k}`, name, () => {
        kind = k;
        renderKinds();
        activate(inputs[k].unit);
        updateRates();
      });
      b.classList.toggle("on", k === kind);
      return b;
    }),
  );
}

function renderRows() {
  const money = kind === "currency";
  $("rows").replaceChildren(
    ...units().map((u) => {
      const row = document.createElement("div");
      row.className = "row";
      row.id = `row-${u}`;
      row.classList.toggle("on", u === active);
      const [code, name] = names(u, lang);
      const unit = button(`unit-${u}`, code, () => activate(u));
      unit.className = "unit";
      unit.title = money ? L("点击输入，右键移除", "Click to enter a value, right-click to remove") : L("点击输入", "Click to enter a value");
      if (name) unit.append(div("name", name));
      row.append(unit, u === active ? inputOf(u, name || code) : valueOf(u));
      // 数字以外的地方都算点单位
      row.onclick = (e) => e.target === row && activate(u);
      if (money) row.oncontextmenu = (e) => openMenu(e, u);
      return row;
    }),
  );
  $("foot").hidden = !money;
  if (money) renderFoot();
  recalc();
}

function inputOf(u, name) {
  const input = document.createElement("input");
  Object.assign(input, { id: `value-${u}`, spellcheck: false, autocomplete: "off", ariaLabel: name });
  input.oninput = () => {
    inputs[kind] = { unit: u, text: input.value };
    recalc();
  };
  input.onkeydown = (e) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const next = units()[units().indexOf(u) + step];
    if (next) activate(next);
  };
  return input;
}

function valueOf(u) {
  const value = button(`value-${u}`, "");
  value.className = "value";
  helper.copyOnClick(value, () => rowText(u));
  return value;
}

/** 输入框换到 u 这一行，全选，直接打字就换掉 */
function activate(u) {
  active = u;
  renderRows();
  $(`value-${u}`).select();
  $(`value-${u}`).focus();
  $(`row-${u}`).scrollIntoView({ block: "nearest" });
}

/** 按最后打过字的那一行，算出其余各行 */
function recalc() {
  const { unit: from, text } = inputs[kind];
  const n = parseNumbers(text);
  const used = {}; // 来源 → { date, units: 哪几行用的它 }
  for (const u of units()) {
    const el = $(`value-${u}`);
    const show = (t) => (u !== active ? (el.textContent = t) : el.value !== t && (el.value = t));
    if (u === from) {
      show(text);
      continue;
    }
    const r = kind === "currency" ? quote(tables, from, u, prefer) : { rate: 1 };
    show(n && r ? result({ kind, unit: from, ...n }, u, r.rate).text : "");
    if (r?.source) (used[r.source] ??= { date: r.date, units: [] }).units.push(u);
  }
  if (kind !== "currency") return;
  // 选的那家只写日期；有几行是别家补上的，写明哪几行、哪家
  const own = used[prefer];
  const others = Object.entries(used).filter(([s]) => s !== prefer);
  const filled = others.map(([s, { date, units }]) => `${own ? `${units.join(L("、", ", "))}${L("：", ": ")}` : L("暂用 ", "Using ")}${SOURCE_NAMES[s]} ${date}`);
  const note = $("note");
  note.classList.toggle("error", failed);
  note.textContent = failed ? NO_RATES : [own?.date, ...filled].filter(Boolean).join(L("，", ", "));
  note.title = note.textContent;
}

let updates = 0; // 第几次更新

async function updateRates() {
  if (kind !== "currency") return;
  const my = ++updates;
  const from = inputs.currency.unit;
  const pairs = units().filter((u) => u !== from).map((u) => [from, u]);
  const latest = await rates.update(pairs, prefer);
  if (my !== updates) return; // 等的时候又换了来源、加了货币：以后一次的为准
  tables = latest;
  failed = pairs.some(([a, b]) => !quote(tables, a, b, prefer));
  recalc();
}

/** 一行复制出来的：不带千分位的数字；没有结果返回 null */
function rowText(u) {
  const { unit, text } = inputs[kind];
  const n = parseNumbers(text);
  const r = kind === "currency" ? quote(tables, unit, u, prefer) : { rate: 1 };
  if (!n || !r) return null;
  return u === unit ? text.trim() : result({ kind, unit, ...n }, u, r.rate).copy;
}

// ───────── 列出哪些货币、用哪家的汇率 ─────────

function renderFoot() {
  const option = (value, text) => Object.assign(document.createElement("option"), { value, textContent: text });
  const rest = Object.keys(CURRENCIES).filter((c) => !currencies.includes(c));
  $("add").replaceChildren(option("", L("＋ 添加货币", "+ Add currency")), ...rest.map((c) => option(c, `${CURRENCIES[c][lang === "en" ? "en" : "zh"]} ${c}`)));
  $("add").hidden = !rest.length;
  document.querySelector("#foot label").textContent = L("汇率来源", "Rates");
  $("source").replaceChildren(...SOURCES.map((s) => option(s, SOURCE_NAMES[s])));
  $("source").value = prefer;
}

$("add").onchange = () => {
  const code = $("add").value;
  if (!code) return;
  setCurrencies([...currencies, code]);
  $(`row-${code}`).scrollIntoView({ block: "nearest" });
  updateRates();
};

$("source").onchange = () => {
  prefer = $("source").value;
  store("source", prefer);
  failed = false;
  recalc(); // 存着的先用上，再去取
  updateRates();
};

function removeCurrency(code) {
  // 移除的是算数用的那一行：换成下一行，数值照现在显示的接着用
  if (inputs.currency.unit === code) {
    const next = units().find((u) => u !== code);
    inputs.currency = { unit: next, text: rowText(next) ?? "100" };
  }
  if (extra === code) extra = null;
  if (active === code) active = inputs.currency.unit;
  setCurrencies(currencies.filter((c) => c !== code));
  activate(active);
}

// 右键一行 → 「移除」（和「我的面板」、计算稿纸右栏一样用右键菜单）。输入框里右键还是系统的剪切、复制、粘贴
const menu = $("menu");
let menuFor;
function openMenu(e, code) {
  if (e.target.closest("input")) return;
  e.preventDefault();
  if (units().length <= 2) return;
  menuFor = code;
  menu.hidden = false;
  menu.style.left = `${Math.min(e.clientX, innerWidth - menu.offsetWidth - 4)}px`;
  menu.style.top = `${Math.min(e.clientY, innerHeight - menu.offsetHeight - 4)}px`;
}
$("menu-remove").textContent = L("移除", "Remove");
$("menu-remove").onclick = () => removeCurrency(menuFor);
addEventListener("click", () => (menu.hidden = true));
addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || menu.hidden) return;
  e.preventDefault(); // 只关菜单，不让面板跟着返回
  menu.hidden = true;
});

function setCurrencies(list) {
  currencies = list;
  store("currencies", list);
  renderRows();
}

const store = (key, value) => helper.db.set(key, value).catch((e) => toast(L(`保存失败：${e.message}`, `Couldn't save: ${e.message}`)));

// ───────── 小工具 ─────────

const element = (tag) => (cls, text) => Object.assign(document.createElement(tag), { className: cls, textContent: text });
const span = element("span");
const div = element("div");

function button(id, text, onclick) {
  return Object.assign(document.createElement("button"), { id, textContent: text, onclick });
}

let toastTimer;
function toast(text) {
  const t = $("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), 1500);
}
