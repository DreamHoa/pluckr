// 翻译插件的纯逻辑测试：node --test plugins/translate/test/
// 词典用手写的小样本（格式同 build-dict.mjs 的输出），不依赖生成的 dict/。

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { lookup, packLoader, packShards, parseExchange, shardName } from "../lib/dict.js";
import { createJob } from "../lib/job.js";
import { createHash } from "node:crypto";
import { aliyunSignature, enabledServices, LANGUAGES, SERVICES, sseReader } from "../lib/services.js";
import { md5 } from "../lib/sign.js";
import { marks, rankMap, suggest } from "../lib/spell.js";
import { asWord, sourceOf, targetOf } from "../lib/text.js";

test("单个英文单词：两头标点去掉，多个词不算", () => {
  assert.equal(asWord("went"), "went");
  assert.equal(asWord(" went. "), "went");
  assert.equal(asWord("“Hello,”"), "Hello");
  assert.equal(asWord("don’t"), "don't");
  assert.equal(asWord("well-known"), "well-known");
  // 干扰数据：只多一个词、带数字、中文
  assert.equal(asWord("went away"), "");
  assert.equal(asWord("abc1"), "");
  assert.equal(asWord("走"), "");
  assert.equal(asWord("--"), "");
});

test("翻译方向：中文为主翻成英文，其它翻成中文", () => {
  assert.equal(targetOf("今天天气不错"), "en");
  assert.equal(targetOf("The weather is nice"), "zh");
  assert.equal(targetOf("我用 Python 写代码"), "en");
  assert.equal(targetOf("This is a 测试"), "zh");
  assert.equal(targetOf("日本語のテキスト"), "zh");
  assert.equal(targetOf("12345"), "zh");
});

test("首选 / 第二译文语言：原文已经是首选语言才翻成第二语言", () => {
  assert.equal(sourceOf("안녕하세요"), "ko");
  assert.equal(sourceOf("Привет, мир"), "ru");
  assert.equal(sourceOf("日本語のテキスト"), "ja");
  // 首选英语：英文原文 → 第二语言（中文）；中文原文 → 英语
  assert.equal(targetOf("The weather is nice", "en", "zh"), "zh");
  assert.equal(targetOf("今天天气不错", "en", "zh"), "en");
  // 首选日语：中文 → 日语，日文 → 第二语言
  assert.equal(targetOf("今天天气不错", "ja", "en"), "ja");
  assert.equal(targetOf("日本語のテキスト", "ja", "en"), "en");
  // 干扰数据：俄文里夹几个英文字母仍算俄语
  assert.equal(targetOf("Привет, мир OK", "ru", "zh"), "zh");
});

test("分文件规则：前两个字符，细分过的加第三个", () => {
  assert.equal(shardName("went", []), "s-we");
  assert.equal(shardName("go", ["go"]), "s-go_");
  assert.equal(shardName("gone", ["go"]), "s-gon");
  // 细分过的再细分：co → con → cong；干扰数据：只细分了 co 时停在 con；词到头了补 _
  assert.equal(shardName("congress", ["co", "con"]), "s-cong");
  assert.equal(shardName("congress", ["co"]), "s-con");
  assert.equal(shardName("con", ["co", "con"]), "s-con_");
  assert.equal(shardName("congress", new Set(["co", "con"])), "s-cong", "生成时传 Set，结果一样");
  assert.equal(shardName("a", []), "s-a_");
  assert.equal(shardName("'tis", []), "s-_t");
  assert.equal(shardName("éclair", []), "s-_c");
});

test("变形字段：按固定顺序列出，认出原形", () => {
  const x = parseExchange("s:goes/i:going/p:went/d:gone/3:goes");
  assert.deepEqual(x.forms.map((f) => f[0]), ["过去式", "过去分词", "现在分词", "第三人称单数", "复数"]);
  assert.deepEqual(parseExchange("0:go/1:p"), { forms: [], base: "go", baseTypes: "p" });
  assert.deepEqual(parseExchange(""), { forms: [], base: "", baseTypes: "" });
});

// 小词典：went 有自己的词条且指向 go；gone 有自己的意思；childs 没有词条、只在 child 的变形里
const FILES = {
  index: { split: ["go"] },
  "s-go_": { go: { d: [["go", "gou", "vi. 去, 走", "p:went/d:gone", "zk gk"]] } },
  "s-gon": { gone: { d: [["gone", "gɒn", "a. 离去的\ngo的过去分词", "0:go/1:d", ""]] } },
  "s-we": { went: { d: [["went", "went", "go的过去式", "0:go/1:p", ""]] }, wentx: undefined },
  "s-ch": {
    child: { d: [["child", "tʃaild", "n. 孩子", "s:childs", ""]] },
    childs: { b: [["child", "s"]] },
  },
  "s-po": { polish: { d: [["polish", "'pɒliʃ", "v. 擦亮", "", ""], ["Polish", "'pəuliʃ", "a. 波兰的", "", ""]] } },
  // 近义词：go 有；干扰数据：gone 在另一个文件里，不该串到 go 上
  "y-index": { split: [] },
  "y-go": { go: ["travel", "move"], gone: ["departed"] },
};
const load = async (name) => FILES[name] ?? null;

