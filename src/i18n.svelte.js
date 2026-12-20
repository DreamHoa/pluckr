// 界面语言（中文 / 英文）。文字写在用到的地方：L("中文", "English")，按当前语言挑一句，在模板里换语言时自动刷新。
// 当前语言由 Rust 定（src-tauri/src/i18n.rs）：每个页面挂载前取一次（initLang），设置里换了语言时 Rust 发 language-changed。
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export const lang = $state({ current: "zh" });

export function L(zh, en) {
  return lang.current === "en" ? en : zh;
}

function apply(code) {
  lang.current = code === "en" ? "en" : "zh";
  document.documentElement.lang = lang.current === "en" ? "en" : "zh-CN";
}

export async function initLang() {
  try {
    apply(await invoke("get_language"));
  } catch {
    // 取不到（开发时在浏览器里直接开页面）就用中文
  }
  listen("language-changed", (e) => apply(e.payload));
}
