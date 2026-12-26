// 备忘录的页面：左栏搜索、新建、列表（照 Apple 备忘录、Simplenote），右边是 Markdown 编辑器（照 Obsidian 实时预览，见 editor/index.js）。
// 一条一个 .md 文件，放在插件自己的文件夹（helper.files，数据文件夹下 data/memo/），文件名跟着第一行（标题）走。
// 打开就进入上次那一条（光标、滚动位置也回去）；停止打字 0.3 秒自动保存（和翻译的「输入文字时」一样），离开、收起、分离前再存一次；
// 平时不显示「已保存」，存失败才在上面显示红字（照 Apple 备忘录、Obsidian）。
// 存不成就停在这一条，不换条、不新建，免得新写的丢掉。读写文件这一层在 lib/store.js，这里只管页面。
// 一条从没写过字就离开不留文件；写过又删空的，离开时删掉（照 Apple 备忘录）。
// 删除照 Google Keep：不确认，挪进「最近删除」（插件文件夹里的 .trash/，文件名前面加删除时间），
// 底部弹「撤销」；左栏底部的「最近删除」里能恢复、立即删除、清空；超过 30 天的下次打开时清掉。
// 选中文字后点「记到备忘录」（功能 capture）：新建一条，内容就是这段文字，马上存。
// 「插入」菜单（照 Google 文档）：表格（旁边出格子选几行几列）、图片…（系统的「打开」）、分隔线。
// 图片（照 Typora、Obsidian）：粘贴、拖进来、「插入 → 图片…」都存进插件文件夹的 assets/，正文里写 ![](assets/名字)；
// 备忘录进最近删除时图片不动，永久删除（立即删除、清空、30 天到期）时清掉没有别的备忘录在用的；导出时图片复制到 .md 旁边的 assets/。
// 数据（helper.db）：last = { name, cursor, scroll } 上次那一条和位置；unsaved = 没存成的内容（见 lib/store.js）；sideHidden = 左栏收起了没有。

import { createEditor } from "./lib/editor.js";
import { L } from "./lib/lang.js";
import { ASSETS, IMAGE_EXTS, IMAGE_TYPES, fileNameFor, filterNotes, imagesIn, isImageName, pastedName, snippetOf, sortNotes, titleOf, whenOf } from "./lib/notes.js";
import { KEEP_DAYS, createStore } from "./lib/store.js";

const $ = (id) => document.getElementById(id);
const [side, list, search, menu] = ["side", "list", "search", "menu"].map($);
// 「撤销」提示条停留多久（Material 的 Snackbar 4～10 秒）
const UNDO_MS = 8000;

// 页面上写死的字（index.html 里留空），按界面语言填
search.placeholder = L("搜索", "Search");
$("new").title = L("新建备忘录（Ctrl+N）", "New note (Ctrl+N)");
$("more").title = L("更多选项", "More options");
$("menu-export").textContent = L("导出…", "Export…");
$("menu-reveal").textContent = L("打开文件所在的位置", "Open file location");
$("menu-delete").textContent = L("删除", "Delete");
$("trash-label").textContent = $("trash-title").textContent = L("最近删除", "Recently deleted");
$("trash-back").title = L("返回（Esc）", "Back (Esc)");
$("trash-note").textContent = L(`已删除的备忘录保留 ${KEEP_DAYS} 天，之后自动清除`, `Deleted notes are kept for ${KEEP_DAYS} days, then removed`);
$("trash-restore").textContent = L("恢复", "Restore");
$("trash-purge").textContent = L("立即删除", "Delete now");
$("trash-empty").textContent = L("清空", "Empty");
$("undo-text").textContent = L("已移至最近删除", "Moved to Recently deleted");
$("undo").textContent = L("撤销", "Undo");
$("insert").title = L("插入", "Insert");
$("insert-table-label").textContent = L("表格", "Table");
$("insert-image-label").textContent = L("图片…", "Image…");
$("insert-hr-label").textContent = L("分隔线", "Divider");
$("table-row-above").textContent = L("在上方插入行", "Insert row above");
$("table-row-below").textContent = L("在下方插入行", "Insert row below");
$("table-col-left").textContent = L("在左侧插入列", "Insert column left");
$("table-col-right").textContent = L("在右侧插入列", "Insert column right");
$("table-row-delete").textContent = L("删除行", "Delete row");
$("table-col-delete").textContent = L("删除列", "Delete column");
const untitled = () => L("未命名", "Untitled");
// 格式工具栏（照 Joplin、Bear；快捷键照 Typora）：悬停提示写名字和快捷键
const TOOL_TITLES = {
  bold: L("加粗（Ctrl+B）", "Bold (Ctrl+B)"),
  italic: L("斜体（Ctrl+I）", "Italic (Ctrl+I)"),
  strike: L("删除线（Alt+Shift+5）", "Strikethrough (Alt+Shift+5)"),
  bullet: L("无序列表（Ctrl+Shift+]）", "Bulleted list (Ctrl+Shift+])"),
  ordered: L("有序列表（Ctrl+Shift+[）", "Numbered list (Ctrl+Shift+[)"),
  task: L("任务列表", "Checklist"),
  quote: L("引用（Ctrl+Shift+Q）", "Quote (Ctrl+Shift+Q)"),
  code: L("代码（Ctrl+Shift+`）", "Code (Ctrl+Shift+`)"),
  link: L("链接（Ctrl+K）", "Link (Ctrl+K)"),
};
for (const [fmt, title] of Object.entries(TOOL_TITLES)) $(`fmt-${fmt}`).title = title;
// 「正文 / 标题」：Markdown 不给单个字设字号，放大字号就是标题级别（照 Apple 备忘录、Typora）
const STYLES = [L("正文", "Body"), L("标题 1", "Heading 1"), L("标题 2", "Heading 2"), L("标题 3", "Heading 3")];
$("style").title = L("文字样式", "Text style");
STYLES.forEach((name, n) => {
  const key = document.createElement("span");
  key.className = "key";
  key.textContent = `Ctrl+${n}`;
  $(`style-h${n}`).replaceChildren(name, key);
});

