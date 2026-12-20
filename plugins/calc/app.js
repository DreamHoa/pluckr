// 计算稿纸的页面，两种样子：
// - 自动运行区（where = "auto"，划到算式时面板顶部一条）：算式 = 结果，点结果复制；
// - 稿纸（面板里或独立窗口）：一行一个算式，结果显示在这一行右边，点一下复制；右边一栏是保存过的稿纸。
// 保存是手动的（Ctrl+S / 「保存」）。正在写的内容（草稿）随打随存进 db，面板收起、分离成窗口、重启都不丢，但不进右栏。
// 打开时：上次停在保存过、之后没再改的稿纸上，就从一张空白稿纸开始（保存过的在右栏点开）；分离成窗口不算重新打开。
// 数据（helper.db）：sheets = [{ id, title, text, updated }]（新的在前），
// draft = { id: 对应哪张（null = 没保存过）, text, title: 没保存过的稿纸先起的名字（可没有） }。

import { evaluate, format, layout, plain, pretty } from "./lib/calc.js";
import { L } from "./lib/lang.js";

const $ = (id) => document.getElementById(id);
const [bar, pad, editor, results, list] = ["bar", "pad", "editor", "results", "list"].map($);

// 页面上写死的字（index.html 里留空），按界面语言填
$("title").title = L("点击重命名", "Click to rename");
$("dirty").textContent = L("● 未保存", "● Unsaved");
$("clear").textContent = L("清空", "Clear");
Object.assign($("save"), { textContent: L("保存", "Save"), title: L("保存（Ctrl+S）", "Save (Ctrl+S)") });
editor.placeholder = L("一行一个算式，如 28*325+1231-213", "One calculation per line, like 28*325+1231-213");
Object.assign($("new"), { textContent: L("＋ 新建", "+ New"), title: L("新建（Ctrl+N）", "New (Ctrl+N)") });
$("empty").textContent = L("已保存的稿纸显示在此处", "Saved sheets appear here");
document.querySelector('[data-act="rename"]').textContent = L("重命名", "Rename");
document.querySelector('[data-act="delete"]').textContent = L("删除", "Delete");
const LINE = 30; // 行高，和样式里的 --line 一致

helper.onEnter(({ text, where, state }) => {
  if (where === "auto") showBar(text);
  else showPad(text, state?.keep);
});

// 分离成窗口：窗口里接着现在这张，不换成空白稿纸
helper.onDetach(() => ({ keep: true }));

// ───────── 自动运行区 ─────────

function showBar(text) {
  const r = evaluate(text);
  // 正则认了但算不了（极少见）：收起自动运行区，不占地方
  if (!r) {
    helper.outPlugin();
    return;
  }
  // 算式排好版：运算符两边空一格、换颜色，符号保持原样；后面是 = 和结果
  const expr = span("expr", "");
  for (const p of layout(text).parts) expr.append(p.op ? span("op", p.text) : p.text);
  expr.append(span("eq", " ="));
  expr.title = text.trim();
  const out = r.error ? span("error", r.error) : span("result value", format(r.value));
  if (!r.error) {
    out.title = L("点击复制", "Click to copy");
    out.onclick = () => copy(r.value);
  }
  bar.replaceChildren(expr, out);
  bar.hidden = false;
  // 算式太长时换行，自动运行区的高度跟着内容走
  helper.setHeight(Math.ceil(bar.getBoundingClientRect().height));
}

// ───────── 稿纸 ─────────

let sheets = [];
let draft = { id: null, text: "" };
let loading = null;
let pending = false; // 草稿改了还没写进 db
let saveTimer;

async function showPad(text, keep) {
  // 读失败就下次打开再读，不带着空的稿纸往下走（不然一保存就把原来存的盖掉了）
  loading ??= load(keep).catch((e) => {
    loading = null;
    throw e;
  });
  await loading;
  pad.hidden = false;
  // 带着算式打开（文字面板里点「计算」、从面板再打开已分离的窗口）：加成新的一行。只是关键字（从搜索打开）不算
  if (text && evaluate(text)) appendLine(pretty(text).replace(/ =$/, ""));
  editor.focus();
}

