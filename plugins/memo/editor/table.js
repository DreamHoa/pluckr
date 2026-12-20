// 表格的纯逻辑（照 Obsidian 的 Advanced Tables 插件、Joplin）：读一张 Markdown 表格、补齐列宽排好竖线、
// 算每一格在原文里的位置、Tab / Enter 去哪一格。不依赖 CodeMirror，单元测试在 test/table.test.mjs。
// 表格的原文按行给：第 0 行表头，第 1 行是分隔行（--- 和对齐的 :），第 2 行起是内容。

// 中文、日文、韩文、全角符号、常见表情按两个字宽算（东亚宽字符），等宽字体里排得齐
const WIDE = "[\\u1100-\\u115f\\u2e80-\\u303e\\u3041-\\u33ff\\u3400-\\u4dbf\\u4e00-\\u9fff\\ua000-\\ua4cf\\uac00-\\ud7a3\\uf900-\\ufaff\\ufe30-\\ufe4f\\uff00-\\uff60\\uffe0-\\uffe6\\u{1f300}-\\u{1f64f}\\u{1f900}-\\u{1f9ff}\\u{20000}-\\u{3fffd}]";
const WIDE_CHAR = new RegExp(WIDE, "u");
// 连着的一串宽字符（编辑器给它们定宽，见 editor/index.js）
export const WIDE_RUN = new RegExp(`${WIDE}+`, "gu");

export function widthOf(s) {
  let w = 0;
  for (const ch of s) w += WIDE_CHAR.test(ch) ? 2 : 1;
  return w;
}

const DELIMITER = /^\s*:?-+:?\s*$/;

// 一行拆成格子：开头、结尾的 | 不算，\| 是格子里的字。返回 [{ text（去掉两边空格）, from, to（这一格在行里的范围，不含 |）}]
export function splitRow(line) {
  const cells = [];
  let start = /^\s*\|?/.exec(line)[0].length;
  for (let i = start; i < line.length; i++) {
    if (line[i] === "\\") i++;
    else if (line[i] === "|") {
      cells.push({ text: line.slice(start, i).trim(), from: start, to: i });
      start = i + 1;
    }
  }
  if (line.slice(start).trim()) cells.push({ text: line.slice(start).trim(), from: start, to: line.length });
  return cells;
}

// 第二行是不是分隔行（判断一段原文是不是表格）
export const isDelimiterRow = (line) => {
  const cells = splitRow(line);
  return cells.length > 0 && cells.every((c) => DELIMITER.test(c.text));
};

// 原文的几行 → { rows: 每行的格子文字（不含分隔行），align: 每列 "left" / "center" / "right" / null }
// 列数取最多的那一行，少的补空格子（不丢字）
export function parseTable(lines) {
  const rows = lines.filter((_, i) => i !== 1).map((l) => splitRow(l).map((c) => c.text));
  const align = splitRow(lines[1] ?? "").map(({ text }) => {
    const l = text.startsWith(":");
    const r = text.endsWith(":");
    return l && r ? "center" : r ? "right" : l ? "left" : null;
  });
  const cols = Math.max(1, ...rows.map((r) => r.length), align.length);
  return { rows: rows.map((r) => [...r, ...Array(cols - r.length).fill("")]), align: [...align, ...Array(cols - align.length).fill(null)] };
}

function pad(text, width, align) {
  const gap = width - widthOf(text);
  if (align === "right") return " ".repeat(gap) + text;
  if (align === "center") return " ".repeat(Math.floor(gap / 2)) + text + " ".repeat(Math.ceil(gap / 2));
  return text + " ".repeat(gap);
}

// 排好：每列一样宽（至少 3），竖线对齐；分隔行按对齐方式写 :
export function formatTable({ rows, align }) {
  const widths = align.map((_, c) => Math.max(3, ...rows.map((r) => widthOf(r[c]))));
  const line = (cells) => `| ${cells.join(" | ")} |`;
  const body = rows.map((r) => line(r.map((t, c) => pad(t, widths[c], align[c]))));
  const delimiter = line(
    widths.map((w, c) => {
      const a = align[c];
      if (a === "center") return `:${"-".repeat(w - 2)}:`;
      if (a === "right") return `${"-".repeat(w - 1)}:`;
      if (a === "left") return `:${"-".repeat(w - 1)}`;
      return "-".repeat(w);
    }),
  );
  return [body[0], delimiter, ...body.slice(1)];
}