test("分片打成一个文件：按位置表只读要的那一段，查出来和一片一个文件时一样", async () => {
  // 生成：目录单独放，分片（s-、y-）打进 dict.pack
  const standalone = ["index", "y-index"];
  const { toc, chunks } = packShards(Object.entries(FILES).filter(([name]) => !standalone.includes(name)));
  const pack = Buffer.concat(chunks);
  // 内容里有中文、音标：位置要按字节算。干扰数据：按字数算的话，第二片起位置就不对了
  const chars = JSON.stringify(FILES["s-go_"]).length;
  assert.equal(toc["s-go_"][0], 0);
  assert.ok(toc["s-go_"][1] > chars, "中文一个字占好几个字节");
  assert.equal(toc["s-gon"][0], toc["s-go_"][1], "一片紧接着一片");
  assert.equal(pack.length, Object.values(toc).reduce((sum, [, bytes]) => sum + bytes, 0));

  const reads = [];
  const packed = packLoader(async (file, range) => {
    reads.push(range ? `${file} ${range[0]}-${range[1]}` : file);
    if (file === "toc.json") return toc;
    if (file === "dict.pack") return JSON.parse(pack.subarray(range[0], range[1] + 1).toString("utf8"));
    return FILES[file.replace(/\.json$/, "")] ?? null;
  });
  for (const word of ["went", "gone", "go", "childs", "Polish", "wentx", "zzz"]) {
    assert.deepEqual(await lookup(word, packed), await lookup(word, load), word);
  }
  // 整个文件只读过位置表和两份目录；dict.pack 每次都带范围，同一片只读一次
  assert.deepEqual(reads.filter((r) => !r.startsWith("dict.pack ")).sort(), ["index.json", "toc.json", "y-index.json"]);
  const ranges = reads.filter((r) => r.startsWith("dict.pack "));
  assert.equal(new Set(ranges).size, ranges.length);
  assert.ok(ranges.includes(`dict.pack ${toc["s-we"][0]}-${toc["s-we"][0] + toc["s-we"][1] - 1}`), "went 那一片：止 = 起 + 字节数 - 1");
  // 位置表里没有的分片、读不到（read 抛错）都是 null
  assert.equal(await packed("s-zz"), null);
  const broken = packLoader(async () => {
    throw new Error("读不到");
  });
  assert.equal(await broken("s-we"), null);
  assert.deepEqual(await lookup("went", broken), []);
});

test("查词：变形词先放自己的词条，再放原形", async () => {
  const went = await lookup("went", load);
  assert.deepEqual(went.map((c) => c.word), ["went", "go"]);
  assert.equal(went[1].note, "went 是 go 的过去式");
  assert.ok(!("tags" in went[1]), "考试标签不显示");
  assert.deepEqual(went[1].synonyms, ["travel", "move"]);
  assert.deepEqual(went[0].synonyms, [], "went 自己没有近义词");
  assert.deepEqual(went[1].forms, [["过去式", "went"], ["过去分词", "gone"]]);

  const gone = await lookup("gone", load);
  assert.deepEqual(gone.map((c) => c.word), ["gone", "go"]);
  assert.deepEqual(gone[0].meanings, ["a. 离去的", "go的过去分词"]);

  // 原形自己：不重复放
  assert.deepEqual((await lookup("go", load)).map((c) => c.word), ["go"]);
  // 自己没词条的变形：指回原形
  const childs = await lookup("childs", load);
  assert.deepEqual(childs.map((c) => [c.word, c.note]), [["child", "childs 是 child 的复数"]]);
});

test("查词：大小写一样的排前面；查不到是空", async () => {
  assert.deepEqual((await lookup("Polish", load)).map((c) => c.word), ["Polish", "polish"]);
  assert.deepEqual((await lookup("polish", load)).map((c) => c.word), ["polish", "Polish"]);
  assert.deepEqual(await lookup("wentx", load), []);
  assert.deepEqual(await lookup("zzz", load), []);
});

const svc = (id) => SERVICES.find((s) => s.id === id);
const ok = (obj) => ({ status: 200, text: JSON.stringify(obj) });

