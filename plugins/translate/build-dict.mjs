// 把 ECDICT 基础版（https://github.com/skywind3000/ECDICT，MIT 许可）拆成一片片、打进 dict/dict.pack 一个文件；
// 再从 WordNet 3.0（https://wordnet.princeton.edu，普林斯顿的许可，可自由使用和分发，要带上它的许可声明）取英文近义词。
// 用法：node plugins/translate/build-dict.mjs [ecdict.csv 的路径]
//   不给路径就下载固定版本到 .cache/（校验 sha256，防止数据被换掉），下载过就直接用；WordNet 同样。
// 只用 Node 自带的东西，不装依赖。生成的 dict/ 不进仓库，CI 打插件 zip 前跑一遍。
//
// 拆法（查一个词只读一片，插件页面不用把整本词典读进内存）：
//   - 键 = 单词转小写；按键的前两个字符分片，超过 SPLIT_BYTES 的再按下一个字符细分（还大就再细分，最多到前 MAX_PREFIX 个字符）；
//     片名前加 s-。
//   - dict/index.json 记哪些组被细分了；片名规则见 lib/dict.js 的 shardName。
//   - 所有分片首尾相接写进 dict/dict.pack，dict/toc.json 记每片在哪（见 lib/dict.js 的 packShards）：
//     dict/ 里一共只有几个文件，导入、删除都快（一片一个文件时是几千个小文件）。
//   - 每个键的值：{ d: [[原词, 音标, 中文释义, 变形, 标签], ...], b: [[原形, 变形类型], ...] }
//     d = 词典里本来就有的词条（同一个键可能有大小写不同的几条）；
//     b = 只出现在别的词的「变形」里、自己没有词条的词（如 ECDICT 没收的某个复数），指回原形。
//   - 近义词另存一套：分片前缀 y-、目录 y-index.json（拆法同上，也在 dict.pack 里），每个键的值是近义词数组（最常用的意思在前，最多 SYNONYMS_MAX 个）。
//   - 拼写纠正用的常用词表 words.json：ECDICT 里标了词频（frq 当代语料库 / bnc 英国国家语料库的名次）的纯字母单词，
//     加上它们的变形（ECDICT 的词频按原形算，went、receives 自己没有名次，用原形的名次），
//     小写、按名次排（最常用的在前），只在查不到词时才读（lib/spell.js）。

import { createHash } from "node:crypto";
import { closeSync, copyFileSync, createReadStream, existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync, writeSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { MAX_PREFIX, PACK_FILE, packShards, shardName, SPLIT_BYTES, SYNONYM_PREFIX, TOC_FILE } from "./lib/dict.js";

const COMMIT = "39cfb9672c0906b63569e0453c2e6abfb9ab182a";
const URL = `https://raw.githubusercontent.com/skywind3000/ECDICT/${COMMIT}/ecdict.csv`;
const SHA256 = "d1ecbdf9ee2b920afb6f430ca6b6bb9f559588cf0dff86e04bd255f9390843cc";
const WORDNET_URL = "https://wordnetcode.princeton.edu/3.0/WNdb-3.0.tar.gz";
const WORDNET_SHA256 = "658b1ba191f5f98c2e9bae3e25c186013158f30ef779f191d2a44e5d25046dc8";
const SYNONYMS_MAX = 8;
// 变形类型：过去式、过去分词、现在分词、第三人称单数、比较级、最高级、复数（0、1 是「我是谁的变形」，不算）
const FORM_TYPES = new Set(["p", "d", "i", "3", "r", "t", "s"]);

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "dict");

/** 下载到 .cache/<name>（下载过就直接用），校验 sha256 */
async function cached(name, url, sha256) {
  const file = join(here, ".cache", name);
  if (!existsSync(file)) {
    mkdirSync(dirname(file), { recursive: true });
    console.log(`下载 ${url}`);
    const res = await fetch(url);
    if (!res.ok) throw new Error(`下载失败：HTTP ${res.status}`);
    writeFileSync(file, Buffer.from(await res.arrayBuffer()));
  }
  const sum = createHash("sha256").update(readFileSync(file)).digest("hex");
  if (sum !== sha256) throw new Error(`${file} 的 sha256 不对：${sum}`);
  return file;
}

// ECDICT 的 csv 每条一行（字段里的换行写成两个字符 \n），带引号的字段里 "" 表示一个引号
function parseLine(line) {
  const fields = [];
  let i = 0;
  while (i <= line.length) {
    if (line[i] === '"') {
      let s = "";
      i++;
      while (i < line.length) {
        if (line[i] === '"' && line[i + 1] === '"') {
          s += '"';
          i += 2;
        } else if (line[i] === '"') {
          i++;
          break;
        } else {
          s += line[i++];
        }
      }
      fields.push(s);
      i++; // 跳过逗号
    } else {
      const end = line.indexOf(",", i);
      const stop = end < 0 ? line.length : end;
      fields.push(line.slice(i, stop));
      i = stop + 1;
    }
  }
  return fields;
}

