// 备忘录的纯逻辑（不碰页面、不调宿主接口，单元测试在 node 里跑）：
// 标题取第一行（照 Apple 备忘录、Bear），文件名跟着标题（照 Simplenote 导出按第一行命名），列表按修改时间排、搜索标题和正文。

import { L } from "./lang.js";

export const EXT = ".md";
// 文件名里标题最多留这么多个字（整个路径别超过 Windows 的 260 字）
const NAME_MAX = 60;

// 列表里图片显示成「[图片]」（照微信、钉钉的消息列表）
const IMAGE_MD = /!\[(?:\\.|[^\]\\])*\]\([^)]*\)/g;
const imageWord = () => L("[图片]", "[Image]");

// 表格的分隔行（| --- | :-: |）：认出表格用（照 GFM，开头结尾的竖线可以不写）
const TABLE_DELIMITER = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

// 第一行不空的字，去掉开头的 # 标题、> 引用、列表、任务框，表头的竖线（下一行是分隔行才算表头；格子里写的 \| 是字），和成对的强调符号
export function titleOf(text) {
  const lines = text.split("\n");
  const at = lines.findIndex((l) => l.trim());
  let line = at < 0 ? "" : lines[at];
  // 分隔行要带竖线：单独一行 --- 是分隔线或标题下划线，不是表格
  if (at >= 0 && TABLE_DELIMITER.test(lines[at + 1] ?? "") && lines[at + 1].includes("|")) {
    line = line.replace(/(^|[^\\])\|/g, "$1 ").replace(/(^|[^\\])\|/g, "$1 ").replace(/\\\|/g, "|").replace(/\s+/g, " ");
  }
  return line
    .replace(IMAGE_MD, imageWord())
    .trim()
    .replace(/^#{1,6}\s+/, "")
    .replace(/^>\s*/, "")
    .replace(/^([-*+]|\d+[.)])\s+(\[[ xX]\]\s+)?/, "")
    .replace(/\*\*|__|~~|`/g, "")
    .trim();
}

// 列表第二行的正文开头：标题之后的字，换行变空格，去掉开头的 Markdown 符号
export function snippetOf(text) {
  const lines = text.split("\n");
  const first = lines.findIndex((l) => l.trim());
  return lines
    .slice(first + 1)
    // 表格去掉分隔行和竖线
    .filter((l) => !TABLE_DELIMITER.test(l))
    .map((l) =>
      l
        .trim()
        .replace(/^(#{1,6}\s+|>\s*|[-*+]\s+(\[[ xX]\]\s+)?|\d+[.)]\s+)/, "")
        .replace(IMAGE_MD, imageWord())
        .replace(/\s*\|\s*/g, " ")
        .trim(),
    )
    .filter(Boolean)
    .join(" ")
    .replace(/\*\*|__|~~|`/g, "")
    .slice(0, 120);
}

const RESERVED = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i;

