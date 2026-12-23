// 按单位表和货币表重新生成 plugin.json 里的正则和货币选项：node plugins/convert/build-manifest.mjs
// 改了 lib/units.js、currencies.js、parse.js 后跑；忘了跑测试会红（test/convert.test.mjs）
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { CURRENCIES } from "./lib/currencies.js";
import { matchSource } from "./lib/parse.js";

const file = new URL("plugin.json", import.meta.url);

/** 填好生成部分的 plugin.json 文字 */
export function build(text) {
  const m = JSON.parse(text);
  Object.assign(m.features[0].cmds.find((c) => c.type === "regex"), matchSource());
  const options = Object.entries(CURRENCIES).map(([value, c]) => ({ value, label: { zh: `${c.zh} ${value}`, en: `${c.en} (${value})` } }));
  for (const s of m.settings) if (s.type === "select") s.options = options;
  return `${JSON.stringify(m, null, 2)}\n`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) writeFileSync(file, build(readFileSync(file, "utf8")));
