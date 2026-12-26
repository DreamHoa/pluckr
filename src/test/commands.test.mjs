// 前端调的 Rust 命令名和 src-tauri/src/lib.rs 的 generate_handler! 清单对得上：
// 名字写错、Rust 那边改了名，编译都不报错，点到那个按钮才失败。在仓库根目录跑：node --test 'src/test/*.test.mjs'
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const src = new URL("../", import.meta.url);
const code = readdirSync(src, { recursive: true })
  .map((f) => f.replaceAll("\\", "/"))
  .filter((f) => /\.(js|svelte)$/.test(f) && !f.startsWith("test/"))
  .map((f) => readFileSync(new URL(f, src), "utf8"))
  .join("\n");
const list = /generate_handler!\[([\s\S]*?)\]/.exec(readFileSync(new URL("../src-tauri/src/lib.rs", src), "utf8"))[1];
const handlers = list.replace(/\/\/.*/g, "").split(",").map((s) => s.trim().split("::").at(-1)).filter(Boolean);

// 命令名作为第一个参数传的：invoke，和把命令名转给 invoke 的几个函数（设置页的两个、面板的 tryInvoke）
const CALLERS = ["invoke", "shortcutCmd", "importWith", "tryInvoke"];
const callsIn = (text) => [...text.matchAll(new RegExp(`\\b(?:${CALLERS.join("|")})\\(\\s*"([^"]+)"`, "g"))].map((m) => m[1]);
const called = new Set(callsIn(code));

test("两边都读得到（干扰：正则对不上时这里先红）", () => {
  assert.ok(handlers.includes("host_call") && called.has("host_call"));
  assert.ok(called.has("set_panel_trigger") && called.has("import_plugins"), "转一道手的也要认出来");
  assert.deepEqual(callsIn('invoke("a_b", {}); invoke( "c"); reinvoke("d"); invoke(cmd)'), ["a_b", "c"]);
});

test("前端调的命令 Rust 都有", () => {
  assert.deepEqual([...called].filter((c) => !handlers.includes(c)), []);
});

test("Rust 的命令前端都在用；命令名是变量的 invoke 只在认得的函数里", () => {
  assert.deepEqual(handlers.filter((c) => !called.has(c)), []);
  // 别处再写 invoke(变量) 的话上面两条查不到它，要先加进 CALLERS
  const indirect = [...code.matchAll(/\binvoke\(\s*([^"\s]\w*)/g)].map((m) => m[1]);
  const passing = [...code.matchAll(/(?:const|function) (shortcutCmd|importWith|tryInvoke)\b[^{]*?\(cmd,/g)].map((m) => m[1]);
  assert.deepEqual([...new Set(indirect)], ["cmd"]);
  assert.deepEqual(passing.sort(), ["importWith", "shortcutCmd", "tryInvoke"]);
});
