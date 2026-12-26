// 自带插件「网页搜索」的设置页（builtin-plugins/web-search/settings.html）：无界面浏览器 + 假的宿主接口，见 page.mjs。
// 在仓库根目录跑：node --test 'src/test/*.test.mjs'
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { closeBrowser, openPage, skip } from "./page.mjs";

after(closeBrowser);

const engine = (code, more = {}) => ({ code, name: code, url: `https://${code}.example/?q=%s`, on: true, ...more });
async function openSettings(...engines) {
  const page = await openPage("builtin-plugins/web-search", { file: "settings.html", height: 700, db: { engines } });
  await page.waitFor(`document.querySelectorAll(".row").length === ${engines.length}`, "引擎列表");
  return page;
}
// 第 n 行（从 0 数）的名称、网址输入框，删除按钮
const at = (n, what) => `document.querySelectorAll(".row")[${n}].querySelector(${JSON.stringify(what)})`;
const [NAME, URL, DEL] = [".name", "input[type=text]:not(.name)", ".del"];
const selectorOf = async (page, n, what) => {
  await page.eval(`document.querySelectorAll("[data-t]").forEach((e) => delete e.dataset.t), ${at(n, what)}.dataset.t = 1, 0`);
  return "[data-t]";
};
const errors = (page) => page.eval("[...document.querySelectorAll('.error')].map((e) => [[...document.querySelectorAll('.row')].indexOf(e.previousElementSibling), e.textContent])");
const saved = async (page) => {
  await page.eval("window.__testHost.save().then(() => 0)");
  return page.db("engines");
};

test("添加：填好名称按 Tab 就到网址框，接着打字就填进去；存下的是填的", { skip }, async () => {
  const page = await openSettings(engine("aa"));
  await page.click("#add");
  assert.equal(await page.eval(`document.activeElement === ${at(1, NAME)}`), true);
  assert.deepEqual(await errors(page), [[1, "请输入名称"]]);
  await page.type(" 新的 ");
  await page.key("Tab");
  assert.equal(await page.eval(`document.activeElement === ${at(1, URL)}`), true, "焦点在网址框");
  await page.waitFor("document.querySelector('.error')?.textContent.startsWith('网址须以 http')", "错误跟着换");
  await page.type("https://new.example/%s");
  await page.key("Tab");
  assert.equal(await page.eval(`document.activeElement === ${at(1, DEL)}`), true, "焦点在删除按钮");
  assert.deepEqual(await errors(page), []);
  assert.equal(await page.eval(`${at(1, NAME)}.value`), "新的", "两头的空格去掉");
  assert.deepEqual(
    await page.eval(`[${at(1, ".switch")}.ariaLabel, ${at(1, URL)}.ariaLabel, ${at(1, DEL)}.ariaLabel, ${at(1, DEL)}.title]`),
    ["启用 新的", "新的 的网址", "删除 新的", "删除 新的"],
  );
  assert.deepEqual((await saved(page)).map((e) => [e.name, e.url, e.on]), [["aa", "https://aa.example/?q=%s", true], ["新的", "https://new.example/%s", true]]);
  assert.deepEqual(await page.close(), []);
});

test("改完文字直接点开关、删除：第一下就有效，改的是点的那一行", { skip }, async () => {
  const page = await openSettings(engine("aa"), engine("bb"), engine("cc"), engine("dd"));
  await page.focus(await selectorOf(page, 0, NAME));
  await page.eval(`${at(0, NAME)}.select()`);
  await page.type("改过");
  await page.click(await selectorOf(page, 0, ".switch"));
  assert.equal(await page.eval(`${at(0, ".switch")}.checked`), false);
  await page.waitFor(`document.querySelectorAll(".row")[0].className === "row off"`, "这一行变灰");

  // 改错了网址：错误行出现会把下面几行往下推，按着的时候不能推，不然松手时按钮已经不在鼠标下面
  await page.focus(await selectorOf(page, 0, URL));
  await page.eval(`${at(0, URL)}.select()`);
  await page.type("错的");
  await page.click(await selectorOf(page, 1, DEL));
  await page.waitFor("document.querySelectorAll('.row').length === 3", "删掉了一行");
  await page.waitFor("document.querySelectorAll('.error').length === 1", "松手后显示错误");
  assert.deepEqual(await errors(page), [[0, "网址须以 http:// 或 https:// 开头"]]);

  // 改对了：错误行消失会把下面几行往上拉
  await page.focus(await selectorOf(page, 0, URL));
  await page.eval(`${at(0, URL)}.select()`);
  await page.type("https://ok.example/%s");
  await page.click(await selectorOf(page, 2, ".switch"));
  await page.waitFor("!document.querySelector('.error')", "松手后错误消失");
  assert.deepEqual((await saved(page)).map((e) => [e.code, e.name, e.url, e.on]), [
    ["aa", "改过", "https://ok.example/%s", false],
    ["cc", "cc", "https://cc.example/?q=%s", true],
    ["dd", "dd", "https://dd.example/?q=%s", false],
  ]);
  assert.deepEqual(await page.close(), []);
});

test("有填错的存不了；恢复默认回到四个引擎", { skip }, async () => {
  const page = await openSettings(engine("aa", { url: "https://aa.example/" }));
  assert.deepEqual(await errors(page), [[0, "网址中须包含 %s"]]);
  assert.equal(await page.eval("window.__testHost.save().then(() => '', (e) => e.message)"), "请修正错误后再保存");
  assert.equal((await page.calls("setFeatures")).length, 0);
  await page.click("#reset");
  assert.deepEqual((await saved(page)).map((e) => e.code), ["google", "bing", "yandex", "duckduckgo"]);
  assert.equal((await page.calls("setFeatures")).length, 1);
  assert.deepEqual(await page.close(), []);
});
