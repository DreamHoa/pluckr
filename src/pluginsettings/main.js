import { mount } from "svelte";
import "../theme.css";
import "../form.css";
import "../logger.js";
import { initLang } from "../i18n.svelte.js";
import App from "./PluginSettings.svelte";

// 先定界面语言再画页面，免得先闪一下另一种语言
await initLang();
mount(App, { target: document.getElementById("app") });
