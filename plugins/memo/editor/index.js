// 备忘录的编辑器：CodeMirror 6（Obsidian、Heynote 用的同一个）+ 照 Obsidian「实时预览」自己写的显示层。
// 打包成 plugins/memo/lib/editor.js（plugins/memo/vite.config.js，npm run build 里跑），页面 app.js 只用 createEditor。
// 实时预览：标题、粗体、斜体、删除线、行内代码直接显示成样式，# ** 这些符号只在光标所在的那几行出现；
// 无序列表的符号画成圆点，任务 - [ ] 画成能点的勾选框，引用左边一道竖条，代码块灰底，--- 画成分隔线，链接只显示文字（Ctrl+点击打开）。
// 表格（照 Obsidian 旧版 + Advanced Tables 插件、Joplin）：光标不在表格里画成格子，点格子光标进到那一格；
// 光标在表格里显示对齐好的原文（等宽字），Tab / Enter 换格子，离开表格时自动排好竖线；格子上右键插入、删除行列（菜单在 app.js，纯逻辑在 table.js）。
// 图片：显示图片（光标在那一行时原文也露出来）；点一下选中，拖右下角改大小，宽度照 Obsidian 写成 ![说明|300](…)；按住拖到别处换位置。
// 快捷键照 Typora、Obsidian：Ctrl+B / I / K、Ctrl+1～6 标题、Ctrl+0 正文、回车接着列表、Tab 缩进列表、Ctrl+F 查找；
// 工具栏（app.js）的按钮也走这里的命令（format）。
// Ctrl+D 不绑（CodeMirror 默认是「选中下一个相同的」），留给本软件的「分离成独立窗口」。

import { EditorSelection, EditorState, Facet, RangeSet, StateField, Text, Transaction } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin, WidgetType, keymap, placeholder } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentLess, indentMore, insertTab } from "@codemirror/commands";
import { HighlightStyle, LanguageSupport, indentUnit, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { search, searchKeymap } from "@codemirror/search";
import { deleteMarkupBackward, insertNewlineContinueMarkup, markdownLanguage } from "@codemirror/lang-markdown";
import { tags as t } from "@lezer/highlight";
import { WIDE_RUN, cellAt, cellEnd, editTable, formatLines, inlineHtml, isDelimiterRow, moveInTable, newTable, parseTable, splitRow } from "./table.js";

const MONO = 'Consolas, "Cascadia Mono", monospace';

// ───────── 快捷键里的格式命令 ─────────

// 选中的字两边加上 / 去掉 mark（Ctrl+B = **，Ctrl+I = *）；没选中就插入一对、光标放中间
function toggleWrap(mark) {
  const n = mark.length;
  const ch = mark[0];
  // 光标两边连着几个 ch：** 要 2 个以上算「已加粗」；* 要正好 1 个或 3 个（*** 是粗斜体）才算「已倾斜」，免得把 ** 拆掉一半
  const wrapped = (run) => (n === 1 ? run === 1 || run === 3 : run >= n);
  return (view) => {
    const { state } = view;
    const runBefore = (pos) => {
      let k = 0;
      while (k < 3 && pos - k > 0 && state.sliceDoc(pos - k - 1, pos - k) === ch) k++;
      return k;
    };
    const runAfter = (pos) => {
      let k = 0;
      while (k < 3 && state.sliceDoc(pos + k, pos + k + 1) === ch) k++;
      return k;
    };
    const tr = state.changeByRange((r) => {
      if (wrapped(Math.min(runBefore(r.from), runAfter(r.to)))) {
        return {
          changes: [
            { from: r.from - n, to: r.from },
            { from: r.to, to: r.to + n },
          ],
          range: EditorSelection.range(r.from - n, r.to - n),
        };
      }
      return {
        changes: [
          { from: r.from, insert: mark },
          { from: r.to, insert: mark },
        ],
        range: EditorSelection.range(r.from + n, r.to + n),
      };
    });
    view.dispatch(state.update(tr, { scrollIntoView: true, userEvent: "input" }));
    return true;
  };
}

// Ctrl+K（照 Obsidian）：选中的字变成 [字]()，光标在括号里等着填网址；没选中就插入 []()，光标在方括号里
function insertLink(view) {
  const { state } = view;
  const tr = state.changeByRange((r) => {
    const text = state.sliceDoc(r.from, r.to);
    const at = text ? r.from + text.length + 3 : r.from + 1;
    return { changes: { from: r.from, to: r.to, insert: `[${text}]()` }, range: EditorSelection.cursor(at) };
  });
  view.dispatch(state.update(tr, { scrollIntoView: true, userEvent: "input" }));
  return true;
}

// Ctrl+1～6 改成几级标题，Ctrl+0 改回正文（照 Typora）：选中的每一行都改
function setHeading(level) {
  return (view) => {
    const { state } = view;
    const changes = [];
    const seen = new Set();
    for (const r of state.selection.ranges) {
      for (let pos = r.from; pos <= r.to; ) {
        const line = state.doc.lineAt(pos);
        if (!seen.has(line.number)) {
          seen.add(line.number);
          const old = /^#{1,6}\s+/.exec(line.text)?.[0] ?? "";
          changes.push({ from: line.from, to: line.from + old.length, insert: level ? `${"#".repeat(level)} ` : "" });
        }
        pos = line.to + 1;
      }
    }
    view.dispatch({ changes, scrollIntoView: true, userEvent: "input" });
    return true;
  };
}

// 列表、引用（工具栏和 Typora 的快捷键）：选中的每一行都是这一种就去掉，否则换成这一种（原来的列表、引用符号先去掉）
const LINE_KINDS = {
  bullet: { test: /^\s*[-*+]\s+(?!\[[ xX]\]\s)/, mark: () => "- " },
  ordered: { test: /^\s*\d+[.)]\s/, mark: (n) => `${n}. ` },
  task: { test: /^\s*[-*+]\s+\[[ xX]\]\s/, mark: () => "- [ ] " },
  quote: { test: /^\s*>/, mark: () => "> " },
};
const LINE_MARK = /^(\s*)(>\s?|[-*+]\s+\[[ xX]\]\s+|[-*+]\s+|\d+[.)]\s+)?/;

function toggleLines(kind) {
  const { test, mark } = LINE_KINDS[kind];
  return (view) => {
    const { state } = view;
    const lines = [];
    for (const r of state.selection.ranges) {
      for (let pos = r.from; pos <= r.to; ) {
        const line = state.doc.lineAt(pos);
        if (!lines.some((l) => l.number === line.number)) lines.push(line);
        pos = line.to + 1;
      }
    }
    const off = lines.every((l) => test.test(l.text));
    const changes = lines.map((l, i) => {
      const [, indent, old = ""] = LINE_MARK.exec(l.text);
      const from = l.from + indent.length;
      return { from, to: from + old.length, insert: off ? "" : mark(i + 1) };
    });
    view.dispatch({ changes, scrollIntoView: true, userEvent: "input" });
    return true;
  };
}

