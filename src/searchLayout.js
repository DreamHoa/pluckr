// 面板搜索结果分两段（照 uTools 超级面板）：
// 上面图标格、一排 COLS 个（本机应用和所有插件功能，最好的在最前、默认选中）→ 细线 → 下面一行一条（文件、显示所有结果）。
// 先后由 Rust 排好（src-tauri/src/lib.rs 的 rank_search，档位见 plugins.rs 的 TIER_*），这里只找两段的分界，不再排。

export const COLS = 4;

/** 放进图标格的：除了文件和「显示所有结果」，都是（本机应用、插件功能） */
export const inGrid = (hit) => hit.kind !== "file" && !hit.show_all;

/** 图标格有几个：它们排在列表最前面，[0, 返回值) 是图标格，后面一行一条 */
export function gridEnd(list) {
  let b = 0;
  while (b < list.length && inGrid(list[b])) b++;
  return b;
}

/**
 * 方向键选下一个（-1 = 还没选）：图标格里 ←→ 走一个、↑↓ 走一排，最后一排往下进下面一段；下面一段里 ↑↓ 走一条，第一条往上回图标格最后一排。
 * b = gridEnd，n = 结果总数。返回新的序号；不归这里管的键（下面一段里按 ←→，留给搜索框挪光标）返回 null
 */
export function step(b, n, sel, key) {
  if (!n) return null;
  const inG = sel >= 0 && sel < b;
  const lastRowStart = Math.floor((b - 1) / COLS) * COLS;
  if (key === "ArrowLeft" || key === "ArrowRight") {
    if (!inG) return null;
    return Math.min(Math.max(sel + (key === "ArrowRight" ? 1 : -1), 0), b - 1);
  }
  if (key === "ArrowDown") {
    if (sel < 0) return 0;
    if (inG) {
      if (sel + COLS < b) return sel + COLS;
      // 在最后一排：去下面一段；倒数第二排下面不满：去最后一个
      return sel >= lastRowStart ? (b < n ? b : sel) : b - 1;
    }
    return Math.min(sel + 1, n - 1);
  }
  if (key === "ArrowUp") {
    if (sel <= 0) return 0;
    if (inG) return sel >= COLS ? sel - COLS : sel;
    // 下面一段的第一条往上：进图标格最后一排的第一个
    if (sel === b && b > 0) return lastRowStart;
    return sel - 1;
  }
  return null;
}