test("只用勾了「启用」的服务，按设置里排的顺序", () => {
  const ids = (s, order) => enabledServices({ ...s, order }).map((x) => x.id);
  assert.deepEqual(ids({ openaiOn: "true", googleOn: "true", deeplOn: "false" }), ["google", "openai"]);
  // 干扰数据：填了密钥但没勾启用
  assert.deepEqual(ids({ googleKey: "k", azureOn: "" }), []);
  // 排过顺序：照排的；排序里没有的（新加的服务）跟在后面，按默认顺序
  const on = { googleOn: "true", baiduOn: "true", openaiOn: "true", deeplOn: "true" };
  assert.deepEqual(ids(on, "baidu,openai"), ["baidu", "openai", "deepl", "google"]);
  assert.deepEqual(ids(on, "gone-service,deepl"), ["deepl", "google", "baidu", "openai"]);
});

test("OpenAI 兼容加了几个：开着的副本才用，各用各的设置和名称", () => {
  const s = {
    openaiOn: "true", openaiUrl: "https://a.com/v1", openaiModel: "m1", openaiKey: "k1",
    "openaiOn#2": "true", "openaiName#2": " DeepSeek ", "openaiUrl#2": "https://api.deepseek.com", "openaiModel#2": "deepseek-chat", "openaiKey#2": "k2",
    "openaiOn#4": "true", "openaiUrl#4": "https://c.com/v1", "openaiModel#4": "m4", "openaiKey#4": "k4",
    // 干扰数据：只差开关——第 3 个填全了但关着
    "openaiOn#3": "false", "openaiUrl#3": "https://b.com/v1", "openaiModel#3": "m3", "openaiKey#3": "k3",
  };
  const list = enabledServices({ ...s, order: "openai#4" });
  assert.deepEqual(list.map((x) => [x.id, x.name]), [["openai#4", "OpenAI 兼容 4"], ["openai", "OpenAI 兼容"], ["openai#2", "DeepSeek"]]);
  // 副本发请求用自己那组：网址、模型、密钥都是 #2 的，不是第一个的
  const r = list.find((x) => x.id === "openai#2").request("hi", "zh", s);
  assert.equal(r.url, "https://api.deepseek.com/chat/completions");
  assert.equal(r.headers.Authorization, "Bearer k2");
  assert.equal(JSON.parse(r.body).model, "deepseek-chat");
  // 第一个填了名称就用名称；它的请求不受副本影响
  const first = enabledServices({ ...s, openaiName: "公司的" }).find((x) => x.id === "openai");
  assert.equal(first.name, "公司的");
  assert.equal(JSON.parse(first.request("hi", "zh", s).body).model, "m1");
  // 副本也能边收边显示、出错照常报
  assert.equal(typeof list[0].stream, "function");
  assert.throws(() => list[0].parse({ status: 401, text: '{"error":{"message":"Invalid key"}}' }, s), /Invalid key/);
});

test("Google：密钥放请求头，回包取译文，错误带说明", () => {
  const r = svc("google").request("hello", "zh", { googleKey: " k1 " });
  assert.equal(r.url, "https://translation.googleapis.com/language/translate/v2");
  assert.equal(r.headers["X-Goog-Api-Key"], "k1");
  assert.deepEqual(JSON.parse(r.body), { q: "hello", target: "zh-CN", format: "text" });
  assert.equal(JSON.parse(svc("google").request("你好", "en", { googleKey: "k" }).body).target, "en");
  assert.equal(svc("google").parse(ok({ data: { translations: [{ translatedText: "你好" }] } })), "你好");
  assert.throws(
    () => svc("google").parse({ status: 400, text: JSON.stringify({ error: { message: "API key not valid" } }) }),
    /HTTP 400：API key not valid/,
  );
  assert.throws(() => svc("google").request("x", "zh", {}), /未填写 Google 密钥/);
});

test("DeepL：:fx 密钥走免费地址，其它走付费地址", () => {
  const free = svc("deepl").request("hello", "zh", { deeplKey: "abc:fx" });
  assert.equal(free.url, "https://api-free.deepl.com/v2/translate");
  assert.equal(free.headers.Authorization, "DeepL-Auth-Key abc:fx");
  assert.deepEqual(JSON.parse(free.body), { text: ["hello"], target_lang: "ZH-HANS" });
  // 干扰数据：fx 在别处、不是结尾
  assert.equal(svc("deepl").request("hi", "en", { deeplKey: "fx:abc" }).url, "https://api.deepl.com/v2/translate");
  assert.equal(JSON.parse(svc("deepl").request("你好", "en", { deeplKey: "k" }).body).target_lang, "EN-US");
  assert.equal(svc("deepl").parse(ok({ translations: [{ text: "你好" }] })), "你好");
  assert.throws(() => svc("deepl").parse({ status: 456, text: '{"message":"Quota exceeded"}' }), /本月额度已用完/);
  assert.throws(() => svc("deepl").parse({ status: 403, text: "" }), /HTTP 403：密钥错误/);
});