const ed = createEditor($("editor"), {
  onChange: () => store.edited(),
  // 光标挪到哪一行，工具栏的「正文 / 标题 n」跟着变（下拉里只有 1～3 级，手打的 4～6 级照样显示「标题 n」）
  onCursor: () => {
    const level = ed.headingLevel();
    $("style-name").textContent = STYLES[level] ?? L(`标题 ${level}`, `Heading ${level}`);
  },
  onOpenLink: (url) => /^https?:\/\//i.test(url) && helper.openUrl(url),
  zh: helper.lang !== "en",
  placeholderText: L("开始记录", "Start writing"),
  resolveImage,
});

const store = createStore({
  files: helper.files,
  db: helper.db,
  ed,
  onChange: render,
  onError: (e) => showError(e && L(`保存失败：${e.message}`, `Couldn't save: ${e.message}`)),
});
let query = "";
let loaded = null;
// inTrash = 正在看最近删除；picked = 选中的那条
let inTrash = false;
let picked = null;
// 还没跑完的 onEnter、还没插进正文的图片：页面被关掉前等它们
let entering = Promise.resolve();
let inserting = Promise.resolve();

// 「记到备忘录」先把文字写进硬盘，再载入列表：点完马上收起面板也不丢
helper.onEnter(({ code, text, state }) => {
  const captured = code === "capture" && text.trim() && !state?.keep ? store.capture(text) : null;
  entering = entering.then(() => enter(state, captured)).catch((e) => showError(e.message));
  return entering;
});

async function enter(state, captured) {
  loaded ??= load();
  try {
    await loaded;
  } catch (e) {
    loaded = null; // 下次打开再读一遍
    throw e;
  }
  if (state?.keep) {
    // 分离成独立窗口：接着面板里那一条，位置也一样（不再按 capture 新建一次）
    const n = store.notes.find((x) => x.name === state.name);
    if (n && !store.dirty()) store.show(n, state.cursor, state.scroll);
  } else if (captured) {
    const note = await captured;
    await setTrashView(false);
    clearSearch();
    await store.openCaptured(note);
  }
  ed.focus();
}

async function load() {
  const looks = Promise.all([helper.db.get("sideHidden").catch(() => false), helper.getSettings()]).then(([sideHidden, settings]) => {
    // 插件设置里的「字号」（默认值写在 plugin.json）：整个编辑区，标题、代码按比例跟着变（见 editor/index.js 的样子）
    const px = Number(settings.fontSize);
    if (px > 0) document.documentElement.style.setProperty("--memo-fs", `${px}px`);
    setSideHidden(!!sideHidden, false);
  });
  await Promise.all([looks, store.load()]);
}

// ───────── 打开、新建 ─────────

async function open(note) {
  if (note.name === store.cur.name) return ed.focus();
  if (await store.leave()) store.show(note);
  ed.focus();
}

