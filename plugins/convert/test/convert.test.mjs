// 换算插件的解析、换算、显示：node --test 'plugins/convert/test/*.test.mjs'（在仓库根目录跑）

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { CURRENCIES } from "../lib/currencies.js";
import { build } from "../build-manifest.mjs";
import { exact, label, mainResult, names, result, roundMoney, source } from "../lib/format.js";
import { parse, parseNumbers } from "../lib/parse.js";
import { UNITS, convertUnit } from "../lib/units.js";

const manifest = readFileSync(new URL("../plugin.json", import.meta.url), "utf8");
const cmd = JSON.parse(manifest).features[0].cmds.find((c) => c.type === "regex");
const [match, exclude] = [new RegExp(cmd.match, "u"), new RegExp(cmd.exclude, "u")];
const hits = (s) => match.test(s.trim()) && !exclude.test(s.trim());

/** 面板认得、插件也认得 */
function read(s, lang) {
  assert.ok(hits(s), `面板的正则应命中：${s}`);
  const q = parse(s, lang);
  assert.ok(q, `应认得：${s}`);
  return q;
}
const near = (a, b, msg) => assert.ok(Math.abs(a - b) <= Math.abs(b) * 1e-9 + 1e-12, `${msg ?? ""} ${a} ≠ ${b}`);
const is = (s, unit, values, shape = "single", lang = "zh") => {
  const q = read(s, lang);
  assert.equal(q.unit, unit, s);
  assert.equal(q.shape, shape, s);
  assert.equal(q.values.length, values.length, s);
  q.values.forEach((v, i) => near(v, values[i], s));
};
const main = (s) => mainResult(read(s));

test("plugin.json 里的正则、货币选项和单位表是同一份（改了表要跑 build-manifest.mjs）", () => {
  assert.equal(build(manifest), manifest);
});

test("每个单位、货币的每种写法，面板和插件都认得", () => {
  for (const [id, u] of Object.entries(UNITS))
    for (const n of u.names) {
      assert.equal(read(`5 ${n}`).unit, id, n);
      assert.equal(read(`5${n}`).unit, id, `5${n}`);
    }
  for (const [code, c] of Object.entries(CURRENCIES)) {
    for (const n of [code, code.toLowerCase(), ...c.names]) assert.equal(read(`5 ${n}`).unit, code, n);
    for (const s of c.sym ?? []) assert.equal(read(`${s}5`).unit, code, s);
    if (!c.noPrefix) assert.equal(read(`${code} 5`).unit, code, code);
  }
});

test("默认换成的单位都在表里、都是同一类", () => {
  for (const [id, u] of Object.entries(UNITS)) {
    assert.equal(UNITS[u.to]?.kind, u.kind, `${id} → ${u.to}`);
    assert.notEqual(u.to, id);
  }
});

test("单位的大小（查定义得来的数）", () => {
  for (const [v, a, b, want] of [
    [1, "in", "cm", 2.54], [1, "mi", "km", 1.609344], [3, "chi", "m", 1],
    [1, "lb", "g", 453.59237], [1, "oz", "g", 28.349523125], [10, "liang", "jin", 1],
    [32, "f", "c", 0], [212, "f", "c", 100], [-40, "c", "f", -40], [37, "c", "f", 98.6],
    [1, "acre", "ft2", 43560], [15, "mu", "ha", 1], [1, "ft2", "m2", 0.09290304],
    [1, "gal", "l", 3.785411784], [1, "gal", "floz", 128], [1, "gal", "cup", 16], [60, "mph", "kmh", 96.56064],
  ]) near(convertUnit(v, a, b), want, `${v} ${a} → ${b}`);
});

test("单位：小数、千分位、分数、全角、负数", () => {
  is("5kg", "kg", [5]);
  is(" 3.5 inches ", "in", [3.5]);
  is("1,234.5 km", "km", [1234.5]);
  is("1/2 inch", "in", [0.5]);
  is("1 1/2 in", "in", [1.5]);
  is("3½ cups", "cup", [3.5]);
  is("５．５公斤", "kg", [5.5]);
  is("-10°C", "c", [-10]);
  is("37 度", "c", [37]);
  is("华氏 72 度", "f", [72]);
  is("摄氏-5度", "c", [-5]);
});