// 代码：一行之内是行内代码（两边加 `），跨行就用 ``` 把这几行围成代码块
function toggleCode(view) {
  const { state } = view;
  const r = state.selection.main;
  const a = state.doc.lineAt(r.from);
  const b = state.doc.lineAt(r.to);
  if (a.number === b.number) return toggleWrap("`")(view);
  view.dispatch({
    changes: [
      { from: a.from, insert: "```\n" },
      { from: b.to, insert: "\n```" },
    ],
    scrollIntoView: true,
    userEvent: "input",
  });
  return true;
}

// 分隔线：单独一行的 ---。前一行有字时先空一行（紧跟在字下面的 --- 会把那行字变成标题）
function insertHr(view) {
  const { state } = view;
  const line = state.doc.lineAt(state.selection.main.head);
  const insert = line.text.trim() ? "\n\n---\n" : "---\n";
  const at = line.text.trim() ? line.to : line.from;
  view.dispatch({ changes: { from: at, to: line.text.trim() ? at : line.to, insert }, selection: { anchor: at + insert.length }, scrollIntoView: true, userEvent: "input" });
  return true;
}

// ───────── 表格（纯逻辑在 table.js） ─────────

// pos 所在的表格：整行的范围 { from, to }，不在表格里返回 null。只认顶格的表格（引用、列表里的不管）
function tableAt(state, pos) {
  for (const side of [-1, 1]) {
    for (let node = syntaxTree(state).resolveInner(pos, side); node; node = node.parent) {
      if (node.name !== "Table") continue;
      const from = state.doc.lineAt(node.from).from;
      if (from !== node.from) return null;
      return { from, to: state.doc.lineAt(node.to).to };
    }
  }
  return null;
}

// 表格里的 Tab / Shift+Tab / Enter：排好整张表，光标放到下一格文字的末尾；不在表格里返回 false，交给后面的按键（列表缩进等）
function tableKey(key) {
  return (view) => {
    const { state } = view;
    const sel = state.selection.main;
    const t = tableAt(state, sel.head);
    if (!t || !sel.empty) return false;
    const lines = state.doc.sliceString(t.from, t.to).split("\n");
    const line = state.doc.lineAt(sel.head);
    const row = line.number - state.doc.lineAt(t.from).number;
    const r = moveInTable(lines, row, cellAt(line.text, sel.head - line.from), key);
    const text = r.lines.join("\n");
    // 离开表格：光标和表格之间隔一个空行（紧跟在表格下面的一行字也算表格的一行，打的字会变成新的一行格子）
    const anchor = r.exit ? t.from + text.length + 2 : t.from + r.lines.slice(0, r.row).reduce((n, l) => n + l.length + 1, 0) + cellEnd(r.lines[r.row], r.col);
    view.dispatch({ changes: { from: t.from, to: t.to, insert: r.exit ? `${text}\n\n` : text }, selection: { anchor }, scrollIntoView: true, userEvent: "input" });
    return true;
  };
}

// 插入空表格（rows 行含表头、cols 列），光标在第一格。前一行有字时先空一行，后面不是空行时也隔一行
function insertTable(view, rows, cols) {
  const { state } = view;
  const line = state.doc.lineAt(state.selection.main.head);
  const lines = newTable(rows, cols);
  const before = line.text.trim() ? "\n\n" : "";
  const next = line.number < state.doc.lines ? state.doc.line(line.number + 1).text : "";
  const after = next.trim() ? "\n" : "";
  const at = line.text.trim() ? line.to : line.from;
  const insert = before + lines.join("\n") + after;
  view.dispatch({
    changes: { from: at, to: line.text.trim() ? at : line.to, insert },
    selection: { anchor: at + before.length + cellEnd(lines[0], 0) },
    scrollIntoView: true,
    userEvent: "input",
  });
}

// 表格里 ↑ / ↓：到上一行 / 下一行的同一格（跳过分隔行），光标放在那一格文字的末尾（照 Obsidian 新版的表格、Typora）；
// 表头再往上、最后一行再往下就离开表格，交给默认的
function tableArrow(dir) {
  return (view) => {
    const { state } = view;
    const sel = state.selection.main;
    const t = tableAt(state, sel.head);
    if (!t || !sel.empty) return false;
    const line = state.doc.lineAt(sel.head);
    const first = state.doc.lineAt(t.from).number;
    let n = line.number + dir;
    if (n === first + 1) n += dir;
    if (n < first || n > state.doc.lineAt(t.to).number) return false;
    const target = state.doc.line(n);
    view.dispatch({ selection: { anchor: target.from + cellEnd(target.text, cellAt(line.text, sel.head - line.from)) }, scrollIntoView: true });
    return true;
  };
}

// 表格的分隔行（第 2 行 | --- |）坏了，这段就不再是表格：一直显示原文，离开时也不排，改不回来
// （例如方向键进到分隔行打了字）。照 Obsidian 新版、Typora（分隔行根本不给编辑）守住它：
// ① 光标在表格里时，分隔行连同它前面的换行算一整块，方向键、点击都停不进去（光标只会在表头末尾或下一行开头）；
// ② 表格里的打字、删除碰到分隔行的不做（整张表一起换的除外：排版、选中整张表删掉；从表格外面选进来的删除算删表，见 guardTable）；
// ③ 表头的格子数变了（在最后一个竖线后打字、打了 |），分隔行跟着补齐或去掉几格：两边格子数不同也不算表格；
// ④ 粘贴进格子的换行变成空格（flattenInTable），不然一个格子被拆成两行
function delimiterOf(state, t) {
  const header = state.doc.lineAt(t.from);
  return header.number < state.doc.lines ? state.doc.line(header.number + 1) : null;
}

const skipDelimiter = EditorView.atomicRanges.of((view) => {
  const { state } = view;
  const t = tableAt(state, state.selection.main.head);
  const d = t && delimiterOf(state, t);
  if (!d) return RangeSet.empty;
  return RangeSet.of([Decoration.mark({}).range(d.from - 1, d.to < t.to ? d.to + 1 : d.to)]);
});

// 格子里放不下换行（换行就是下一行格子了）：粘贴进表格里（不是整张表一起换）的多行文字，换行变成空格。
// 字数不变，光标位置照旧
const flattenInTable = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || !tr.isUserEvent("input")) return tr;
  let flattened = false;
  const changes = [];
  tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    let text = inserted.toString();
    const t = text.includes("\n") && tableAt(tr.startState, fromA);
    if (t && toA <= t.to && !(fromA <= t.from && toA >= t.to)) {
      text = text.replace(/\n/g, " ");
      flattened = true;
    }
    changes.push({ from: fromA, to: toA, insert: text });
  });
  if (!flattened) return tr;
  return { changes, selection: tr.newSelection, scrollIntoView: tr.scrollIntoView, annotations: Transaction.userEvent.of(tr.annotation(Transaction.userEvent)) };
});

