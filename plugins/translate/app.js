// 翻译插件的页面。两个功能：
// - dict = 查词典：只认单个英文单词（默认划词自动运行）。只查离线词典（不做在线词典）；
//   查不到先猜是不是拼错了（lib/spell.js），猜得出就显示纠正后的词条、错的字母标红；猜不出时，只有开了「划词后自动翻译」才交给翻译服务。
// - translate = 翻译：什么文字都收（默认点了才翻），一律交给翻译服务，不先查词典。按设置里排的顺序；
//   设置里的「显示方式」：全部列出 = 开着几家就同时问几家，每家一块；
//   一次一家 = 服务排成一排卡片，只问选中的那家（默认排第一的），点别的卡片才问那家，同一段文字每家只问一次。
// 本插件不存任何翻译内容；发出去的只有要翻的文字和目标语言，只发给设置里勾了「启用」的服务。

import { lookup, packLoader } from "./lib/dict.js";
import { createJob } from "./lib/job.js";
import { enabledServices } from "./lib/services.js";
import { marks, rankMap, suggest } from "./lib/spell.js";
import { asWord, targetOf } from "./lib/text.js";
import { L } from "./lib/lang.js";

const $ = (id) => document.getElementById(id);
const results = $("results");
const input = $("text");
const tabs = $("tabs");

// 页面上写死的几处字（index.html 里留空），按界面语言填
input.placeholder = L("输入要翻译的文字", "Type text to translate");
$("to-label").textContent = L("译成", "To");
$("to").options[0].textContent = L("自动", "Auto");

// 词典数据（dict/，怎么存见 lib/dict.js）：同一次打开里读过的不再读（面板一藏，整个页面卸掉，这些也就释放了）
const load = packLoader(async (file, range) => {
  const r = await fetch(`dict/${file}`, range ? { headers: { Range: `bytes=${range[0]}-${range[1]}` } } : undefined);
  // 要的是一段、回的却是整个文件（200 不是 206）：基座太旧，不认按范围读。不要这份回应，当作读不到
  if (!r.ok || (range && r.status !== 206)) {
    r.body?.cancel();
    return null;
  }
  return r.json();
});

// 每翻一次加一：用户又改了文字重翻时，旧的回应回来了也不显示
let seq = 0;

// 这一页现在是哪个功能：自己输入文字后按 Enter 也照它来
let mode = "translate";
// 在哪里打开的（onEnter 的 where）：复制后关闭面板时，独立窗口里是关窗口，别处是收起面板
let where = "panel";
// 插件设置（默认值写在 plugin.json，getSettings 已补上）。每次翻译前重读：设置窗口里改了，下一次就用新的
let settings = {};
async function loadSettings() {
  settings = await helper.getSettings();
  // 字号：正文用它，标题、小字按比例跟着变（index.html 里用 --fs 算）
  const px = Number(settings.fontSize);
  if (px > 0) document.documentElement.style.setProperty("--fs", `${px}px`);
  return settings;
}
// known：分离成独立窗口时从面板带过来的、已经翻好的结果（见 helper.onDetach），这几家不再发请求
const run = async (text, collapse = false, known = {}) => {
  await loadSettings();
  return mode === "dict" ? lookupWord(text, collapse) : translate(text, known);
};

// 这一次翻译（lib/job.js）：哪段文字、各家已经翻好的结果、正翻到一半的 { text, results: { 服务 id: { out, cut } }, partial, ask }
let job = null;
// 「一次一家」里选中的是哪家（服务 id）。点卡片时存进 helper.db（键 picked），下次打开还是它；
// 没选过、或那家关掉了，就是排第一的
let picked = "";
// 翻译页里「译成」选的语言（lib/services.js 的 LANGUAGES 的键）；空 = 自动，照设置里的首选 / 第二译文语言。只管这一次打开，不存
let toPick = "";
// 现在显示的是哪段文字的结果（查词典、翻译都记；用户可能在输入框里改过，和打开时带来的文字不一定一样）
let shown = "";
// 分离成独立窗口时交给基座带过去的：{ input 输入框里现在的字, text 正显示着结果的那段文字, results 它已经翻好的结果 }。
// 窗口里照原样摆回去，翻好的不再发一遍（只在内存里传，本插件不存翻译内容）；查词典是本机查，到窗口里重查就行
helper.onDetach(() => ({
  input: input.value,
  text: shown,
  results: mode === "translate" && job?.text === shown ? job.results : {},
}));

// 自动运行区、查词典（fit 排法，见 index.html）：内容变高变矮，插件区跟着变。行高带小数，向上取整（scrollHeight 会四舍五入，
// 少一点就多出滚动条）；高度上限写在样式里。翻译页（fill 排法）高度固定，不量
const fit = new ResizeObserver(() => helper.setHeight(Math.ceil(document.body.getBoundingClientRect().height)));