const file = process.argv[2] ?? (await cached("ecdict.csv", URL, SHA256));
const entries = new Map(); // 键 → { d: [], b: [] }
const forms = []; // [变形, 原形, 类型]
const ranks = new Map(); // 常用词（小写）→ 词频名次（两个语料库里取靠前的）
let header = null;
for await (const line of createInterface({ input: createReadStream(file, "utf8"), crlfDelay: Infinity })) {
  if (!header) {
    header = parseLine(line);
    continue;
  }
  const values = parseLine(line);
  const f = Object.fromEntries(header.map((h, i) => [h, values[i] ?? ""]));
  const translation = f.translation.replaceAll("\\n", "\n").trim();
  if (!f.word.trim() || !translation) continue;
  const key = f.word.toLowerCase();
  if (!entries.has(key)) entries.set(key, {});
  const e = entries.get(key);
  (e.d ??= []).push([f.word, f.phonetic, translation, f.exchange, f.tag]);
  const rank = Math.min(...[f.frq, f.bnc].map(Number).filter((n) => n > 0));
  if (rank < Infinity && /^[a-z]+$/i.test(f.word) && !(ranks.get(key) <= rank)) ranks.set(key, rank);
  for (const part of f.exchange.split("/")) {
    const [type, form] = part.split(":");
    if (FORM_TYPES.has(type) && form) forms.push([form.toLowerCase(), f.word, type]);
  }
}
for (const [form, base, type] of forms) {
  const e = entries.get(form);
  if (e?.d) continue; // 自己有词条：它的「变形」字段里有 0:原形，查词时从那里找
  const target = e ?? entries.set(form, {}).get(form);
  const b = (target.b ??= []);
  const same = b.find((x) => x[0] === base);
  if (same) same[1] += type;
  else b.push([base, type]);
}

/** 按前两个字符分组，太大的组再按下一个字符细分，直到都不超过 SPLIT_BYTES（或到了 MAX_PREFIX）；返回 { split, shards: 文件名 → 内容 } */
function shard(map, prefix) {
  const bytes = new Map([...map].map(([key, value]) => [key, Buffer.byteLength(JSON.stringify(key) + JSON.stringify(value)) + 2]));
  const split = new Set();
  for (;;) {
    const sizes = new Map();
    for (const [key, n] of bytes) {
      const name = shardName(key, split, "");
      sizes.set(name, (sizes.get(name) ?? 0) + n);
    }
    const big = [...sizes].filter(([name, n]) => n > SPLIT_BYTES && name.length < MAX_PREFIX).map(([name]) => name);
    if (!big.length) break;
    big.forEach((name) => split.add(name));
  }
  const shards = new Map();
  for (const [key, value] of map) {
    const name = shardName(key, split, prefix);
    if (!shards.has(name)) shards.set(name, {});
    shards.get(name)[key] = value;
  }
  return { split: [...split].sort(), shards };
}

// ───── WordNet 近义词 ─────

/** tar.gz 里的文本文件：文件名 → 内容（tar 格式：每个文件 512 字节的头 + 按 512 补齐的内容） */
function untar(gz) {
  const buf = gunzipSync(readFileSync(gz));
  const files = new Map();
  for (let at = 0; at + 512 <= buf.length; ) {
    const name = buf.toString("latin1", at, at + 100).replace(/\0.*$/s, "");
    if (!name) break;
    const size = parseInt(buf.toString("latin1", at + 124, at + 136).replace(/\0.*$/s, "").trim() || "0", 8);
    files.set(name, buf.toString("latin1", at + 512, at + 512 + size));
    at += 512 + Math.ceil(size / 512) * 512;
  }
  return files;
}

/**
 * 每个单词（只要单个词，不要词组）→ 近义词：同一个意思（synset）里的别的词。
 * 意思按 WordNet 语料里的使用次数排（index.sense 的 tag_cnt，一样多再按意思编号），最常用的意思的近义词在前；
 * 形容词再用「相似」链接（WordNet 的 & 指针，beautiful → pretty、lovely）指向的意思里的词补上。
 * 顺序：语料里用过的意思（次数 > 0）的近义词 → 它们的相似词 → 没用过的意思的近义词 → 它们的相似词
 * 词组里的 _ 换成空格，形容词后面的 (a) 这类标记去掉，大写开头的（人名、地名）不要
 */