// 按改动落在哪判断（不看光标在哪：从表格外面选进来再删，光标那一端在表格外面）。两头都在同一张表里的改动：
// 碰到分隔行的不做；只改了表头的，分隔行跟着补齐格子数。一头在表格外面的是在删表：盖住了分隔行、又是从表头中间开始的，
// 连表头前半截一起删掉，不留半截表头
const guardTable = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || !(tr.isUserEvent("input") || tr.isUserEvent("delete") || tr.isUserEvent("move"))) return tr;
  const start = tr.startState;
  const extra = [];
  let reject = false;
  let headerOnly = null; // 只改了这一张表的表头：{ header }
  let ranges = 0;
  tr.changes.iterChangedRanges((fromA, toA) => {
    ranges++;
    const [a, b] = [tableAt(start, fromA), tableAt(start, toA)];
    const t = a ?? b;
    const d = t && delimiterOf(start, t);
    if (!d || (fromA <= t.from && toA >= t.to)) return;
    const header = start.doc.lineAt(t.from);
    if (!(a && b && a.from === b.from)) {
      if (a && fromA > header.from && fromA <= header.to && toA > d.to) extra.push({ changes: { from: header.from, to: fromA } });
      return;
    }
    if (fromA <= d.to && toA >= d.from) reject = true;
    else if (fromA >= header.from && toA <= header.to) headerOnly = { header };
  });
  if (reject) return [];
  if (extra.length) return [tr, ...extra];
  if (!headerOnly || ranges > 1) return tr;
  const newHeader = tr.newDoc.lineAt(tr.changes.mapPos(headerOnly.header.from, -1));
  if (newHeader.number >= tr.newDoc.lines) return tr;
  const newDelim = tr.newDoc.line(newHeader.number + 1);
  const n = splitRow(newHeader.text).length;
  const cells = splitRow(newDelim.text).map((c) => c.text);
  if (!n || !isDelimiterRow(newDelim.text) || cells.length === n) return tr;
  const fixed = [...cells.slice(0, n), ...Array(Math.max(n - cells.length, 0)).fill("---")];
  return [tr, { changes: { from: newDelim.from, to: newDelim.to, insert: `| ${fixed.join(" | ")} |` }, sequential: true }];
});

// 点在表格里格子外面（行首竖线左边、行尾竖线右边，点分隔行也落到这两处）：光标挪到最近那一格文字的末尾
// （照 Typora、Obsidian 新版：光标总在格子里），免得打的字落在竖线外面、整行错开一格
const snapIntoCell = EditorState.transactionFilter.of((tr) => {
  if (tr.docChanged || !tr.selection || !tr.isUserEvent("select.pointer")) return tr;
  const sel = tr.newSelection.main;
  if (!sel.empty || tr.newSelection.ranges.length > 1 || !tableAt(tr.startState, sel.head)) return tr;
  const line = tr.startState.doc.lineAt(sel.head);
  const cells = splitRow(line.text);
  const off = sel.head - line.from;
  if (!cells.length || (off >= cells[0].from && off <= cells.at(-1).to)) return tr;
  const col = off < cells[0].from ? 0 : cells.length - 1;
  return [tr, { selection: { anchor: line.from + cellEnd(line.text, col) } }];
});

// 光标（连同选区）离开表格时把那张表排好（照 Advanced Tables）：和挪光标是同一笔，撤销时一起撤
const formatOnLeave = EditorState.transactionFilter.of((tr) => {
  if (!tr.selection) return tr;
  const was = tableAt(tr.startState, tr.startState.selection.main.head);
  if (!was) return tr;
  const from = tr.changes.mapPos(was.from, 1);
  const to = tr.changes.mapPos(was.to, -1);
  // 选区还压着这张表（从表格里按住 Shift 选到外面）不算离开：这时整张表换掉，选区在表里的那一头会被挤到表格末尾
  const { main } = tr.newSelection;
  if (from >= to || (main.to >= from && main.from <= to)) return tr;
  const lines = tr.newDoc.sliceString(from, to).split("\n");
  if (lines.length < 2 || !isDelimiterRow(lines[1])) return tr;
  const text = formatLines(lines).join("\n");
  if (text === lines.join("\n")) return tr;
  return [tr, { changes: { from, to, insert: text }, sequential: true }];
});

// 光标不在里面的表格画成格子：整块换掉要跨行，只能放在 StateField 里（ViewPlugin 做不了）
class TableWidget extends WidgetType {
  constructor(text) {
    super();
    this.text = text;
  }
  eq(other) {
    return other.text === this.text;
  }
  get estimatedHeight() {
    return this.text.split("\n").length * 30;
  }
  toDOM(view) {
    const lines = this.text.split("\n");
    const { rows, align } = parseTable(lines);
    const wrap = document.createElement("div");
    wrap.className = "cm-table-wrap";
    const table = document.createElement("table");
    table.className = "cm-table";
    rows.forEach((cells, r) => {
      const tr = table.insertRow();
      cells.forEach((text, c) => {
        const cell = document.createElement(r === 0 ? "th" : "td");
        cell.innerHTML = inlineHtml(text);
        if (align[c]) cell.style.textAlign = align[c];
        cell.dataset.row = r === 0 ? 0 : r + 1;
        cell.dataset.col = c;
        tr.append(cell);
      });
    });
    wrap.append(table);
    // 点格子：光标放到原文里那一格文字的末尾，表格随即显示原文。右键不挪光标（表格保持画成格子，右键菜单读格子上记的行列）
    wrap.addEventListener("mousedown", (e) => {
      const cell = e.target.closest("th, td");
      e.preventDefault();
      if (e.button !== 0) return;
      const start = view.posAtDOM(wrap);
      const lines = view.state.doc.sliceString(start, start + this.text.length).split("\n");
      const row = Number(cell?.dataset.row ?? 0);
      const col = Number(cell?.dataset.col ?? 0);
      const anchor = start + lines.slice(0, row).reduce((n, l) => n + l.length + 1, 0) + cellEnd(lines[row], col);
      view.dispatch({ selection: { anchor } });
      view.focus();
    });
    return wrap;
  }
  ignoreEvent() {
    return true;
  }
}

