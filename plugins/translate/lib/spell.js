// 拼写纠正：离线词典查不到的英文单词，猜用户想打的词。照 Norvig 的做法（https://norvig.com/spell-correct.html）：
// 先找差一处（删、换、加一个字母，或相邻两个字母对调）的常用词，没有再找差两处的，按词频挑最常用的。
// 常用词表 = build-dict.mjs 生成的 dict/words.json（按词频排好的数组，名次就是下标），只在查不到词时才读。
// 浏览器和 Node 测试共用，不碰 window。

const LETTERS = "abcdefghijklmnopqrstuvwxyz";

/** 差一处的所有写法（Norvig 的 edits1） */
function edits1(w) {
  const out = new Set();
  for (let i = 0; i <= w.length; i++) {
    const [a, b] = [w.slice(0, i), w.slice(i)];
    if (b) out.add(a + b.slice(1));
    if (b.length > 1) out.add(a + b[1] + b[0] + b.slice(2));
    for (const c of LETTERS) {
      if (b) out.add(a + c + b.slice(1));
      out.add(a + c + b);
    }
  }
  out.delete(w);
  return out;
}

/** 常用词表（数组）→ 查名次用的 Map */
export const rankMap = (words) => new Map(words.map((w, i) => [w, i]));

/**
 * 猜用户想打的词，最可能的在前（最多 limit 个）；不纠正的返回空数组。
 * 不纠正（防误纠，采用的默认）：3 个字母以内；带撇号、连字符的；全大写（缩写）和中间有大写的（iPhone）。
 * 4 个字母的只认差一处；5 个字母以上差一处的没有，才找差两处的。
 * 超过 25 个字母的也不猜：差两处的写法按长度的平方增加，45 个字母要算一秒左右，会卡住页面；常用词没有这么长的。
 */
export function suggest(word, ranks, limit = 4) {
  if (word.length <= 3 || word.length > 25 || !/^[A-Za-z]+$/.test(word) || /[A-Z]/.test(word.slice(1))) return [];
  const w = word.toLowerCase();
  if (ranks.has(w)) return [];
  const byRank = (set) => [...set].sort((a, b) => ranks.get(a) - ranks.get(b)).slice(0, limit);
  const one = edits1(w);
  const found = new Set([...one].filter((e) => ranks.has(e)));
  if (found.size || w.length < 5) return byRank(found);
  for (const e of one) for (const e2 of edits1(e)) if (ranks.has(e2) && e2 !== w) found.add(e2);
  return byRank(found);
}

/**
 * 两边哪些字母不一样：按编辑距离（相邻对调算一处）对齐原词和纠正后的词。
 * 返回 { typed, fixed }：typed 是原词的每个字母 [{ ch, bad }]，漏了字母的地方插一个 { missing: true }（显示成红色 ‸）；
 * fixed 是纠正后的词的每个字母 [{ ch, bad }]，bad = 改过、补上的字母
 */
export function marks(typed, fixed) {
  const a = typed.toLowerCase();
  const b = fixed.toLowerCase();
  const [n, m] = [a.length, b.length];
  const d = Array.from({ length: n + 1 }, (_, i) => Array.from({ length: m + 1 }, (_, j) => (i ? (j ? 0 : i) : j)));
  for (let i = 1; i <= n; i++) {
    for (let j = 1; j <= m; j++) {
      d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) d[i][j] = Math.min(d[i][j], d[i - 2][j - 2] + 1);
    }
  }
  // 从尾往回走。几种走法一样短时，先认「一样」，再认对调、多出来、漏了，最后才认「换了一个」：
  // tommorow → tomorrow 标成「多了个 m、漏了个 r」，比「两个字母都换了」更像人打错的样子
  const [t, f] = [[], []];
  let [i, j] = [n, m];
  while (i > 0 || j > 0) {
    if (i && j && a[i - 1] === b[j - 1] && d[i][j] === d[i - 1][j - 1]) {
      t.push({ ch: typed[--i], bad: false });
      f.push({ ch: fixed[--j], bad: false });
    } else if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1] && d[i][j] === d[i - 2][j - 2] + 1) {
      t.push({ ch: typed[i - 1], bad: true }, { ch: typed[i - 2], bad: true });
      f.push({ ch: fixed[j - 1], bad: true }, { ch: fixed[j - 2], bad: true });
      i -= 2;
      j -= 2;
    } else if (i && d[i][j] === d[i - 1][j] + 1) {
      t.push({ ch: typed[--i], bad: true });
    } else if (j && d[i][j] === d[i][j - 1] + 1) {
      t.push({ missing: true });
      f.push({ ch: fixed[--j], bad: true });
    } else {
      t.push({ ch: typed[--i], bad: true });
      f.push({ ch: fixed[--j], bad: true });
    }
  }
  return { typed: t.reverse(), fixed: f.reverse() };
}