export const formatLines = (lines) => formatTable(parseTable(lines));

// 插入用的空表格：rows 行（含表头）、cols 列
export function newTable(rows, cols) {
  const empty = () => Array(cols).fill("");
  return formatTable({ rows: Array.from({ length: Math.max(rows, 2) }, empty), align: Array(cols).fill(null) });
}

// 第 col 格里文字的末尾在这一行的哪里（空格子是 | 后面一个空格的位置）
export function cellEnd(line, col) {
  const cells = splitRow(line);
  const c = cells[Math.min(col, cells.length - 1)];
  if (!c) return line.length;
  const inner = line.slice(c.from, c.to);
  const lead = inner.length - inner.trimStart().length;
  return inner.trim() ? c.from + lead + inner.trim().length : Math.min(c.from + 1, c.to);
}

// 光标在这一行的 offset 处，是第几格
export function cellAt(line, offset) {
  const cells = splitRow(line);
  const i = cells.findIndex((c) => offset <= c.to);
  return i < 0 ? Math.max(cells.length - 1, 0) : i;
}

// 表格里按 Tab / Shift+Tab / Enter：先排好，再算去哪一格。row 是原文的第几行（1 是分隔行）。
// 返回 { lines（排好的原文，可能多了一行或少了最后一行空行）, row, col, exit（离开表格：最后一行是空的时按 Enter）}
export function moveInTable(lines, row, col, key) {
  const table = parseTable(lines);
  const cols = table.align.length;
  const at = row <= 1 ? 0 : row - 1; // rows 里的第几行（不含分隔行）
  let [r, c] = [at, col];
  let exit = false;
  if (key === "Tab") {
    if (c + 1 < cols) c++;
    else [r, c] = [r + 1, 0];
  } else if (key === "Shift-Tab") {
    if (c > 0) c--;
    else if (r > 0) [r, c] = [r - 1, cols - 1];
  } else if (key === "Enter") {
    if (r + 1 >= table.rows.length && r > 0 && table.rows[r].every((t) => !t)) {
      table.rows.pop();
      exit = true;
    } else r++;
  }
  if (!exit && r >= table.rows.length) table.rows.push(Array(cols).fill(""));
  return { lines: formatTable(table), row: r === 0 ? 0 : r + 1, col: c, exit };
}

// 表格的格子里显示的字：先转义，再认粗体、斜体、删除线、行内代码、链接（只显示文字）
export function inlineHtml(text) {
  const esc = text.replace(/\\\|/g, "|").replace(/[&<>"]/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[ch]);
  return esc
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>")
    .replace(/~~(.+?)~~/g, "<s>$1</s>")
    .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<em>$2</em>")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '<span class="cm-link">$1</span>');
}

// 右键菜单改表格（照 Typora、Obsidian 新版）：op = rowAbove / rowBelow / colLeft / colRight / rowDelete / colDelete。
// row 是原文的第几行（0 表头，1 分隔行也算表头，2 起是内容），col 第几格。表头上面不能加行、表头不能删，只剩一列时不能删列（菜单里灰掉，这里也不做）。
// 返回 { lines（排好的原文）, row, col（光标去哪一格：新加的那一格；删掉后是旁边那一格）}
export function editTable(lines, row, col, op) {
  const { rows, align } = parseTable(lines);
  let r = row <= 1 ? 0 : row - 1; // rows 里的第几行（不含分隔行）
  let c = Math.min(col, align.length - 1);
  const blankRow = () => Array(align.length).fill("");
  if (op === "rowAbove" && r > 0) rows.splice(r, 0, blankRow());
  else if (op === "rowBelow") rows.splice(++r, 0, blankRow());
  else if (op === "colLeft" || op === "colRight") {
    if (op === "colRight") c++;
    for (const cells of rows) cells.splice(c, 0, "");
    align.splice(c, 0, null);
  } else if (op === "rowDelete" && r > 0) {
    rows.splice(r, 1);
    r = Math.min(r, rows.length - 1);
  } else if (op === "colDelete" && align.length > 1) {
    for (const cells of rows) cells.splice(c, 1);
    align.splice(c, 1);
    c = Math.min(c, align.length - 1);
  }
  return { lines: formatTable({ rows, align }), row: r === 0 ? 0 : r + 1, col: c };
}
