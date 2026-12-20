// 随安装包带的插件（plugins/ 下，tauri.conf.json 的 resources 逐个文件列，好把 test/ 排除在外）：
// 页面引用的本地文件、plugin.json 的入口页和图标都要在清单里，否则装好后才发现缺文件。
// 运行：node --test 'src/test/*.test.mjs'（仓库根目录）

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../../", import.meta.url);
const read = (path) => readFileSync(new URL(path, root), "utf8");
const resources = Object.keys(JSON.parse(read("src-tauri/tauri.conf.json")).bundle.resources).map((k) => k.replace(/^\.\.\//, ""));
// 清单里的一项盖住这个文件：同名文件，或以 / 结尾的文件夹
const covered = (file) => resources.some((r) => r === file || (r.endsWith("/") && file.startsWith(r)));

// 打进安装包的插件 = 清单里出现过的 plugins/<id>/
const bundled = [...new Set(resources.map((r) => r.match(/^plugins\/([^/]+)\//)?.[1]).filter(Boolean))];

// 页面里 <script src> / <link href> 引用的本地文件（不含 http:、data: 这类）
function localRefs(html) {
  return [...html.matchAll(/<(?:script|link)\b[^>]*\b(?:src|href)="([^"]+)"/g)].map((m) => m[1]).filter((u) => !/^[a-z]+:/i.test(u));
}

test("找得到打进安装包的插件（干扰：清单读错时这里先红）", () => {
  assert.ok(bundled.includes("phone-transfer") && bundled.includes("memo"), bundled.join(","));
});

test("插件页面引用的文件、入口页、图标都在安装包清单里", () => {
  const missing = [];
  for (const id of bundled) {
    const manifest = JSON.parse(read(`plugins/${id}/plugin.json`));
    const main = manifest.main ?? "index.html";
    const files = ["plugin.json", main, manifest.logo, ...localRefs(read(`plugins/${id}/${main}`))].filter(Boolean);
    for (const f of files) if (!covered(`plugins/${id}/${f.replace(/^\.\//, "")}`)) missing.push(`plugins/${id}/${f}`);
  }
  assert.deepEqual(missing, []);
});

test("判断「在不在清单里」分得出对错（干扰：同名但不在清单里的文件）", () => {
  assert.equal(covered("plugins/phone-transfer/qrcodegen.js"), true);
  assert.equal(covered("plugins/phone-transfer/qrcodegen2.js"), false);
  assert.equal(covered("plugins/calc/lib/x.js"), true, "文件夹盖住里面的文件");
});
