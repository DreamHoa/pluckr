// 软件图标：把 src-tauri/icons/source/ 里的 SVG 画成 Windows 要的 PNG 和 ICO，改了 SVG 后跑一次（node tools/icons.mjs）。
// 用法（仓库根目录）：node tools/icons.mjs
//
// 源文件：pluckr.svg 是 48 像素以上用的大图；pluckr-16/20/24/32.svg 是按像素格子另画的小图
// （pluckr-dark.svg 只给设置「关于」页深色主题用，页面直接引用，不经这里）
// （微软的图标规范：小尺寸要单独简化，直接缩小大图会糊）。
// 生成：
//   icon.ico          exe、任务栏、开始菜单、安装包用（Windows 按要显示的大小自己挑一张）：16/20/24/32 用小图，40/48/64/256 用大图
//   32x32.png、128x128.png、128x128@2x.png、icon.png    tauri.conf.json 的 bundle.icon 要的（icon.png 也是介绍视频片尾用的）
//   tray/N.png                                          托盘图标（tray_icon.rs 按屏幕缩放挑一张正好大小的，只用浅色版）
// 画图借页面测试的无界面浏览器（src/test/page.mjs），不加依赖；ICO 里每张都是 PNG（Windows Vista 起支持）。

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { closeBrowser, openPage, skip } from "../src/test/page.mjs";

const ROOT = resolve(import.meta.dirname, "..");
const ICONS = join(ROOT, "src-tauri/icons");
const SMALL = [16, 20, 24, 32];
const TRAY = [16, 20, 24, 32, 40, 48];

if (skip) {
  console.error(skip);
  process.exit(1);
}

// 某个尺寸用哪张源图：小尺寸有单独画的就用它，否则用大图
const source = (n) => `pluckr${SMALL.includes(n) ? `-${n}` : ""}.svg`;

const page = await openPage("src-tauri/icons/source", { file: "pluckr.svg" });
// 在页面里把 SVG 按目标大小画到画布上（矢量直接按这个大小画，不是先画大再缩），返回 PNG 的 base64
async function png(file, n) {
  const b64 = await page.eval(`(async () => {
    const img = new Image();
    img.src = ${JSON.stringify(file)};
    await img.decode();
    const c = new OffscreenCanvas(${n}, ${n});
    c.getContext("2d").drawImage(img, 0, 0, ${n}, ${n});
    const bytes = new Uint8Array(await (await c.convertToBlob({ type: "image/png" })).arrayBuffer());
    let s = "";
    for (const b of bytes) s += String.fromCharCode(b);
    return btoa(s);
  })()`);
  return Buffer.from(b64, "base64");
}

// ICO：6 字节文件头 + 每张 16 字节目录 + 各张 PNG。宽高 256 在目录里写 0
function ico(images) {
  const head = Buffer.alloc(6 + 16 * images.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(images.length, 4);
  let offset = head.length;
  images.forEach(([n, data], i) => {
    const e = 6 + 16 * i;
    head.writeUInt8(n % 256, e);
    head.writeUInt8(n % 256, e + 1);
    head.writeUInt16LE(1, e + 4);
    head.writeUInt16LE(32, e + 6);
    head.writeUInt32LE(data.length, e + 8);
    head.writeUInt32LE(offset, e + 12);
    offset += data.length;
  });
  return Buffer.concat([head, ...images.map(([, data]) => data)]);
}

try {
  const icoSizes = [16, 20, 24, 32, 40, 48, 64, 256];
  const images = [];
  for (const n of icoSizes) images.push([n, await png(source(n), n)]);
  writeFileSync(join(ICONS, "icon.ico"), ico(images));
  writeFileSync(join(ICONS, "32x32.png"), await png(source(32), 32));
  writeFileSync(join(ICONS, "128x128.png"), await png(source(128), 128));
  writeFileSync(join(ICONS, "128x128@2x.png"), await png(source(256), 256));
  writeFileSync(join(ICONS, "icon.png"), await png(source(512), 512));
  mkdirSync(join(ICONS, "tray"), { recursive: true });
  for (const n of TRAY) writeFileSync(join(ICONS, "tray", `${n}.png`), await png(source(n), n));
  console.log(`已生成：icon.ico（${icoSizes.join("、")}）、4 张 bundle 用的 PNG、托盘 ${TRAY.length} 张`);
} finally {
  await page.close();
  closeBrowser();
}
