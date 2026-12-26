// 复制的统一做法，插件页面里是 helper.copyButton、helper.copyOnClick（样子在 theme.css 的 .pk-copy、.pk-copied）：
// - 有按钮的：「复制」，点了按钮上的字换成「已复制」，1.5 秒后换回来，宽度不变；
// - 点文字本身就复制的（划词条的结果、稿纸里的结果）：旁边出一下「已复制」，不挡住那段文字。
// 由 src-tauri/src/protocol.rs 把这个文件原样塞进插件页面的注入脚本（去掉 export），所以只能用浏览器自带的东西，不能 import。

const SHOW = 1500;
const word = (zh, en) => (window.helper.lang === "en" ? en : zh);
const copied = () => word("已复制", "Copied");

// text 可以是文字，也可以是点的时候才算的函数；算出来是空的就什么也不做
async function copyNow(text) {
  const t = typeof text === "function" ? text() : text;
  if (t == null || t === "") return false;
  await window.helper.copyText(t);
  return true;
}

/** 复制按钮。opts：id；label 按钮的字（默认「复制」）；onCopied 复制好以后接着做的（如收起面板） */
export function copyButton(text, { id = "", label = word("复制", "Copy"), onCopied } = {}) {
  const b = document.createElement("button");
  Object.assign(b, { id, type: "button", className: "pk-copy", textContent: label });
  // 按两种字里长的那个定宽（见 theme.css）
  b.dataset.alt = copied();
  let timer;
  b.onclick = async () => {
    if (!(await copyNow(text))) return;
    b.textContent = copied();
    clearTimeout(timer);
    timer = setTimeout(() => (b.textContent = label), SHOW);
    onCopied?.();
  };
  return b;
}

let tip = null; // 正显示着的「已复制」，同一时间只有一个

/** 让 el 点一下就复制，键盘 Tab 到它按回车或空格也一样。提示放在它左边，左边放不下放右边 */
export function copyOnClick(el, text) {
  el.classList.add("pk-copyable");
  el.title = word("点击复制", "Click to copy");
  // 按钮自己就能 Tab 到、按回车和空格就是点击；别的元素（span 等）照着补上
  if (el.tagName !== "BUTTON") {
    el.role = "button";
    el.tabIndex = 0;
    el.onkeydown = (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      e.preventDefault(); // 空格不滚动页面
      if (!e.repeat) el.click();
    };
  }
  el.onclick = async () => {
    if (!(await copyNow(text))) return;
    tip?.remove();
    const t = document.createElement("span");
    t.className = "pk-copied";
    t.textContent = copied();
    document.body.append(t);
    const r = el.getBoundingClientRect();
    const left = r.left - t.offsetWidth - 8;
    t.style.left = `${left >= 4 ? left : Math.min(r.right + 8, innerWidth - t.offsetWidth - 4)}px`;
    t.style.top = `${r.top + (r.height - t.offsetHeight) / 2}px`;
    tip = t;
    setTimeout(() => t.remove(), SHOW);
  };
}
