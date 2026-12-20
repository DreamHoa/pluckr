<script>
  import { invoke, Channel } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import ShortcutInput, { formatShortcut } from "./ShortcutInput.svelte";
  import logo from "../../src-tauri/icons/source/pluckr.svg";
  import logoDark from "../../src-tauri/icons/source/pluckr-dark.svg";
  import TitleBar from "../TitleBar.svelte";
  import Icon from "../Icon.svelte";
  import Toast from "../Toast.svelte";
  import FeatureIcon from "../FeatureIcon.svelte";
  import MoreLink from "../MoreLink.svelte";
  import { helpText } from "./help.js";
  import { confirmPopup } from "../popup.js";
  import { logError } from "../logger.js";
  import { L, lang } from "../i18n.svelte.js";

  // 下拉框、导航的文字随语言变，写成函数（在模板里调用，换语言时自动刷新）
  const LOG_LEVELS = () => [
    ["off", L("关闭", "Off")],
    ["error", L("错误", "Error")],
    ["warn", L("警告", "Warning")],
    ["info", L("信息", "Info")],
    ["debug", L("调试", "Debug")],
  ];
  const THEMES = () => [
    ["system", L("跟随系统", "System")],
    ["light", L("浅色", "Light")],
    ["dark", L("深色", "Dark")],
  ];
  // 语言的名字用各自的语言写（照 Windows、PowerToys）
  const LANGUAGES = [
    ["zh", "中文"],
    ["en", "English"],
  ];

  // [页, 名字, 图标, 底色]；托盘「导入插件…」打开 settings.html#plugins
  const TABS = () => [
    ["panel", L("面板", "Panel"), "panel", "#2563eb"],
    ["plugins", L("插件", "Plugins"), "plugin", "#8a63e6"],
    ["shortcuts", L("快捷键", "Shortcuts"), "keyboard", "#f08a3c"],
    ["general", L("通用", "General"), "general", "#7a8291"],
    ["about", L("关于", "About"), "info", "#13a3b3"],
  ];
  const tabOf = (t) => (TABS().some(([k]) => k === t) ? t : "panel");

  let tab = $state(tabOf(location.hash.slice(1)));
  let ov = $state(null); // Rust 的 overview()
  let notice = $state(null); // { ok, text, action?: { label, fn } }，见 Toast.svelte
  let dragging = $state(false);
  // 导入进度（导入命令经通道送来，最多 0.1 秒一次）：{ index, total, name, step, done? }；importing = 在跑的导入命令个数
  let progress = $state(null);
  let importing = $state(0);
  const STEPS = () => ({
    copy: L("复制", "Copying"),
    unzip: L("解压", "Unzipping"),
    check: L("检查", "Checking"),
    install: L("安装", "Installing"),
  });
  // 新增插件快捷键时选中的「插件/功能」
  let newTarget = $state("");
  // 正在添加插件功能快捷键：点「＋ 添加快捷键」后出现那一行，「取消」、Esc、加好了都收起（照 PowerToys 键盘管理器）
  let adding = $state(false);
  const stopAdding = () => {
    adding = false;
    newTarget = "";
  };

  // 设置窗口已经开着时，托盘「导入插件…」让它换到插件页
  listen("settings-tab", (e) => {
    tab = tabOf(e.payload);
  });

  // 读不到（极少见）就留着上一份，只记日志：run 的 finally 里也调它，这里再抛错会盖掉原来的提示
  async function reload() {
    try {
      ov = await invoke("overview");
    } catch (e) {
      logError(`读设置失败：${e?.message ?? e}`);
    }
  }

  // 面板唤起键：空 = 只从托盘打开，mouse:back / mouse:forward = 鼠标侧键（settings.rs 的 MOUSE_BACK 等），其余是键盘组合键
  const isKeyboardTrigger = (t) => t !== "" && !t.startsWith("mouse:");
  const saved = () => L("已保存", "Saved");

  // 下拉框里的值写成「插件 id/功能 code」（插件 id 里不会有 /）。拼和拆只在这两处
  const refOf = (plugin, code) => `${plugin}/${code}`;
  const parseRef = (value) => {
    const i = value.indexOf("/");
    return { plugin: value.slice(0, i), code: value.slice(i + 1) };
  };
  reload();
  // 换了语言：插件的名字、功能名由 Rust 按新语言重新读过，再取一次
  listen("language-changed", reload);

  // 提示卡片（Toast：成功的几秒后自己消失，出错的留着等用户关）
  const show = (n) => (notice = n);

  // 每个命令都走这里，最后刷新。ok：成功时的提示（文字、提示对象，或拿结果算出它们的函数）；
  // onError：出错时提示里要不要带按钮（返回 { label, fn } 或 null）
  async function run(fn, ok, onError) {
    try {
      const r = await fn();
      const n = typeof ok === "function" ? ok(r) : ok;
      if (n) show(typeof n === "string" ? { ok: true, text: n } : n);
      return r;
    } catch (e) {
      const text = e?.message ?? String(e);
      show({ ok: false, text, action: onError?.(e) ?? null });
      logError(`设置页操作失败：${text}`);
    } finally {
      await reload();
    }
  }

  // 开关、下拉框显示的是设置里的值（单向）。命令失败时设置没变，页面不会重写控件，控件就停在用户刚点的样子、和实际不符：
  // 等命令跑完（run 里已经刷新过），把控件摆回设置里现在的值。el 要在等之前取（事件的 currentTarget 等完就没了）
  const settle = async (el, prop, pending, current) => {
    await pending;
    el[prop] = current();
  };

  // 改快捷键：被别的软件占用时，提示里带「强制使用」按钮，点了就带上 force 再试一次
  const shortcutCmd = (cmd, args, okText) =>
    run(
      () => invoke(cmd, { ...args, force: false }),
      okText,
      (e) =>
        e?.occupied
          ? { label: L("强制使用", "Override"), fn: () => run(() => invoke(cmd, { ...args, force: true }), okText) }
          : null,
    );

  const isForced = (shortcut) => ov.forced_shortcuts.includes(shortcut);
  const setForced = (shortcut, forced) =>
    run(() => invoke("set_shortcut_forced", { shortcut, forced }), saved);

  const setRunAsAdmin = (enabled) =>
    run(() => invoke("set_run_as_admin", { enabled }), {
      ok: true,
      text: L("重启软件后生效", "Restart the app to apply"),
      action: { label: L("立即重启", "Restart now"), fn: () => run(() => invoke("restart_app")) },
    });

  // 导入命令返回每一项的结果：{ Ok: 插件信息 } 或 { Err: "文件名：原因" }。合成一条提示；没选东西不提示
  async function importWith(cmd, args) {
    importing++;
    let results;
    const onProgress = new Channel();
    onProgress.onmessage = (p) => (progress = p);
    try {
      results = await run(() => invoke(cmd, { ...args, onProgress }));
    } finally {
      if (--importing === 0) progress = null;
    }
    if (!results?.length) return;
    const names = results.filter((r) => r.Ok).map((r) => r.Ok.name);
    const errors = results.filter((r) => r.Err !== undefined).map((r) => r.Err);
    const parts = [
      names.length ? L(`已导入${names.map((n) => `「${n}」`).join("")}`, `Imported ${names.join(", ")}`) : "",
      errors.length ? L(`导入失败：${errors.join("；")}`, `Import failed: ${errors.join("; ")}`) : "",
    ];
    show({ ok: !errors.length, text: parts.filter(Boolean).join(L("。", ". ")) });
  }

  const pick = (kind) => importWith("pick_and_import", { kind });

  // 把文件夹或 zip 拖进窗口就导入（可以一次拖多个）
  getCurrentWebview().onDragDropEvent((e) => {
    const t = e.payload.type;
    dragging = t === "enter" || t === "over";
    if (t !== "drop") return;
    tab = "plugins";
    importWith("import_plugins", { paths: e.payload.paths });
  });

  // 搜索框里打什么能找到这个插件：鼠标停在插件名上时显示（列表里不占一行）
  function keywords(m) {
    const list = m.features.flatMap((f) => f.cmds.map((c) => (typeof c === "string" ? c : `〔${c.label}〕`)));
    return L(`关键字：${list.join("、")}`, `Keywords: ${list.join(", ")}`);
  }

  // 插件的设置是单独的窗口（plugin_settings_window.rs）。插件在那里（或别处）换了自己的功能列表（setFeatures），
  // Rust 发 plugins-changed，这里刷新一次（列表里显示关键字）
  listen("plugins-changed", reload);

  // 确认框由 Rust 弹系统对话框
  // 先在删除按钮旁问一句（确认气泡，src/popup.js）
  async function remove(m, button) {
    const ok = await confirmPopup(button, {
      title: L(`删除「${m.name}」？`, `Remove ${m.name}?`),
      description: L("插件数据将一并删除，此操作无法撤销。", "Its data will be deleted too. This can't be undone."),
      okText: L("删除", "Remove"),
      danger: true,
    });
    if (ok) run(() => invoke("remove_plugin", { id: m.id }), L(`已删除「${m.name}」`, `Removed ${m.name}`));
  }

  // 下拉框里的「插件 - 功能」选项
  const targets = $derived(
    (ov?.plugins ?? []).flatMap(({ manifest: m }) =>
      m.features
        // 只能靠选中文件触发的功能不列：快捷键打开时没有文件可交
        .filter((f) => !f.cmds.every((c) => c.type === "files"))
        .map((f) => ({
          value: refOf(m.id, f.code),
          text: `${m.name} - ${f.explain || f.code}`,
        })),
    ),
  );
  const targetText = (plugin, code) =>
    targets.find((t) => t.value === refOf(plugin, code))?.text ?? `${plugin} - ${code}`;

  async function addShortcut(shortcut) {
    const ok = await shortcutCmd("add_plugin_shortcut", { shortcut, ...parseRef(newTarget) }, L("快捷键已添加", "Shortcut added"));
    if (ok !== undefined) stopAdding();
  }
