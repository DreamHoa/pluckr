// 计算稿纸的计算部分：node --test 'plugins/calc/test/*.test.mjs'（在仓库根目录跑）

import assert from "node:assert/strict";
import { test } from "node:test";
import { evaluate, format, layout, plain, pretty } from "../lib/calc.js";

const val = (s) => evaluate(s)?.value;

test("加减乘混合，结尾的 = 可有可无", () => {
  assert.equal(val("28*325+1231-213="), 10118);
  assert.equal(val(" 28*325+1231-213 "), 10118);
  assert.equal(format(10118), "10,118");
  assert.equal(plain(10118), "10118");
});

test("先乘除后加减、括号、乘方", () => {
  assert.equal(val("1+2*3"), 7);
  assert.equal(val("(1+2)*3"), 9);
  assert.equal(val("10-4-3"), 3, "减法从左往右");
  assert.equal(val("100/10/5"), 2);
  assert.equal(val("2^3^2"), 512, "乘方右结合");
  assert.equal(val("-2^2"), -4, "负号在乘方外面");
  assert.equal(val("2^-1"), 0.5);
  assert.equal(val("-(3+4)*-2"), 14);
  assert.equal(val("((2))*((3))"), 6);
});

test("全角、× ÷、减号、千分位", () => {
  assert.equal(val("２８×３２５"), 9100);
  assert.equal(val("９÷（１＋２）＝"), 3);
  assert.equal(val("10 − 3"), 7, "U+2212 减号");
  assert.equal(val("1,234.5+0.5"), 1235);
  assert.equal(val("1,000,000/4"), 250000);
  // 干扰数据：逗号后面不是正好三位数，不当千分位，整行不是算式
  assert.equal(evaluate("1,23+1"), null);
});

test("百分号：a ± b% 按 a 的百分比，其它地方是 /100", () => {
  assert.equal(val("200*15%"), 30);
  assert.equal(val("100+10%"), 110);
  assert.equal(val("100-10%"), 90);
  assert.equal(val("50%"), 0.5);
  // 干扰数据：百分号后面又乘了，就不是「a + b%」了
  assert.equal(val("100+10%*2"), 100.2);
});

test("小数误差和显示", () => {
  assert.equal(val("0.1+0.2"), 0.3);
  assert.equal(format(val("3200/3")), "1,066.6666666667", "除不尽的最多显示 10 位小数");
  assert.equal(format(val("2/3")), "0.6666666667");
  assert.equal(format(1e20), "100000000000000000000", "很大的不加千分位");
  assert.equal(format(-1234.5), "-1,234.5");
  assert.equal(format(0), "0");
});

test("整数部分很长的小数不丢位；相减、连加也没有浮点数的尾巴", () => {
  assert.equal(val("12345678901.23+1"), 12345678902.23);
  assert.equal(val("1234567890123.5+1"), 1234567890124.5);
  assert.equal(val("9.077*854.603*59.8*9.2"), 4267718.44407896);
  // 直接用浮点数算的话，按 15 位取整后仍露出尾巴的：两个相近的数相减，把原来很小的误差放大了
  for (const [s, want] of [
    ["1.1*3", 3.3], ["1.1*3-3.3", 0], ["85-82.6", 2.4], ["92.32-97.47", -5.15], ["1000000.1-1000000", 0.1], ["63.5+42+9166.38-9105.5", 166.38],
    ["0.1+0.1+0.1+0.1+0.1+0.1+0.1+0.1+0.1+0.1", 1], ["10-9.9+100-10%", 90.09], ["4.35*100-435", 0], ["1/3+1/3+1/3", 1],
  ]) {
    assert.equal(val(s), want, s);
    assert.equal(plain(val(s)), String(want), `${s} 复制出来的`);
  }
  assert.deepEqual(evaluate("5/(1.1*3-3.3)"), { error: "除数不能为 0" });
  // 干扰数据：相差真的很小、不是误差的照样给
  assert.equal(val("1.00000000001-1"), 0.00000000001);
  assert.equal(val("0.000001-0.0000001"), 0.0000009);
});

test("算不出的给原因", () => {
  assert.deepEqual(evaluate("1/0"), { error: "除数不能为 0" });
  assert.deepEqual(evaluate("5/(2-2)"), { error: "除数不能为 0" });
  assert.deepEqual(evaluate("10^400"), { error: "结果过大" });
  // 干扰数据：同样算不出，但原因不是太大
  assert.deepEqual(evaluate("0^-1"), { error: "除数不能为 0" });
  assert.deepEqual(evaluate("(-8)^0.5"), { error: "负数不能开方" });
  assert.deepEqual(evaluate("(-8)^2"), { value: 64 });
  // 13 位以上的整数照原样给；带小数误差的照旧去掉（干扰数据：只差是不是整数）
  assert.deepEqual(evaluate("2^50"), { value: 1125899906842624 });
  assert.deepEqual(evaluate("1234567890123+1"), { value: 1234567890124 });
  assert.deepEqual(evaluate("0.1+0.2"), { value: 0.3 });
});

test("不是算式的行返回 null", () => {
  for (const s of ["", "   ", "这一行是文字", "123", "(5)", "1,234", "3200/3 房租", "1+", "*2", "(1+2", "1+2)", "abc+1", "1..2+1"]) {
    assert.equal(evaluate(s), null, s);
  }
});

test("排版：运算符两边空一格，符号一律半角（× x 显示成 *）", () => {
  assert.equal(pretty("28*325+1231-213="), "28 * 325 + 1231 - 213 =");
  assert.equal(pretty("  28 *325+ 1231-213 "), "28 * 325 + 1231 - 213");
  assert.equal(pretty("-5+(3-2)*-4"), "-5 + (3 - 2) * -4", "负号、括号贴着数字");
  assert.equal(pretty("200*15%"), "200 * 15%");
  assert.equal(pretty("２８×３２５＝"), "28 * 325 =", "全角、× 统一成半角");
  assert.equal(pretty("720×480"), "720 * 480");
  assert.equal(pretty("720x480"), "720 * 480");
  assert.equal(pretty("9÷（1−2）"), "9 / (1 - 2)");
  assert.equal(pretty("1,234.5/2"), "1,234.5 / 2");
  // 干扰数据：不是算式的行不排
  assert.equal(pretty("rent 3200/3"), null);
  assert.equal(pretty("123"), null);
  const ops = layout("1+2*3").parts.filter((p) => p.op).map((p) => p.text.trim());
  assert.deepEqual(ops, ["+", "*"]);
});

test("两个数之间的字母 x / X 当乘号", () => {
  assert.equal(val("720x480"), 345600);
  assert.equal(val("720 X 480"), 345600);
  assert.equal(val("(2+3)x4"), 20);
  assert.equal(val("3x(1+1)"), 6);
  // 干扰数据：x 不在两个数之间就不是乘号
  for (const s of ["x+1", "3x", "0x1F", "2xx3", "max(1,2)"]) assert.equal(evaluate(s), null, s);
});