function synonyms(files) {
  const text = (name) => [...files].find(([n]) => n.endsWith(`/${name}`))?.[1] ?? "";
  const clean = (w) => w.replace(/\([a-z]+\)$/, "").replaceAll("_", " ");
  // sense key 里 % 后面第一位是词性：1 名词、2 动词、3 形容词、4 副词、5 卫星形容词（在 data.adj 里）
  const FILE = { 1: "noun", 2: "verb", 3: "adj", 4: "adv", 5: "adj" };
  const members = new Map(); // "词性 偏移" → 这个意思里的词
  const similar = new Map(); // "adj 偏移" → 相似的意思 ["adj 偏移"]
  for (const pos of new Set(Object.values(FILE))) {
    for (const line of text(`data.${pos}`).split("\n")) {
      if (!line || line.startsWith(" ")) continue; // 开头是许可声明
      // 偏移 文件号 类型 词数(16进制) [词 编号]… 指针数 [符号 偏移 词性 源/目标]…
      const f = line.split(" ");
      const n = parseInt(f[3], 16);
      const id = `${pos} ${f[0]}`;
      members.set(id, Array.from({ length: n }, (_, i) => clean(f[4 + i * 2])));
      const at = 4 + n * 2;
      for (let i = 0; i < +f[at]; i++) {
        const [symbol, offset] = f.slice(at + 1 + i * 4, at + 3 + i * 4);
        if (pos === "adj" && symbol === "&") (similar.get(id) ?? similar.set(id, []).get(id)).push(`adj ${offset}`);
      }
    }
  }
  const senses = new Map(); // 单词 → [[使用次数, 意思编号, "词性 偏移"]]
  for (const line of text("index.sense").split("\n")) {
    const [key, offset, number, count] = line.split(" ");
    if (!count) continue;
    const [lemma, rest] = key.split("%");
    const word = clean(lemma);
    if (word.includes(" ")) continue;
    if (!senses.has(word)) senses.set(word, []);
    senses.get(word).push([+count, +number, `${FILE[rest[0]]} ${offset}`]);
  }
  const out = new Map();
  for (const [word, list] of senses) {
    list.sort((a, b) => b[0] - a[0] || a[1] - b[1]);
    const picked = [];
    const used = list.filter((x) => x[0] > 0).map((x) => x[2]);
    const rare = list.filter((x) => x[0] === 0).map((x) => x[2]);
    const near = (ids) => ids.flatMap((id) => similar.get(id) ?? []);
    const ids = [...used, ...near(used), ...rare, ...near(rare)];
    for (const id of ids) {
      for (const w of members.get(id) ?? []) {
        if (picked.length < SYNONYMS_MAX && w.toLowerCase() !== word && !/^[A-Z]/.test(w) && !picked.includes(w)) picked.push(w);
      }
    }
    if (picked.length) out.set(word, picked);
  }
  return out;
}

const wordnet = untar(await cached("WNdb-3.0.tar.gz", WORDNET_URL, WORDNET_SHA256));
const syn = synonyms(wordnet);

const parts = [
  ["", "index.json", shard(entries, "s-")],
  ["近义词 ", `${SYNONYM_PREFIX}index.json`, shard(syn, SYNONYM_PREFIX)],
];
rmSync(out, { recursive: true, force: true });
mkdirSync(out);
const mb = (n) => (n / 1024 / 1024).toFixed(1);
const { toc, chunks } = packShards(parts.flatMap(([, , { shards }]) => [...shards]));
const pack = openSync(join(out, PACK_FILE), "w");
for (const chunk of chunks) writeSync(pack, chunk);
closeSync(pack);
writeFileSync(join(out, TOC_FILE), JSON.stringify(toc));
for (const [label, indexName, { split, shards }] of parts) {
  const sizes = [...shards.keys()].map((name) => [name, toc[name][1]]);
  const total = sizes.reduce((sum, [, bytes]) => sum + bytes, 0);
  const biggest = sizes.reduce((a, b) => (b[1] > a[1] ? b : a), ["", 0]);
  writeFileSync(join(out, indexName), JSON.stringify({ split }));
  console.log(
    `${label}${shards.size} 片，共 ${mb(total)} MB；细分了 ${split.length} 组；最大的一片 ${biggest[0]} ${(biggest[1] / 1024).toFixed(0)} KB`,
  );
}
// WordNet 的许可要求分发时带上它的声明：在每个数据文件开头（以空格开头、带行号的那些行）
const license = [...wordnet]
  .find(([n]) => n.endsWith("/data.noun"))[1]
  .split("\n")
  .filter((l) => l.startsWith("  "))
  .map((l) => l.replace(/^\s+\d+ ?/, "").trimEnd())
  .join("\n");
if (!license.includes("Princeton University")) throw new Error("WordNet 数据文件开头没找到许可声明");
writeFileSync(join(out, "WORDNET-LICENSE.txt"), license + "\n");
// ECDICT 是 MIT 许可，分发时同样要带上它的声明（仓库里的 ECDICT-LICENSE.txt 取自上面固定的那个提交）
copyFileSync(join(here, "ECDICT-LICENSE.txt"), join(out, "ECDICT-LICENSE.txt"));
for (const [form, base] of forms) {
  const rank = ranks.get(base.toLowerCase());
  if (rank !== undefined && /^[a-z]+$/.test(form) && !(ranks.get(form) <= rank)) ranks.set(form, rank);
}
const words = [...ranks].sort((a, b) => a[1] - b[1]).map(([w]) => w);
const wordsText = JSON.stringify(words);
writeFileSync(join(out, "words.json"), wordsText);
console.log(`拼写纠正词表 ${words.length} 个词，${(Buffer.byteLength(wordsText) / 1024).toFixed(0)} KB`);
console.log(`${entries.size} 个词条键，${syn.size} 个词有近义词`);
