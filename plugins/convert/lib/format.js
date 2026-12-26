// 数字怎么显示、怎么复制，和默认换成哪些单位。

import { CURRENCIES } from "./currencies.js";
import { UNITS, convertUnit } from "./units.js";

/** 单位换算留几位：1000 以上留 1 位小数，1 以上 2 位，更小的 3 位有效数字。末尾的 0 不要 */
export function round(v) {
  const abs = Math.abs(v);
  if (abs === 0) return 0;
  if (abs < 1) return Number(v.toPrecision(3));
  return Number(v.toFixed(abs >= 1000 ? 1 : 2));
}

/** 金额：按货币的习惯留小数；不到 1 的留 3 位有效数字（1 韩元 = 0.00501 元） */
export function roundMoney(v, code) {
  if (v !== 0 && Math.abs(v) < 1) return Number(v.toPrecision(3));
  return Number(v.toFixed(CURRENCIES[code]?.digits ?? 2));
}

const group = (v, min = 0) => v.toLocaleString("en-US", { minimumFractionDigits: min, maximumFractionDigits: 12 });

/** 几个数连成一段：3–5、20 × 30 × 40 */
const join = (list, shape) => list.join(shape === "by" ? " × " : "–");

/** 换算结果：text 显示用（带千分位），copy 复制用（一个数只给数字；几个数的带上连接符） */
export function result(q, unit, rate) {
  const money = q.kind === "currency";
  const values = q.values.map((v) => (money ? roundMoney(v * rate, unit) : round(convertUnit(v, q.unit, unit))));
  // 金额有小数就写满两位：670.80，不写 670.8
  const digits = (v) => (money && Math.abs(v) >= 1 && !Number.isInteger(v) ? 2 : 0);
  return { unit, text: join(values.map((v) => group(v, digits(v))), q.shape), copy: join(values.map(String), q.shape) };
}

/** 带进换算页输入框的数：不四舍五入，小数只留 12 位有效数字去掉浮点数的尾巴，整数照原样；不带千分位，也不写成科学计数法 */
export const exact = (q) => join(q.values.map((v) => v.toLocaleString("en-US", { useGrouping: false, maximumSignificantDigits: Number.isSafeInteger(v) ? 16 : 12 })), q.shape);

/** 身高这样的长度另给一个 5′10″ 的写法；别的返回 null */
export function feetInches(q) {
  if (q.kind !== "length" || q.shape !== "single" || !["cm", "m"].includes(q.unit)) return null;
  const m = q.values[0] * UNITS[q.unit].f;
  if (m < 1 || m > 2.5) return null;
  const inches = Math.round(m / UNITS.in.f);
  const s = `${Math.floor(inches / 12)}′${inches % 12}″`;
  return { unit: "ftin", text: s, copy: s.replace("′", "'").replace("″", '"') };
}

/** 划词条的结果：身高给 5′10″，其余给表里定的那个单位 */
export const mainResult = (q) => feetInches(q) ?? result(q, UNITS[q.unit].to);

/** 数字后面跟的：货币是代码，温度是 °C、°F；其余单位中文界面写名称、英文界面写缩写 */
export function label(unit, lang) {
  if (unit === "ftin") return "";
  if (!UNITS[unit]) return unit;
  return lang === "en" || UNITS[unit].kind === "temperature" ? UNITS[unit].code : UNITS[unit].zh;
}

/** 换算页一行的大字和小字：USD / 美元、cm / 厘米；没有缩写的（斤、亩）中文界面只有大字 */
export function names(unit, lang) {
  const u = UNITS[unit] ?? { ...CURRENCIES[unit], code: unit };
  if (lang === "en") return [u.code, u.en];
  return u.cn ? [u.zh, ""] : [u.code, u.zh];
}

/** 划词条左边：「30,000 USD」「10 加仑（美）」。写明是哪种货币、哪种加仑；连着写的单位照原文 */
export function source(q, lang) {
  if (q.raw) return q.raw;
  return `${join(q.values.map((v) => group(Number(v.toPrecision(12)))), q.shape)} ${label(q.unit, lang)}`;
}