// 当前这条还是空的就不再多建一条，只把光标放进去（照 Apple 备忘录）
async function newNote() {
  if (!ed.text().trim()) {
    if (query) clearSearch();
    return ed.focus();
  }
  if (await store.leave()) {
    clearSearch();
    store.showBlank();
  }
  ed.focus();
}

// 收起面板、分离、关窗口：先存编辑器里的，再等没做完的（刚打开就收起时，载入可能还没完）
helper.onPluginOut(async () => {
  await store.close();
  await Promise.all([entering, inserting]);
  await store.close();
});
// 回到窗口：别的程序（同步软件、别的编辑器）可能改过文件夹里的文件（照 Obsidian，在外面改了这边跟着变）
addEventListener("focus", () => loaded?.then(() => store.refresh(), () => {}));
// 分离成窗口：先存好，把这一条和位置带过去。宿主只等半秒，存得慢就先回话（没存成的由 lib/store.js 留着，窗口里接着存）
helper.onDetach(async () => {
  await Promise.race([entering.then(store.flush), new Promise((ok) => setTimeout(ok, 300))]);
  return { keep: true, name: store.cur.name, cursor: ed.cursor(), scroll: ed.scrollTop() };
});

function showError(text) {
  const el = $("error");
  el.hidden = !text;
  el.textContent = el.title = text ?? "";
}

// ───────── 列表 ─────────

// 列表里显示的：搜索过滤后的，新的在前；正在写的新备忘录（还没存）排在最上面（照 Apple 备忘录）
function shown() {
  const rows = filterNotes(sortNotes(store.notes), query);
  return store.cur.name === null && !query ? [null, ...rows] : rows;
}

function render() {
  renderTrashEntry();
  if (inTrash) return renderTrash();
  const { cur } = store;
  const rows = shown();
  list.replaceChildren(
    ...rows.map((n, i) => {
      const li = document.createElement("li");
      li.id = `note-${i}`; // 给 e2e 找（note-0 = 最上面一条）
      const isCur = n ? n.name === cur.name : true;
      li.classList.toggle("current", isCur);
      // 正在写的那条用编辑器里的字，免得标题等保存了才变
      const text = isCur ? ed.text() : n.text;
      const name = document.createElement("span");
      name.className = "name";
      name.textContent = titleOf(text) || (n ? untitled() : L("新备忘录", "New note"));
      const sub = document.createElement("span");
      sub.className = "sub";
      const time = document.createElement("span");
      time.className = "time";
      time.textContent = whenOf(n?.modified ?? Date.now());
      sub.append(time, snippetOf(text));
      li.append(name, sub);
      li.onclick = () => (n ? open(n) : ed.focus());
      li.oncontextmenu = (e) => {
        e.preventDefault();
        openMenu(n, li, e.clientX, e.clientY);
      };
      return li;
    }),
  );
  const empty = $("empty");
  empty.hidden = rows.length > 0;
  empty.textContent = L("未找到匹配的备忘录", "No matching notes");
}

function clearSearch() {
  if (!query && !search.value) return;
  search.value = query = "";
  render();
}

// 列表里 ↑ ↓ 换一条，回车进入编辑，Delete 删除（最近删除里是立即删除，先确认）
list.addEventListener("keydown", (e) => {
  if (inTrash) return trashKeys(e);
  const rows = shown();
  const { cur } = store;
  const at = rows.findIndex((n) => (n ? n.name === cur.name : cur.name === null));
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const next = rows[Math.min(Math.max(at + (e.key === "ArrowDown" ? 1 : -1), 0), rows.length - 1)];
    if (next) open(next).then(() => list.focus());
  } else if (e.key === "Enter") {
    e.preventDefault();
    ed.focus();
  } else if (e.key === "Delete" && at >= 0) {
    e.preventDefault();
    deleteNote(rows[at]).then(() => list.focus());
  }
});

search.addEventListener("input", () => {
  query = search.value;
  render();
});
search.addEventListener("keydown", (e) => {
  if (e.isComposing) return;
  if (e.key === "Escape" && search.value) {
    // 先清空搜索，不让面板跟着返回；已经是空的再按 Esc 照常返回
    e.preventDefault();
    clearSearch();
  } else if (e.key === "Enter") {
    e.preventDefault();
    const first = shown()[0];
    if (first) open(first);
    else ed.focus();
  } else if (e.key === "ArrowDown") {
    e.preventDefault();
    list.focus();
  }
});

// ───────── 左栏收起（Ctrl+\，照 Obsidian） ─────────