function tableDecorations(state) {
  const ranges = [];
  const sel = state.selection.ranges;
  syntaxTree(state).iterate({
    enter(node) {
      if (node.name !== "Table") return;
      const from = state.doc.lineAt(node.from).from;
      const to = state.doc.lineAt(node.to).to;
      if (from === node.from && !sel.some((r) => r.from <= to && r.to >= from)) {
        ranges.push(Decoration.replace({ widget: new TableWidget(state.doc.sliceString(from, to)), block: true }).range(from, to));
      }
      return false;
    },
  });
  return Decoration.set(ranges);
}

const tableField = StateField.define({
  create: tableDecorations,
  update(decos, tr) {
    return tr.docChanged || tr.selection || syntaxTree(tr.state) !== syntaxTree(tr.startState) ? tableDecorations(tr.state) : decos;
  },
  provide: (f) => EditorView.decorations.from(f),
});

// 工具栏按钮的名字 → 命令
const FORMATS = {
  bold: toggleWrap("**"),
  italic: toggleWrap("*"),
  strike: toggleWrap("~~"),
  code: toggleCode,
  link: insertLink,
  bullet: toggleLines("bullet"),
  ordered: toggleLines("ordered"),
  task: toggleLines("task"),
  quote: toggleLines("quote"),
  hr: insertHr,
  ...Object.fromEntries([0, 1, 2, 3, 4, 5, 6].map((n) => [`h${n}`, setHeading(n)])),
};

// Tab：列表里是缩进一级，别处插入制表符（照 Obsidian）
const LIST_LINE = /^\s*([-*+]|\d+[.)])\s/;
const onListLine = (state) => state.selection.ranges.every((r) => LIST_LINE.test(state.doc.lineAt(r.from).text));
const tab = (view) => (onListLine(view.state) ? indentMore(view) : insertTab(view));

// 本软件和插件页面要用的键，CodeMirror 不能抢：Ctrl+D = 分离成独立窗口；Ctrl+Alt+G（跳到第几行）用不上
const RESERVED = new Set(["Mod-d", "Mod-Alt-g"]);
const keep = (bindings) => bindings.filter((b) => !RESERVED.has(b.key));

const memoKeymap = [
  // 表格里的 Tab / Enter 排在前面，不在表格里时交给后面的（列表缩进、接着列表）
  { key: "Tab", run: tableKey("Tab"), shift: tableKey("Shift-Tab") },
  { key: "Enter", run: tableKey("Enter") },
  { key: "ArrowUp", run: tableArrow(-1) },
  { key: "ArrowDown", run: tableArrow(1) },
  { key: "Mod-b", run: toggleWrap("**") },
  { key: "Mod-i", run: toggleWrap("*") },
  { key: "Mod-k", run: insertLink },
  ...[0, 1, 2, 3, 4, 5, 6].map((n) => ({ key: `Mod-${n}`, run: setHeading(n) })),
  { key: "Enter", run: insertNewlineContinueMarkup },
  { key: "Backspace", run: deleteMarkupBackward },
  { key: "Tab", run: tab, shift: indentLess },
  // 照 Typora（Windows）
  { key: "Alt-Shift-5", run: FORMATS.strike },
  { key: "Mod-Shift-]", run: FORMATS.bullet },
  { key: "Mod-Shift-[", run: FORMATS.ordered },
  { key: "Mod-Shift-q", run: FORMATS.quote },
  { key: "Mod-Shift-`", run: FORMATS.code },
];

// ───────── 实时预览 ─────────

const hidden = Decoration.replace({});

class Bullet extends WidgetType {
  eq() {
    return true;
  }
  toDOM() {
    const s = document.createElement("span");
    s.className = "cm-bullet";
    s.textContent = "•";
    return s;
  }
}

class TaskBox extends WidgetType {
  constructor(checked) {
    super();
    this.checked = checked;
  }
  eq(other) {
    return other.checked === this.checked;
  }
  toDOM(view) {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.className = "cm-task";
    box.checked = this.checked;
    // 点勾选框 = 把 [ ] 和 [x] 互换（按下时就换，不让编辑器把光标挪过来、露出原文）
    box.addEventListener("mousedown", (e) => {
      e.preventDefault();
      const pos = view.posAtDOM(box);
      view.dispatch({ changes: { from: pos + 1, to: pos + 2, insert: this.checked ? " " : "x" }, userEvent: "input" });
    });
    return box;
  }
  ignoreEvent() {
    return true;
  }
}

// ───────── 图片 ─────────

// 正文里的图片地址 → 页面里能显示的地址（app.js 给：assets/ 下的交给插件数据文件夹的地址）
const imageResolver = Facet.define({ combine: (v) => v[0] ?? ((src) => src) });

// 图片节点里的说明（![说明|300](…) 的方括号里）和宽度
function imageParts(state, node) {
  const marks = node.getChildren("LinkMark");
  const altFrom = node.from + 2;
  const altTo = marks[1]?.from ?? altFrom;
  const alt = state.sliceDoc(altFrom, altTo);
  const m = /^(.*?)\|(\d+)(?:x\d+)?\s*$/.exec(alt);
  return { altFrom, altTo, alt: m ? m[1] : alt, width: m ? Number(m[2]) : null };
}

// pos 处的图片节点。side：图片部件换掉原文时在开头（1 = 找从这里开始的），光标在那行时跟在结尾（-1 = 找在这里结束的）。
// 只认这一边：同一行紧挨着两张图时，前一张的结尾就是后一张的开头，两边都找会找错
function imageNodeAt(state, pos, side) {
  for (let node = syntaxTree(state).resolveInner(pos, side); node; node = node.parent) if (node.name === "Image") return node;
  return null;
}