test("Azure：区域填了才带，回包取译文", () => {
  const r = svc("azure").request("hello", "zh", { azureKey: "k", azureRegion: "eastasia" });
  assert.equal(r.url, "https://api.cognitive.microsofttranslator.com/translate?api-version=3.0&to=zh-Hans");
  assert.equal(r.headers["Ocp-Apim-Subscription-Region"], "eastasia");
  assert.deepEqual(JSON.parse(r.body), [{ Text: "hello" }]);
  const global = svc("azure").request("你好", "en", { azureKey: "k", azureRegion: " " });
  assert.equal("Ocp-Apim-Subscription-Region" in global.headers, false);
  assert.ok(global.url.endsWith("&to=en"));
  assert.equal(svc("azure").parse(ok([{ translations: [{ text: "你好", to: "zh-Hans" }] }])), "你好");
  assert.throws(
    () => svc("azure").parse({ status: 401, text: JSON.stringify({ error: { code: 401000, message: "bad key" } }) }),
    /HTTP 401：bad key/,
  );
});

test("OpenAI 兼容：补 /chat/completions，提示词写明目标语言", () => {
  const s = { openaiUrl: "https://api.deepseek.com/", openaiModel: "deepseek-chat", openaiKey: "sk" };
  const r = svc("openai").request("hello", "zh", s);
  assert.equal(r.url, "https://api.deepseek.com/chat/completions");
  assert.equal(r.headers.Authorization, "Bearer sk");
  const body = JSON.parse(r.body);
  assert.equal(body.model, "deepseek-chat");
  assert.match(body.messages[0].content, /Simplified Chinese/);
  assert.deepEqual(body.messages[1], { role: "user", content: "hello" });
  assert.match(JSON.parse(svc("openai").request("你好", "en", s).body).messages[0].content, /into English/);
  // 已经是完整地址就不再补
  const full = { ...s, openaiUrl: "https://x.com/v1/chat/completions" };
  assert.equal(svc("openai").request("hi", "zh", full).url, "https://x.com/v1/chat/completions");
  assert.equal(svc("openai").parse(ok({ choices: [{ message: { content: " 你好\n" } }] })), "你好");
  assert.throws(() => svc("openai").parse(ok({ choices: [] })), /没有译文/);
  assert.throws(() => svc("openai").parse({ status: 401, text: '{"error":{"message":"Invalid key"}}' }), /Invalid key/);
  assert.throws(() => svc("openai").request("x", "zh", { ...s, openaiModel: "" }), /模型名/);
  assert.throws(() => svc("openai").parse({ status: 502, text: "<html>Bad Gateway</html>" }), /不是 JSON/);
});

test("OpenAI 兼容：流式回应边收边拼，没收全的那一行先不算", () => {
  assert.equal(JSON.parse(svc("openai").request("hi", "zh", { openaiUrl: "u", openaiModel: "m", openaiKey: "k" }).body).stream, true);
  const delta = (content) => `data: ${JSON.stringify({ choices: [{ delta: { content } }] })}\n\n`;
  // 干扰数据：注释行、只带角色没有文字的第一条、推理模型的思考内容、空的 choices（有的服务最后发一条用量）都不算译文
  const full =
    ": keep-alive\n\n" +
    'data: {"choices":[{"delta":{"role":"assistant"}}]}\n\n' +
    'data: {"choices":[{"delta":{"content":null,"reasoning_content":"想一想"}}]}\n\n' +
    delta("你") +
    delta("好，") +
    delta("世界") +
    'data: {"choices":[],"usage":{"total_tokens":9}}\r\n\r\n' +
    "data: [DONE]\n\n";
  const read = (...chunks) => {
    const r = sseReader();
    for (const c of chunks) r.push(c);
    return r.end();
  };
  assert.equal(read(full).text, "你好，世界");
  // 一条 data 被切成两段：前半段到「好，」那一行的中间，只算已经完整的「你」；后半段来了才有「好，」
  const cut = full.indexOf(delta("好，")) + 20;
  const r = svc("openai").stream();
  assert.equal(r.push(full.slice(0, cut)), "你");
  assert.equal(r.push(full.slice(cut, cut + delta("好，").length)), "你好，");
  assert.equal(r.push(full.slice(cut + delta("好，").length)), "你好，世界");
  // 切在任意位置、一个字一个字地到、换行是 CRLF、最后一行没有换行：都和整段一次给的一样
  const tail = "data: [DONE]\n\n";
  for (const raw of [full, full.replace(/\r?\n/g, "\r\n"), full.slice(0, -tail.length).trimEnd() + "\n\n" + delta("！").trimEnd()]) {
    const whole = read(raw);
    assert.equal(whole.text, raw === full || raw.includes("DONE") ? "你好，世界" : "你好，世界！");
    for (let i = 0; i <= raw.length; i++) assert.deepEqual(read(raw.slice(0, i), raw.slice(i)), whole, `切在第 ${i} 个字`);
    assert.deepEqual(read(...raw), whole);
  }
  // 收完后整段交给 parse
  assert.equal(svc("openai").parse({ status: 200, text: delta(" 你好") + delta("\n") + "data: [DONE]\n\n" }), "你好");
  assert.throws(() => svc("openai").parse({ status: 200, text: "data: [DONE]\n\n" }), /没有译文/);
  // 干扰数据：出错时回的是一整个 JSON，哪怕里面有 data 字样也照 JSON 读
  assert.throws(() => svc("openai").parse({ status: 429, text: '{"error":{"message":"data: too many"}}' }), /HTTP 429：data: too many/);
});