function setSideHidden(hidden, remember = true) {
  side.hidden = hidden;
  $("toggle-side").title = hidden ? L("展开侧栏（Ctrl+\\）", "Expand sidebar (Ctrl+\\)") : L("收起侧栏（Ctrl+\\）", "Collapse sidebar (Ctrl+\\)");
  if (remember) helper.db.set("sideHidden", hidden).catch(() => {});
}

// ───────── 菜单：导出、打开文件所在的位置、删除 ─────────

let menuFor = null; // { note（null = 还没存过的新备忘录）, anchor }

// byKeyboard：用键盘打开的才把焦点放到第一项（鼠标打开不显示焦点框，照 Windows 11 的菜单）
function openMenu(note, anchor, x, y, byKeyboard = false) {
  menuFor = { note, anchor };
  const blank = note === null && !ed.text().trim();
  $("menu-export").disabled = blank;
  menu.hidden = false;
  menu.style.left = `${Math.min(x, innerWidth - menu.offsetWidth - 4)}px`;
  menu.style.top = `${Math.min(y, innerHeight - menu.offsetHeight - 4)}px`;
  if (byKeyboard) menu.querySelector("button:not(:disabled)")?.focus();
}

const closeMenu = () => (menu.hidden = true);

menu.onclick = async (e) => {
  const act = e.target.dataset?.act;
  if (!act || !menuFor || e.target.disabled) return;
  closeMenu();
  let { note } = menuFor;
  // 对正在写的那条先存好，拿到最新的内容和文件名；存不成也照样能导出编辑器里的
  const isCur = !note || note.name === store.cur.name;
  if (isCur) {
    await store.flush();
    note = curNote();
  }
  if (act === "export") exportNote(note, isCur ? ed.text() : note.text);
  else if (act === "reveal") helper.files.reveal(note?.name ?? "").catch((err) => showError(err.message));
  else deleteNote(note);
};

// 导出：交给系统的「另存为」；用到的图片复制到 .md 旁边的 assets/（相对路径照样对得上，照 Joplin 导出的 _resources、Bear 的 TextBundle）
async function exportNote(note, text) {
  try {
    const path = await helper.saveFile({
      name: note?.name ?? fileNameFor(titleOf(text), []),
      text,
      filters: [{ name: "Markdown", extensions: ["md"] }],
    });
    const images = [...imagesIn(text)];
    if (path && images.length) {
      const sep = path.includes("\\") ? "\\" : "/";
      const dir = path.slice(0, path.lastIndexOf(sep) + 1);
      const results = await Promise.allSettled(images.map((p) => helper.files.copyOut(p, dir + p.split("/").join(sep))));
      const missing = results.filter((r) => r.status === "rejected").length;
      if (missing) showError(L(`已导出，但有 ${missing} 张图片未找到`, `Exported, but ${missing} images were missing`));
    }
  } catch (e) {
    showError(L(`导出失败：${e.message}`, `Couldn't export: ${e.message}`));
  }
  ed.focus();
}

// ───────── 图片 ─────────

// 正文里的图片地址 → 页面能显示的：assets/ 下的交给插件数据文件夹（helper.files.url），网址、data: 照用，别的（跑出文件夹的）不显示
function resolveImage(src) {
  if (/^(https?:|data:image\/)/i.test(src)) return src;
  const path = [...imagesIn(`![](${src})`)][0];
  return path ? helper.files.url(path) : "";
}

const unsupported = () => showError(L(`不支持的图片格式（仅支持 ${IMAGE_EXTS.join("、")}）`, `Unsupported image format (use ${IMAGE_EXTS.join(", ")})`));

// 存一个图片文件（粘贴、拖进来的 File），返回它的名字；类型不认识返回 null
async function saveImageFile(file) {
  const ext = IMAGE_TYPES[file.type];
  if (!ext) return null;
  const name = await store.imageName(file.name && isImageName(file.name) && file.name !== "image.png" ? file.name : pastedName(ext));
  await helper.files.writeBytes(`${ASSETS}/${name}`, await file.arrayBuffer());
  return name;
}

// 页面被关掉前要等图片插完
function whileInserting(work) {
  inserting = Promise.allSettled([inserting, work]);
  return work;
}

// 粘贴、拖进来的文件：图片存好插进 pos（不写就是光标处），别的类型提示不支持。存的时候换到别的条了，仍插进原来那条
const insertImageFiles = (files, pos) => whileInserting(saveAndInsert(files, pos));
async function saveAndInsert(files, pos) {
  const doc = store.cur;
  const names = [];
  let skipped = false;
  for (const f of files) {
    try {
      const name = await saveImageFile(f);
      if (name) names.push(name);
      else skipped = true;
    } catch (e) {
      showError(L(`图片保存失败：${e.message}`, `Couldn't save image: ${e.message}`));
      return;
    }
  }
  if (skipped) unsupported();
  else showError(null);
  if (names.length) await store.insertImages(doc, names, pos);
}

