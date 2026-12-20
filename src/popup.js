// 浮在页面上、带小箭头指着某个控件的卡片（样子在 theme.css 的 .pk-pop）。两处用：
// - 「了解更多」的说明卡片（src/MoreLink.svelte，只用 placePopup）；
// - 确认气泡 confirmPopup（照 Ant Design 的 Popconfirm：在被点的按钮旁问一句，代替窗口底部的确认条、正中的对话框）。
// 不依赖任何库：基座页面 import；插件页面里由 src-tauri/src/protocol.rs 把这个文件原样塞进注入脚本（去掉 export），给 helper.confirm 用。
// 所以这里只能用浏览器自带的东西，不能 import。

const MARGIN = 12; // 离窗口边至少这么远
const GAP = 10; // 卡片和控件之间（含小箭头）

/** r = 控件的 getBoundingClientRect()，w、h = 卡片的大小 → 卡片放哪：下面放得下就放下面，否则放空间大的那边；
 *  横向对着控件中间，挪到不出窗口；arrow = 小箭头离卡片左边多远（指着控件中间，但不出卡片的圆角） */
export function placePopup(r, w, h) {
  const roomBelow = innerHeight - r.bottom - GAP - MARGIN;
  const roomAbove = r.top - GAP - MARGIN;
  const below = roomBelow >= h || roomBelow >= roomAbove;
  const top = Math.max(MARGIN, Math.min(below ? r.bottom + GAP : r.top - GAP - h, innerHeight - h - MARGIN));
  const left = Math.max(MARGIN, Math.min(r.left + r.width / 2 - w / 2, innerWidth - w - MARGIN));
  const arrow = Math.max(16, Math.min(r.left + r.width / 2 - left, w - 16));
  return { left, top, arrow, below };
}

/** 把卡片 card（position: fixed）摆到控件 anchor 旁 */
export function placeAt(card, anchor) {
  const p = placePopup(anchor.getBoundingClientRect(), card.offsetWidth, card.offsetHeight);
  card.style.left = `${p.left}px`;
  card.style.top = `${p.top}px`;
  card.style.setProperty("--arrow", `${p.arrow}px`);
  card.classList.toggle("above", !p.below);
}

let openNow = null; // 开着的确认气泡的 close；同一时间只开一个

/** 确认气泡：在 anchor（被点的按钮、列表里被右键的那一项）旁弹出，问一句话。
 *  返回 Promise：点了哪个按钮就是它的 value；点「取消」、按 Esc、点气泡外面都是 null。
 *  opts：
 *    title       问的那句话，例如「删除「草稿」？」
 *    description 补充一句（可不写），例如「此操作无法撤销。」
 *    okText      执行按钮的字（默认「确定」），value = true，按钮 id 是 pk-confirm-ok
 *    danger      执行的是删除、清空这类改不回来的：执行按钮用红色
 *    buttons     不止一个执行按钮时用，代替 okText：[{ text, value, primary }]，排在「取消」右边；按钮 id 是 pk-confirm-<value>
 *    cancelText  「取消」按钮的字（默认「取消」），id 是 pk-confirm-cancel
 *  打开时焦点在主按钮（primary，没有就是最后一个）上，回车就执行；Tab 只在气泡的按钮之间转。
 *  收起后焦点回到 anchor（anchor 能拿焦点的话）。再点一次 anchor = 收起，不会又弹出来 */
export function confirmPopup(anchor, opts) {
  openNow?.(null);
  const en = (document.documentElement.lang || "").startsWith("en");
  const actions = opts.buttons ?? [{ text: opts.okText ?? (en ? "OK" : "确定"), value: true, primary: true }];
  const make = (tag, cls, text) => {
    const el = document.createElement(tag);
    if (cls) el.className = cls;
    if (text != null) el.textContent = text;
    return el;
  };

  const card = make("div", "pk-pop pk-confirm");
  card.setAttribute("role", "alertdialog");
  card.setAttribute("aria-labelledby", "pk-confirm-title");
  const icon = make("span", "pk-confirm-icon", "!");
  icon.setAttribute("aria-hidden", "true");
  const words = make("div", "pk-confirm-words");
  const title = make("div", "pk-confirm-title", opts.title);
  title.id = "pk-confirm-title";
  words.append(title);
  if (opts.description) {
    const desc = make("div", "pk-confirm-desc", opts.description);
    desc.id = "pk-confirm-desc";
    card.setAttribute("aria-describedby", desc.id);
    words.append(desc);
  }
  const body = make("div", "pk-confirm-body");
  body.append(icon, words);

  const row = make("div", "pk-confirm-actions");
  const cancel = make("button", "", opts.cancelText ?? (en ? "Cancel" : "取消"));
  cancel.id = "pk-confirm-cancel";
  cancel.type = "button";
  cancel.onclick = () => close(null);
  row.append(cancel);
  const main = actions.find((a) => a.primary) ?? actions.at(-1);
  let mainButton;
  for (const a of actions) {
    const b = make("button", a === main ? (opts.danger ? "danger" : "primary") : "", a.text);
    b.id = `pk-confirm-${a.value === true ? "ok" : a.value}`;
    b.type = "button";
    b.onclick = () => close(a.value);
    if (a === main) mainButton = b;
    row.append(b);
  }
  card.append(body, row);
  document.body.append(card);

  const place = () => (anchor.isConnected ? placeAt(card, anchor) : close(null));
  // 在气泡外按下 = 取消；按在 anchor 上时把接下来的那次 click 吃掉（不然刚收起又弹出来）
  const down = (e) => {
    if (card.contains(e.target)) return;
    if (anchor.contains(e.target)) {
      const eat = (ev) => {
        ev.stopImmediatePropagation();
        ev.preventDefault();
      };
      anchor.addEventListener("click", eat, { capture: true, once: true });
      // 没变成 click（按下后拖走了）：松开后撤掉，免得吃掉以后正常的一次点击
      addEventListener("pointerup", () => setTimeout(() => anchor.removeEventListener("click", eat, { capture: true })), { capture: true, once: true });
    }
    close(null, false);
  };
  // 捕获阶段先接：Esc 只收起气泡，不再传给页面上别的 Esc 处理（例如插件页面里的 Esc = 面板返回）
  const key = (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(null);
    } else if (e.key === "Tab") {
      const list = [...row.querySelectorAll("button")];
      const i = list.indexOf(document.activeElement);
      e.preventDefault();
      list[(i + (e.shiftKey ? -1 : 1) + list.length) % list.length].focus();
    }
  };
  addEventListener("pointerdown", down, true);
  addEventListener("keydown", key, true);
  addEventListener("resize", place);
  addEventListener("scroll", place, true);

  let resolve;
  const result = new Promise((r) => (resolve = r));
  function close(value, focusBack = true) {
    if (openNow !== close) return;
    openNow = null;
    removeEventListener("pointerdown", down, true);
    removeEventListener("keydown", key, true);
    removeEventListener("resize", place);
    removeEventListener("scroll", place, true);
    card.remove();
    if (focusBack && anchor.isConnected) anchor.focus({ preventScroll: true });
    resolve(value);
  }
  openNow = close;
  place();
  mainButton.focus({ preventScroll: true });
  return result;
}