test("OpenAI 兼容：流里报错就报出服务给的原因，不把收到的半截当译文；没翻完就停的认得出来", () => {
  const data = (x) => `data: ${JSON.stringify(x)}\n\n`;
  const delta = (content, more) => data({ choices: [{ delta: { content }, ...more }] });
  const parse = (text) => svc("openai").parse({ status: 200, text });
  const err = { error: { message: "rate limit exceeded", type: "rate_limit", code: 429 } };
  assert.throws(() => parse(delta("前半句") + data(err)), /^Error: HTTP 200：rate limit exceeded$/, "中途");
  assert.throws(() => parse(data(err)), /^Error: HTTP 200：rate limit exceeded$/, "一开始");
  assert.throws(() => parse(delta("前半句") + data(err).trimEnd()), /rate limit exceeded/, "最后一行没有换行");
  assert.throws(() => parse(delta("前半句") + data({ ...err, choices: [{ delta: { content: "" }, finish_reason: "error" }] })), /rate limit exceeded/, "和 choices 写在一起");
  assert.throws(() => parse(delta("前半句") + "event: error\n" + data({ object: "error", message: "out of memory", code: 500 })), /out of memory/, "没有包在 error 里");
  assert.throws(() => parse(delta("前半句") + data({ error: "upstream closed" })), /HTTP 200：upstream closed/, "只有一句话");
  // 干扰数据：每条都带 error: null 的服务；译文里正好有 error 字样
  assert.equal(parse(data({ error: null, choices: [{ delta: { content: '{"error":"x"}' } }] })), '{"error":"x"}');
  // 超过长度上限停下：cut = true，译文照给
  const read = (text) => {
    const r = sseReader();
    r.push(text);
    return r.end();
  };
  const cut = delta("前半") + delta("", { finish_reason: "length" }) + "data: [DONE]\n\n";
  assert.deepEqual(read(cut), { text: "前半", error: "", cut: true });
  assert.equal(parse(cut), "前半");
  // 流式、一整个 JSON 都认得出；对照只差停下的原因
  const isCut = (text) => svc("openai").cut({ status: 200, text });
  assert.equal(isCut(cut), true);
  assert.equal(isCut(cut.replace('"length"', '"stop"')), false);
  const whole = (finish_reason) => JSON.stringify({ choices: [{ message: { content: "前半" }, finish_reason }] });
  assert.equal(isCut(whole("length")), true);
  assert.equal(isCut(whole("stop")), false);
  // 干扰数据：只差停下的原因
  assert.deepEqual(read(cut.replace('"length"', '"stop"')), { text: "前半", error: "", cut: false });
});

test("回应是 200 但没有译文：说「响应中没有译文」，服务写了原因的报原因，不露出程序自己的错误", () => {
  const empty = { google: { data: {} }, azure: {}, baidu: {}, alibaba: { Code: "200" }, deepl: {}, openai: {} };
  assert.deepEqual(Object.keys(empty).sort(), SERVICES.map((s) => s.id).sort(), "每家都测到");
  for (const [id, body] of Object.entries(empty)) {
    for (const b of [body, null, [], "x"]) assert.throws(() => svc(id).parse(ok(b), {}), (e) => /没有译文|^HTTP 200/.test(e.message) && !/undefined|null|function/.test(e.message), `${id} ${JSON.stringify(b)}`);
    assert.throws(() => svc(id).parse(ok(body), {}), /^Error: 响应中没有译文$/, id);
  }
  // 有外壳、里面缺字段或是空的
  assert.throws(() => svc("google").parse(ok({ data: { translations: [{}] } })), /没有译文/);
  assert.throws(() => svc("azure").parse(ok([])), /没有译文/);
  assert.throws(() => svc("alibaba").parse(ok({ Code: "200", Message: "success", Data: {} })), /没有译文/);
  // 状态码是 200，内容却是错误说明
  assert.throws(() => svc("google").parse(ok({ error: { message: "API key expired" } })), /^Error: HTTP 200：API key expired$/);
  assert.throws(() => svc("deepl").parse(ok({ message: "Quota exceeded" })), /^Error: HTTP 200：Quota exceeded$/);
  assert.throws(() => svc("openai").parse(ok({ error: { message: "model not found" } })), /^Error: HTTP 200：model not found$/);
  // 干扰数据：正常的回应里也带着 message，不受影响
  assert.equal(svc("deepl").parse(ok({ message: "ok", translations: [{ text: "你好" }] })), "你好");
});