// 「插入 → 图片…」：系统的「打开」，可以多选；文件由宿主直接复制进来，不经过网页
async function pickImages() {
  const doc = store.cur;
  let picked;
  try {
    picked = await helper.openFile({ filters: [{ name: L("图片", "Images"), extensions: IMAGE_EXTS }], multiple: true });
  } catch (e) {
    return showError(e.message);
  }
  await whileInserting(copyAndInsert(doc, picked));
}

async function copyAndInsert(doc, picked) {
  const names = [];
  for (const f of picked) {
    if (!isImageName(f.name)) {
      unsupported();
      continue;
    }
    try {
      const name = await store.imageName(f.name);
      await helper.files.copyIn(f.path, `${ASSETS}/${name}`);
      names.push(name);
    } catch (e) {
      showError(L(`图片保存失败：${e.message}`, `Couldn't save image: ${e.message}`));
    }
  }
  if (names.length) await store.insertImages(doc, names);
  else ed.focus();
}

// 粘贴：剪贴板里只有图片（截图、在资源管理器里复制的图片文件）才当图片插；同时带文字的（如从 Word、Excel 复制）照常贴文字
const editorDom = $("editor");
editorDom.addEventListener(
  "paste",
  (e) => {
    const files = [...(e.clipboardData?.files ?? [])];
    if (!files.length || e.clipboardData.getData("text/plain")) return;
    e.preventDefault();
    e.stopPropagation();
    insertImageFiles(files);
  },
  true,
);
// 拖进来：图片放在松手的位置（拖文字照旧交给编辑器）
editorDom.addEventListener(
  "dragover",
  (e) => {
    if (!e.dataTransfer?.types.includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  },
  true,
);
editorDom.addEventListener(
  "drop",
  (e) => {
    const files = [...(e.dataTransfer?.files ?? [])];
    if (!files.length) return;
    e.preventDefault();
    e.stopPropagation();
    insertImageFiles(files, ed.posAt(e.clientX, e.clientY) ?? undefined);
  },
  true,
);

// ───────── 表格的右键菜单 ─────────

// 在表格格子上点右键（照 Typora、Obsidian 新版）：插入行 / 列、删除行 / 列；编辑区别处还是系统的剪切 / 复制 / 粘贴。
// 表头上面不能插入行、表头不能删，只剩一列时不能删列：这几项灰掉。
// 打开时焦点放到第一项（方向键选菜单，不再挪正文里的光标；鼠标打开的不显示焦点框，照 Windows 11 的菜单）；
// 菜单开着时再在别处右键，先收起它
const tableMenu = $("table-menu");
let menuCell = null;
editorDom.addEventListener("contextmenu", (e) => {
  tableMenu.hidden = true;
  const cell = ed.tableCellAt(e.target, e.clientX, e.clientY);
  if (!cell) return;
  e.preventDefault();
  menuCell = cell;
  $("table-row-above").disabled = $("table-row-delete").disabled = cell.row <= 1;
  $("table-col-delete").disabled = cell.cols < 2;
  tableMenu.hidden = false;
  tableMenu.style.left = `${Math.min(e.clientX, innerWidth - tableMenu.offsetWidth - 4)}px`;
  tableMenu.style.top = `${Math.min(e.clientY, innerHeight - tableMenu.offsetHeight - 4)}px`;
  tableMenu.querySelector("button:not(:disabled)").focus();
});
tableMenu.onclick = (e) => {
  const op = e.target.closest("button")?.dataset.op;
  if (!op || e.target.disabled) return;
  tableMenu.hidden = true;
  ed.tableOp(menuCell, op);
};

// ───────── 「插入」菜单 ─────────

const GRID_COLS = 8;
const GRID_ROWS = 6;
let gridSize = [3, 3]; // [行, 列]
for (let i = 0; i < GRID_COLS * GRID_ROWS; i++) {
  const cell = document.createElement("span");
  cell.dataset.row = Math.floor(i / GRID_COLS) + 1;
  cell.dataset.col = (i % GRID_COLS) + 1;
  $("table-cells").append(cell);
}
function setGrid(rows, cols) {
  gridSize = [Math.min(Math.max(rows, 1), GRID_ROWS), Math.min(Math.max(cols, 1), GRID_COLS)];
  for (const c of $("table-cells").children) c.classList.toggle("on", c.dataset.row <= gridSize[0] && c.dataset.col <= gridSize[1]);
  $("table-size").textContent = L(`${gridSize[1]} 列 × ${gridSize[0]} 行`, `${gridSize[1]} × ${gridSize[0]}`);
}
function closeInsert() {
  $("insert-menu").hidden = $("table-grid").hidden = true;
}
// 格子贴在「插入」菜单左边，和「表格」那一项对齐（菜单靠右，右边没地方）
function openGrid(byKeyboard) {
  const grid = $("table-grid");
  const item = $("insert-table").getBoundingClientRect();
  grid.hidden = false;
  setGrid(3, 3);
  grid.style.left = `${Math.max(4, $("insert-menu").getBoundingClientRect().left - grid.offsetWidth - 4)}px`;
  grid.style.top = `${item.top - 4}px`;
  if (byKeyboard) grid.focus();
}
function insertTableNow() {
  closeInsert();
  ed.insertTable(...gridSize);
}
$("insert").onclick = (e) => {
  e.stopPropagation();
  const m = $("insert-menu");
  if (!m.hidden) return closeInsert();
  closeMenu();
  $("style-menu").hidden = true;
  const r = $("insert").getBoundingClientRect();
  m.hidden = false;
  m.style.left = `${Math.max(4, r.right - m.offsetWidth)}px`;
  m.style.top = `${r.bottom + 4}px`;
  if (e.detail === 0) $("insert-table").focus();
};
$("insert-table").onmouseenter = () => openGrid(false);
$("insert-image").onmouseenter = $("insert-hr").onmouseenter = () => ($("table-grid").hidden = true);
$("insert-menu").onclick = (e) => {
  const act = e.target.closest("[data-insert]")?.dataset.insert;
  if (act === "table") return openGrid(e.detail === 0);
  closeInsert();
  if (act === "image") pickImages();
  else if (act === "hr") ed.format("hr");
};
$("table-cells").onmouseover = (e) => e.target.dataset.row && setGrid(Number(e.target.dataset.row), Number(e.target.dataset.col));
$("table-cells").onclick = (e) => e.target.dataset.row && insertTableNow();
// 键盘：方向键改大小，回车插入
$("table-grid").onkeydown = (e) => {
  const [r, c] = gridSize;
  const moves = { ArrowUp: [r - 1, c], ArrowDown: [r + 1, c], ArrowLeft: [r, c - 1], ArrowRight: [r, c + 1] };
  if (moves[e.key]) {
    e.preventDefault();
    setGrid(...moves[e.key]);
  } else if (e.key === "Enter") {
    e.preventDefault();
    insertTableNow();
  }
};
for (const b of document.querySelectorAll("#insert, #insert-menu button, #table-cells")) b.addEventListener("mousedown", (e) => e.preventDefault());

const curNote = () => store.notes.find((n) => n.name === store.cur.name) ?? null;

// 删除（照 Google Keep）：不确认，挪进最近删除，底部弹「撤销」。删的是正在写的那条：先存好，最新的内容一起进最近删除；存不成就不删
async function deleteNote(note) {
  const isCur = !note || note.name === store.cur.name;
  if (isCur) {
    if (!(await store.flush())) return;
    note = curNote();
  }
  const rows = shown();
  const at = rows.indexOf(note);
  let entry = null;
  if (note) {
    try {
      entry = await store.toTrash(note);
    } catch (e) {
      showError(L(`删除失败：${e.message}`, `Couldn't delete: ${e.message}`));
      return;
    }
  }
  if (isCur) {
    // 删完选中下面一条（最后一条就选上面的），一条都没有了就是空白的新备忘录；还没存过的空白新备忘录直接丢掉
    const left = rows.filter((n) => n && n !== note);
    const next = left[Math.min(Math.max(at, 0), left.length - 1)];
    if (next) store.show(next);
    else store.showBlank();
  } else render();
  if (entry) showUndo(entry);
  ed.focus();
}

// ───────── 撤销提示条 ─────────

let undoTimer;
function showUndo(entry) {
  const bar = $("undo-bar");
  bar.hidden = false;
  $("undo").onclick = async () => {
    hideUndo();
    await restore(entry);
  };
  clearTimeout(undoTimer);
  undoTimer = setTimeout(hideUndo, UNDO_MS);
}
function hideUndo() {
  clearTimeout(undoTimer);
  $("undo-bar").hidden = true;
}

// ───────── 最近删除 ─────────

// 恢复：挪回备忘录里，打开它（正在写的存不成就只恢复，不打开）
async function restore(entry) {
  let note;
  try {
    note = await store.restore(entry);
  } catch (e) {
    showError(L(`恢复失败：${e.message}`, `Couldn't restore: ${e.message}`));
    return;
  }
  if (inTrash) setTrashView(false);
  if (await store.leave()) store.show(note);
  else render();
  ed.focus();
}

// 立即删除：改不回来，先在按钮旁确认（照 Apple 备忘录）
async function purge(entry, anchor) {
  const title = titleOf(entry.text) || untitled();
  const ok = await helper.confirm(anchor, {
    title: L(`永久删除「${title}」？`, `Delete "${title}" permanently?`),
    description: L("删除后无法恢复。", "This can't be undone."),
    okText: L("删除", "Delete"),
    danger: true,
  });
  if (!ok) return;
  const at = sortedTrash().indexOf(entry);
  const e = await store.purge([entry]);
  if (e) return showError(L(`删除失败：${e.message}`, `Couldn't delete: ${e.message}`));
  const left = sortedTrash();
  picked = left[Math.min(at, left.length - 1)] ?? null;
  render();
}

// 清空：最近删除里的全部永久删掉，先在按钮旁确认（照 Google Keep 的 Empty Trash）；删不掉的留在里面并报错
async function purgeAll() {
  const ok = await helper.confirm($("trash-empty"), {
    title: L("清空最近删除？", "Empty Recently deleted?"),
    description: L(`将永久删除这 ${store.trash.length} 条备忘录，此操作无法撤销。`, `${store.trash.length} notes will be deleted permanently. This can't be undone.`),
    okText: L("清空", "Empty"),
    danger: true,
  });
  if (!ok) return;
  const e = await store.purge([...store.trash]);
  if (e) showError(L(`删除失败：${e.message}`, `Couldn't delete: ${e.message}`));
  picked = sortedTrash()[0] ?? null;
  render();
  list.focus();
}

const sortedTrash = () => [...store.trash].sort((a, b) => b.deletedAt - a.deletedAt);

// 进出最近删除：进去前把正在写的存好（存不成就不进去）；左栏顶部换成「← 最近删除」，右边换成只读的内容和「恢复」「立即删除」
async function setTrashView(on) {
  if (on === inTrash) return;
  if (on) {
    if (!(await store.leave())) return;
    hideUndo();
    picked = sortedTrash()[0] ?? null;
  }
  inTrash = on;
  for (const id of ["side-top", "tools", "more", "editor"]) $(id).hidden = on;
  $("trash-head").hidden = $("trash-view").hidden = !on;
  render();
  if (on) list.focus();
  else ed.focus();
}

function renderTrashEntry() {
  $("trash-entry").classList.toggle("on", inTrash);
  $("trash-count").textContent = store.trash.length || "";
  const n = store.unreadable;
  $("unreadable").hidden = !n || inTrash;
  $("unreadable").textContent = L(
    `有 ${n} 个文件过大或无法读取，未显示`,
    n === 1 ? "1 file is too large or can't be read, so it isn't shown" : `${n} files are too large or can't be read, so they aren't shown`,
  );
}

function renderTrash() {
  const rows = sortedTrash();
  list.replaceChildren(
    ...rows.map((t, i) => {
      const li = document.createElement("li");
      li.id = `trash-${i}`;
      li.classList.toggle("current", t === picked);
      const name = document.createElement("span");
      name.className = "name";
      name.textContent = titleOf(t.text) || untitled();
      const sub = document.createElement("span");
      sub.className = "sub";
      const time = document.createElement("span");
      time.className = "time";
      time.textContent = L(`${whenOf(t.deletedAt)} 删除`, `Deleted ${whenOf(t.deletedAt)}`);
      sub.append(time, snippetOf(t.text));
      li.append(name, sub);
      li.onclick = () => {
        picked = t;
        render();
      };
      return li;
    }),
  );
  const empty = $("empty");
  empty.hidden = rows.length > 0;
  empty.textContent = L("最近删除中没有备忘录", "Nothing in Recently deleted");
  $("trash-empty").hidden = rows.length === 0;
  $("trash-bar").hidden = !picked;
  $("trash-text").textContent = picked?.text ?? "";
}

// 最近删除的列表里 ↑ ↓ 选，Delete 立即删除
function trashKeys(e) {
  const rows = sortedTrash();
  const at = rows.indexOf(picked);
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    picked = rows[Math.min(Math.max(at + (e.key === "ArrowDown" ? 1 : -1), 0), rows.length - 1)] ?? null;
    render();
  } else if (e.key === "Delete" && picked) {
    e.preventDefault();
    purge(picked, $(`trash-${at}`));
  }
}