// 标题 → 不带扩展名的文件名：去掉 Windows 文件名不能用的字符；con、aux 这类保留名后面加 _；空的叫「未命名」
export function baseNameOf(title) {
  let s = [...title.replace(/[\\/:*?"<>|\u0000-\u001f]/g, " ").replace(/\s+/g, " ").trim()]
    .slice(0, NAME_MAX)
    .join("")
    .replace(/[. ]+$/, "");
  if (!s) s = L("未命名", "Untitled");
  if (RESERVED.test(s.split(".")[0])) s += "_";
  return s;
}

// 标题 → 文件名（带 .md）；taken 里已有的（不分大小写，Windows 上 A.md 和 a.md 是同一个）加「 2」「 3」
export function fileNameFor(title, taken) {
  const used = new Set([...taken].map((n) => n.toLowerCase()));
  const base = baseNameOf(title);
  for (let n = 1; ; n++) {
    const name = n === 1 ? `${base}${EXT}` : `${base} ${n}${EXT}`;
    if (!used.has(name.toLowerCase())) return name;
  }
}

// 新的在前；一样新的按名字，免得每次顺序跳
export function sortNotes(notes) {
  return [...notes].sort((a, b) => b.modified - a.modified || a.name.localeCompare(b.name));
}

// 内容（标题就是第一行）里含这些字（不分大小写）；空的就是全部
export function filterNotes(notes, query) {
  const q = query.trim().toLowerCase();
  if (!q) return notes;
  return notes.filter((n) => n.text.toLowerCase().includes(q));
}

// 列表里的时间（照 Apple 备忘录）：今天的显示「14:32」，昨天的「昨天」，更早的显示日期
export function whenOf(ms, now = Date.now()) {
  const d = new Date(ms);
  const day = (t) => new Date(t).setHours(0, 0, 0, 0);
  const p = (n) => String(n).padStart(2, "0");
  const today = day(now);
  if (day(ms) === today) return `${p(d.getHours())}:${p(d.getMinutes())}`;
  if (day(ms) === day(today - 1)) return L("昨天", "Yesterday");
  return `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}`;
}

// ───────── 图片（存在备忘录文件夹的 assets/ 里，正文里写相对路径，照 Typora、Obsidian） ─────────

export const ASSETS = "assets";
// 能插入的图片：类型 → 扩展名
export const IMAGE_TYPES = { "image/png": "png", "image/jpeg": "jpg", "image/gif": "gif", "image/webp": "webp" };
export const IMAGE_EXTS = ["png", "jpg", "jpeg", "gif", "webp"];
export const isImageName = (name) => IMAGE_EXTS.includes(name.split(".").pop().toLowerCase());

// 链接、图片的地址：](<地址>) 或 ](地址)，地址里的字符可以用 \ 转义、可以有成对的括号；从 ]( 认起，说明文字里写什么都不影响
const LINK_DEST = /\]\(\s*(?:<((?:\\.|[^<>\\\n])*)>|((?:\\.|[^\s()\\]|\((?:\\.|[^\s()\\])*\))+))/g;
const HTML_IMG = /<img\b[^>]*?\ssrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))/gi;
const unescapeMd = (s) => s.replace(/\\([!-/:-@[-`{-~])/g, "$1");
// 一串 %xx 解不开的（不是合规的 UTF-8）照原样，不影响别处的
const decodeUrl = (s) =>
  s.replace(/(?:%[0-9a-f]{2})+/gi, (run) => {
    try {
      return decodeURIComponent(run);
    } catch {
      return run;
    }
  });
const decodeEntities = (s) => s.replace(/&(?:amp|#38|#x26);/gi, "&").replace(/&(?:apos|#39|#x27);/gi, "'");

// 正文里引用的本地图片：「assets/文件名」的集合（网址、别处的图片不算）
export function imagesIn(text) {
  const out = new Set();
  const add = (url) => {
    const [dir, name, ...rest] = decodeUrl(url).replace(/^\.\//, "").split("/");
    if (dir.toLowerCase() === ASSETS && name && !rest.length && !name.includes("..")) out.add(`${ASSETS}/${name}`);
  };
  for (const m of text.matchAll(LINK_DEST)) add(unescapeMd(m[1] ?? m[2]));
  for (const m of text.matchAll(HTML_IMG)) add(decodeEntities(m[1] ?? m[2] ?? m[3]));
  return out;
}

// paths（「assets/文件名」）里这些正文都没提到的：删图片前用，宁可多认。不管写成什么格式，
// 只要出现文件名就算提到（不分大小写；转义、%xx、HTML 的 &amp; 解开前后各看一遍）
export function unusedImages(paths, texts) {
  const all = texts.flatMap((text) => {
    const plain = decodeEntities(unescapeMd(text));
    return [text, decodeUrl(text), plain, decodeUrl(plain)].map((t) => t.toLowerCase());
  });
  return [...paths].filter((p) => {
    const name = p.slice(p.lastIndexOf("/") + 1).toLowerCase();
    return !all.some((t) => t.includes(name));
  });
}

// 图片的 Markdown：路径里的空格、括号、% 转成 %xx（其它字原样，中文名照样看得懂）
export const imageMarkdown = (name) => `![](${ASSETS}/${name.replace(/[% ()<>]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0")}`)})`;

// 粘贴的截图起名（照 Typora）：image-年月日时分秒.png
export function pastedName(ext, now = new Date()) {
  const p = (n) => String(n).padStart(2, "0");
  return `image-${now.getFullYear()}${p(now.getMonth() + 1)}${p(now.getDate())}${p(now.getHours())}${p(now.getMinutes())}${p(now.getSeconds())}.${ext}`;
}

// 名字被占了（不分大小写）就在扩展名前加 -1、-2；文件名里 Windows 不许的字符换成 _
export function uniqueName(name, taken) {
  const used = new Set([...taken].map((n) => n.toLowerCase()));
  const clean = name.replace(/[\\/:*?"<>|\u0000-\u001f]/g, "_");
  const dot = clean.lastIndexOf(".");
  const [base, ext] = dot > 0 ? [clean.slice(0, dot), clean.slice(dot)] : [clean, ""];
  for (let n = 0; ; n++) {
    const candidate = n ? `${base}-${n}${ext}` : clean;
    if (!used.has(candidate.toLowerCase())) return candidate;
  }
}
