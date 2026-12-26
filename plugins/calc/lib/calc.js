// 计算稿纸的计算部分（纯逻辑，测试见 test/calc.test.mjs）。
// 自己写的递归下降，只认四则运算、乘方、百分号、括号；不用 eval，也不引 math.js 这类大库。
//
// 写法：+ - * / × ÷ ^ %，两个数之间的字母 x / X 也当乘号（720x480），半角 / 全角括号，全角数字和符号，
// 千分位逗号（1,234.5），结尾的 = 可有可无。显示（排版）时一律换成半角的 + - * / ^ %（× 也显示成 *）。
// 百分号照 Windows 计算器、Numi：a + b% = a × (1 + b/100)，a - b% 同理；其它地方 b% = b/100（200*15% = 30）。
// 结果按 15 位有效数字取整再显示，0.1+0.2 显示 0.3；加减的误差当场去掉（见 add）。

import { L } from "./lang.js";

// 全角和常见的「长得像运算符」的字符换成半角
const WIDE = { "（": "(", "）": ")", "＋": "+", "－": "-", "−": "-", "×": "*", "＊": "*", "÷": "/", "／": "/", "＾": "^", "％": "%", "＝": "=", "．": "." };

/** 全角、× ÷ 和两数之间的 x / X 换成半角的 + - * / ^ %，其它（含千分位逗号、空格）不动 */
function ascii(line) {
  let s = String(line).replace(/[０-９]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0xfee0));
  s = s.replace(/[（）＋－−×＊÷／＾％＝．]/g, (c) => WIDE[c]);
  // 字母 x：前面是数字或右括号、后面是数字或左括号才算乘号（0x1F、x+1、3x 都不算）
  return s.replace(/([\d)])(\s*)[xX](?=\s*[\d(])/g, "$1$2*");
}

function normalize(line) {
  // 千分位：逗号后面正好三位数字才算（1,234 → 1234；1,23 不认）
  const s = ascii(line).replace(/(\d),(?=\d{3}(?!\d))/g, "$1");
  return s.trim().replace(/=\s*$/, "").trim();
}

function tokenize(s) {
  const tokens = [];
  const re = /\s*(?:(\d+(?:\.\d*)?|\.\d+)|([-+*/^%()]))/y;
  let i = 0;
  while (i < s.length) {
    re.lastIndex = i;
    const m = re.exec(s);
    if (!m) return null;
    tokens.push(m[1] !== undefined ? { num: Number(m[1]) } : { op: m[2] });
    i = re.lastIndex;
  }
  return tokens;
}

class CalcError extends Error {}

/**
 * 加减。浮点数存不准小数，两个相近的数相减会把很小的误差放大：85 - 82.6 得 2.4000000000000057，最后只按 15 位取整去不掉。
 * 所以按较大的那个数的第 15 位对齐；离得不够近的说明不是误差（如除不尽的小数），保持原样
 */
function add(a, b) {
  const v = a + b;
  const big = Math.max(Math.abs(a), Math.abs(b));
  const digits = 14 - Math.floor(Math.log10(big));
  if (!(digits >= 0 && digits <= 100)) return v; // 太大（15 位以内没有小数）、太小、是 0
  const near = Number(v.toFixed(digits));
  return Math.abs(near - v) <= 2 * Number.EPSILON * big ? near + 0 : v; // + 0：不留 -0
}