// ───────── 格式工具栏 ─────────

// 按下时不让按钮抢走焦点：编辑区里选中的字、光标都还在，点完接着打字
for (const b of document.querySelectorAll("#tools button, #style-menu button")) b.addEventListener("mousedown", (e) => e.preventDefault());
document.querySelectorAll("[data-fmt]").forEach((b) => {
  b.onclick = () => {
    $("style-menu").hidden = true;
    ed.format(b.dataset.fmt);
  };
});
$("style").onclick = (e) => {
  e.stopPropagation();
  const m = $("style-menu");
  if (!m.hidden) return (m.hidden = true);
  closeMenu();
  const r = $("style").getBoundingClientRect();
  m.hidden = false;
  m.style.left = `${Math.min(r.left, innerWidth - m.offsetWidth - 4)}px`;
  m.style.top = `${r.bottom + 4}px`;
};

// ───────── 按键、事件 ─────────

$("new").onclick = newNote;
$("trash-entry").onclick = () => setTrashView(!inTrash);
$("trash-back").onclick = () => setTrashView(false);
$("trash-restore").onclick = () => picked && restore(picked);
$("trash-purge").onclick = () => picked && purge(picked, $("trash-purge"));
$("trash-empty").onclick = purgeAll;
$("toggle-side").onclick = () => setSideHidden(!side.hidden);
$("more").onclick = (e) => {
  e.stopPropagation();
  if (!menu.hidden) return closeMenu();
  const r = $("more").getBoundingClientRect();
  // e.detail = 0：按回车、空格点的（键盘）
  openMenu(curNote(), $("more"), r.right - menu.offsetWidth, r.bottom + 4, e.detail === 0);
  // 菜单要先显示出来才量得到宽度，再靠右对齐到按钮
  menu.style.left = `${Math.max(4, r.right - menu.offsetWidth)}px`;
};
document.addEventListener("click", (e) => {
  if (!menu.contains(e.target)) closeMenu();
  if (!tableMenu.contains(e.target)) tableMenu.hidden = true;
  if (!$("style-menu").contains(e.target)) $("style-menu").hidden = true;
  if (!$("insert-menu").contains(e.target) && !$("table-grid").contains(e.target)) closeInsert();
});
document.addEventListener("contextmenu", (e) => {
  // 编辑区里留给系统的剪切 / 复制 / 粘贴菜单，别处不弹
  if ($("editor").contains(e.target)) return;
  e.preventDefault();
  tableMenu.hidden = true;
});