test("几个单位连着写、几个数一起换", () => {
  is("5'10\"", "ft", [70 / 12]);
  is("5′10″", "ft", [70 / 12]);
  is("5 ft 10 in", "ft", [70 / 12]);
  is("5 lb 3 oz", "lb", [5.1875]);
  is("1斤2两", "jin", [1.2]);
  is("2尺1寸", "chi", [2.1]);
  is("27寸", "in", [27]);
  is("1米75", "m", [1.75]);
  is("1米8", "m", [1.8]);
  is("20×30×40 cm", "cm", [20, 30, 40], "by");
  is("20 x 30cm", "cm", [20, 30], "by");
  is("20cm*30cm*1.5m", "m", [0.2, 0.3, 1.5], "by");
  is("3-5 kg", "kg", [3, 5], "range");
  is("20到30公斤", "kg", [20, 30], "range");
});

test("钱：符号、代码、叫法、量级、范围", () => {
  is("$100", "USD", [100]);
  is("US$1,299.00", "USD", [1299]);
  is("100美元", "USD", [100]);
  is("100 usd", "USD", [100]);
  is("USD1299", "USD", [1299]);
  is("HK$ 88", "HKD", [88]);
  is("$100 CAD", "CAD", [100]);
  is("3万美元", "USD", [30000]);
  is("1.5 亿日元", "JPY", [1.5e8]);
  is("$1.5M", "USD", [1.5e6]);
  is("$2 billion", "USD", [2e9]);
  is("€20k", "EUR", [20000]);
  is("$10-20", "USD", [10, 20], "range");
  is("1-2万美元", "USD", [10000, 20000], "range");
  is("5000元", "CNY", [5000]);
  is("¥5000", "CNY", [5000]);
  is("￥5000", "JPY", [5000], "single", "en");
  is("100 PHP", "PHP", [100]);
  is("RMB 100", "CNY", [100]);
  is("rmb100", "CNY", [100]);
  is("RMB 1.5万", "CNY", [15000]);
  is("RMB 10-20", "CNY", [10, 20], "range");
  is("RMB¥100", "CNY", [100]);
  is("RM100", "MYR", [100]);
});

test("长得像但不是的：面板不命中", () => {
  for (const s of [
    "5G", "3C", "20K", "5M", "4K", "2T", "1080p", "1st", "12pt", "42码", "120迈", "A4", "30°", "100", "kg", "美元", "1920x1080", "3-5", "2026-12-23",
    "2026年", "3月5日", "PHP 8", "PHP 8.3", "COP 28", "COP28", "CAD 2024", "5 kg 的米", "about 5 kg", "5 min", "24h", "5 apples", "1.2.3 kg", "3 in 1", "13800138000", "90s", "i7 14700K", "$", "5 mm2x",
    "RMB", "RMB abc", "RMB-100", "RMBS 100", "xrmb 100", "armband 5", "RMB 100 kg",
    // 日常用不到、特意不收的
    "500 GB", "100 Mbps", "10海里", "5克拉", "100 SEK", "5里",
  ])
    assert.ok(!hits(s), `不该命中：${s}`);
});

test("正则放过、但算不出的，解析返回 null（插件收起自动运行区）", () => {
  for (const s of ["5 kg 3 cm", "3 in 5 ft", "20×30 kg", "€100 USD", "1-2-3 kg", "5 kg - 3 cm", "20 l 5 ml", "RMB 100 USD"]) assert.equal(parse(s), null, s);
});