async function load(keep) {
  sheets = (await helper.db.get("sheets")) ?? [];
  draft = (await helper.db.get("draft")) ?? { id: null, text: "" };
  if (draft.id && !current()) draft.id = null;
  // 已保存、没再改：这次从空白稿纸开始，并写回 db（之后分离成窗口时读到的也是这张空白的）
  if (!keep && current() && !dirty()) {
    draft = { id: null, text: "" };
    pending = true;
    flush();
  }
  editor.value = draft.text;
  render();
}

const current = () => sheets.find((s) => s.id === draft.id);
const dirty = () => (current() ? current().text !== draft.text : draft.text.trim() !== "");

function appendLine(expr) {
  const lines = editor.value.split("\n").filter((l) => l.trim());
  // 已经是最后一行就不重复加（例如带着算式打开后又分离成窗口，窗口会再收到一次）
  if (lines.at(-1)?.trim() === expr) return;
  const v = editor.value;
  editor.value = v + (v && !v.endsWith("\n") ? "\n" : "") + expr;
  editor.selectionStart = editor.selectionEnd = editor.value.length;
  edited();
}

function edited(e) {
  // 按回车结束一行：刚写完的那行是算式就排好版（运算符两边空一格），光标跟着挪
  if (e?.inputType === "insertLineBreak") formatLineBefore(editor.selectionStart);
  draft.text = editor.value;
  render();
  pending = true;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(flush, 300);
}

function formatLineBefore(caret) {
  const v = editor.value;
  const end = v.lastIndexOf("\n", caret - 1); // 刚按的回车
  if (end < 0) return;
  const start = v.lastIndexOf("\n", end - 1) + 1;
  const line = v.slice(start, end);
  const p = pretty(line);
  if (!p || p === line) return;
  editor.value = v.slice(0, start) + p + v.slice(end);
  editor.selectionStart = editor.selectionEnd = caret + p.length - line.length;
}

// 草稿马上写进 db（打字停下 300 毫秒、失去焦点、页面要被关掉前）。
// 没写成功就还算没存，下次失焦、再打字时再写
async function flush() {
  if (!pending) return;
  pending = false;
  clearTimeout(saveTimer);
  try {
    await helper.db.set("draft", draft);
  } catch {
    pending = true;
  }
}

function setDraft(d) {
  draft = d;
  editor.value = d.text;
  pending = true;
  flush();
  render();
  editor.focus();
}

function render() {
  const lines = editor.value.split("\n");
  editor.style.height = `${lines.length * LINE}px`;
  results.replaceChildren(
    ...lines.map((line) => {
      const row = document.createElement("div");
      const r = evaluate(line);
      if (r?.error) row.append(span("error", r.error));
      else if (r) {
        const v = span("value", `= ${format(r.value)}`);
        v.title = L("点击复制", "Click to copy");
        v.onclick = () => copy(r.value);
        row.append(v);
      }
      return row;
    }),
  );
  if (!renaming) $("title").textContent = titleNow() ?? L("未命名", "Untitled");
  $("dirty").hidden = !dirty();
  renderList();
}

function renderList() {
  list.replaceChildren(
    ...sheets.map((s, i) => {
      const li = document.createElement("li");
      li.id = `sheet-${i}`; // 给 e2e 找（sheet-0 = 最新的一张）
      li.classList.toggle("current", s.id === draft.id);
      li.append(span("name", s.title), span("time", when(s.updated)));
      li.onclick = () => s.id !== draft.id && guard(li, () => setDraft({ id: s.id, text: s.text }));
      li.oncontextmenu = (e) => {
        e.preventDefault();
        openMenu(s, li, e.clientX, e.clientY);
      };
      return li;
    }),
  );
  $("empty").hidden = sheets.length > 0;
}

// 现在这张的名字：保存过的用列表里的，没保存过的用先起的（都没有 = undefined）
const titleNow = () => current()?.title ?? draft.title;