helper.onEnter(async ({ code, text, type, where: w, state }) => {
  const opened = code === "dict" ? "dict" : "translate";
  // 独立窗口开着时换了另一个功能打开：输入框里的字留着，那个功能的结果收掉
  if (opened !== mode) {
    ++seq;
    job = null;
    shown = "";
    results.replaceChildren();
    tabs.hidden = true;
  }
  mode = opened;
  where = w;
  const saved = helper.db.get("picked");
  const fill = mode === "translate" && where !== "auto";
  document.body.className = fill ? "fill" : "fit";
  fill ? fit.disconnect() : fit.observe(document.body);
  // 分离成独立窗口后重新打开的（state，见上面的 onDetach）：照分离前的来，不看打开面板时带的文字。
  // 搜索框里打关键字打开的（type = keyword），打的字是关键字不是要翻的文字
  const t = state ? state.text || "" : type === "keyword" ? "" : (text || "").trim();
  // 自动运行区只显示结果；面板、独立窗口里都带输入框：划词打开的把文字填进去，想改可以改了再翻
  if (where !== "auto") {
    await loadSettings();
    $("input").hidden = false;
    $("enter-hint").textContent =
      settings.trigger === "input" ? L("停止输入后翻译", "Translates when typing stops") : L("Enter 翻译", "Press Enter to translate");
    input.focus();
    // 独立窗口开着时再打开、没带新的文字：输入框里的字和译文都不动
    const typed = state ? (state.input ?? t) : t || input.value;
    if (typed !== input.value) {
      input.value = typed;
      input.setSelectionRange(typed.length, typed.length);
    }
    showCount();
  }
  picked = (await saved) || picked;
  if (t) run(t, where === "auto", state?.results ?? {});
  // 还没有要翻的文字：「一次一家」先把卡片摆出来
  else if (mode === "translate" && !job) showTabs();
});

// 「译成」的选项：语言名只在 plugin.json 的「译成」设置项里写了一份（{ zh, en }），从那里读
fetch("plugin.json")
  .then((r) => r.json())
  .then((m) => {
    const languages = m.settings.find((f) => f.key === "target").options;
    $("to").append(...languages.map((o) => el("option", { value: o.value }, L(o.label.zh, o.label.en))));
  });
// 换了「译成」：输入框里有文字就马上按新的语言重翻
$("to").addEventListener("change", (e) => {
  toPick = e.target.value;
  clearTimeout(typing);
  if (input.value.trim()) run(input.value.trim());
});

// 输入框右下角的字数（翻译页才显示）
function showCount() {
  const n = [...input.value].length;
  $("count").textContent = L(`${n} 字`, n === 1 ? "1 char" : `${n} chars`);
}

input.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    clearTimeout(typing);
    if (input.value.trim()) run(input.value.trim());
  }
});

// 触发方式「输入文字时」：停下打字 0.3 秒就翻（输入法还在拼字时不算）。每次只发最后停下时的整段文字；
// 不做「每打一个字就发」：每个字母都发一次请求，额度用得快，回来的先后还会乱
const TYPING_PAUSE = 300;
let typing;
input.addEventListener("input", (e) => {
  showCount();
  clearTimeout(typing);
  if (settings.trigger !== "input" || e.isComposing) return;
  typing = setTimeout(() => input.value.trim() && run(input.value.trim()), TYPING_PAUSE);
});
input.addEventListener("compositionend", () => input.dispatchEvent(new Event("input")));

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "onclick") node.onclick = v;
    else node.setAttribute(k, v);
  }
  node.append(...children.filter((c) => c !== null && c !== undefined && c !== ""));
  return node;
}

// 复制：默认只复制、面板留着（要收起点别处就行）。
// 只有翻译结果的复制按钮照设置里的「复制按钮」走（选了「复制后关闭面板」就收起面板，独立窗口里是关掉窗口）；词典、拼写纠正的复制不受它管
function copyButton(text, id, followSetting) {
  const close = () => settings.copyAction === "hide" && (where === "window" ? helper.outPlugin() : helper.hideMainWindow());
  return helper.copyButton(text, { id, onCopied: followSetting ? close : undefined });
}

// 贴回：把译文贴进唤起面板前的那个窗口（那里选中着原文就是替换它），面板收起。独立窗口里没有「原来的窗口」，不给这个按钮
const pasteButton = (text, id) =>
  where === "window"
    ? null
    : el("button", { id, title: L("粘贴到原窗口", "Paste into the previous window"), onclick: () => helper.pasteText(text) }, L("贴回", "Paste back"));