test("各家都认得全部译文语言（不会落到默认值）", () => {
  const google = (to) => JSON.parse(svc("google").request("x", to, { googleKey: "k" }).body).target;
  const deepl = (to) => JSON.parse(svc("deepl").request("x", to, { deeplKey: "k" }).body).target_lang;
  assert.deepEqual(["ja", "ko", "fr", "de", "ru", "es"].map(google), ["ja", "ko", "fr", "de", "ru", "es"]);
  assert.deepEqual(["ja", "es"].map(deepl), ["JA", "ES"]);
  assert.match(JSON.parse(svc("openai").request("x", "ja", { openaiUrl: "u", openaiModel: "m", openaiKey: "k" }).body).messages[0].content, /Japanese/);
});

test("MD5：标准测试串、百度文档里的签名示例", () => {
  assert.equal(md5(""), "d41d8cd98f00b204e9800998ecf8427e");
  assert.equal(md5("abc"), "900150983cd24fb0d6963f7d28e17f72");
  // 百度文档：appid=2015063000000001, q=apple, salt=1435660288, 密钥=12345678
  assert.equal(md5("2015063000000001apple143566028812345678"), "f89f9594663708c1605f3d736d01d2d4");
  // 中文（UTF-8）、跨块边界的长度，和 Node 自带的比
  for (const t of ["你好，世界", "a".repeat(55), "a".repeat(56), "汉".repeat(100)]) {
    assert.equal(md5(t), createHash("md5").update(t).digest("hex"), t.slice(0, 5));
  }
});

test("百度：表单里带签名，回包取译文，错误码带说明", () => {
  const r = svc("baidu").request("apple", "zh", { baiduAppId: "2015063000000001", baiduKey: "12345678" }, "1435660288");
  assert.equal(r.url, "https://fanyi-api.baidu.com/api/trans/vip/translate");
  const form = new URLSearchParams(r.body);
  assert.equal(form.get("sign"), "f89f9594663708c1605f3d736d01d2d4");
  assert.deepEqual([form.get("from"), form.get("to"), form.get("q")], ["auto", "zh", "apple"]);
  assert.equal(new URLSearchParams(svc("baidu").request("x", "ja", { baiduAppId: "a", baiduKey: "k" }).body).get("to"), "jp");
  assert.equal(svc("baidu").parse(ok({ trans_result: [{ src: "a", dst: "第一行" }, { src: "b", dst: "第二行" }] })), "第一行\n第二行");
  // 出错时 HTTP 也是 200
  assert.throws(() => svc("baidu").parse(ok({ error_code: "54001", error_msg: "Invalid Sign" })), /54001 签名不匹配/);
  assert.throws(() => svc("baidu").request("x", "zh", { baiduAppId: "a" }), /未填写百度密钥/);
});

test("阿里：签名和阿里云文档的示例一致，请求带上签名，回包取译文", async () => {
  // 阿里云文档「RPC 签名」示例：AccessKeySecret = testsecret，GET 请求 DescribeRegions
  const docParams = {
    Timestamp: "2016-02-23T12:46:24Z",
    Format: "XML",
    AccessKeyId: "testid",
    Action: "DescribeRegions",
    SignatureMethod: "HMAC-SHA1",
    SignatureNonce: "3ee8c1b8-83d3-44af-a94f-4e0ad82fd6cf",
    Version: "2014-05-26",
    SignatureVersion: "1.0",
  };
  assert.equal(await aliyunSignature("GET", docParams, "testsecret"), "OLeaidS1JvxuMvnyHOwuJ+uX5qY=");
  // 干扰数据：只差方法，签名就不同
  assert.notEqual(await aliyunSignature("POST", docParams, "testsecret"), "OLeaidS1JvxuMvnyHOwuJ+uX5qY=");

  const s = { alibabaId: "id1", alibabaSecret: "sec" };
  const r = await svc("alibaba").request("hello world!", "ja", s, new Date("2026-01-02T03:04:05.678Z"), "n1");
  assert.equal(r.url, "https://mt.cn-hangzhou.aliyuncs.com/");
  const form = new URLSearchParams(r.body);
  assert.deepEqual([form.get("SourceText"), form.get("TargetLanguage"), form.get("Timestamp")], ["hello world!", "ja", "2026-01-02T03:04:05Z"]);
  // 空格编成 %20、! 编成 %21（阿里的编码规则，不是表单的 +）
  assert.match(r.body, /SourceText=hello%20world%21/);
  const params = Object.fromEntries([...form].filter(([k]) => k !== "Signature"));
  assert.equal(form.get("Signature"), await aliyunSignature("POST", params, "sec"));
  assert.equal(svc("alibaba").parse(ok({ Code: "200", Data: { Translated: "こんにちは" } })), "こんにちは");
  assert.throws(
    () => svc("alibaba").parse({ status: 404, text: JSON.stringify({ Code: "InvalidAccessKeyId.NotFound", Message: "Specified access key is not found." }) }),
    /HTTP 404：Specified access key/,
  );
  await assert.rejects(svc("alibaba").request("x", "zh", { alibabaId: "a" }), /未填写阿里 AccessKey Secret/);
});

