// src/popup.js 的测试：卡片放哪（纯计算），以及塞进插件页面注入脚本后能不能运行。在仓库根目录跑：node --test 'src/test/*.test.mjs'
// 气泡本身的点击、Esc、焦点要在真窗口里验证。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

globalThis.innerWidth = 800;
globalThis.innerHeight = 600;
const { placePopup } = await import("../popup.js");
const rect = (left, top, width, height) => ({ left, top, width, height, right: left + width, bottom: top + height });

test("下面放得下就放下面，箭头指着控件中间", () => {
  const p = placePopup(rect(300, 100, 60, 30), 240, 120);
  assert.equal(p.below, true);
  assert.equal(p.top, 100 + 30 + 10);
  assert.equal(p.left + p.arrow, 330);
});

test("下面放不下就放上面；干扰数据：正好放得下仍放下面", () => {
  // 下面空间 = 600 - 450 - 10 - 12 = 128
  assert.equal(placePopup(rect(300, 420, 60, 30), 240, 128).below, true);
  const up = placePopup(rect(300, 420, 60, 30), 240, 129);
  assert.equal(up.below, false);
  assert.equal(up.top, 420 - 10 - 129);
});

test("横向不出窗口，箭头仍指着控件、不出卡片圆角", () => {
  const p = placePopup(rect(740, 100, 30, 30), 240, 100);
  assert.equal(p.left, 800 - 240 - 12);
  assert.equal(p.left + p.arrow, 755);
  const q = placePopup(rect(0, 100, 10, 30), 240, 100);
  assert.equal(q.left, 12);
  assert.equal(q.arrow, 16, "控件在卡片圆角外面时箭头停在圆角边上");
});

test("照 protocol.rs 的拼法塞进普通脚本（去掉 export）后语法没问题，并交出 confirmPopup", () => {
  const src = readFileSync(new URL("../popup.js", import.meta.url), "utf8").replaceAll("export function ", "function ");
  assert.ok(!src.includes("export "), "去掉 export 后不该还有别的 export（普通脚本里会整段报错）");
  const popup = new Function(`return (()=>{${src}\nreturn {confirmPopup};})();`)();
  assert.equal(typeof popup.confirmPopup, "function");
});