// 单词发音：用 Windows 自带的朗读（网页的 speechSynthesis），不联网、不发任何东西
function speakButton(word) {
  if (!("speechSynthesis" in window)) return null;
  const speak = () => {
    const u = new SpeechSynthesisUtterance(word);
    u.lang = "en-US";
    speechSynthesis.cancel();
    speechSynthesis.speak(u);
  };
  return el("button", { title: L(`朗读「${word}」`, `Say "${word}"`), onclick: speak }, L("发音", "Listen"));
}

// 变形词、近义词：点了就查这个词（自己输入文字的那种打开方式，输入框里也换成它）。cls：word = 像链接，chip = 小标签
const wordLink = (w, cls = "word") =>
  el("button", { id: `word-${w}`, class: cls, title: L(`查询「${w}」`, `Look up "${w}"`), onclick: () => lookupWord((input.value = w)) }, w);

/** 变形：「过去式 went」「过去分词 gone」一组一组用间距隔开（不用「·」），词能点 */
function formsLine(forms) {
  const line = el("div", { class: "forms" });
  for (const [label, w] of forms) line.append(el("span", {}, `${label} `, wordLink(w)));
  return line;
}

/** 拼写纠正那一行：「recieve → receive」，两边不一样的字母都标红（原词里漏字母的地方一个红色 ‸）；纠正后的词点一下就复制 */
function showFix(typed, fixed) {
  const m = marks(typed, fixed);
  const letters = (list) =>
    list.map((x) => (x.missing ? el("span", { class: "bad", title: L("此处缺少字母", "Missing letter") }, "‸") : x.bad ? el("span", { class: "bad" }, x.ch) : x.ch));
  const word = el("span", { class: "typed" }, ...letters(m.typed));
  const right = el("button", { class: "fixed" }, ...letters(m.fixed));
  helper.copyOnClick(right, fixed);
  results.append(el("div", { class: "fix" }, L("拼写纠正", "Corrected"), word, "→", right));
}

// 常用词表的名次（拼写纠正用）：只在查不到词时才读，同一次打开里只读一次
let ranks = null;
async function guess(word) {
  if (!ranks) {
    const words = await load("words");
    if (!words) return [];
    ranks = rankMap(words);
  }
  return suggest(word, ranks);
}

function showCards(cards) {
  for (const [i, c] of cards.entries()) {
    results.append(
      el(
        "div",
        { class: "block dict" },
        el(
          "div",
          { class: "head" },
          el("b", {}, c.word),
          c.phonetic ? el("span", { class: "phonetic" }, `/${c.phonetic}/`) : null,
          el("span", { class: "actions" }, speakButton(c.word), copyButton(c.meanings.join("\n"), `copy-dict-${i}`)),
        ),
        c.note ? el("div", { class: "note" }, c.note) : null,
        el("div", { class: "out" }, c.meanings.join("\n")),
        c.forms.length ? formsLine(c.forms) : null,
        // 近义词：一个个小标签，能点
        c.synonyms.length
          ? el("div", { class: "chips" }, el("span", {}, L("近义词", "Synonyms")), ...c.synonyms.map((w) => wordLink(w, "chip")))
          : null,
      ),
    );
  }
}

/** 一家服务一块：先显示「翻译中…」，回来了换成译文或错误；能边收边出的服务中途先显示收到的部分（partial）。node = 这一块本身。
 *  bar = 复制按钮放哪：不给就放在这一块自己的标题行（服务名右边）；「一次一家」给的是卡片那一行，块里只有译文 */
function serviceBlock(id, name, bar) {
  const body = el("div", { class: "pending" }, L("翻译中…", "Translating…"));
  const actions = el("span", { class: "actions" });
  const block = el("div", { class: "block" }, bar ? null : el("div", { class: "head" }, el("span", { class: "name" }, name), actions), body);
  bar?.append(actions);
  results.append(block);
  return {
    node: block,
    partial(text) {
      if (!text.trim()) return;
      body.className = "out";
      body.textContent = text.trimStart();
    },
    done(text, cut) {
      body.className = "out";
      body.textContent = text;
      if (cut) block.append(el("div", { class: "cut" }, L("译文不完整：已达到模型的输出长度上限", "Translation incomplete: the model's output limit was reached")));
      actions.append(...[pasteButton(text, `paste-${id}`), copyButton(text, `copy-${id}`, true)].filter(Boolean));
    },
    fail(message) {
      body.className = "error";
      body.textContent = message;
    },
  };
}

/** 查词典：只查离线词典。查不到：划词自动运行时（collapse）收起结果区，面板变回普通的选中文字面板；
 *  自己点开的给一句提示。开了「划词后自动翻译」时，划词查不到的交给翻译服务 */