test("plugin.json 和代码对得上：每家服务有「启用」开关、在「显示顺序」里，译文语言的选项就是 LANGUAGES", () => {
  const settings = JSON.parse(readFileSync(new URL("../plugin.json", import.meta.url), "utf8")).settings;
  const sections = settings.filter((f) => f.type === "section" && f.key).map((f) => f.key);
  assert.deepEqual(sections, SERVICES.map((s) => s.on));
  // 可以加多个的：plugin.json 里写了 repeat，名称的键两边一样
  const repeats = settings.filter((f) => f.type === "section" && f.repeat).map((f) => [f.key, f.nameKey]);
  assert.deepEqual(repeats, SERVICES.filter((s) => s.nameKey).map((s) => [s.on, s.nameKey]));
  const order = settings.find((f) => f.key === "order").options;
  // 名字可以分语言写（{ zh, en }）；测试里没有 helper，代码用的是中文那份
  const zh = (v) => (typeof v === "object" ? v.zh : v);
  assert.deepEqual(order.map((o) => [o.value, zh(o.label), o.enabledBy]), SERVICES.map((s) => [s.id, s.name, s.on]));
  for (const key of ["target", "second"]) {
    assert.deepEqual(settings.find((f) => f.key === key).options.map((o) => o.value), Object.keys(LANGUAGES));
  }
});

// 常用词表的小样本：按词频排（下标就是名次）
const RANKS = rankMap(["the", "went", "receive", "relieve", "want", "government", "tomorrow", "because", "net", "python", "deceive", "west"]);
const draw = (list) => list.map((x) => (x.missing ? "‸" : x.bad ? `[${x.ch}]` : x.ch)).join("");
const show = (typed, fixed) => draw(marks(typed, fixed).typed);
const showFixed = (typed, fixed) => draw(marks(typed, fixed).fixed);

test("拼写纠正：差一处的先、按词频挑；没有才找差两处的", () => {
  assert.deepEqual(suggest("recieve", RANKS), ["receive", "relieve"]);
  assert.deepEqual(suggest("wentx", RANKS), ["went"]);
  assert.deepEqual(suggest("wnet", RANKS), ["went", "net"]);
  assert.equal(suggest("Recieve", RANKS)[0], "receive", "开头大写照样纠正");
  // 差两处（5 个字母以上才找）
  assert.deepEqual(suggest("goverrmint", RANKS), ["government"]);
  assert.deepEqual(suggest("tommorow", RANKS), ["tomorrow"]);
});

test("拼写纠正：不该纠正的不纠正", () => {
  // 3 个字母以内、带撇号连字符、全大写、中间大写、本来就是常用词、差太远
  for (const w of ["teh", "re-ceive", "RECIEVE", "iRecieve", "receive", "qzxwvq"]) assert.deepEqual(suggest(w, RANKS), [], w);
  // 4 个字母只认差一处：干扰数据 wnte 差两处才是 went，不纠正；wnet 差一处（对调），纠正
  assert.deepEqual(suggest("wnte", RANKS), []);
  assert.equal(suggest("wnet", RANKS)[0], "went");
});

test("拼写纠正：超过 25 个字母的不猜（差两处的写法太多，会卡住页面）", () => {
  const long = "electroencephalographicall"; // 26 个字母
  const ranks = rankMap([long, long.slice(0, 25), "electroencephalographically"]);
  const typo = (w) => `${w.slice(0, 4)}${w[5]}${w[4]}${w.slice(6)}`; // 对调两个字母
  assert.deepEqual(suggest(typo(long.slice(0, 25)), ranks), [long.slice(0, 25)], "25 个照猜");
  assert.deepEqual(suggest(typo(long), ranks), [], "26 个不猜");
});

test("标红：错的字母、漏字母的位置", () => {
  assert.equal(show("recieve", "receive"), "rec[i][e]ve"); // 对调
  assert.equal(show("recive", "receive"), "rec‸ive"); // 漏了
  assert.equal(show("wentx", "went"), "went[x]"); // 多了
  assert.equal(show("definately", "definitely"), "defin[a]tely"); // 换了
  assert.equal(show("tommorow", "tomorrow"), "to[m]mo‸row"); // 多一个、漏一个，不标成两个都换了
  assert.equal(show("Recieve", "receive"), "Rec[i][e]ve", "保留原词的大小写");
});

