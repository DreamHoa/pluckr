// 拖动排序共用的两样（面板的图标、插件设置里的排序）。

// 其它项滑开让位的动画时长（毫秒），给 Svelte 的 animate:flip 用。
// animate:flip 走的是网页动画接口，theme.css 里「Windows 关掉了动画效果」那条 CSS 管不到，在这里一起判断
export const moveMs = () => (matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 180);

/** 鼠标在 container 里落在第几项（selector 选出来的子项，按文档顺序）；不在任何一项上 = -1。
 *  按排版位置（offsetLeft / offsetTop）算，不看屏幕上的样子：项正在滑开时屏幕上的位置是动画里的，
 *  拿它判断会把刚换过去的又换回来。container 要是 position: relative（子项的 offsetParent） */
export function slotAt(container, selector, x, y) {
  const r = container.getBoundingClientRect();
  const px = x - r.left - container.clientLeft + container.scrollLeft;
  const py = y - r.top - container.clientTop + container.scrollTop;
  return [...container.querySelectorAll(selector)].findIndex(
    (el) => px >= el.offsetLeft && px < el.offsetLeft + el.offsetWidth && py >= el.offsetTop && py < el.offsetTop + el.offsetHeight,
  );
}
