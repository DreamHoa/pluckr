import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// 四个页面：index.html = 面板，settings.html = 设置窗口，plugin-window.html = 插件独立窗口，plugin-settings.html = 插件设置窗口
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    target: "chrome120",
    // 图片等资源一律出成单独的文件：小于 4 KB 的默认会内嵌成 data: 地址，被 tauri.conf.json 的 CSP（img-src 不含 data:）拦下显示成破图
    assetsInlineLimit: 0,
    rollupOptions: { input: { main: "index.html", settings: "settings.html", pluginWindow: "plugin-window.html", pluginSettings: "plugin-settings.html" } },
  },
});