class ImageWidget extends WidgetType {
  // atEnd：部件跟在原文结尾（光标在那一行），不是换掉原文
  constructor(src, alt, width, resolve, atEnd) {
    super();
    Object.assign(this, { src, alt, width, resolve, atEnd });
  }
  eq(o) {
    return o.src === this.src && o.alt === this.alt && o.width === this.width && o.atEnd === this.atEnd;
  }
  // 这个部件对应的图片节点（删除、改大小、拖动都走这里）
  nodeOf(view, wrap) {
    return imageNodeAt(view.state, view.posAtDOM(wrap), this.atEnd ? -1 : 1);
  }
  toDOM(view) {
    const wrap = document.createElement("span");
    wrap.className = "cm-image";
    wrap.tabIndex = -1;
    const img = document.createElement("img");
    img.src = this.resolve(this.src);
    img.alt = this.alt;
    img.loading = "lazy";
    img.draggable = false;
    if (this.width) img.style.width = `${this.width}px`;
    // 找不到图片：显示文件名（照浏览器的破图，但看得出是哪张）
    img.addEventListener("error", () => {
      wrap.classList.add("cm-image-broken");
      img.hidden = true;
      wrap.prepend(decodeSafe(this.src.split("/").pop()));
    });
    const handle = document.createElement("span");
    handle.className = "cm-image-handle";
    const size = document.createElement("span");
    size.className = "cm-image-size";
    wrap.append(img, handle, size);
    // 点一下选中（蓝框和右下角的把手），不挪光标、不露原文；按住拖动换位置（dragImage）
    wrap.addEventListener("mousedown", (e) => {
      if (e.target === handle || e.button !== 0) return;
      e.preventDefault();
      wrap.focus();
    });
    wrap.addEventListener("pointerdown", (e) => {
      if (e.target !== handle && e.button === 0) dragImage(view, wrap, img, e, () => this.nodeOf(view, wrap));
    });
    // 选中时：Delete / Backspace 删掉这张图（只删正文里的这一段），Esc、回车回到文字
    wrap.addEventListener("keydown", (e) => {
      if (e.key === "Delete" || e.key === "Backspace") {
        e.preventDefault();
        const node = this.nodeOf(view, wrap);
        if (!node) return;
        const line = view.state.doc.lineAt(node.from);
        const whole = view.state.sliceDoc(line.from, line.to).trim() === view.state.sliceDoc(node.from, node.to);
        const [from, to] = whole ? [line.from, Math.min(line.to + 1, view.state.doc.length)] : [node.from, node.to];
        view.dispatch({ changes: { from, to }, selection: { anchor: from }, userEvent: "delete" });
        view.focus();
      } else if (e.key === "Escape" || e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        view.focus();
      }
    });
    // 拖右下角改大小：拖的时候显示「宽 × 高」，松手把宽度写进说明里
    handle.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      // 拖出图片外也收得到移动（合成的指针事件没有真指针，捕获不了也照常拖）
      try {
        handle.setPointerCapture(e.pointerId);
      } catch {}
      const startX = e.clientX;
      const startW = img.getBoundingClientRect().width;
      const max = view.contentDOM.clientWidth - 48;
      let w = Math.round(startW);
      wrap.classList.add("cm-image-resizing");
      const move = (ev) => {
        w = Math.round(Math.min(Math.max(startW + ev.clientX - startX, 32), max));
        img.style.width = `${w}px`;
        size.textContent = `${w} × ${Math.round((w * img.naturalHeight) / (img.naturalWidth || 1))}`;
      };
      const up = () => {
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", up);
        wrap.classList.remove("cm-image-resizing");
        const node = this.nodeOf(view, wrap);
        if (!node) return;
        const { altFrom, altTo, alt } = imageParts(view.state, node);
        view.dispatch({ changes: { from: altFrom, to: altTo, insert: `${alt}|${w}` }, userEvent: "input" });
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", up);
    });
    return wrap;
  }
  ignoreEvent() {
    return true;
  }
}

// 按住图片拖到别处（照 Notion、Bear 拖图片块）：移动超过 DRAG_START 像素才算拖，不然还是点一下选中；
// 拖的时候原图变淡、一张小图跟着鼠标，松手处两行之间出现一道蓝线；松手图片挪过去、单独占一行，Esc 取消。
// 用鼠标事件自己做，不用网页的拖放（拖放会被编辑器当成拖文字）。表格整张算一块，不会放进表格中间
const DRAG_START = 4;

// nodeOf()：松手时这张图片的节点（ImageWidget.nodeOf）
function dragImage(view, wrap, img, e, nodeOf) {
  const [x0, y0] = [e.clientX, e.clientY];
  let ghost = null;
  let bar = null;
  let target = null;
  // 鼠标高度 → 放在哪：所在那一行（或整张表格）的上半截 = 它前面，下半截 = 它后面。
  // 按屏幕上每一行的真实位置找，不用编辑器记的行高：图片加载完撑高了一行，它要等下次重新量才知道
  const dropAt = (y) => {
    const { doc } = view.state;
    const kids = [...view.contentDOM.children].filter((k) => k.getBoundingClientRect().height > 0);
    const el = kids.find((k) => k.getBoundingClientRect().bottom > y) ?? kids.at(-1);
    const at = view.posAtDOM(el);
    const t = tableAt(view.state, at);
    const [from, to] = t ? [t.from, t.to] : [doc.lineAt(at).from, doc.lineAt(at).to];
    const block = kids.filter((k) => view.posAtDOM(k) >= from && view.posAtDOM(k) <= to);
    const [top, bottom] = [block[0].getBoundingClientRect().top, block.at(-1).getBoundingClientRect().bottom];
    const before = y < (top + bottom) / 2;
    return { pos: before ? from : to, before, table: !!t, y: before ? top : bottom };
  };
  // 只认按下的那个指针
  const move = (ev) => {
    if (ev.pointerId !== e.pointerId) return;
    if (!ghost) {
      if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < DRAG_START) return;
      ghost = img.cloneNode();
      ghost.removeAttribute("style");
      ghost.className = "cm-image-ghost";
      bar = document.createElement("div");
      bar.className = "cm-image-drop";
      view.dom.append(ghost, bar);
      wrap.classList.add("cm-image-dragging");
      view.dom.classList.add("cm-dragging-image");
    }
    ghost.style.left = `${ev.clientX + 10}px`;
    ghost.style.top = `${ev.clientY + 10}px`;
    target = dropAt(ev.clientY);
    const r = view.contentDOM.getBoundingClientRect();
    Object.assign(bar.style, { left: `${r.left}px`, width: `${r.width}px`, top: `${target.y - 1}px` });
  };
  const end = (drop) => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("blur", cancel);
    window.removeEventListener("keydown", esc, true);
    if (!ghost) return;
    ghost.remove();
    bar.remove();
    wrap.classList.remove("cm-image-dragging");
    view.dom.classList.remove("cm-dragging-image");
    const node = drop && target && nodeOf();
    if (node) moveImage(view, node, target);
  };
  const up = (ev) => ev.pointerId === e.pointerId && end(true);
  // 系统打断了这次拖动（只来了取消、没来松手）、窗口失焦：收起，不挪
  const cancel = () => end(false);
  const esc = (ev) => {
    if (ev.key !== "Escape" || !ghost) return;
    ev.preventDefault();
    ev.stopPropagation();
    end(false);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("blur", cancel);
  window.addEventListener("keydown", esc, true);
}

