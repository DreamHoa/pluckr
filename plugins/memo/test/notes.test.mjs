// 备忘录的纯逻辑：node --test 'plugins/memo/test/*.test.mjs'（在仓库根目录跑）

import assert from "node:assert/strict";
import { test } from "node:test";
import { baseNameOf, fileNameFor, filterNotes, imageMarkdown, imagesIn, pastedName, snippetOf, sortNotes, titleOf, uniqueName, unusedImages, whenOf } from "../lib/notes.js";

test("标题取第一行不空的字，去掉 Markdown 符号", () => {
  assert.equal(titleOf("\n\n  # 周报  \n正文"), "周报");
  assert.equal(titleOf("## **重要** 的事"), "重要 的事");
  assert.equal(titleOf("- [ ] 买牛奶\n- [x] 交电费"), "买牛奶");
  assert.equal(titleOf("1. 第一步"), "第一步");
  assert.equal(titleOf("> 引用的话"), "引用的话");
  assert.equal(titleOf("   \n"), "");
  // 表格在第一行：去掉表头的竖线（开头结尾不写竖线的也算），格子里写的 \| 是字
  assert.equal(titleOf("| 阿斯顿 |     |     |\n| --- | --- | --- |"), "阿斯顿");
  assert.equal(titleOf("A | B\n--- | ---"), "A B");
  assert.equal(titleOf("| a \\| b | c |\n| --- | --- |"), "a | b c");
  // 干扰数据：只差下一行不是分隔行（没有、或单独的 --- 分隔线），竖线照原样
  assert.equal(titleOf("a | b"), "a | b");
  assert.equal(titleOf("a | b\n---"), "a | b");
  // 干扰数据：不是标题符号的 # 不去掉
  assert.equal(titleOf("#标签 不是标题"), "#标签 不是标题");
});

test("正文开头：标题之后的几行连成一行", () => {
  assert.equal(snippetOf("# 标题\n\n- 第一条\n- **第二条**\n"), "第一条 第二条");
  assert.equal(snippetOf("只有一行"), "");
});

test("文件名：去掉不能用的字符、保留名加 _、空的叫未命名", () => {
  assert.equal(baseNameOf('a/b\\c:d*e?f"g<h>i|j'), "a b c d e f g h i j");
  assert.equal(baseNameOf("结尾的点..."), "结尾的点");
  assert.equal(baseNameOf("CON"), "CON_");
  assert.equal(baseNameOf("aux.txt"), "aux.txt_");
  assert.equal(baseNameOf("console"), "console");
  assert.equal(baseNameOf("  "), "未命名");
  assert.equal([...baseNameOf("长".repeat(100))].length, 60);
});

test("文件名重了加序号，不分大小写", () => {
  assert.equal(fileNameFor("笔记", []), "笔记.md");
  assert.equal(fileNameFor("笔记", ["笔记.md"]), "笔记 2.md");
  assert.equal(fileNameFor("笔记", ["笔记.md", "笔记 2.md"]), "笔记 3.md");
  assert.equal(fileNameFor("Note", ["note.md"]), "Note 2.md");
  // 干扰数据：只是前缀相同的不算重
  assert.equal(fileNameFor("笔记", ["笔记本.md"]), "笔记.md");
});

test("新的在前，搜索看内容", () => {
  const notes = [
    { name: "a.md", text: "苹果\n红的", modified: 1 },
    { name: "b.md", text: "香蕉\n黄的", modified: 3 },
    { name: "c.md", text: "Apple pie", modified: 2 },
  ];
  assert.deepEqual(sortNotes(notes).map((n) => n.name), ["b.md", "c.md", "a.md"]);
  assert.deepEqual(filterNotes(notes, "红").map((n) => n.name), ["a.md"]);
  assert.deepEqual(filterNotes(notes, " APPLE ").map((n) => n.name), ["c.md"]);
  assert.equal(filterNotes(notes, "").length, 3);
  // 干扰数据：文件名里的字（扩展名 md）不算
  assert.equal(filterNotes(notes, "md").length, 0);
});

