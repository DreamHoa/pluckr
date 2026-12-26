// 翻译服务列表。每家一段、形状相同：
//   id、name：代号和显示名；on：「启用」开关的设置键（plugin.json 的 settings 里这家那一组 section 的 key）
//   request(文字, 目标语言, 设置) → { url, method, headers, body }（交给 helper.fetch；要签名的几家是 async，返回 Promise）
//     目标语言是 LANGUAGES 里的代号，各家自己换成自己的写法；原文语言一律让服务自己认（auto）
//   parse(回应 { status, text }, 设置) → 译文；失败时抛 Error，消息直接显示给用户。只管按自己的格式取，缺字段不用自己查（见下面的 checked）
//   stream() → { push(新到的一段) → 到目前为止的译文 }：能边收边显示的服务才写（现在只有 OpenAI 兼容），
//     写了就用 helper.fetchStream 发，收完仍把整段文字交给 parse
//   cut(回应) → 译文是不是没翻完就停了（到了模型的输出长度上限）：会这样停的服务才写
//   nameKey：可以加多个的服务才写（plugin.json 里它那组 section 写了 "repeat": true），是「名称」设置项的键；
//     第 n 个（n 从 2 起）的设置键是原名加 #n（如 openaiUrl#2），见 docs/plugin-format.md。展开见下面的 copiesOf
// 加一家 = 在 SERVICES 里加一段 + 在 plugin.json 里加它的设置项。浏览器和 Node 测试共用，不碰 window。
// 阿里、百度的请求格式照 Pot（https://github.com/pot-app/pot-desktop 的 src/services/translate/）。

import { hmacBase64, md5 } from "./sign.js";
import { L } from "./lang.js";

/** 译文语言（设置里「首选 / 第二译文语言」的选项，和 plugin.json 里的 options 一致）→ 各家的写法 */
export const LANGUAGES = {
  //        Google    DeepL      Azure      OpenAI 提示词         百度
  zh: { google: "zh-CN", deepl: "ZH-HANS", azure: "zh-Hans", name: "Simplified Chinese", baidu: "zh" },
  en: { google: "en", deepl: "EN-US", azure: "en", name: "English", baidu: "en" },
  ja: { google: "ja", deepl: "JA", azure: "ja", name: "Japanese", baidu: "jp" },
  ko: { google: "ko", deepl: "KO", azure: "ko", name: "Korean", baidu: "kor" },
  fr: { google: "fr", deepl: "FR", azure: "fr", name: "French", baidu: "fra" },
  de: { google: "de", deepl: "DE", azure: "de", name: "German", baidu: "de" },
  ru: { google: "ru", deepl: "RU", azure: "ru", name: "Russian", baidu: "ru" },
  es: { google: "es", deepl: "ES", azure: "es", name: "Spanish", baidu: "spa" },
};
// 阿里的写法就是 LANGUAGES 的键本身
const lang = (to, who) => LANGUAGES[to]?.[who] ?? LANGUAGES.zh[who];

const json = (res) => {
  try {
    return JSON.parse(res.text);
  } catch {
    throw new Error(L(`HTTP ${res.status}，响应不是 JSON：${res.text.slice(0, 200)}`, `HTTP ${res.status}, the response isn't JSON: ${res.text.slice(0, 200)}`));
  }
};

// 回应不是 2xx 时，从各家的错误格式里找出说明
const fail = (res, message) => {
  throw new Error(`HTTP ${res.status}${message ? L("：", ": ") + message : ""}`);
};

// 填的密钥、网址、模型名里本来就没有空白：去掉所有空白和看不见的字符（从网页上复制常带进零宽空格、换行）
const clean = (value) => (value ?? "").replace(/[\s\u200b-\u200d\u2060\ufeff]/g, "");
const need = (value, label) => {
  const v = clean(value);
  if (!v) throw new Error(L(`未填写${label}`, `${label.trim()} is empty`));
  return v;
};

/** 签名对不上时的说明：ID 对了（ID 错是另一种错），多半是密钥填错了，告诉用户现在填了几个字符、一般该是几个 */
const keyHint = (value, usual, where) =>
  L(
    `签名不匹配，密钥可能有误：当前为 ${clean(value).length} 个字符（通常为 ${usual} 个），请从${where}重新复制`,
    `Signature mismatch; the key may be incorrect: it has ${clean(value).length} characters (usually ${usual}). Copy it again from ${where}`,
  );

const post = (url, headers, body) => ({
  url,
  method: "POST",
  headers: { "Content-Type": "application/json", ...headers },
  body: JSON.stringify(body),
});