// 把图片节点 node 的原文挪到 target（dropAt 算的）：原处单独一行的连这一行一起去掉，夹在字里的只去掉图片；放下的地方单独占一行。
// 紧跟在表格下面的一行字也算表格的一行，所以放下的地方上面是表格（放在表格后面、或表格下面那一行的前面）时隔一个空行
function moveImage(view, node, target) {
  const { state } = view;
  const md = state.sliceDoc(node.from, node.to);
  const line = state.doc.lineAt(node.from);
  const alone = state.sliceDoc(line.from, line.to).trim() === md;
  const [from, to] = !alone ? [node.from, node.to] : line.to < state.doc.length ? [line.from, line.to + 1] : [Math.max(line.from - 1, 0), line.to];
  if (target.pos >= from && target.pos <= to) return; // 放回原处
  const tableAbove = target.before ? target.pos > 0 && !!tableAt(state, target.pos - 1) : target.table;
  const insert = target.before ? (tableAbove ? "\n" : "") + md + (target.table ? "\n\n" : "\n") : (tableAbove ? "\n\n" : "\n") + md;
  view.dispatch({ changes: [{ from, to }, { from: target.pos, insert }], userEvent: "move" });
  view.focus();
}

function decodeSafe(s) {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

function buildDecorations(view) {
  const { state } = view;
  const doc = state.doc;
  // 光标、选中范围所在的行：这些行显示原文符号
  const active = new Set();
  for (const r of state.selection.ranges) {
    for (let n = doc.lineAt(r.from).number; n <= doc.lineAt(r.to).number; n++) active.add(n);
  }
  const isActive = (pos) => active.has(doc.lineAt(pos).number);
  const ranges = [];
  const lineClasses = new Map();
  const addLines = (from, to, cls) => {
    for (let pos = from; pos <= to; ) {
      const line = doc.lineAt(pos);
      if (!lineClasses.has(line.from)) lineClasses.set(line.from, new Set());
      lineClasses.get(line.from).add(cls);
      pos = line.to + 1;
    }
  };
  const hide = (from, to) => from < to && ranges.push(hidden.range(from, to));
  const charAt = (pos) => doc.sliceString(pos, pos + 1);

  const { from, to } = view.viewport;
  syntaxTree(state).iterate({
    from,
    to,
    enter: (node) => {
      const name = node.name;
      const heading = /^(ATX|Setext)Heading(\d)$/.exec(name);
      if (heading) {
        addLines(node.from, node.from, `cm-h${heading[2]}`);
        return;
      }
      switch (name) {
        case "Table": {
          // 光标在表格里：显示原文，等宽字；宽字符（中文等）一串定成整两个字宽，竖线才对得齐。
          // 光标不在里面的由 tableField 画成格子。两种都不往里走（不藏 ** 这些符号，免得原文对不齐）
          const t = tableAt(state, node.from);
          if (!t || !state.selection.ranges.some((r) => r.from <= t.to && r.to >= t.from)) return false;
          addLines(t.from, t.to, "cm-table-src");
          const text = doc.sliceString(t.from, t.to);
          for (const m of text.matchAll(WIDE_RUN)) {
            const n = [...m[0]].length;
            ranges.push(Decoration.mark({ class: "cm-wide", attributes: { style: `width: ${2 * n}ch` } }).range(t.from + m.index, t.from + m.index + m[0].length));
          }
          return false;
        }
        case "Image": {
          const url = node.node.getChild("URL");
          if (!url) return false;
          const { alt, width } = imageParts(state, node.node);
          const atEnd = isActive(node.from);
          const widget = new ImageWidget(doc.sliceString(url.from, url.to), alt, width, view.state.facet(imageResolver), atEnd);
          // 光标在这一行：原文照常显示，图片跟在后面；否则整段原文换成图片
          if (atEnd) ranges.push(Decoration.widget({ widget, side: 1 }).range(node.to));
          else ranges.push(Decoration.replace({ widget }).range(node.from, node.to));
          return false;
        }
        case "FencedCode":
        case "CodeBlock": {
          addLines(node.from, node.to, "cm-codeblock");
          addLines(node.from, node.from, "cm-codeblock-first");
          addLines(node.to, node.to, "cm-codeblock-last");
          return false;
        }
        case "Blockquote":
          addLines(node.from, node.to, "cm-quote");
          return;
        case "HorizontalRule":
          if (!isActive(node.from)) {
            addLines(node.from, node.from, "cm-hr");
            hide(node.from, node.to);
          }
          return;
        case "InlineCode":
          ranges.push(Decoration.mark({ class: "cm-inline-code" }).range(node.from, node.to));
          return;
        case "HeaderMark": {
          if (isActive(node.from) || node.node.parent?.name.startsWith("Setext")) return;
          const line = doc.lineAt(node.from);
          // 开头的 # 连同后面的空格；结尾可选的 # 连同前面的空格
          if (node.from === line.from + (line.text.length - line.text.trimStart().length)) hide(node.from, node.to + (charAt(node.to) === " " ? 1 : 0));
          else hide(node.from - (charAt(node.from - 1) === " " ? 1 : 0), node.to);
          return;
        }
        case "EmphasisMark":
        case "StrikethroughMark":
          if (!isActive(node.from)) hide(node.from, node.to);
          return;
        case "CodeMark":
          if (node.node.parent?.name === "InlineCode" && !isActive(node.from)) hide(node.from, node.to);
          return;
        case "QuoteMark":
          if (!isActive(node.from)) hide(node.from, node.to + (charAt(node.to) === " " ? 1 : 0));
          return;
        case "ListMark": {
          if (isActive(node.from)) return;
          const item = node.node.parent;
          const task = item?.getChild("Task")?.getChild("TaskMarker");
          if (task) hide(node.from, task.from);
          else if (item?.parent?.name === "BulletList") ranges.push(Decoration.replace({ widget: new Bullet() }).range(node.from, node.to));
          return;
        }
        case "TaskMarker":
          if (!isActive(node.from)) {
            const checked = /x/i.test(doc.sliceString(node.from, node.to));
            ranges.push(Decoration.replace({ widget: new TaskBox(checked) }).range(node.from, node.to));
          }
          return;
        case "Link": {
          const marks = node.node.getChildren("LinkMark");
          const url = node.node.getChild("URL");
          if (!url || marks.length < 2) return;
          ranges.push(Decoration.mark({ class: "cm-link" }).range(marks[0].to, marks[1].from));
          if (!isActive(node.from)) {
            hide(node.from, marks[0].to);
            hide(marks[1].from, node.to);
          }
          return;
        }
        case "URL":
          if (node.node.parent?.name !== "Link") ranges.push(Decoration.mark({ class: "cm-link" }).range(node.from, node.to));
          return;
      }
    },
  });
  for (const [at, classes] of lineClasses) ranges.push(Decoration.line({ class: [...classes].join(" ") }).range(at));
  return Decoration.set(ranges, true);
}

const livePreview = ViewPlugin.fromClass(
  class {
    constructor(view) {
      this.decorations = buildDecorations(view);
    }
    update(u) {
      if (u.docChanged || u.selectionSet || u.viewportChanged || syntaxTree(u.state) !== syntaxTree(u.startState)) {
        this.decorations = buildDecorations(u.view);
      }
    }
  },
  { decorations: (v) => v.decorations },
);

// Ctrl+点击链接（[文字](网址) 或直接写的网址）用浏览器打开，照 Obsidian；不带 Ctrl 的点击只是挪光标
function linkAt(state, pos) {
  for (const side of [1, -1]) {
    for (let node = syntaxTree(state).resolveInner(pos, side); node; node = node.parent) {
      if (node.name === "URL") return state.sliceDoc(node.from, node.to);
      if (node.name === "Link") {
        const url = node.getChild("URL");
        if (url) return state.sliceDoc(url.from, url.to);
      }
    }
  }
  return null;
}

// ───────── 样子 ─────────

const highlight = HighlightStyle.define([
  { tag: t.strong, fontWeight: "700" },
  { tag: t.emphasis, fontStyle: "italic" },
  { tag: t.strikethrough, textDecoration: "line-through" },
  { tag: t.heading, fontWeight: "700" },
  { tag: t.processingInstruction, color: "var(--pk-text-muted)" },
  { tag: t.monospace, fontFamily: MONO },
  { tag: t.quote, color: "var(--pk-text-muted)" },
]);

const theme = EditorView.theme({
  // 字号是插件设置里的「字号」（app.js 设 --memo-fs），标题、代码按比例跟着变
  "&": { height: "100%", color: "var(--pk-text)", backgroundColor: "transparent", fontSize: "var(--memo-fs, 16px)" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--pk-font)", lineHeight: "1.6", overflow: "auto" },
  ".cm-content": { padding: "12px 24px 48px", caretColor: "var(--pk-text)" },
  ".cm-line": { padding: "0" },
  ".cm-placeholder": { color: "var(--pk-text-muted)" },
  ".cm-h1": { fontSize: "1.5em", fontWeight: "700" },
  ".cm-h2": { fontSize: "1.25em", fontWeight: "700" },
  ".cm-h3, .cm-h4, .cm-h5, .cm-h6": { fontWeight: "700" },
  ".cm-quote": { borderLeft: "3px solid var(--pk-line)", paddingLeft: "12px", color: "var(--pk-text-muted)" },
  ".cm-codeblock": { backgroundColor: "var(--pk-bg-soft)", fontFamily: MONO, fontSize: "0.875em", padding: "0 12px" },
  ".cm-codeblock-first": { borderTopLeftRadius: "var(--pk-radius)", borderTopRightRadius: "var(--pk-radius)" },
  ".cm-codeblock-last": { borderBottomLeftRadius: "var(--pk-radius)", borderBottomRightRadius: "var(--pk-radius)" },
  ".cm-inline-code": { backgroundColor: "var(--pk-bg-soft)", borderRadius: "var(--pk-radius-sm)", padding: "1px 4px", fontFamily: MONO, fontSize: "0.9em" },
  ".cm-bullet": { color: "var(--pk-text-muted)" },
  ".cm-task": { margin: "0 4px 0 0", verticalAlign: "-2px", cursor: "pointer" },
  ".cm-hr": { background: "linear-gradient(var(--pk-line), var(--pk-line)) center / 100% 1px no-repeat" },
  ".cm-link": { color: "var(--pk-accent-text)", textDecoration: "underline", textUnderlineOffset: "2px" },
  // 表格：画成格子时（照 GitHub、Obsidian 的表格样子），光标在里面时的原文（等宽，宽字符一串定宽）
  ".cm-table-wrap": { overflowX: "auto", padding: "4px 0" },
  ".cm-table": { borderCollapse: "collapse", fontSize: "0.94em", lineHeight: "1.5" },
  ".cm-table th, .cm-table td": { border: "1px solid var(--pk-line)", padding: "3px 12px", minWidth: "3em", textAlign: "left", verticalAlign: "top", cursor: "text" },
  ".cm-table th": { backgroundColor: "var(--pk-bg-soft)", fontWeight: "600" },
  ".cm-table code": { backgroundColor: "var(--pk-bg-soft)", borderRadius: "var(--pk-radius-sm)", padding: "1px 4px", fontFamily: MONO, fontSize: "0.9em" },
  ".cm-table-src": { fontFamily: MONO, fontSize: "0.875em" },
  ".cm-wide": { display: "inline-block", whiteSpace: "nowrap" },
  // 图片：最宽到编辑区那么宽；选中时蓝框 + 右下角把手（照 Bear、Typora），拖的时候右下角显示「宽 × 高」
  ".cm-image": { display: "inline-block", position: "relative", maxWidth: "100%", verticalAlign: "bottom", margin: "2px 0", outline: "none" },
  ".cm-image img": { display: "block", maxWidth: "100%", borderRadius: "var(--pk-radius-sm)" },
  ".cm-image:focus img": { outline: "2px solid var(--pk-accent)", outlineOffset: "1px" },
  ".cm-image-handle": { display: "none", position: "absolute", right: "-5px", bottom: "-5px", width: "10px", height: "10px", boxSizing: "border-box", backgroundColor: "var(--pk-bg)", border: "2px solid var(--pk-accent)", borderRadius: "2px", cursor: "nwse-resize", touchAction: "none" },
  ".cm-image:focus .cm-image-handle, .cm-image-resizing .cm-image-handle": { display: "block" },
  ".cm-image-size": { display: "none", position: "absolute", right: "8px", bottom: "8px", padding: "1px 6px", borderRadius: "var(--pk-radius-sm)", backgroundColor: "rgba(0, 0, 0, 0.6)", color: "#fff", fontSize: "12px" },
  ".cm-image-resizing .cm-image-size": { display: "block" },
  ".cm-image-broken": { padding: "2px 8px", border: "1px dashed var(--pk-line)", borderRadius: "var(--pk-radius-sm)", color: "var(--pk-text-muted)", fontSize: "0.875em" },
  // 拖图片换位置：原图变淡，跟着鼠标的小图，松手处的蓝线
  ".cm-image-dragging img": { opacity: "0.4" },
  ".cm-image-ghost": { position: "fixed", maxWidth: "160px", maxHeight: "120px", opacity: "0.8", borderRadius: "var(--pk-radius-sm)", boxShadow: "0 4px 12px rgba(0, 0, 0, 0.2)", pointerEvents: "none", zIndex: "10" },
  ".cm-image-drop": { position: "fixed", height: "2px", borderRadius: "1px", backgroundColor: "var(--pk-accent)", pointerEvents: "none", zIndex: "10" },
  "&.cm-dragging-image, &.cm-dragging-image *": { cursor: "grabbing" },
  // 查找条（Ctrl+F）在上面，照 Obsidian；按钮、输入框用本软件注入的默认样子
  ".cm-panels": { backgroundColor: "var(--pk-bg-soft)", color: "var(--pk-text)" },
  ".cm-panels-top": { borderBottom: "1px solid var(--pk-line)" },
  ".cm-search": { fontSize: "var(--pk-fs-small)", padding: "6px 12px" },
  ".cm-search label": { fontSize: "var(--pk-fs-small)" },
  ".cm-searchMatch": { backgroundColor: "rgba(250, 204, 21, 0.3)" },
  ".cm-searchMatch-selected": { backgroundColor: "rgba(250, 204, 21, 0.65)" },
});

// 查找条上的字（CodeMirror 的 phrases）
const PHRASES_ZH = {
  Find: "查找",
  Replace: "替换",
  next: "下一个",
  previous: "上一个",
  all: "全部",
  "match case": "区分大小写",
  "by word": "全字匹配",
  regexp: "正则表达式",
  replace: "替换",
  "replace all": "全部替换",
  close: "关闭",
  "current match": "当前匹配",
  "on line": "在行",
  "replaced match on line $": "已替换第 $ 行的匹配",
  "replaced $ matches": "已替换 $ 处",
};

// ───────── 对外 ─────────

// parent：放编辑器的元素；onChange()：内容变了（每次输入）；onCursor()：光标挪了或内容变了（工具栏更新「正文 / 标题」）；
// onOpenLink(url)：Ctrl+点击了链接；zh：界面是不是中文；placeholderText：空白时的提示；
// resolveImage(src)：正文里的图片地址 → 页面里能显示的地址
export function createEditor(parent, { onChange, onCursor, onOpenLink, zh, placeholderText, resolveImage }) {
  const extensions = [
    history(),
    EditorView.lineWrapping,
    EditorState.tabSize.of(4),
    indentUnit.of("\t"),
    new LanguageSupport(markdownLanguage),
    syntaxHighlighting(highlight),
    livePreview,
    tableField,
    flattenInTable,
    guardTable,
    skipDelimiter,
    snapIntoCell,
    formatOnLeave,
    resolveImage ? imageResolver.of(resolveImage) : [],
    search({ top: true }),
    placeholder(placeholderText),
    zh ? EditorState.phrases.of(PHRASES_ZH) : [],
    keymap.of([...memoKeymap, ...keep(searchKeymap), ...historyKeymap, ...keep(defaultKeymap)]),
    EditorView.contentAttributes.of({ spellcheck: "false", id: "editor-content" }),
    EditorView.domEventHandlers({
      mousedown(e, view) {
        if (!e.ctrlKey) return false;
        const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
        const url = pos == null ? null : linkAt(view.state, pos);
        if (!url) return false;
        e.preventDefault();
        onOpenLink(/^www\./i.test(url) ? `https://${url}` : url);
        return true;
      },
    }),
    EditorView.updateListener.of((u) => {
      if (u.docChanged) onChange();
      if (u.docChanged || u.selectionSet) onCursor?.();
    }),
    theme,
  ];
  const view = new EditorView({ parent, state: EditorState.create({ doc: "", extensions }) });

  return {
    view,
    text: () => view.state.doc.toString(),
    // 换成另一条：新的历史（撤销不会撤回到上一条），光标放在 cursor（超出、不写就放末尾），滚动到 scrollTop。
    // 末尾按建好的文档算：text 里的 \r\n 在文档里只占一个位置
    load(text, cursor = Infinity, scrollTop = 0) {
      const doc = Text.of(text.split(/\r\n?|\n/));
      const at = Math.min(Math.max(cursor, 0), doc.length);
      view.setState(EditorState.create({ doc, selection: EditorSelection.cursor(at), extensions }));
      requestAnimationFrame(() => (view.scrollDOM.scrollTop = scrollTop));
      onCursor?.();
    },
    // 工具栏：name 是 FORMATS 里的（bold、italic、h1…），做完把焦点还给编辑区
    format(name) {
      FORMATS[name](view);
      view.focus();
    },
    // 插入：表格（rows 行含表头、cols 列）、一段文字（pos 不写就是光标处，插完光标在后面）
    insertTable(rows, cols) {
      insertTable(view, rows, cols);
      view.focus();
    },
    insertText(text, pos = view.state.selection.main.head) {
      pos = Math.min(pos, view.state.doc.length); // 等的时候（如存图片）可能删掉了一些字
      view.dispatch({ changes: { from: pos, insert: text }, selection: { anchor: pos + text.length }, scrollIntoView: true, userEvent: "input" });
      view.focus();
    },
    // 右键点在哪个表格格子上（target 是右键的元素，x、y 是屏幕坐标）：{ pos（表格里的一个位置）, row（原文第几行，0 表头、1 分隔行）, col, cols（几列）}；不在表格里 = null。
    // 画成格子的读格子上记的行列，露原文的按光标算
    tableCellAt(target, x, y) {
      const { state } = view;
      const cell = target.closest?.(".cm-table th, .cm-table td");
      const wrap = cell?.closest(".cm-table-wrap");
      const pos = wrap ? view.posAtDOM(wrap) : view.posAtCoords({ x, y });
      const t = pos == null ? null : tableAt(state, pos);
      if (!t) return null;
      const cols = parseTable(state.doc.sliceString(t.from, t.to).split("\n")).align.length;
      if (cell) return { pos, row: Number(cell.dataset.row), col: Number(cell.dataset.col), cols };
      const line = state.doc.lineAt(pos);
      return { pos, row: line.number - state.doc.lineAt(t.from).number, col: cellAt(line.text, pos - line.from), cols };
    },
    // 右键菜单里选的操作（table.js 的 editTable）：整张表一起换掉、排好，光标放到新的那一格（或删掉后旁边那一格）文字的末尾
    tableOp({ pos, row, col }, op) {
      const t = tableAt(view.state, pos);
      if (!t) return;
      const r = editTable(view.state.doc.sliceString(t.from, t.to).split("\n"), row, col, op);
      const text = r.lines.join("\n");
      const anchor = t.from + r.lines.slice(0, r.row).reduce((n, l) => n + l.length + 1, 0) + cellEnd(r.lines[r.row], r.col);
      view.dispatch({ changes: { from: t.from, to: t.to, insert: text }, selection: { anchor }, scrollIntoView: true, userEvent: "input" });
      view.focus();
    },
    // 屏幕坐标 → 正文里的位置（拖进来的图片放在哪）
    posAt: (x, y) => view.posAtCoords({ x, y }),
    // 光标所在行是几级标题（0 = 正文）
    headingLevel: () => /^(#{1,6})\s/.exec(view.state.doc.lineAt(view.state.selection.main.head).text)?.[1].length ?? 0,
    cursor: () => view.state.selection.main.head,
    scrollTop: () => view.scrollDOM.scrollTop,
    focus: () => view.focus(),
  };
}