test("标红：纠正后的词里改过、补上的字母", () => {
  assert.equal(showFixed("recieve", "receive"), "rec[e][i]ve"); // 对调
  assert.equal(showFixed("recive", "receive"), "rec[e]ive"); // 补上的
  assert.equal(showFixed("wentx", "went"), "went"); // 只是多了，纠正后的词里没有要标的
  assert.equal(showFixed("definately", "definitely"), "defin[i]tely"); // 换了
  assert.equal(showFixed("tommorow", "tomorrow"), "tomo[r]row"); // 和原词里 ‸ 的位置对得上
});

test("密钥里的空白和看不见的字符去掉；签名对不上时说清现在填了几个字符", () => {
  // 复制时带进来的换行、零宽空格
  const form = new URLSearchParams(svc("baidu").request("apple", "zh", { baiduAppId: " 2015063000000001\n", baiduKey: "1234\u200b5678 " }, "1435660288").body);
  assert.equal(form.get("sign"), "f89f9594663708c1605f3d736d01d2d4");
  assert.throws(() => svc("baidu").parse(ok({ error_code: "54001", error_msg: "Invalid Sign" }), { baiduKey: "12345678" }), /当前为 8 个字符（通常为 20 个）/);
  // 阿里：不显示回包里带 AccessKey ID 的那串
  const ali = { status: 400, text: JSON.stringify({ Code: "SignatureDoesNotMatch", Message: "server string to sign is:POST&AccessKeyId%3DLTAIsecretid" }) };
  assert.throws(() => svc("alibaba").parse(ali, { alibabaSecret: "s".repeat(30) }), (e) => /30 个字符/.test(e.message) && !e.message.includes("LTAI"));
  // 干扰数据：别的错误照旧显示服务回的说明
  assert.throws(() => svc("baidu").parse(ok({ error_code: "52003", error_msg: "UNAUTHORIZED USER" }), {}), /52003 UNAUTHORIZED USER/);
});

test("同一段文字每家只问一次：来回切、还没回来时再问都不重发；出错的再问才重发", async () => {
  const sent = [];
  let broken = true;
  const send = async (s) => {
    sent.push(s.id);
    if (s.id === "c" && broken) throw new Error("网络不通");
    return { out: `${s.id} 的译文` };
  };
  const [a, b, c] = ["a", "b", "c"].map((id) => ({ id }));
  const job = createJob("hello", send);
  // A 还没回来就再问一次：等的是同一个请求
  const [first, again] = await Promise.all([job.ask(a), job.ask(a)]);
  assert.deepEqual([first, again], [{ out: "a 的译文" }, { out: "a 的译文" }]);
  assert.deepEqual(sent, ["a"]);
  // A → B → A
  assert.deepEqual(await job.ask(b), { out: "b 的译文" });
  assert.deepEqual(await job.ask(a), { out: "a 的译文" });
  assert.deepEqual(sent, ["a", "b"]);
  assert.deepEqual(job.results, { a: { out: "a 的译文" }, b: { out: "b 的译文" } });
  // 干扰数据：出错的那家不记，再问就重发
  assert.deepEqual(await job.ask(c), { error: "网络不通" });
  broken = false;
  assert.deepEqual(await job.ask(c), { out: "c 的译文" });
  assert.deepEqual(sent, ["a", "b", "c", "c"]);
});

test("边收边出的服务：中途的译文记在 partial 里并通知 onPartial，翻完就清掉", async () => {
  let finish;
  const job = createJob("hello", (s, progress) => {
    progress("你");
    progress("你好");
    return new Promise((resolve) => (finish = resolve));
  });
  const seen = [];
  job.onPartial = (id, text) => seen.push([id, text]);
  const asked = job.ask({ id: "a" });
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(seen, [["a", "你"], ["a", "你好"]]);
  // 干扰数据：没在翻的那家没有中途结果
  assert.deepEqual(job.partial, { a: "你好" });
  finish({ out: "你好，世界", cut: true });
  assert.deepEqual(await asked, { out: "你好，世界", cut: true });
  assert.deepEqual(job.partial, {});
});

test("带过来的已翻好的结果不再发请求，没带的照常发", async () => {
  const sent = [];
  const job = createJob("hello", async (s) => (sent.push(s.id), { out: "新翻的" }), { a: { out: "带来的" } });
  assert.deepEqual(await job.ask({ id: "a" }), { out: "带来的" });
  assert.deepEqual(await job.ask({ id: "b" }), { out: "新翻的" });
  assert.deepEqual(sent, ["b"]);
});

test("界面是英文时（helper.lang = en），给用户看的报错用英文", () => {
  globalThis.helper = { lang: "en" };
  try {
    assert.throws(() => svc("google").request("x", "zh", {}), /^Error: Google key is empty$/);
    assert.throws(() => svc("deepl").parse({ status: 403, text: "" }), /HTTP 403: Wrong key/);
  } finally {
    delete globalThis.helper;
  }
  // 干扰数据：没有 helper（中文）时还是中文
  assert.throws(() => svc("google").request("x", "zh", {}), /未填写 Google 密钥/);
});
