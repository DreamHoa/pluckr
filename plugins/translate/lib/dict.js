// 离线词典（ECDICT 拆成一片片，见 build-dict.mjs）：分片的名字、怎么存、怎么查。浏览器和 Node 测试共用，不碰 window。

import { L } from "./lang.js";

// 一组超过这么大就按下一个字符细分，最多细分到前 MAX_PREFIX 个字符（只在生成时用）
export const SPLIT_BYTES = 256 * 1024;
export const MAX_PREFIX = 10;

const norm = (c) => (c && /^[a-z0-9]$/.test(c) ? c : "_");

/**
 * 键（小写单词）在哪一片：前两个字符；这一组被细分过（在 split 里）就再加一个字符，加完的还被细分过就再加，以此类推。
 * 不是字母数字的字符（和词已经到头了）写成 _。
 * 前面固定加前缀，区分词条和近义词：
 * 词条用 s-，近义词用 y-（各自一份 index：index.json、y-index.json）
 */
export const SYNONYM_PREFIX = "y-";
export function shardName(key, split, prefix = "s-") {
  let name = norm(key[0]) + norm(key[1]);
  // split：查词时是 index.json 里的数组；生成时是 Set（几百万个词，数组太慢）
  const has = split instanceof Set ? (n) => split.has(n) : (n) => split.includes(n);
  while (has(name)) name += norm(key[name.length]);
  return prefix + name;
}

// ───── 分片怎么存 ─────
// 词条、近义词的分片首尾相接放进 dict.pack 一个文件，toc.json 记每片在哪：{ 分片名: [起点, 字节数] }。
// 不一片一个文件：那样是几千个小文件，导入、删除、杀毒软件扫描都慢。查一个词还是只读它那一片：
// 按范围读 dict.pack 的一段（基座的 plugin:// 认 Range，见 src-tauri/src/protocol.rs）。
// 两份目录（index、y-index）和常用词表（words）各是单独的小文件。
export const PACK_FILE = "dict.pack";
export const TOC_FILE = "toc.json";
const STANDALONE = ["index", SYNONYM_PREFIX + "index", "words"];

/** 生成时用：[[分片名, 内容], ...] → { toc, chunks }；chunks 是照顺序写进 dict.pack 的字节块。位置按字节算，不按字数 */
export function packShards(shards) {
  const encoder = new TextEncoder();
  const [toc, chunks] = [{}, []];
  let offset = 0;
  for (const [name, content] of shards) {
    const bytes = encoder.encode(JSON.stringify(content));
    toc[name] = [offset, bytes.length];
    chunks.push(bytes);
    offset += bytes.length;
  }
  return { toc, chunks };
}

/**
 * 查词时用：返回 load(名字)，交给 lookup 和拼写纠正；同一个名字只读一次，读不到是 null。
 * read(文件名, 范围) 由调用方给（网页里用 fetch）：范围是 [第一个字节, 最后一个字节]，不给就是整个文件；
 * 返回解析好的 JSON，读不到返回 null。
 */
export function packLoader(read) {
  const loaded = new Map();
  let toc = null;
  const get = async (name) => {
    // 位置表第一次用到词典就开始读，和目录一起读、不排在它后面
    toc ??= read(TOC_FILE);
    if (STANDALONE.includes(name)) return read(`${name}.json`);
    const at = (await toc)?.[name];
    return at ? read(PACK_FILE, [at[0], at[0] + at[1] - 1]) : null;
  };
  return (name) => {
    if (!loaded.has(name)) loaded.set(name, get(name).catch(() => null));
    return loaded.get(name);
  };
}

const FORM_LABELS = {
  p: L("过去式", "past tense"),
  d: L("过去分词", "past participle"),
  i: L("现在分词", "present participle"),
  3: L("第三人称单数", "third person singular"),
  r: L("比较级", "comparative"),
  t: L("最高级", "superlative"),
  s: L("复数", "plural"),
};

const typesText = (types) => [...types].map((t) => FORM_LABELS[t]).filter(Boolean).join(L("、", " and "));

/** ECDICT 的「变形」字段：p:went/d:gone/0:go/1:p … → { forms: [[说明, 词]], base: 原形, baseTypes: 我是原形的哪种变形 } */
export function parseExchange(exchange) {
  const out = { forms: [], base: "", baseTypes: "" };
  for (const part of (exchange || "").split("/")) {
    const [type, word] = part.split(":");
    if (!word) continue;
    if (type === "0") out.base = word;
    else if (type === "1") out.baseTypes = word;
    else if (FORM_LABELS[type]) out.forms.push([type, word]);
  }
  // 按「过去式、过去分词、现在分词……」的固定顺序显示（不用 Object.keys：数字键 3 会被排到最前）
  const order = "pdi3rts";
  out.forms.sort((a, b) => order.indexOf(a[0]) - order.indexOf(b[0]));
  out.forms = out.forms.map(([type, word]) => [FORM_LABELS[type], word]);
  return out;
}

// 词条里的考试标签（中考、高考……）不显示
function card([word, phonetic, translation, exchange], note = "") {
  return {
    word,
    phonetic,
    meanings: translation.split("\n").filter((l) => l.trim()),
    forms: parseExchange(exchange).forms,
    synonyms: [],
    note,
  };
}

/**
 * 查一个英文单词，返回要显示的词条卡片（没查到是空数组）。
 * 先放这个词自己的词条；它是别的词的变形（went 是 go 的过去式）就再放原形的词条。
 * 每张卡片带上近义词（WordNet，没有就是空数组）。
 * load(文件名) 返回那个文件的内容，没有返回 null。
 */
export async function lookup(word, load) {
  // 两份目录一起读，不一个等一个（划词自动查词时，这段时间用户在等结果）
  const [index, synIndex] = (await Promise.all([load("index"), load(SYNONYM_PREFIX + "index")])).map((i) => i ?? { split: [] });
  const get = async (w) => {
    const key = w.toLowerCase();
    return (await load(shardName(key, index.split)))?.[key] ?? null;
  };
  const own = await get(word);
  if (!own) return [];
  // 大小写完全一样的词条排前面（polish / Polish）
  const entries = [...(own.d ?? [])].sort((a, b) => (b[0] === word) - (a[0] === word));
  const cards = entries.map((e) => card(e));
  const bases = [];
  for (const e of entries) {
    const { base, baseTypes } = parseExchange(e[3]);
    if (base) bases.push([base, baseTypes]);
  }
  if (!entries.length) bases.push(...(own.b ?? []));
  const shown = new Set(entries.map((e) => e[0].toLowerCase()));
  const wanted = bases.filter(([base]) => !shown.has(base.toLowerCase()) && shown.add(base.toLowerCase()));
  // 几个原形的词条一起读，卡片照原来的顺序排
  const founds = await Promise.all(wanted.map(([base]) => get(base)));
  wanted.forEach(([base, types], i) => {
    const found = founds[i]?.d?.[0];
    if (found) cards.push(card(found, L(`${word} 是 ${base} 的${typesText(types) || "变形"}`, `${word} is the ${typesText(types) || "form"} of ${base}`)));
  });
  await Promise.all(
    cards.map(async (c) => {
      const key = c.word.toLowerCase();
      c.synonyms = (await load(shardName(key, synIndex.split, SYNONYM_PREFIX)))?.[key] ?? [];
    }),
  );
  return cards;
}
