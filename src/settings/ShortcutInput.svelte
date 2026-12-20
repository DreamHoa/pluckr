<script module>
  import { L } from "../i18n.svelte.js";

  const MOD_NAMES = { control: "Ctrl", alt: "Alt", shift: "Shift", super: "Win" };

  // "control+alt+KeyK" → "Ctrl + Alt + K"；面板唤起键还可能是鼠标侧键（settings.rs 的 MOUSE_BACK / MOUSE_FORWARD）
  export function formatShortcut(s) {
    if (!s) return "";
    if (s === "mouse:back") return L("鼠标后退键", "Mouse back button");
    if (s === "mouse:forward") return L("鼠标前进键", "Mouse forward button");
    return s
      .split("+")
      .map((t) => MOD_NAMES[t.toLowerCase()] ?? t.replace(/^Key/, "").replace(/^Digit/, ""))
      .join(" + ");
  }
</script>

<script>
  // 快捷键录入框（照 macOS 的录入框：KeyboardShortcuts、Alfred）：胶囊形，文字居中；点一下开始录，按下组合键就存；
  // Esc、点别处或 10 秒不按就取消。传了 onclear 时框里有 ×，点了清空。
  // Windows 上由 Rust 的键盘钩子录入（Alt+Space、Win+键 这类系统组合也能录到，不会弹系统菜单），
  // 结果走 shortcut-recorded 事件，按下的修饰键走 shortcut-recording 事件实时显示。
  // mouse：也能录鼠标后退 / 前进键（面板唤起键用）。侧键由网页自己读（鼠标在这个窗口上按），录入时宿主停了鼠标钩子（shortcuts::pause）。
  // 钩子装不上时（极少见）才显示手动输入框兜底。
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";

  let { value = "", onchange, onclear = undefined, mouse = false, id = undefined } = $props();
  let recording = $state(false);
  let typed = $state("");
  // 录入中已按下的修饰键（钩子报上来的），如 "control+alt"
  let live = $state("");
  let hookError = $state("");
  let box;

  // 事件发给整个设置窗口：页面上可能有好几个录入框，只有正在录的那个接
  $effect(() => {
    const off = [
      listen("shortcut-recorded", async (e) => {
        if (!recording) return;
        if (e.payload) await onchange?.(e.payload);
        box?.blur();
      }),
      listen("shortcut-recording", (e) => {
        if (recording) live = e.payload ?? "";
      }),
    ];
    return () => off.forEach(async (p) => (await p)());
  });

  // 录侧键：按下时录（3 = 后退，4 = 前进），按下、抬起都拦住，不让网页后退，也不让焦点离开录入框
  $effect(() => {
    if (!mouse || !recording) return;
    const onMouse = async (e) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.type !== "mousedown") return;
      await onchange?.(e.button === 3 ? "mouse:back" : "mouse:forward");
      box?.blur();
    };
    const types = ["mousedown", "mouseup", "auxclick"];
    types.forEach((t) => window.addEventListener(t, onMouse, true));
    return () => types.forEach((t) => window.removeEventListener(t, onMouse, true));
  });

  async function start() {
    if (recording) return;
    recording = true;
    live = "";
    hookError = "";
    try {
      await invoke("start_recording");
    } catch (e) {
      hookError = String(e);
    }
  }

  async function stop() {
    if (!recording) return;
    recording = false;
    live = "";
    await invoke("stop_recording");
  }

  async function submitTyped(e) {
    e.preventDefault();
    const s = typed.trim();
    if (!s) return;
    await onchange?.(s);
    typed = "";
  }

  const prompt = () =>
    mouse
      ? L("请按快捷键或鼠标侧键（Esc 取消）", "Press keys or a mouse side button (Esc to cancel)")
      : L("请按快捷键（Esc 取消）", "Press keys (Esc to cancel)");
</script>

<span class="wrap">
  <span class="pill">
    <button
      {id}
      bind:this={box}
      class="shortcut"
      class:recording
      class:empty={!value && !recording}
      onfocus={start}
      onblur={stop}
    >
      {recording ? (live ? `${formatShortcut(live)} + …` : prompt()) : formatShortcut(value) || L("录入快捷键", "Record shortcut")}
    </button>
    {#if onclear && value && !recording}
      <button
        id={id ? `${id}-clear` : undefined}
        class="clear"
        aria-label={L("清除", "Clear")}
        title={L("清除", "Clear")}
        onclick={onclear}>✕</button
      >
    {/if}
  </span>
  {#if hookError}
    <form onsubmit={submitTyped}>
      <input bind:value={typed} placeholder={L("手动输入，如 Alt+Space", "Type one, like Alt+Space")} spellcheck="false" />
    </form>
    <span class="error">{hookError}</span>
  {/if}
</span>

<style>
  .wrap {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .pill {
    position: relative;
    display: inline-flex;
  }
  .shortcut {
    min-width: 200px;
    padding: 5px 30px;
    text-align: center;
  }
  .empty {
    color: var(--pk-text-muted);
  }
  .recording {
    border-color: var(--pk-accent);
    background: var(--pk-hover);
    color: var(--pk-accent-text);
    outline: 3px solid color-mix(in srgb, var(--pk-accent) 30%, transparent);
  }
  /* × 在胶囊里靠右 */
  .clear {
    position: absolute;
    right: 6px;
    top: 50%;
    transform: translateY(-50%);
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: none;
    border-radius: 50%;
    font-size: 10px;
    color: var(--pk-text-muted);
    background: var(--pk-bg-sunken);
  }
  .clear:hover {
    color: var(--pk-text);
    background: var(--pk-hover);
  }
  .error {
    color: var(--pk-danger);
    font-size: var(--pk-fs-small);
  }
  input {
    width: 210px;
  }
</style>