async function lookupWord(text, collapse = false) {
  const my = ++seq;
  shown = text;
  results.replaceChildren();
  const word = asWord(text);
  let cards = word ? await lookup(word, load) : [];
  // 查不到：猜是不是拼错了，猜得出就查最可能的那个，其它的放在下面「还可能是」
  const guesses = word && !cards.length ? await guess(word) : [];
  if (guesses.length) cards = await lookup(guesses[0], load);
  if (my !== seq) return;
  if (cards.length) {
    if (guesses.length) showFix(word, guesses[0]);
    showCards(cards);
    if (guesses.length > 1) {
      results.append(el("div", { class: "chips" }, el("span", {}, L("还可能是", "Or maybe")), ...guesses.slice(1).map((w) => wordLink(w, "chip"))));
    }
    return;
  }
  // 用户开了「划词后自动翻译」：词典里没有的词也交给翻译服务
  if (collapse) return settings.autoTranslate === "true" ? translate(text) : helper.outPlugin();
  results.append(el("div", { class: "hint" }, word ? L(`词典中未找到「${word}」`, `"${word}" isn't in the dictionary`) : L("词典仅支持查询单个英文单词", "The dictionary only looks up single English words")));
}

/** 翻译：交给设置里开着的翻译服务。known = 已经翻好的（分离成独立窗口时带过来的），这几家不再发请求 */
function translate(text, known = {}) {
  ++seq;
  shown = text;
  const used = settings;
  const to = toPick || targetOf(text, used.target, used.second);
  job = createJob(
    text,
    async (s, progress) => {
      const req = await s.request(text, to, used);
      const result = (res) => ({ out: s.parse(res, used), ...(s.cut?.(res) && { cut: true }) });
      if (!s.stream) return result(await helper.fetch(req.url, req));
      // 能边收边出的服务（OpenAI 兼容）：收到多少先显示多少，收完把整段照常交给 parse
      let raw = "";
      const reader = s.stream();
      const res = await helper.fetchStream(req.url, req, (chunk) => {
        raw += chunk;
        progress(reader.push(chunk));
      });
      return result({ ...res, text: raw });
    },
    known,
  );
  showResults();
}

/** 「一次一家」的那排卡片（「全部列出」、自动运行区里不显示）。返回现在该显示结果的服务：
 *  全部列出 = 开着的每一家，一次一家 = 选中的那家；自动运行区（划词后自动翻译）只用一家：一次一家时是选中的那家，否则排第一的 */
function showTabs() {
  const services = enabledServices(settings);
  const one = settings.layout === "tabs";
  if (!services.some((s) => s.id === picked)) picked = services[0]?.id ?? "";
  tabs.hidden = !one || where === "auto" || !services.length;
  tabs.replaceChildren(
    ...(one ? services : []).map((s) => el("button", { id: `tab-${s.id}`, class: s.id === picked ? "on" : "", onclick: () => pick(s.id) }, s.name)),
  );
  if (one) return services.filter((s) => s.id === picked);
  return where === "auto" ? services.slice(0, 1) : services;
}

/** 点卡片换一家。输入框里还是正显示着结果的那段文字：只把这家的结果摆出来（翻过的不再发请求，出错的重试）；
 *  文字改过还没翻：用这家翻新的文字；输入框空了：只换选中的卡片，不把已经删掉的文字再发出去 */
function pick(id) {
  picked = id;
  helper.db.set("picked", id);
  clearTimeout(typing);
  const text = input.value.trim();
  if (text && text !== job?.text) return run(text);
  if (!text) {
    job = null;
    shown = "";
  }
  showResults();
}

/** 把这一次翻译的结果摆出来，按设置里排的顺序一家一块（结果从 job 拿，翻过的不重发） */
function showResults() {
  const services = showTabs();
  results.replaceChildren();
  if (!job) return;
  if (!services.length) {
    results.append(
      el(
        "div",
        { class: "hint" },
        L("未启用翻译服务。请点击右上角的设置按钮，启用服务并填写密钥。", "No translation service is turned on. Click Settings at the top right, turn on a service and enter its key."),
      ),
    );
    return;
  }
  const blocks = {};
  for (const s of services) {
    // 卡片上已经有服务名，块里不再写一遍，复制按钮也放到卡片那一行
    const block = (blocks[s.id] = serviceBlock(s.id, s.name, tabs.hidden ? null : tabs));
    // 这家正翻到一半（换卡片又换回来）：先把已经收到的显示出来
    if (job.partial[s.id]) block.partial(job.partial[s.id]);
    // 回来时这一块已经不在页面上（又翻了别的文字、换了卡片）就不管
    job.ask(s).then((r) => block.node.isConnected && ("out" in r ? block.done(r.out, r.cut) : block.fail(r.error)));
  }
  job.onPartial = (id, text) => blocks[id]?.node.isConnected && blocks[id].partial(text);
}