function parse(tokens) {
  let pos = 0;
  const peek = () => tokens[pos]?.op;
  const take = (op) => (peek() === op ? (pos++, true) : false);

  // 返回 { v, pct }：pct = 这一项就是「X%」本身（给 a ± b% 用）
  function expr() {
    let left = term().v;
    for (;;) {
      const op = take("+") ? 1 : take("-") ? -1 : 0;
      if (!op) return left;
      const right = term();
      left = add(left, op * (right.pct ? left * right.v : right.v));
    }
  }
  function term() {
    let r = unary();
    for (;;) {
      if (take("*")) r = { v: r.v * unary().v, pct: false };
      else if (take("/")) {
        const d = unary().v;
        if (d === 0) throw new CalcError(L("除数不能为 0", "Can't divide by 0"));
        r = { v: r.v / d, pct: false };
      } else return r;
    }
  }
  function unary() {
    if (take("-")) return { v: -unary().v, pct: false };
    if (take("+")) return unary();
    return power();
  }
  function power() {
    const base = postfix();
    // 右结合：2^3^2 = 2^9；-2^2 = -4（负号在乘方外面）
    if (!take("^")) return base;
    const e = unary().v;
    // 0 的负数次方 = 除以 0；负数的小数次方（开方）在实数里没有结果
    if (base.v === 0 && e < 0) throw new CalcError(L("除数不能为 0", "Can't divide by 0"));
    const v = Math.pow(base.v, e);
    if (Number.isNaN(v) && !Number.isNaN(base.v) && !Number.isNaN(e)) throw new CalcError(L("负数不能开方", "Can't take the root of a negative number"));
    return { v, pct: false };
  }
  function postfix() {
    let r = { v: primary(), pct: false };
    while (take("%")) r = { v: r.v / 100, pct: true };
    return r;
  }
  function primary() {
    const t = tokens[pos];
    if (t && t.num !== undefined) {
      pos++;
      return t.num;
    }
    if (take("(")) {
      const v = expr();
      if (!take(")")) throw new SyntaxError();
      return v;
    }
    throw new SyntaxError();
  }

  const v = expr();
  if (pos !== tokens.length) throw new SyntaxError();
  return v;
}

/**
 * 算一行。不是算式（空行、文字、只有一个数）返回 null；
 * 算得出返回 { value }；是算式但算不出（除以 0、太大）返回 { error }。
 */
export function evaluate(line) {
  const tokens = tokenize(normalize(String(line)));
  // 只有一个数不算算式（稿纸里单独写个数字不用出结果）
  if (!tokens || !tokens.some((t) => t.op && t.op !== "(" && t.op !== ")")) return null;
  try {
    const v = parse(tokens);
    if (Number.isNaN(v)) return { error: L("无法计算", "Can't calculate") };
    if (!Number.isFinite(v)) return { error: L("结果过大", "Result too large") };
    // 留 15 位有效数字是为了去掉小数的误差（1.1 * 3），浮点数最多准到这么多位；整数本来就是准的，照原样给，不然 16 位的整数末尾会被抹成 0
    return { value: Number.isSafeInteger(v) ? v : Number(v.toPrecision(15)) };
  } catch (e) {
    if (e instanceof CalcError) return { error: e.message };
    return null;
  }
}

// 显示用：千分位，最多 10 位小数；很大或很小的用科学计数法
export function format(value) {
  const abs = Math.abs(value);
  if (abs !== 0 && (abs >= 1e15 || abs < 1e-10)) return String(value);
  return value.toLocaleString("en-US", { maximumFractionDigits: 10 });
}

// 复制用：不带千分位
export const plain = (value) => String(value);

/**
 * 排版用：把一行算式切成一段段，运算符两边各空一格（负号、括号、百分号贴着数字），符号一律半角（× x 显示成 *，÷ 显示成 /）。
 * 返回 { parts: [{ text, op }], eq }：op = 这段是运算符（显示时换颜色）；eq = 原来结尾有没有 =。不是算式返回 null
 */
export function layout(line) {
  if (!evaluate(line)) return null;
  let s = ascii(line).trim();
  const eq = /=\s*$/.test(s);
  s = s.replace(/=\s*$/, "").trim();
  const re = /\s*(?:(\d[\d,.]*|\.\d+)|([-+*/^])|(%)|(\()|(\)))/y;
  const parts = [];
  let prev = null; // 上一段的种类：num / op / pct / open / close
  for (let i = 0; i < s.length; ) {
    re.lastIndex = i;
    const m = re.exec(s);
    if (!m) return null;
    i = re.lastIndex;
    if (m[1] !== undefined) {
      parts.push({ text: m[1], op: false });
      prev = "num";
    } else if (m[2] !== undefined) {
      // 前面是数字、右括号、百分号 = 两数之间的运算符；否则是正负号，贴着后面的数
      const binary = prev === "num" || prev === "close" || prev === "pct";
      parts.push({ text: binary ? ` ${m[2]} ` : m[2], op: true });
      prev = "op";
    } else if (m[3] !== undefined) {
      parts.push({ text: m[3], op: true });
      prev = "pct";
    } else {
      parts.push({ text: m[4] ?? m[5], op: false });
      prev = m[4] !== undefined ? "open" : "close";
    }
  }
  return { parts, eq };
}

/** 排好版的一行（稿纸里按回车后换成它）；不是算式返回 null */
export function pretty(line) {
  const l = layout(line);
  return l && l.parts.map((p) => p.text).join("") + (l.eq ? " =" : "");
}