</script>

<!-- 开关：其实是勾选框（UI 自动化里仍是 CheckBox），样子画成开关 -->
{#snippet toggle(checked, onchange, label, text = "", id = undefined)}
  <label class="toggle">
    <input
      {id}
      type="checkbox"
      class="switch"
      {checked}
      aria-label={text ? undefined : label}
      onchange={(e) => settle(e.currentTarget, "checked", onchange(e.currentTarget.checked), () => checked)}
    />
    {#if text}<span>{text}</span>{/if}
  </label>
{/snippet}

<!-- 卡片里的一行：左边名字和一段短说明（默认窗口宽度下不超过 2 行），右边控件（可以没有）。help：src/settings/help.js 里这一项的 id，说明末尾放「了解更多」，点了弹出卡片 -->
{#snippet row(title, desc, control = null, help = "")}
  <div class="row">
    <div class="text">
      <div class="title">{title}</div>
      {#if desc || help}<div class="desc">{desc}{#if help}{" "}<MoreLink id="more-{help}" text={helpText(help)} />{/if}</div>{/if}
    </div>
    {#if control}<div class="control">{@render control()}</div>{/if}
  </div>
{/snippet}

<TitleBar title={L("Pluckr 设置", "Pluckr Settings")}>
<main>
  <nav>
    {#each TABS() as [key, name, icon, color] (key)}
      <button
        id="nav-{key}"
        class:active={tab === key}
        onclick={() => (tab = key)}
      >
        <span class="dot" style:background={color}><Icon name={icon} size={13} /></span>
        {name}
      </button>
    {/each}
  </nav>

  <section>
    {#if !ov}
      <p class="desc">{L("加载中…", "Loading…")}</p>
    {:else if tab === "panel"}
      <h2>{L("面板", "Panel")}</h2>
      <div class="card">
        <!-- 唤起键：点了就录（键盘组合键或鼠标侧键），× 清空 = 只从托盘打开（照 macOS 的快捷键录入框） -->
        {#snippet triggerControl()}
          <ShortcutInput
            id="panel-key-box"
            mouse
            value={ov.panel_trigger}
            onchange={(s) => shortcutCmd("set_panel_trigger", { trigger: s }, saved())}
            onclear={() => shortcutCmd("set_panel_trigger", { trigger: "" }, saved())}
          />
        {/snippet}
        {@render row(
          L("激活快捷键", "Activation shortcut"),
          L("打开面板的按键：选中文字时列出可用功能，否则打开我的面板", "Opens the panel: features for selected text, or My panel"),
          triggerControl,
          "panel-key",
        )}
        {#if isKeyboardTrigger(ov.panel_trigger)}
          <div class="row sub">
            {@render toggle(isForced(ov.panel_trigger), (v) => setForced(ov.panel_trigger, v), L("强制使用", "Override"), L("强制使用", "Override"), "force-panel-key")}
            <MoreLink text={helpText("override")} />
          </div>
        {/if}
        {#snippet fullscreenControl()}
          {@render toggle(
            ov.ignore_fullscreen,
            (v) => run(() => invoke("set_ignore_fullscreen", { on: v }), saved),
            L("全屏模式下忽略快捷键", "Ignore shortcuts in fullscreen mode"),
          )}
        {/snippet}
        {@render row(
          L("全屏模式下忽略快捷键", "Ignore shortcuts in fullscreen mode"),
          L("全屏应用在前台时禁用快捷键（建议游戏时开启）", "Disable shortcuts while a full-screen app is in the foreground (recommended for games)"),
          fullscreenControl,
          "fullscreen",
        )}
        {#snippet excludedControl()}
          <textarea
            class="apps"
            rows="3"
            spellcheck="false"
            placeholder="mstsc.exe"
            aria-label={L("排除的应用", "Excluded apps")}
            value={ov.excluded_apps.join("\n")}
            onchange={(e) => run(() => invoke("set_excluded_apps", { apps: e.currentTarget.value.split("\n") }), saved)}
          ></textarea>
        {/snippet}
        {@render row(
          L("排除的应用", "Excluded apps"),
          L("这些应用在前台时禁用快捷键。每行一个，如 mstsc.exe", "Disable shortcuts while these apps are in the foreground. One per line, like mstsc.exe"),
          excludedControl,
          "excluded",
        )}
        {#snippet autoRunControl()}
          {@render toggle(
            ov.auto_run,
            (v) => run(() => invoke("set_auto_run", { on: v }), saved),
            L("自动运行", "Run automatically"),
          )}
        {/snippet}
        {@render row(
          L("自动运行", "Run automatically"),
          ov.auto_features.length
            ? L(`选中文字打开面板时立即显示结果。当前：${ov.auto_features.join("、")}`, `Show results when the panel opens with text selected. Current: ${ov.auto_features.join(", ")}`)
            : L("选中文字打开面板时立即显示结果", "Show results when the panel opens with text selected"),
          autoRunControl,
          "auto-run",
        )}
      </div>

      <h3>{L("外观", "Appearance")}</h3>
      <div class="card">
        {#snippet themeControl()}
          <select
            aria-label={L("主题", "Theme")}
            value={ov.theme}
            onchange={(e) => {
              const theme = e.currentTarget.value;
              settle(e.currentTarget, "value", run(() => invoke("set_theme", { theme }), saved), () => ov.theme);
            }}
          >
            {#each THEMES() as [value, text] (value)}
              <option {value}>{text}</option>
            {/each}
          </select>
        {/snippet}
        {@render row(L("主题", "Theme"), "", themeControl)}
        {#snippet zoomControl()}
          <select
            aria-label={L("缩放", "Scale")}
            value={ov.zoom}
            onchange={(e) => {
              const percent = Number(e.currentTarget.value);
              settle(e.currentTarget, "value", run(() => invoke("set_zoom", { percent }), saved), () => ov.zoom);
            }}
          >
            {#each ov.zooms as z (z)}
              <option value={z}>{z}%</option>
            {/each}
          </select>
        {/snippet}
        {@render row(L("缩放", "Scale"), L("更改面板、设置窗口和插件窗口中项目的大小", "Change the size of items in the panel, settings and plugin windows"), zoomControl)}
      </div>
    {:else if tab === "plugins"}
      <h2>{L("插件", "Plugins")}</h2>
      <div class="card">
        {#snippet importControl()}
          <button id="import-folder" disabled={importing > 0} onclick={() => pick("folder")}><Icon name="folder" size={14} />{L("导入文件夹", "Import folder")}</button>
          <button id="import-zip" disabled={importing > 0} onclick={() => pick("zip")}><Icon name="zip" size={14} />{L("导入压缩包", "Import .zip")}</button>
        {/snippet}
        {@render row(
          L("导入插件", "Import plugins"),
          ov.elevated
            ? L("以管理员身份运行时不支持拖放，请使用按钮导入", "Drag and drop isn't available when running as administrator")
            : L("支持文件夹和 .zip 压缩包，也可拖放到此窗口", "Folders and .zip files. Drag and drop into this window is also supported"),
          importControl,
          "plugins",
        )}
      </div>
      {#if ov.plugins.length === 0}
        <p class="desc">{L("暂无插件，请使用上方按钮导入", "No plugins. Use the buttons above to import")}</p>
      {:else}
        <div class="card">
          {#each ov.plugins.filter((p) => !p.hidden) as { manifest: m, enabled, builtin } (m.id)}
            <div class="row plugin" class:off={!enabled}>
              <FeatureIcon hit={{ plugin_id: m.id, logo: m.logo, plugin_name: m.name }} size={36} />
              <div class="text">
                <div class="title" title={keywords(m)}>
                  {m.name} <span class="muted">{m.version}</span>
                  {#if builtin}<span class="badge">{L("内置", "Built-in")}</span>{/if}
                </div>
                {#if m.description}<div class="desc">{m.description}</div>{/if}
              </div>
              <!-- 每行「开关、设置、删除」三个位置固定：用不了的（没有设置的插件、不能删的自带插件）留着位置但不显示，按钮上下对齐 -->
              <div class="control">
                {@render toggle(
                  enabled,
                  (v) =>
                    run(
                      () => invoke("set_plugin_enabled", { id: m.id, enabled: v }),
                      v ? L(`已启用「${m.name}」`, `Turned on ${m.name}`) : L(`已停用「${m.name}」`, `Turned off ${m.name}`),
                    ),
                  L(`启用「${m.name}」`, `Turn on ${m.name}`),
                  "",
                  `plugin-on-${m.id}`,
                )}
                {#if m.settings.length || m.settingsPage}
                  <button id="plugin-settings-{m.id}" aria-label={L(`「${m.name}」的设置`, `${m.name} settings`)} onclick={() => run(() => invoke("open_plugin_settings", { id: m.id }))}>{L("设置", "Settings")}</button>
                {:else}
                  <button class="slot" aria-hidden="true" tabindex="-1" disabled>{L("设置", "Settings")}</button>
                {/if}
                {#if builtin}
                  <button class="icon-btn slot" aria-hidden="true" tabindex="-1" disabled><Icon name="trash" /></button>
                {:else}
                  <button id="plugin-remove-{m.id}" class="icon-btn danger" onclick={(e) => remove(m, e.currentTarget)} title={L("删除", "Remove")}><Icon name="trash" /></button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    {:else if tab === "shortcuts"}
      <h2>{L("快捷键", "Shortcuts")}</h2>
      <div class="card">
        {@render row(L("功能快捷键", "Feature shortcuts"), L("使用快捷键直接打开指定功能", "Open a feature directly with a shortcut"), null, "shortcuts")}
        {#each ov.plugin_shortcuts as p (p.shortcut)}
          <div class="row sub">
            <kbd>{formatShortcut(p.shortcut)}</kbd>
            <span class="text">
              {targetText(p.plugin, p.code)}
              {#if !p.usable}<span class="desc">{L("（暂不生效）", "(inactive)")}</span>{/if}
            </span>
            <div class="control">
              {@render toggle(isForced(p.shortcut), (v) => setForced(p.shortcut, v), L("强制使用", "Override"), L("强制使用", "Override"))}
              <button
                class="icon-btn danger"
                title={L("删除", "Remove")}
                onclick={() => run(() => invoke("remove_plugin_shortcut", { shortcut: p.shortcut }), L("快捷键已删除", "Shortcut removed"))}
              >
                <Icon name="trash" />
              </button>
            </div>
          </div>
        {/each}
        {#if adding}
          <!-- 录快捷键时按键交给 Rust 的钩子（Esc 只取消这次录），这里收到的 Esc 是没在录的时候按的 -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <!-- 点「添加快捷键」后那个按钮没了，焦点放到新出现的下拉框上（照 PowerToys），接着就能选、能按 Esc 取消 -->
          <div class="row sub" onkeydown={(e) => e.key === "Escape" && stopAdding()}>
            <!-- svelte-ignore a11y_autofocus -->
            <select id="new-shortcut-target" bind:value={newTarget} aria-label={L("选择功能", "Choose a feature")} autofocus>
              <option value="" disabled>{L("选择功能", "Choose a feature")}</option>
              {#each targets as t (t.value)}
                <option value={t.value}>{t.text}</option>
              {/each}
            </select>
            {#if newTarget}
              <ShortcutInput id="new-shortcut-box" onchange={addShortcut} />
            {/if}
            <button id="new-shortcut-cancel" onclick={stopAdding}>{L("取消", "Cancel")}</button>
          </div>
        {:else if targets.length}
          <div class="row sub">
            <button id="new-shortcut-add" onclick={() => (adding = true)}><Icon name="plus" size={14} />{L("添加快捷键", "Add shortcut")}</button>
          </div>
        {/if}
      </div>

      <h3>{L("滚动模式", "Scroll mode")}</h3>
      <div class="card">
        {#snippet scrollSpeedControl()}
          <select
            id="scroll-speed"
            aria-label={L("滚动速度", "Scroll speed")}
            value={ov.scroll_speed}
            onchange={(e) => {
              const speed = e.currentTarget.value;
              settle(e.currentTarget, "value", run(() => invoke("set_scroll_speed", { speed }), saved), () => ov.scroll_speed);
            }}
          >
            <option value="slow">{L("慢", "Slow")}</option>
            <option value="medium">{L("中", "Medium")}</option>
            <option value="fast">{L("快", "Fast")}</option>
          </select>
        {/snippet}
        {@render row(
          L("滚动速度", "Scroll speed"),
          L("滚动模式下移动鼠标时页面滚动的快慢。在「功能快捷键」中添加「系统 - 滚动模式」后使用", "How fast pages scroll as the mouse moves in scroll mode. Add System - Scroll mode under Feature shortcuts to use it"),
          scrollSpeedControl,
        )}
      </div>
    {:else if tab === "general"}
      <h2>{L("通用", "General")}</h2>
      <div class="card">
        {#snippet languageControl()}
          <select
            id="language"
            aria-label="Language"
            value={lang.current}
            onchange={(e) => {
              const l = e.currentTarget.value;
              settle(e.currentTarget, "value", run(() => invoke("set_language", { lang: l })), () => lang.current);
            }}
          >
            {#each LANGUAGES as [value, text] (value)}
              <option {value}>{text}</option>
            {/each}
          </select>
        {/snippet}
        {@render row(L("语言", "Language"), "", languageControl)}
        {#snippet autostartControl()}
          {@render toggle(ov.autostart, (v) => run(() => invoke("set_autostart", { enabled: v }), saved), L("开机时启动", "Run at startup"))}
        {/snippet}
        {@render row(L("开机时启动", "Run at startup"), "", autostartControl)}
        {#snippet adminControl()}
          {@render toggle(ov.run_as_admin, setRunAsAdmin, L("始终以管理员身份运行", "Always run as administrator"))}
        {/snippet}
        {@render row(
          L("始终以管理员身份运行", "Always run as administrator"),
          ov.elevated
            ? L("在以管理员身份运行的窗口中也可使用。当前：以管理员身份运行", "Also works in windows running as administrator. Currently running as administrator")
            : L("在以管理员身份运行的窗口中也可使用。当前：以普通用户身份运行", "Also works in windows running as administrator. Currently running as a standard user"),
          adminControl,
          "admin",
        )}
      </div>

      <h3>{L("疑难解答", "Troubleshooting")}</h3>
      <div class="card">
        {#snippet logControl()}
          <select
            aria-label={L("日志", "Log")}
            value={ov.log_level}
            onchange={(e) => {
              const level = e.currentTarget.value;
              settle(e.currentTarget, "value", run(() => invoke("set_log_level", { level }), saved), () => ov.log_level);
            }}
          >
            {#each LOG_LEVELS() as [value, text] (value)}
              <option {value}>{text}</option>
            {/each}
          </select>
          <button aria-label={L("打开日志文件夹", "Open log folder")} onclick={() => run(() => invoke("open_log_dir"))}>{L("打开", "Open")}</button>
        {/snippet}
        {@render row(
          L("日志", "Log"),
          L("记录运行信息，用于排查问题", "Records app events for troubleshooting"),
          logControl,
          "log",
        )}
        {#snippet dataControl()}
          <button aria-label={L("打开数据文件夹", "Open data folder")} onclick={() => run(() => invoke("open_data_dir"))}>{L("打开", "Open")}</button>
        {/snippet}
        {@render row(L("数据文件夹", "Data folder"), ov.data_dir, dataControl, "data")}
      </div>
    {:else if tab === "about"}
      <h2>{L("关于", "About")}</h2>
      <div class="card">
        <div class="row">
          <!-- 软件图标（照 PowerToys「关于」、Windows 设置「系统 → 关于」）：深色界面用深色版 -->
          <picture class="logo">
            <source srcset={logoDark} media="(prefers-color-scheme: dark)" />
            <img src={logo} alt="" width="48" height="48" />
          </picture>
          <div class="text">
            <div class="title strong">Pluckr {ov.version}</div>
            <div class="desc">{L("选中即摘，轻拨直达。Windows 上的划词工具。", "Pluck it. Right here. Text selection tools for Windows.")}</div>
          </div>
        </div>
      </div>
    {/if}
  </section>

  <!-- 提示和导入进度：右下角浮起的小卡片，盖在内容上面，不推动内容 -->
  <div class="toasts">
    <Toast bind:notice />
    {#if progress}
      <div id="import-progress" class="toast progress" role="status">
        <!-- 检查、换上没有比例，圆环转圈 -->
        <span
          class="ring"
          class:spin={progress.done === undefined}
          style:--p={`${Math.round((progress.done ?? 0.25) * 100)}%`}
        ></span>
        <span class="msg">
          <b>{L(`正在导入 ${progress.name}`, `Importing ${progress.name}`)}</b>{progress.total > 1
            ? L(`（第 ${progress.index} 个，共 ${progress.total} 个）`, ` (${progress.index} of ${progress.total})`)
            : ""}
          <span class="desc">{STEPS()[progress.step]}{progress.done !== undefined ? ` ${Math.round(progress.done * 100)}%` : ""}</span>
        </span>
      </div>
    {/if}
  </div>

  {#if dragging}
    <div class="drop">
      <Icon name="import" size={40} />
      <span>{L("释放以导入", "Drop to import")}</span>
    </div>
  {/if}
</main>
</TitleBar>

<style>
  main {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }
  /* 拖文件进来：整个窗口（标题栏以下）模糊变淡，中间一个图标一句话 */
  .drop {
    position: absolute;
    inset: 0;
    z-index: 3;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    pointer-events: none;
    backdrop-filter: blur(8px) saturate(1.2);
    background: color-mix(in srgb, var(--pk-bg-sunken) 55%, transparent);
    color: var(--pk-text-muted);
    font-size: var(--pk-fs-small);
    letter-spacing: 0.5px;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 156px;
    padding: 12px 10px;
    flex: none;
    background: var(--pk-bg);
    border-right: 1px solid var(--pk-line);
  }
  nav button {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 38px;
    padding: 0 10px;
    border: none;
    border-radius: var(--pk-radius);
    background: none;
    text-align: left;
  }
  nav button:hover {
    background: var(--pk-bg-soft);
  }
  nav button.active {
    background: var(--pk-hover);
    color: var(--pk-accent-text);
    font-weight: 600;
  }
  .dot {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: #fff;
    flex: none;
  }
  section {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 18px 22px 24px;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 14px;
    font-size: var(--pk-fs-title);
  }
  h3 {
    margin: 18px 0 8px 4px;
    font-size: var(--pk-fs-small);
    font-weight: 400;
    color: var(--pk-text-muted);
  }
  .muted {
    color: var(--pk-text-muted);
    font-weight: 400;
  }
  .logo {
    display: flex;
    flex: none;
  }
  .row.sub {
    min-height: 48px;
    flex-wrap: wrap;
  }
  .badge {
    margin-left: 6px;
    padding: 0 6px;
    border-radius: var(--pk-radius-sm);
    font-size: var(--pk-fs-caption);
    color: var(--pk-text-muted);
    background: var(--pk-bg-sunken);
  }
  .plugin.off .text {
    opacity: 0.5;
  }
  select {
    min-width: 170px;
    max-width: 260px;
  }
  /* 「在这些程序里不生效」的名单：和下拉框一样宽，只能上下拉高 */
  textarea.apps {
    display: block;
    width: 170px;
    resize: vertical;
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  /* 插件列表里用不了的按钮：只占位置、看不见（按钮上下对齐） */
  .slot {
    visibility: hidden;
  }
  button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  button:disabled:hover {
    background: var(--pk-bg);
  }
  kbd {
    font: var(--pk-fs-caption) var(--pk-font);
    padding: 2px 8px;
    border: 1px solid var(--pk-input-border);
    border-bottom-width: 2px;
    border-radius: var(--pk-radius-sm);
    background: var(--pk-bg-soft);
  }
  /* 右下角的提示 / 导入进度卡片（盖在内容上面，不推动内容） */
  /* 导入进度的卡片（外框和卡片的样子在 form.css，和 Toast 共用） */
  .toast.progress {
    padding-right: 14px;
  }
  /* 圆环：--p 是做到的比例；转圈时只亮四分之一 */
  .ring {
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 50%;
    background: conic-gradient(var(--pk-accent) 0 var(--p), var(--pk-line) var(--p) 100%);
    -webkit-mask: radial-gradient(circle, transparent 10px, #000 11px);
    mask: radial-gradient(circle, transparent 10px, #000 11px);
  }
  .ring.spin {
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(1turn);
    }
  }
</style>