// then：存好以后接着做的（有没保存的改动时点「新建」、换一张，在确认气泡里选了「保存」）
async function save(then) {
  flush();
  if (!draft.text.trim()) {
    toast(L("稿纸为空", "Nothing to save"));
    return;
  }
  // 第一次保存还没起名：先在上面起名（第一行填好），回车再存
  if (!titleNow()) {
    editTitle(titleOf(draft.text), () => save(then));
    return;
  }
  const now = Date.now();
  let s = current();
  if (s) {
    s.text = draft.text;
    s.updated = now;
    sheets = [s, ...sheets.filter((x) => x !== s)];
  } else {
    s = { id: now.toString(36), title: draft.title, text: draft.text, updated: now };
    sheets.unshift(s);
    draft = { id: s.id, text: draft.text };
  }
  try {
    await helper.db.set("sheets", sheets);
    await helper.db.set("draft", draft);
  } catch (e) {
    render();
    toast(L(`保存失败：${e.message}`, `Couldn't save: ${e.message}`));
    return;
  }
  render();
  toast(L("已保存", "Saved"));
  then?.();
}

// 名字默认取第一个不空的行
const titleOf = (text) => [...(text.split("\n").find((l) => l.trim()) ?? L("未命名", "Untitled")).trim()].slice(0, 20).join("");

// 有没保存的改动时，在被点的地方（anchor：「新建」按钮、右栏的那一项）问一句：保存 / 不保存 / 取消（照记事本）
async function guard(anchor, action) {
  if (!dirty()) return action();
  const name = titleNow() ?? L("未命名", "Untitled");
  const pick = await helper.confirm(anchor, {
    title: L(`是否保存对「${name}」的更改？`, `Save changes to "${name}"?`),
    buttons: [
      { text: L("不保存", "Don't save"), value: "discard" },
      { text: L("保存", "Save"), value: "save", primary: true },
    ],
  });
  if (pick === "save") save(action);
  else if (pick === "discard") action();
  else editor.focus();
}

function newSheet() {
  guard($("new"), () => setDraft({ id: null, text: "" }));
}

// 清空当前稿纸的内容（已保存的那份不动，要存成空的得再按保存）
async function clearSheet() {
  if (!editor.value) return;
  const ok = await helper.confirm($("clear"), {
    title: L("清空当前稿纸？", "Clear this sheet?"),
    description: L("已保存的版本不受影响。", "The saved version isn't affected."),
    okText: L("清空", "Clear"),
    danger: true,
  });
  if (ok) {
    editor.value = "";
    edited();
  }
  editor.focus();
}

// ───────── 起名 / 改名（点上面的名字；第一次保存时也走这里） ─────────

let renaming = false;

// value：输入框里先填的；then：起好名以后接着做的（第一次保存）
function editTitle(value = titleNow() ?? "", then) {
  if (renaming) return;
  renaming = true;
  const input = document.createElement("input");
  input.id = "title-input";
  input.value = value;
  input.placeholder = L("输入稿纸名称", "Enter a name");
  $("title").replaceChildren(input);
  input.focus();
  input.select();
  let done = false;
  const finish = async (ok) => {
    if (done) return;
    done = true;
    renaming = false;
    const t = [...input.value.trim()].slice(0, 40).join("");
    if (ok && t) {
      if (current()) {
        current().title = t;
        await helper.db.set("sheets", sheets);
      } else {
        draft.title = t;
        pending = true;
        flush();
      }
    }
    render();
    editor.focus();
    if (ok && t) then?.();
  };
  input.onkeydown = (e) => {
    if (e.key === "Enter") {
      // 吃掉这次回车：finish 会把光标挪回稿纸，不拦的话这个回车会接着打进稿纸，多出一个空行
      e.preventDefault();
      finish(true);
    }
    if (e.key === "Escape") {
      e.preventDefault(); // 只是取消起名，不让面板跟着返回
      finish(false);
    }
  };
  input.onblur = () => finish(true);
}

// ───────── 右键菜单：改名、删除 ─────────

let menuFor = null;

