// 给页面截图：插件页面（配假的宿主接口，和页面测试同一套，见 page.mjs），或做设计时的网页样稿。
// 用来看排版：文案几行、有没有滚动条、中英文是否都放得下。截图不做断言，靠人看。
//
// 用法（仓库根目录）：node src/test/shot.mjs <文件夹> [选项]
//   <文件夹>        插件文件夹（如 plugins/phone-transfer）或样稿文件夹（里面要有页面文件，可以没有 plugin.json）。
//                   页面要有 <head>：theme.css 和假的宿主接口是插在 <head> 后面的（page.mjs 的 serve）
//   --lang zh|en|both  界面语言，默认 both（中英各一张）
//   --size 宽x高     默认用 plugin.json 的 width / height（插件独立窗口的大小），没写的用 760x496（页面测试的默认）
//   --file 名字      打开哪个页面文件，默认 plugin.json 的 main，再不行 index.html
//   --enter 代码     进入时用的功能代码，默认第一个功能；样稿没有功能就不发进入事件
//   --dark           深色
//   --config JSON    合进假宿主接口的配置（openPage 的 config，如 '{"phoneStatus":{"enabled":false}}'）
//   --out 文件夹     截图放哪，默认 /tmp/pluckr-shots；文件名 <文件夹名>-<语言>[-dark].png
// 例：node src/test/shot.mjs plugins/phone-transfer --dark
//     （--config 里写的项整项替换默认值，如 phoneStatus 要写全，字段见 page.mjs 的 openPage）

import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { closeBrowser, openPage, skip } from "./page.mjs";

const { values: opt, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    lang: { type: "string", default: "both" },
    size: { type: "string" },
    file: { type: "string" },
    enter: { type: "string" },
    dark: { type: "boolean", default: false },
    config: { type: "string", default: "{}" },
    out: { type: "string", default: "/tmp/pluckr-shots" },
  },
});
const dir = positionals[0];
if (!dir) {
  console.error("用法：node src/test/shot.mjs <文件夹> [--lang zh|en|both] [--size 宽x高] [--file 名字] [--enter 代码] [--dark] [--config JSON] [--out 文件夹]");
  process.exit(2);
}
if (skip) {
  console.error(skip);
  process.exit(1);
}

const root = resolve(import.meta.dirname, "../..");
const manifestFile = join(root, dir, "plugin.json");
const manifest = existsSync(manifestFile) ? JSON.parse(readFileSync(manifestFile, "utf8")) : {};
const [width, height] = (opt.size ?? `${manifest.width ?? 760}x${manifest.height ?? 496}`).split("x").map(Number);
const file = opt.file ?? manifest.main ?? "index.html";
const enter = opt.enter ?? manifest.features?.[0]?.code;
mkdirSync(opt.out, { recursive: true });

try {
  for (const lang of opt.lang === "both" ? ["zh", "en"] : [opt.lang]) {
    const page = await openPage(dir, { ...JSON.parse(opt.config), lang, width, height, file, dark: opt.dark });
    if (enter) await page.enter({ code: enter });
    // 等页面画出东西，再留一点时间给异步取数据（宿主接口是假的，几毫秒就回）和字体排版
    await page.waitFor("document.body && document.body.innerText.trim().length > 0", "页面画出了内容");
    await new Promise((r) => setTimeout(r, 300));
    const path = join(opt.out, `${basename(resolve(root, dir))}-${lang}${opt.dark ? "-dark" : ""}.png`);
    await page.screenshot(path);
    const errors = await page.close();
    console.log(`${path}（${width}x${height}）${errors.length ? `，页面里有 JS 错误：${errors.join("；")}` : ""}`);
  }
} finally {
  await closeBrowser();
}