window.addEventListener("keydown", (e) => {
  const ctrl = e.ctrlKey && !e.altKey && !e.metaKey;
  if (ctrl && !e.shiftKey && e.code === "KeyN") {
    e.preventDefault();
    setTrashView(false).then(newNote);
  } else if (ctrl && e.shiftKey && e.code === "KeyF") {
    e.preventDefault();
    if (side.hidden) setSideHidden(false);
    search.focus();
    search.select();
  } else if (ctrl && !e.shiftKey && e.code === "Backslash") {
    e.preventDefault();
    setSideHidden(!side.hidden);
  } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !e.defaultPrevented && !(menu.hidden && $("insert-menu").hidden && tableMenu.hidden)) {
    // 菜单里上下选（选表格大小的格子自己接方向键）
    e.preventDefault();
    const open = [menu, $("insert-menu"), tableMenu].find((m) => !m.hidden);
    const items = [...open.querySelectorAll("button:not(:disabled)")];
    const at = items.indexOf(document.activeElement);
    items[(at + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
  } else if (e.key === "Escape" && !(menu.hidden && $("style-menu").hidden && $("insert-menu").hidden && tableMenu.hidden)) {
    // 先关菜单，不让面板跟着返回（确认气泡的 Esc 由它自己接）
    e.preventDefault();
    closeMenu();
    tableMenu.hidden = true;
    $("style-menu").hidden = true;
    closeInsert();
    ed.focus();
  } else if (e.key === "Escape" && inTrash && !e.defaultPrevented) {
    // 最近删除里按 Esc 先回到备忘录，不让面板跟着返回（确认气泡的 Esc 由它自己先接）
    e.preventDefault();
    setTrashView(false);
  }
});