test("显示和复制", () => {
  const show = (s, lang) => `${source(read(s), lang)} = ${main(s).text} ${label(main(s).unit, lang)}`.trim();
  assert.equal(show("5kg"), "5 公斤 = 11.02 磅");
  assert.equal(show("5kg", "en"), "5 kg = 11.02 lb");
  assert.equal(show("178cm"), "178 厘米 = 5′10″");
  assert.equal(show("30 cm"), "30 厘米 = 11.81 英寸", "不像身高的不给 5′10″");
  assert.equal(show("5 ft 10 in"), "5 ft 10 in = 1.78 米", "连着写的单位照原文");
  assert.equal(show("1米75"), "1米75 = 5′9″");
  assert.equal(show("10 gal"), "10 加仑（美） = 37.85 升", "写明是哪种加仑");
  assert.equal(show("72°F"), "72 °F = 22.22 °C");
  assert.equal(source(read("$1.5M")), "1,500,000 USD", "货币写代码");
  assert.deepEqual([names("USD", "zh"), names("USD", "en"), names("cm", "zh")], [["USD", "美元"], ["USD", "US dollar"], ["cm", "厘米"]]);
  assert.deepEqual([names("jin", "zh"), names("jin", "en")], [["斤", ""], ["jin", "Chinese catties"]], "没有缩写的只写名称");
  assert.equal(source(read("1-2万美元"), "en"), "10,000–20,000 USD");
  assert.equal(main("72°F").text, "22.22");
  assert.equal(main("20×30×40 cm").text, "7.87 × 11.81 × 15.75");
  assert.equal(main("3-5 kg").text, "6.61–11.02");
  assert.equal(main("26.2 miles").text, "42.16");
  assert.equal(main("2000 kg").text, "4,409.2");
  assert.equal(main("2000 kg").copy, "4409.2", "复制的不带千分位");
  const usd = read("$100");
  assert.deepEqual(result(usd, "CNY", 6.7081), { unit: "CNY", text: "670.81", copy: "670.81" });
  assert.equal(result(usd, "CNY", 6.708).text, "670.80", "有小数就写满两位");
  assert.equal(result(usd, "JPY", 161.684).text, "16,168", "日元没有小数");
  assert.equal(roundMoney(1 / 199.42, "CNY"), 0.00501);
});

test("带进换算页输入框的数不先四舍五入：再换算和直接换算一样", () => {
  // 期望值按定义算：1 磅 = 0.45359237 千克，1 英寸 = 2.54 厘米，1 英里 = 1609.344 米；美元按 1 : 6.7081
  for (const [s, text, unit, rate, want] of [
    ["5.1234 kg", "5.1234", "lb", 1, "11.3"], // 5.1234 / 0.45359237 = 11.2952
    ["5 ft 10 in", "5.83333333333", "cm", 1, "177.8"], // 70 × 2.54 = 177.8
    ["1234.56 km", "1234.56", "mi", 1, "767.12"], // 1234560 / 1609.344 = 767.1200
    ["$1.2345", "1.2345", "CNY", 6.7081, "8.28"], // 1.2345 × 6.7081 = 8.2811
  ]) {
    const q = read(s);
    assert.equal(exact(q), text, s);
    assert.equal(result({ kind: q.kind, unit: q.unit, ...parseNumbers(text) }, unit, rate).text, want, s);
    assert.equal(result(q, unit, rate).text, want, `${s} 直接换算`);
  }
  // 没有浮点数的尾巴，也不写成科学计数法
  const text = (values, shape = "single") => exact({ kind: "length", unit: "m", shape, values });
  assert.equal(text([0.1 + 0.2]), "0.3");
  assert.equal(text([0.000000125]), "0.000000125");
  assert.equal(text([1.5e21]), "1500000000000000000000");
  assert.equal(text([1234567.5]), "1234567.5", "不带千分位");
  assert.equal(text([-0.5]), "-0.5");
  assert.equal(text([0.2, 0.3, 1.5], "by"), "0.2 × 0.3 × 1.5");
  assert.equal(exact(read("$1,299.00")), "1299");
  assert.equal(text([1234567890123]), "1234567890123"); // 整数多长都不抹尾数
});

test("换算页的输入框：一个数、几个数、认不出的", () => {
  assert.deepEqual(parseNumbers(" 1,234.5 "), { shape: "single", values: [1234.5] });
  assert.deepEqual(parseNumbers("-10"), { shape: "single", values: [-10] });
  assert.deepEqual(parseNumbers("1/2"), { shape: "single", values: [0.5] });
  assert.deepEqual(parseNumbers("20 × 30 x40"), { shape: "by", values: [20, 30, 40] });
  assert.deepEqual(parseNumbers("3–5"), { shape: "range", values: [3, 5] });
  for (const s of ["", "abc", "1.2.3", "5 kg", "1-2-3", "-"]) assert.equal(parseNumbers(s), null, s);
});