function openMenu(sheet, li, x, y) {
  menuFor = { sheet, li };
  const m = $("menu");
  m.hidden = false;
  m.style.left = `${Math.min(x, innerWidth - m.offsetWidth - 4)}px`;
  m.style.top = `${Math.min(y, innerHeight - m.offsetHeight - 4)}px`;
}

const closeMenu = () => ($("menu").hidden = true);

$("menu").onclick = (e) => {
  const act = e.target.dataset?.act;
  if (!act || !menuFor) return;
  closeMenu();
  const { sheet, li } = menuFor;
  if (act === "rename") rename(sheet, li);
  else confirmRemove(sheet, li);
};

// 在右栏被右键的那一项旁问一句
async function confirmRemove(sheet, li) {
  const ok = await helper.confirm(li, {
    title: L(`删除「${sheet.title}」？`, `Delete "${sheet.title}"?`),
    description: L("此操作无法撤销。", "This can't be undone."),
    okText: L("删除", "Delete"),
    danger: true,
  });
  if (ok) await remove(sheet);
  editor.focus();
}

function rename(sheet, li) {
  const input = document.createElement("input");
  input.value = sheet.title;
  li.replaceChildren(input);
  li.onclick = null;
  input.focus();
  input.select();
  let done = false;
  const finish = async (ok) => {
    if (done) return;
    done = true;
    const t = input.value.trim();
    if (ok && t && t !== sheet.title) {
      sheet.title = t;
      await helper.db.set("sheets", sheets);
    }
    render();
  };
  input.onkeydown = (e) => {
    if (e.key === "Enter") {
      // 吃掉这次回车：finish 会把光标挪回稿纸，不拦的话这个回车会接着打进稿纸，多出一个空行
      e.preventDefault();
      finish(true);
    }
    if (e.key === "Escape") {
      e.preventDefault(); // 只是取消改名，不让面板跟着返回
      finish(false);
    }
  };
  input.onblur = () => finish(true);
}

async function remove(sheet) {
  sheets = sheets.filter((s) => s !== sheet);
  await helper.db.set("sheets", sheets);
  // 删的是正在看的那张：内容留在稿纸上，变成没保存过的
  if (draft.id === sheet.id) {
    draft.id = null;
    pending = true;
    flush();
  }
  render();
}

// ───────── 按键、事件 ─────────

editor.addEventListener("input", edited);
editor.addEventListener("blur", flush);
// 面板藏起、返回、分离成窗口、关窗口前，宿主等这里存完再卸掉页面
helper.onPluginOut(flush);
$("save").onclick = () => save();
$("new").onclick = newSheet;
$("clear").onclick = clearSheet;
$("title").onclick = () => editTitle();
// 点稿纸下面的空白处也能接着写
$("scroll").addEventListener("mousedown", (e) => {
  if (e.target.id === "sheet" || e.target.id === "scroll") {
    e.preventDefault();
    editor.focus();
    editor.selectionStart = editor.selectionEnd = editor.value.length;
  }
});
document.addEventListener("click", (e) => {
  if (!$("menu").contains(e.target)) closeMenu();
});
document.addEventListener("contextmenu", (e) => e.preventDefault());

window.addEventListener("keydown", (e) => {
  const ctrl = e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey;
  if (ctrl && e.code === "KeyS") {
    e.preventDefault();
    save();
  } else if (ctrl && e.code === "KeyN") {
    e.preventDefault();
    newSheet();
  } else if (e.key === "Escape" && !$("menu").hidden) {
    // 先关菜单，不让面板跟着返回（确认气泡的 Esc 由它自己接）
    e.preventDefault();
    closeMenu();
    editor.focus();
  }
});

// ───────── 小工具 ─────────

function span(cls, text) {
  const el = document.createElement("span");
  el.className = cls;
  el.textContent = text;
  return el;
}

async function copy(value) {
  await helper.copyText(plain(value));
  toast(L(`已复制 ${plain(value)}`, `Copied ${plain(value)}`));
}

let toastTimer;
function toast(text) {
  const t = $("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), 1500);
}

function when(ms) {
  const d = new Date(ms);
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}
