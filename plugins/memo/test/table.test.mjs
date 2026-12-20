// 表格的纯逻辑（editor/table.js）：node --test 'plugins/memo/test/*.test.mjs'（在仓库根目录跑）

import assert from "node:assert/strict";
import { test } from "node:test";
import { cellAt, cellEnd, editTable, formatLines, inlineHtml, isDelimiterRow, moveInTable, newTable, parseTable, splitRow, widthOf } from "../editor/table.js";

test("拆格子：开头结尾的 | 不算，\\| 是字", () => {
  assert.deepEqual(splitRow("| a | b\\|c |  |").map((c) => c.text), ["a", "b\\|c", ""]);
  assert.deepEqual(splitRow("a | b").map((c) => c.text), ["a", "b"]);
  assert.deepEqual(splitRow("|x|"), [{ text: "x", from: 1, to: 2 }]);
  assert.equal(isDelimiterRow("| --- | :-: | --: |"), true);
  // 干扰数据：像分隔行但混了字
  assert.equal(isDelimiterRow("| --- | a |"), false);
});

test("中文、全角、表情按两个字宽算", () => {
  assert.equal(widthOf("ab"), 2);
  assert.equal(widthOf("充电器"), 6);
  assert.equal(widthOf("ａ，😀"), 6);
});

test("排好：列宽一样、竖线对齐、对齐方式写进分隔行；少的格子补上", () => {
  const lines = formatLines(["|物品|数量|", "|-|-:|", "|充电器|2|", "|护照|1|放随身包|"]);
  assert.deepEqual(lines, [
    "| 物品   | 数量 |          |",
    "| ------ | ---: | -------- |",
    "| 充电器 |    2 |          |",
    "| 护照   |    1 | 放随身包 |",
  ]);
  assert.deepEqual(parseTable(["| a | b |", "| :-: | :-- |"]).align, ["center", "left"]);
  assert.deepEqual(formatLines(["| a | b |", "| :-: | :-- |", "| x | y |"]), ["|  a  | b   |", "| :-: | :-- |", "|  x  | y   |"]);
});

test("插入的空表格：行数含表头，至少两行", () => {
  assert.deepEqual(newTable(3, 2), ["|     |     |", "| --- | --- |", "|     |     |", "|     |     |"]);
  assert.equal(newTable(1, 1).length, 3);
});

test("格子的位置：光标在第几格、格子里文字的末尾", () => {
  const line = "| 充电器 | 2    |";
  assert.equal(cellAt(line, 3), 0);
  assert.equal(cellAt(line, 9), 1);
  assert.equal(line.slice(0, cellEnd(line, 0)), "| 充电器");
  assert.equal(line.slice(0, cellEnd(line, 1)), "| 充电器 | 2");
  assert.equal(cellEnd("|     |     |", 1), 8, "空格子：| 和一个空格之后");
});

test("Tab 到下一格，行末到下一行（跳过分隔行），最后一格再按 Tab 加一行", () => {
  const t = ["| a | b |", "| --- | --- |", "| c | d |"];
  assert.deepEqual(pick(moveInTable(t, 0, 0, "Tab")), [0, 1, 3]);
  assert.deepEqual(pick(moveInTable(t, 0, 1, "Tab")), [2, 0, 3]);
  const added = moveInTable(t, 2, 1, "Tab");
  assert.deepEqual(pick(added), [3, 0, 4]);
  assert.equal(added.lines[3], "| --- | --- |".replace(/-/g, " "));
});

test("Shift+Tab 回上一格，第一格不动", () => {
  const t = ["| a | b |", "| --- | --- |", "| c | d |"];
  assert.deepEqual(pick(moveInTable(t, 2, 0, "Shift-Tab")), [0, 1, 3]);
  assert.deepEqual(pick(moveInTable(t, 0, 0, "Shift-Tab")), [0, 0, 3]);
});

test("Enter 到下一行同一列，最后一行加一行；最后一行是空的再按 Enter 离开表格并去掉这一空行", () => {
  const t = ["| a | b |", "| --- | --- |", "| c | d |"];
  assert.deepEqual(pick(moveInTable(t, 0, 1, "Enter")), [2, 1, 3]);
  const added = moveInTable(t, 2, 1, "Enter");
  assert.deepEqual(pick(added), [3, 1, 4]);
  const left = moveInTable(added.lines, 3, 0, "Enter");
  assert.equal(left.exit, true);
  assert.equal(left.lines.length, 3);
  // 干扰数据：最后一行有字就不离开
  assert.equal(moveInTable(t, 2, 0, "Enter").exit, false);
});

test("格子里显示的字：先转义再认格式", () => {
  assert.equal(inlineHtml("**粗** *斜* `a<b` [链接](https://x)"), '<strong>粗</strong> <em>斜</em> <code>a&lt;b</code> <span class="cm-link">链接</span>');
  assert.equal(inlineHtml("<script>"), "&lt;script&gt;");
  assert.equal(inlineHtml("a \\| b"), "a | b");
});

const pick = (r) => [r.row, r.col, r.lines.length];

test("右键菜单：上下插入行、左右插入列，光标去新的那一格；对齐方式跟着列走", () => {
  const t = ["| a | b |", "| --- | --: |", "| c | d |"];
  assert.deepEqual(editTable(t, 2, 1, "rowAbove"), { lines: ["| a   |   b |", "| --- | --: |", "|     |     |", "| c   |   d |"], row: 2, col: 1 });
  assert.deepEqual(editTable(t, 0, 0, "rowBelow"), { lines: ["| a   |   b |", "| --- | --: |", "|     |     |", "| c   |   d |"], row: 2, col: 0 });
  assert.deepEqual(editTable(t, 2, 0, "colRight"), { lines: ["| a   |     |   b |", "| --- | --- | --: |", "| c   |     |   d |"], row: 2, col: 1 });
  assert.deepEqual(editTable(t, 0, 1, "colLeft"), { lines: ["| a   |     |   b |", "| --- | --- | --: |", "| c   |     |   d |"], row: 0, col: 1 });
});

test("右键菜单：删行、删列，光标去旁边那一格；表头上面不加行、表头不删、只剩一列不删", () => {
  const t = ["| a | b |", "| --- | --: |", "| c | d |", "| e | f |"];
  assert.deepEqual(editTable(t, 3, 1, "rowDelete"), { lines: ["| a   |   b |", "| --- | --: |", "| c   |   d |"], row: 2, col: 1 });
  assert.deepEqual(editTable(t, 2, 1, "colDelete"), { lines: ["| a   |", "| --- |", "| c   |", "| e   |"], row: 2, col: 0 });
  // 干扰数据：只差是不是表头 / 是不是只剩一列
  assert.deepEqual(editTable(t, 0, 0, "rowAbove").lines, editTable(t, 0, 0, "none").lines);
  assert.deepEqual(editTable(t, 1, 0, "rowDelete").lines, editTable(t, 1, 0, "none").lines, "点在分隔行上也算表头");
  assert.deepEqual(editTable(["| a |", "| --- |", "| c |"], 2, 0, "colDelete").lines, ["| a   |", "| --- |", "| c   |"]);
});