/** 回应里写的出错原因，没写就是空的：{ error: { message } }、{ error: "…" }，或者整条就是错误 { object: "error", message } */
const errorOf = (d) => {
  const e = d?.error ?? (d?.object === "error" ? d : null);
  if (!e) return "";
  return typeof e === "string" ? e : String(e.message || e.code || JSON.stringify(e).slice(0, 200));
};

/** 读 OpenAI 格式的流式回应（SSE：一行一条「data: {…}」，最后是 data: [DONE]）。每一行只解析一次，没收全的那一行留到下一段：
 *  push(新到的一段) → 到目前为止的译文；
 *  end() → { text 全部译文, error 服务中途报的错（空 = 没有）, cut 没翻完就停了（到了模型的长度上限） } */
export function sseReader() {
  let [rest, text, error, cut] = ["", "", "", false];
  const read = (line) => {
    if (!line.startsWith("data:")) return;
    let d;
    try {
      d = JSON.parse(line.slice(5));
    } catch {
      return; // [DONE]，或者连接断在一行中间
    }
    const c = d?.choices?.[0];
    text += c?.delta?.content ?? "";
    error ||= errorOf(d);
    cut ||= c?.finish_reason === "length";
  };
  return {
    push(chunk) {
      const lines = chunk.split("\n");
      lines[0] = rest + lines[0];
      rest = lines.pop();
      lines.forEach(read);
      return text;
    },
    end() {
      read(rest); // 最后一行可以没有换行
      rest = "";
      return { text, error, cut };
    },
  };
}

/** 流式回应是一行一条 data；不认 stream 的服务、出错时，仍是一整个 JSON */
const streamed = (res) => res.status === 200 && /^data:/m.test(res.text);
const readAll = (raw) => {
  const reader = sseReader();
  reader.push(raw);
  return reader.end();
};

/** 给每家的 parse 兜底：取不到译文（缺字段、是空的）时，回应里写了原因的报原因，没写的报「响应中没有译文」 */
const checked = (service) => ({
  ...service,
  parse(res, ...rest) {
    let out;
    try {
      out = service.parse(res, ...rest);
    } catch (e) {
      if (!(e instanceof TypeError)) throw e; // TypeError = 读了没有的字段
    }
    if (typeof out === "string" && out.trim()) return out;
    let d;
    try {
      d = JSON.parse(res.text);
    } catch {} // 流式回应不是一整个 JSON
    const said = errorOf(d) || (typeof d?.message === "string" && !/^(ok|success)$/i.test(d.message) && d.message);
    if (said) fail(res, said);
    throw new Error(L("响应中没有译文", "No translation in the response"));
  },
});

