// 面板搜索结果的分段和方向键（src/searchLayout.js）：node --test src/test/searchLayout.test.mjs

import assert from "node:assert/strict";
import { test } from "node:test";
import { gridEnd, step } from "../searchLayout.js";

const app = { kind: "app" };
const kw = { kind: "keyword" };
const over = { kind: "over" };
const regex = { kind: "regex" };
const file = { kind: "file" };
const all = { kind: "over", show_all: true };

test("按种类切两段：应用和所有插件功能进图标格，文件和「显示所有结果」一行一条", () => {
  assert.equal(gridEnd([app, kw, regex, over, over, file, file, all]), 5);
  assert.equal(gridEnd([file, all]), 0, "只有文件时图标格是空的");
  assert.equal(gridEnd([app, kw]), 2, "没有文件");
  // 「显示所有结果」也是 over，但不进图标格
  assert.equal(gridEnd([over, all]), 1);
});

test("图标格里 ←→ 走一个、↑↓ 走一排，最后一排往下进文件；文件那段里 ←→ 不归这里管", () => {
  // 0..6 图标格（两排：0-3、4-6）| 7、8 文件
  const list = [app, kw, regex, over, over, over, over, file, file];
  const b = gridEnd(list);
  const go = (sel, key) => step(b, list.length, sel, key);
  assert.equal(go(-1, "ArrowDown"), 0);
  assert.equal(go(0, "ArrowRight"), 1);
  assert.equal(go(6, "ArrowRight"), 6, "到头不动");
  assert.equal(go(0, "ArrowLeft"), 0);
  assert.equal(go(1, "ArrowDown"), 5, "往下一排同一列");
  assert.equal(go(3, "ArrowDown"), 6, "下一排这一列没有：去最后一个");
  assert.equal(go(5, "ArrowDown"), 7, "最后一排往下进文件");
  assert.equal(go(7, "ArrowUp"), 4, "文件第一条往上进图标格最后一排的第一个");
  assert.equal(go(5, "ArrowUp"), 1);
  assert.equal(go(1, "ArrowUp"), 1, "第一排往上不动");
  assert.equal(go(8, "ArrowUp"), 7);
  assert.equal(go(8, "ArrowDown"), 8);
  assert.equal(go(7, "ArrowRight"), null, "文件那段里 ←→ 留给搜索框挪光标");
});

test("只有文件：↑↓ 一条一条走", () => {
  const list = [file, file, all];
  const b = gridEnd(list);
  assert.equal(step(b, 3, 0, "ArrowDown"), 1);
  assert.equal(step(b, 3, 2, "ArrowUp"), 1);
  assert.equal(step(b, 3, 1, "ArrowLeft"), null);
});
