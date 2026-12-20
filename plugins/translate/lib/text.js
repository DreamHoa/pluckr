// 看选中的文字是什么：是不是单个英文单词、该翻成哪种语言。全在本机判断，不联网。

// 单词两头常带着的标点（选中时顺手带上的句号、引号、括号）
const EDGE = /^[\s"'“”‘’()（）[\]{}<>《》.,;:!?。，；：！？、…-]+|[\s"'“”‘’()（）[\]{}<>《》.,;:!?。，；：！？、…-]+$/g;

/** 单个英文单词（允许 don't、well-known 这种中间带撇号、连字符的）就返回去掉两头标点的词，否则返回 "" */
export function asWord(text) {
  const w = text.replace(EDGE, "");
  return /^[A-Za-z]+(?:['’-][A-Za-z]+)*$/.test(w) ? w.replaceAll("’", "'") : "";
}

/** 原文大概是什么语言（只按文字种类猜，不联网）：假名 → 日语，韩文 → 韩语，汉字为主 → 中文，西里尔字母为主 → 俄语，其它 → 英语。
 *  拉丁字母的几种语言（英、法、德、西）分不出来，一律当英语 */
export function sourceOf(text) {
  if (/[\p{Script=Hiragana}\p{Script=Katakana}]/u.test(text)) return "ja";
  if (/\p{Script=Hangul}/u.test(text)) return "ko";
  const count = (re) => (text.match(re) ?? []).length;
  const latin = count(/[A-Za-z]/g);
  const han = count(/\p{Script=Han}/gu);
  // 一个汉字顶两个字母：「我用 Python 写代码」算中文，「This is a 测试」算英文
  if (han > 0 && han * 2 >= latin) return "zh";
  if (count(/\p{Script=Cyrillic}/gu) > latin) return "ru";
  return "en";
}

/** 翻成哪种语言（照 Pot）：原文不是首选语言就翻成首选语言，已经是了就翻成第二语言。默认首选中文、第二英语 */
export function targetOf(text, first = "zh", second = "en") {
  return sourceOf(text) === first ? second : first;
}