export const SERVICES = [
  {
    id: "deepl",
    name: "DeepL",
    on: "deeplOn",
    // 免费版密钥以 :fx 结尾，走 api-free；其余走付费版地址（照 Pot）
    request: (text, to, s) => {
      const key = need(s.deeplKey, L(" DeepL 密钥", "DeepL key"));
      const host = key.endsWith(":fx") ? "api-free.deepl.com" : "api.deepl.com";
      return post(
        `https://${host}/v2/translate`,
        { Authorization: `DeepL-Auth-Key ${key}` },
        { text: [text], target_lang: lang(to, "deepl") },
      );
    },
    parse: (res) => {
      if (res.status !== 200) {
        let message = res.text.slice(0, 200);
        try {
          message = JSON.parse(res.text).message ?? message;
        } catch {}
        // DeepL 文档里的几个常见状态码
        const known = {
          403: L("密钥错误", "Wrong key"),
          456: L("本月额度已用完", "Monthly quota used up"),
          429: L("请求过于频繁", "Too many requests"),
        }[res.status];
        fail(res, known ? L(`${known}（${message}）`, `${known} (${message})`) : message);
      }
      return json(res).translations.map((t) => t.text).join("\n");
    },
  },
  {
    id: "google",
    name: L("谷歌翻译", "Google Translate"),
    on: "googleOn",
    // Cloud Translation 基础版（v2）。密钥放请求头，不放网址里
    request: (text, to, s) =>
      post(
        "https://translation.googleapis.com/language/translate/v2",
        { "X-Goog-Api-Key": need(s.googleKey, L(" Google 密钥", "Google key")) },
        { q: text, target: lang(to, "google"), format: "text" },
      ),
    parse: (res) => {
      const d = json(res);
      if (res.status !== 200) fail(res, d?.error?.message);
      return d.data.translations.map((t) => t.translatedText).join("\n");
    },
  },
  {
    id: "azure",
    name: L("微软翻译", "Microsoft Translator"),
    on: "azureOn",
    request: (text, to, s) => {
      const headers = { "Ocp-Apim-Subscription-Key": need(s.azureKey, L(" Azure 密钥", "Azure key")) };
      // 区域资源要带区域；全球资源不带
      if (s.azureRegion?.trim()) headers["Ocp-Apim-Subscription-Region"] = s.azureRegion.trim();
      return post(
        `https://api.cognitive.microsofttranslator.com/translate?api-version=3.0&to=${lang(to, "azure")}`,
        headers,
        [{ Text: text }],
      );
    },
    parse: (res) => {
      const d = json(res);
      if (res.status !== 200) fail(res, d?.error?.message);
      return d[0].translations.map((t) => t.text).join("\n");
    },
  },
  {
    id: "alibaba",
    name: L("阿里翻译", "Alibaba Translate"),
    on: "alibabaOn",
    // 阿里云翻译通用版 TranslateGeneral，RPC 签名（HMAC-SHA1）：https://help.aliyun.com/zh/sdk/product-overview/rpc-mechanism
    // 用 POST 表单（长文字放网址里会超长），签名串的第一段相应写 POST
    request: async (text, to, s, now = new Date(), nonce = crypto.randomUUID()) => {
      const params = {
        AccessKeyId: need(s.alibabaId, L("阿里 AccessKey ID", "Alibaba AccessKey ID")),
        Action: "TranslateGeneral",
        Format: "JSON",
        FormatType: "text",
        Scene: "general",
        SignatureMethod: "HMAC-SHA1",
        SignatureNonce: nonce,
        SignatureVersion: "1.0",
        SourceLanguage: "auto",
        SourceText: text,
        TargetLanguage: to,
        Timestamp: now.toISOString().replace(/\.\d+Z$/, "Z"),
        Version: "2018-10-12",
      };
      const signature = await aliyunSignature("POST", params, need(s.alibabaSecret, L("阿里 AccessKey Secret", "Alibaba AccessKey Secret")));
      return {
        url: "https://mt.cn-hangzhou.aliyuncs.com/",
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: `${aliyunQuery(params)}&Signature=${aliyunEncode(signature)}`,
      };
    },
    parse: (res, s = {}) => {
      const d = json(res);
      // 签名不对时阿里回的说明里带着整串待签名字符串（含 AccessKey ID），不显示它
      if (d?.Code === "SignatureDoesNotMatch") fail(res, `SignatureDoesNotMatch ${keyHint(s.alibabaSecret, 30, L("阿里云控制台的 AccessKey 管理", "AccessKey management in the Alibaba Cloud console"))}`);
      if (res.status !== 200 || String(d.Code) !== "200") fail(res, d?.Message ?? d?.Code);
      return d.Data.Translated;
    },
  },
  {
    id: "baidu",
    name: L("百度翻译", "Baidu Translate"),
    on: "baiduOn",
    // 百度翻译开放平台通用文本翻译：sign = MD5(appid + 原文 + 随机数 + 密钥)。https://fanyi-api.baidu.com/doc/21
    request: (text, to, s, salt = String(Date.now())) => {
      const appid = need(s.baiduAppId, L("百度 APP ID", "Baidu APP ID"));
      const sign = md5(appid + text + salt + need(s.baiduKey, L("百度密钥", "Baidu key")));
      const form = new URLSearchParams({ q: text, from: "auto", to: lang(to, "baidu"), appid, salt, sign });
      return {
        url: "https://fanyi-api.baidu.com/api/trans/vip/translate",
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: form.toString(),
      };
    },
    parse: (res, s = {}) => {
      const d = json(res);
      // 出错时 HTTP 也是 200，看 error_code；54001 = 签名不对
      if (String(d.error_code) === "54001") fail(res, `54001 ${keyHint(s.baiduKey, 20, L("百度翻译开放平台的「开发者信息」", "Developer info on the Baidu Translate open platform"))}`);
      if (res.status !== 200 || d.error_code) fail(res, d.error_code ? `${d.error_code} ${d.error_msg ?? ""}`.trim() : "");
      return d.trans_result.map((t) => t.dst).join("\n");
    },
  },
  {
    id: "openai",
    name: L("OpenAI 兼容", "OpenAI-compatible"),
    on: "openaiOn",
    nameKey: "openaiName",
    // 网址填到 /v1 这一级（如 https://api.openai.com/v1、https://api.deepseek.com），这里补上 /chat/completions；
    // 已经填了完整的 …/chat/completions 就照用（照 Pot）
    request: (text, to, s) => {
      const base = need(s.openaiUrl, L(" OpenAI 兼容的网址", "OpenAI-compatible URL")).replace(/\/+$/, "");
      const url = base.endsWith("/chat/completions") ? base : `${base}/chat/completions`;
      const name = lang(to, "name");
      return post(
        url,
        { Authorization: `Bearer ${need(s.openaiKey, L(" OpenAI 兼容的密钥", "OpenAI-compatible key"))}` },
        {
          model: need(s.openaiModel, L(" OpenAI 兼容的模型名称", "OpenAI-compatible model")),
          messages: [
            {
              role: "system",
              content: `You are a translation engine. Translate the user's text into ${name}. Output only the translation, with no explanations or quotes.`,
            },
            { role: "user", content: text },
          ],
          stream: true,
        },
      );
    },
    stream: sseReader,
    cut: (res) => (streamed(res) ? readAll(res.text).cut : json(res)?.choices?.[0]?.finish_reason === "length"),
    parse: (res) => {
      if (streamed(res)) {
        const { text, error } = readAll(res.text);
        if (error) fail(res, error);
        return text.trim();
      }
      const d = json(res);
      if (res.status !== 200) fail(res, d?.error?.message ?? d?.message);
      return d.choices[0].message.content.trim();
    },
  },
].map(checked);

