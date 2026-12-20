// 搜索引擎列表：存在插件的 db（键 engines），没存过用 DEFAULTS。
// 每个用着的引擎是插件的一个功能（setFeatures），本软件据此在文字面板、搜索框里列出「xx 搜索」，不用运行插件就能匹配。
// DEFAULTS 和 plugin.json 里的 features 要对得上：没改过列表时，本软件用的是 plugin.json 里那份。
// 网址里的 %s 换成要搜的字（和浏览器「自定义搜索引擎」的写法一样，可以直接从浏览器设置里复制）。
// 界面文字按 helper.lang（本软件的界面语言）挑中文或英文；交给本软件的功能名两种都写，换了语言不用重存
export const DEFAULTS = [
  { code: "google", name: "Google", url: "https://www.google.com/search?q=%s", on: true },
  { code: "bing", name: "Bing", url: "https://www.bing.com/search?q=%s", on: true },
  { code: "yandex", name: "Yandex", url: "https://yandex.com/search/?text=%s", on: true },
  { code: "duckduckgo", name: "DuckDuckGo", url: "https://duckduckgo.com/?q=%s", on: true },
];

// 选中的文字、搜索框里的字最多这么多字才列出引擎（太长的不像是要搜的）
export const MAX_LENGTH = 500;

export const L = (zh, en) => (helper.lang === "en" ? en : zh);

export async function loadEngines() {
  const saved = await helper.db.get("engines");
  return Array.isArray(saved) ? saved : DEFAULTS.map((e) => ({ ...e }));
}

// 存列表，并把用着的引擎交给本软件当功能
export async function saveEngines(list) {
  await helper.db.set("engines", list);
  await helper.setFeatures(
    list
      .filter((e) => e.on)
      .map((e) => ({
        code: e.code,
        explain: { zh: `${e.name} 搜索`, en: `Search ${e.name}` },
        mainHide: true,
        cmds: [e.name, { type: "over", label: { zh: `${e.name} 搜索`, en: e.name }, maxLength: MAX_LENGTH }],
      })),
  );
}

// 名字、网址对不对；对了返回 null，否则返回要提示的话
export function problemOf(e) {
  if (!e.name.trim()) return L("请输入名称", "Enter a name");
  if (!/^https?:\/\//i.test(e.url)) return L("网址须以 http:// 或 https:// 开头", "The URL must start with http:// or https://");
  if (!e.url.includes("%s")) return L("网址中须包含 %s", "The URL needs %s");
  return null;
}

// 要打开的网址：有字就搜，没字（从我的面板、快捷键打开，或在搜索框里只打了引擎名）就打开引擎首页
export function urlFor(engine, text) {
  const q = text.trim();
  return q ? engine.url.replaceAll("%s", encodeURIComponent(q)) : new URL(engine.url.replaceAll("%s", "")).origin;
}
