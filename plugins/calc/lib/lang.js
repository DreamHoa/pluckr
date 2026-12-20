// 界面语言：本软件注入的 helper.lang（"zh" / "en"）。按它挑中文或英文；单元测试在 node 里跑，没有 helper，用中文
export const L = (zh, en) => (globalThis.helper?.lang === "en" ? en : zh);