// ───── 阿里云 RPC 签名 ─────
// 编码照阿里文档：除了 A-Z a-z 0-9 - _ . ~ 都编码，空格是 %20（encodeURIComponent 不编 ! ' ( ) *，补上）
export const aliyunEncode = (s) =>
  encodeURIComponent(s).replace(/[!'()*]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
const aliyunQuery = (params) =>
  Object.keys(params)
    .sort()
    .map((k) => `${aliyunEncode(k)}=${aliyunEncode(params[k])}`)
    .join("&");
/** 签名串 = 方法 & 编码后的 / & 编码后的「排好序的参数」；密钥后面加 & 做 HMAC-SHA1，结果 base64 */
export const aliyunSignature = (method, params, secret) =>
  hmacBase64(`${secret}&`, `${method}&${aliyunEncode("/")}&${aliyunEncode(aliyunQuery(params))}`, "SHA-1");

/** 一家服务在设置里的全部副本：第一个就是它自己，其余看设置里有没有「启用」键加 #n（openaiOn#2 …），按 n 排。
 *  显示名用填的名称，没填的是「OpenAI 兼容」「OpenAI 兼容 2」；副本读自己那组设置（键去掉 #n 后交给 request / parse） */
export function copiesOf(service, settings) {
  if (!service.nameKey) return [service];
  const named = (key, fallback) => settings[key]?.trim() || fallback;
  const nums = Object.keys(settings)
    .map((k) => (k.startsWith(`${service.on}#`) ? Number(k.slice(service.on.length + 1)) : NaN))
    .filter((n) => Number.isInteger(n) && n >= 2)
    .sort((a, b) => a - b);
  const copy = (n) => {
    const tag = `#${n}`;
    const own = (s = {}) => ({
      ...s,
      ...Object.fromEntries(Object.entries(s).filter(([k]) => k.endsWith(tag)).map(([k, v]) => [k.slice(0, -tag.length), v])),
    });
    return {
      ...service,
      id: service.id + tag,
      on: service.on + tag,
      name: named(service.nameKey + tag, `${service.name} ${n}`),
      request: (text, to, s, ...rest) => service.request(text, to, own(s), ...rest),
      parse: (res, s, ...rest) => service.parse(res, own(s), ...rest),
    };
  };
  return [{ ...service, name: named(service.nameKey, service.name) }, ...nums.map(copy)];
}

/** 设置里勾了「启用」的服务（含副本），按设置里的「显示顺序」（order：服务 id 用逗号连起来）排；里面没有的（如新加的）按默认顺序跟在后面 */
export function enabledServices(settings) {
  const order = (settings.order ?? "").split(",");
  const all = SERVICES.flatMap((s) => copiesOf(s, settings));
  const rank = (s) => {
    const i = order.indexOf(s.id);
    return i < 0 ? order.length + all.indexOf(s) : i;
  };
  return all.filter((s) => settings[s.on] === "true").sort((a, b) => rank(a) - rank(b));
}
