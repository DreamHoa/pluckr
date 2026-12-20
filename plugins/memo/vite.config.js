import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";

// 备忘录的编辑器（CodeMirror）打成一个文件 plugins/memo/lib/editor.js，页面 app.js 直接 import。
// 生成的文件不提交（.gitignore），npm run build 里跟着基座一起打；随安装包带的是 lib/ 整个文件夹（tauri.conf.json）。
// 不用 vite 的库模式：库模式出 ES 格式时不压缩空白，文件大一倍
export default defineConfig({
  configFile: false,
  logLevel: "warn",
  build: {
    target: "chrome120",
    outDir: fileURLToPath(new URL("lib", import.meta.url)),
    emptyOutDir: false,
    rollupOptions: {
      input: fileURLToPath(new URL("editor/index.js", import.meta.url)),
      preserveEntrySignatures: "strict",
      output: { format: "es", entryFileNames: "editor.js" },
    },
  },
});