test("时间：今天显示几点，昨天显示昨天，更早显示日期", () => {
  const now = new Date(2026, 10, 14, 15, 0).getTime();
  assert.equal(whenOf(new Date(2026, 10, 14, 9, 5).getTime(), now), "09:05");
  assert.equal(whenOf(new Date(2026, 10, 13, 23, 59).getTime(), now), "昨天");
  assert.equal(whenOf(new Date(2026, 10, 12, 8, 0).getTime(), now), "2026/11/12");
});

test("列表里：图片显示成 [图片]，表格去掉分隔行和竖线", () => {
  assert.equal(titleOf("![](assets/a.png)"), "[图片]");
  assert.equal(snippetOf("标题\n| 物品 | 数量 |\n| --- | ---: |\n| 充电器 | 2 |\n![x](assets/a%20b.png) 后面"), "物品 数量 充电器 2 [图片] 后面");
});

test("正文里引用的本地图片：只认 assets/ 下的，解开 %xx", () => {
  const text = "![](assets/a.png) ![说明|300](assets/%E5%9B%BE%201.png)\n![](./assets/b.gif)\n![](https://x/c.png) ![](other/d.png) ![](assets/../e.png) ![](assets/sub/f.png)";
  assert.deepEqual([...imagesIn(text)].sort(), ["assets/a.png", "assets/b.gif", "assets/图 1.png"]);
  assert.deepEqual([...imagesIn(imageMarkdown("我的 图(1).png"))], ["assets/我的 图(1).png"], "写进去的再读出来是同一个名字");
  assert.equal(imageMarkdown("我的 图(1).png"), "![](assets/我的%20图%281%29.png)");
});

test("正文里引用的本地图片：说明里有转义的 ]、尖括号地址、带标题、有括号、转义、大小写、HTML 的 <img>", () => {
  const one = (text) => [...imagesIn(text)];
  assert.deepEqual(one("![a\\]b](assets/x.png) ![[c]](assets/y.png)"), ["assets/x.png", "assets/y.png"]);
  assert.deepEqual(one('![](<assets/a b.png>) ![](assets/c.png "标题") ![](assets/d(1).png) ![](assets/e\\_f.png)'), ["assets/a b.png", "assets/c.png", "assets/d(1).png", "assets/e_f.png"]);
  assert.deepEqual(one("![](Assets/X.png)"), ["assets/X.png"]);
  assert.deepEqual(one(`<img src="assets/a&amp;b.png"> <img width=3 src='assets/c.png'/> <img src=assets/d.png>`), ["assets/a&b.png", "assets/c.png", "assets/d.png"]);
  // 解不开的 %xx 照原样
  assert.deepEqual(one("![](assets/100%.png) ![](assets/%FF.png)"), ["assets/100%.png", "assets/%FF.png"]);
  // 反例：别的文件夹、只写了 data-src
  assert.deepEqual(one('![](assetsx/a.png) <img data-src="assets/a.png"> ![](/assets/a.png)'), []);
});

test("没人用的图片：只要提到文件名就算在用，不管什么写法", () => {
  const unused = (text) => unusedImages(["assets/图 1.png"], ["别的", text]);
  for (const text of ["![](assets/图%201.png)", "[1]: <assets/图 1.PNG>", "![](assets/%E5%9B%BE%201.png)", "![](assets/图\\ 1.png) ![](assets/图 1.png)", "坏的 %E5 图%201.png"]) {
    assert.deepEqual(unused(text), [], text);
  }
  // 反例：只差名字里一个字
  assert.deepEqual(unused("![](assets/图%202.png)"), ["assets/图 1.png"]);
});

test("图片起名：截图按时间，重名加 -1，Windows 不许的字符换掉", () => {
  assert.equal(pastedName("png", new Date(2026, 10, 5, 9, 3, 7)), "image-20261105090307.png");
  assert.equal(uniqueName("a.png", ["b.png"]), "a.png");
  assert.equal(uniqueName("a.png", ["A.PNG", "a-1.png"]), "a-2.png");
  assert.equal(uniqueName("a:b.png", []), "a_b.png");
  assert.equal(uniqueName("noext", ["noext"]), "noext-1");
});
