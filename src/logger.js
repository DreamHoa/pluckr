// 网页里的出错写进本软件的日志（Rust 的 log_frontend）；两个窗口的入口都引入它
import { invoke } from "@tauri-apps/api/core";

export function logError(message) {
  invoke("log_frontend", { level: "error", message: String(message) }).catch(() => {});
}

window.addEventListener("error", (e) => logError(`${e.message} @ ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => logError(`未处理的异步错误：${e.reason?.message ?? e.reason}`));
