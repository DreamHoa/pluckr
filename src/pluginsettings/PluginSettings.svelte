<script>
  // 插件的设置窗口（src-tauri/src/plugin_settings_window.rs 的 open 建；照 uTools，插件设置是单独的窗口）。
  // 上面是插件自己的设置页（plugin.json 的 settingsPage，iframe，宿主接口照常能用），下面是按 plugin.json 的 settings 生成的表单。
  // 表单底部「取消」「保存」，保存后窗口留着。要显示哪个插件由 Rust 在页面加载前放进 window.__PLUGIN_SETTINGS__ = { manifest }。
  // 设置项写了 help（说明文字，三五句）的，说明末尾有「了解更多」，点了在旁边弹出卡片（src/MoreLink.svelte）
  import { invoke } from "@tauri-apps/api/core";
  import { tick } from "svelte";
  import { flip } from "svelte/animate";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import TitleBar from "../TitleBar.svelte";
  import FeatureIcon, { pluginUrl } from "../FeatureIcon.svelte";
  import { enter, leave, listenPlugins, clampHeight, savePage } from "../bridge.js";
  import Toast from "../Toast.svelte";
  import { logError } from "../logger.js";
  import { moveMs, slotAt } from "../motion.js";
  import MoreLink from "../MoreLink.svelte";
  import { L } from "../i18n.svelte.js";

  const { manifest: m } = window.__PLUGIN_SETTINGS__;
  const appWindow = getCurrentWindow();
  const hit = { plugin_id: m.id, plugin_name: m.name, logo: m.logo };

  // 表单值：存过的 + 没存过的用 plugin.json 里的 default（Rust 补好）
  let form = $state(null);
  let error = $state(""); // 读设置失败的说明（这时表单不显示）
  let notice = $state(null); // 右下角的提示（Toast）
  invoke("plugin_settings", { id: m.id })
    .then((v) => (form = v))
    .catch((e) => {
      error = L(`读取设置失败：${e?.message ?? e}`, `Couldn't load settings: ${e?.message ?? e}`);
      notice = { ok: false, text: error };
      logError(`插件 ${m.id} 设置读取失败：${error}`);
    });

  // 设置项按 section 分成几张卡片：[{ head: section 或 null, fields }]；第一个 section 前面的放进没有标题的卡片
  function groupsOf(settings) {
    const groups = [];
    for (const f of settings) {
      if (f.type === "section") groups.push({ head: f, fields: [] });
      else {
        if (!groups.length) groups.push({ head: null, fields: [] });
        groups.at(-1).fields.push(f);
      }
    }
    return groups;
  }
  // 可以加多个的组（section 写了 repeat，如几个 OpenAI 兼容服务）：第 n 个（n ≥ 2）的设置键是原名加 #n（Rust 的 plugins::copy_of）。
  // 每个组用编号 n 指一个：0 = plugin.json 里原来那个
  const keyOf = (key, n) => (n ? `${key}#${n}` : key);
  // 表单里现有的几个：看组标题开关的键（原名#n）在不在
  function copiesOf(head) {
    if (!head?.repeat) return [0];
    const nums = Object.keys(form)
      .map((k) => (k.startsWith(`${head.key}#`) ? k.slice(head.key.length + 1) : ""))
      .filter((t) => /^[1-9]\d*$/.test(t) && Number(t) >= 2)
      .map(Number);
    return [0, ...nums.sort((a, b) => a - b)];
  }
  // 这一个的名字：填了名称用名称，没填的是「OpenAI 兼容」「OpenAI 兼容 2」
  const copyName = (head, n) => form[keyOf(head.nameKey, n)]?.trim() || (n ? `${head.label} ${n}` : head.label);
  // 加一个：编号接着最大的往后排，开关打开，其余项照 default（没有就空着）
  function addCopy(g) {
    const n = Math.max(1, ...copiesOf(g.head)) + 1;
    form[keyOf(g.head.key, n)] = "true";
    for (const f of g.fields) form[keyOf(f.key, n)] = f.default ?? "";
  }
  // 删掉一个：这一组的键全去掉；排序里它那一项随之消失（orderOf 只认现有的）。点「取消」不保存就还在
  function removeCopy(g, n) {
    for (const f of [g.head, ...g.fields]) delete form[keyOf(f.key, n)];
  }
  // 组标题上有开关、并且关着：这一组的输入框变灰
  const groupOff = (head, n) => head?.key && form[keyOf(head.key, n)] !== "true";

  // folder 类型的「浏览…」：弹系统的选文件夹对话框；取消不改值
  async function pickFolder(f, k) {
    try {
      const dir = await invoke("pick_folder", { title: f.label });
      if (dir) form[k] = dir;
    } catch (e) {
      notice = { ok: false, text: L(`无法打开文件夹选择窗口：${e?.message ?? e}`, `Couldn't open the folder picker: ${e?.message ?? e}`) };
    }
  }

  // 数字：按 min / max 收住，步长默认 1
  function setNumber(f, k, n) {
    if (!Number.isFinite(n)) return;
    if (f.min != null) n = Math.max(n, f.min);
    if (f.max != null) n = Math.min(n, f.max);
    form[k] = String(n);
  }

  // 排序的选项：enabledBy 指向可以加多个的组的那项，展开成每个一项（value、enabledBy 都加 #n，名字用 copyName）
  function optionsOf(f) {
    return f.options.flatMap((o) => {
      const head = m.settings.find((s) => s.type === "section" && s.repeat && s.key && s.key === o.enabledBy);
      if (!head) return [o];
      return copiesOf(head).map((n) => ({ value: keyOf(o.value, n), label: copyName(head, n), enabledBy: keyOf(o.enabledBy, n) }));
    });
  }

  // 排序：存的是 value 用逗号连起来；存的里面没有的项（插件后来加的）按 options 的顺序跟在后面，不认识的丢掉。
  // k：这一项的设置键，在可以加多个的组里是带 #n 的（见 keyOf），读写表单都用它，不用 f.key
  function orderOf(f, k) {
    const values = optionsOf(f).map((o) => o.value);
    const saved = (form[k] ?? "").split(",").filter((v) => values.includes(v));
    return [...saved, ...values.filter((v) => !saved.includes(v))];
  }
  // 把 value 挪到第 to 位
  function moveTo(f, k, value, to) {
    const list = orderOf(f, k).filter((v) => v !== value);
    list.splice(Math.max(0, Math.min(to, list.length)), 0, value);
    form[k] = list.join(",");
  }
  const labelOf = (f, value) => optionsOf(f).find((o) => o.value === value).label;
  // 只列开着的项（选项写了 enabledBy 的，看那个开关；表单里改了开关马上跟着变）。没列出来的项在排好的顺序里位置不动
  const shownOf = (f, k) =>
    orderOf(f, k).filter((v) => {
      const by = optionsOf(f).find((o) => o.value === v).enabledBy;
      return !by || form[by] === "true";
    });

  // 拖动排序（照 Pot 的服务列表）：按住一项上下拖，经过别的项就和它换位置，其它项滑开让位（animate:flip）。
  // 用鼠标事件自己做，不用网页的拖放（窗口开着「拖文件进来」时，WebView2 收不到网页自己的拖放）
  let dragging = $state(null); // { k, value }
  function startDrag(e, f, k, value) {
    if (e.button !== 0) return;
    e.preventDefault();
    dragging = { k, value };
    const list = e.currentTarget.parentElement;
    const over = (ev) => {
      // 只看上下：鼠标往左右偏出列表也照样换
      const r = list.getBoundingClientRect();
      const target = shownOf(f, k)[slotAt(list, "[data-value]", r.left + r.width / 2, ev.clientY)];
      if (target === undefined || target === value) return;
      moveTo(f, k, value, orderOf(f, k).indexOf(target));
    };
    // 松开、系统打断了这次拖动（pointercancel）、窗口失焦，都算拖完：不然会一直停在拖动的样子、一直跟着鼠标换位置
    const ends = ["pointerup", "pointercancel", "blur"];
    const up = () => {
      dragging = null;
      window.removeEventListener("pointermove", over);
      ends.forEach((type) => window.removeEventListener(type, up));
    };
    window.addEventListener("pointermove", over);
    ends.forEach((type) => window.addEventListener(type, up));
  }
  // 键盘：选中一项按 Alt + ↑ / ↓ 挪
  function onOrderKey(e, f, k, value, i) {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    const target = shownOf(f, k)[i + (e.key === "ArrowUp" ? -1 : 1)];
    if (target === undefined) return;
    moveTo(f, k, value, orderOf(f, k).indexOf(target));
    // 列表重排后焦点留在挪动的那一项上，可以接着挪
    tick().then(() => document.querySelector(`[data-key="${k}"][data-value="${value}"]`)?.focus());
  }

  // 保存：插件自己的设置页先存（helper.onSave，它说有填错的就不往下存），再存表单。存完窗口不关，弹「已保存」；
  // 失败的提示留着，等用户关。
  // 正在存的时候又点了保存（双击、按住回车）：不同时存两遍，等这次存完再存一次（这期间可能又改过），提示只弹最后一次的结果
  let saving = false;
  let again = false;
  async function save() {
    again = true;
    if (saving) return;
    saving = true;
    let result;
    while (again) {
      again = false;
      result = await saveOnce();
    }
    saving = false;
    notice = result;
  }
  async function saveOnce() {
    try {
      if (m.settingsPage) await savePage(frame);
      if (m.settings.length) await invoke("save_plugin_settings", { id: m.id, values: $state.snapshot(form) });
      return { ok: true, text: L("已保存", "Saved") };
    } catch (e) {
      const why = e?.timeout ? L("设置页未响应", "The settings page didn't respond") : (e?.message ?? e);
      const text = L(`保存失败：${why}`, `Couldn't save: ${why}`);
      logError(`插件 ${m.id} 设置保存失败：${text}`);
      return { ok: false, text };
    }
  }

  // 插件自己的设置页：退出插件 = 关窗口；改高度改的是这块 iframe；Esc、Ctrl+D 不管
  let frame = $state();
  let frameHeight = $state(400);
  // 设置页报了自己的高度（或加载完 1 秒还没报）才显示整页：不然先按 400 高排、再缩回去，下面的表单会整体跳一下
  let frameReady = $state(!m.settingsPage);
  listenPlugins((source) =>
    frame && source === frame.contentWindow
      ? {
          hit,
          local: {
            outPlugin: () => appWindow.close(),
            setHeight: ({ height }) => {
              frameHeight = clampHeight(height);
              frameReady = true;
            },
            escape: () => {},
            detach: () => {},
          },
        }
      : null,
  );
  // 关窗口前让设置页存好（helper.onPluginOut），和插件独立窗口一样
  appWindow.onCloseRequested(() => leave(frame));

</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<!-- 分组、设置项名字下面的小字；写了 help（说明文字，三五句）的末尾加「了解更多」，点了弹出卡片 -->
{#snippet desc(item)}
  {#if item.description || item.help}
    <span class="desc">
      {item.description}{#if item.help}{" "}<MoreLink text={item.help} />{/if}
    </span>
  {/if}
{/snippet}

<TitleBar title={L(`${m.name} 设置`, `${m.name} settings`)}>
  {#snippet icon()}<FeatureIcon {hit} size={18} />{/snippet}
  <form
    onsubmit={(e) => {
      e.preventDefault();
      save();
    }}
  >
    <div class="main">
      <div class="body" class:waiting={!frameReady || (!form && !error)}>
        {#if m.settingsPage}
          <div class="card">
            <iframe
              class="page"
              bind:this={frame}
              title={L(`${m.name} 设置`, `${m.name} settings`)}
              style:height={`${frameHeight}px`}
              src={pluginUrl(m.id, m.settingsPage)}
              onload={() => {
                enter(frame, { code: "", text: "", type: "direct" }, "settings");
                setTimeout(() => (frameReady = true), 1000);
              }}
            ></iframe>
          </div>
        {/if}
        {#if form}
          {#each groupsOf(m.settings) as g, gi (gi)}
            {@const copies = copiesOf(g.head)}
            {#each copies as n (n)}
              <div class="card">
                {#if g.head}
                  <div class="row">
                    <div class="text">
                      <div class="title strong">{g.head.repeat ? copyName(g.head, n) : g.head.label}</div>
                      {@render desc(g.head)}
                    </div>
                    {#if n}
                      <button type="button" id="remove-{keyOf(g.head.key, n)}" class="remove" onclick={() => removeCopy(g, n)}>{L("删除", "Remove")}</button>
                    {/if}
                    {#if g.head.key}
                      <label class="control">
                        <input
                          id="opt-{keyOf(g.head.key, n)}"
                          type="checkbox"
                          class="switch"
                          aria-label={L(`${g.head.repeat ? copyName(g.head, n) : g.head.label}：启用`, `Turn on ${g.head.repeat ? copyName(g.head, n) : g.head.label}`)}
                          checked={form[keyOf(g.head.key, n)] === "true"}
                          onchange={(e) => (form[keyOf(g.head.key, n)] = e.currentTarget.checked ? "true" : "false")}
                        />
                      </label>
                    {/if}
                  </div>
                {/if}
                <!-- collapse：开关关着时收起，不只是变淡（如文件搜索的「高级」） -->
                {#each g.head?.collapse && groupOff(g.head, n) ? [] : g.fields as f (f.key)}
                  {@const k = keyOf(f.key, n)}
                  <!-- 单选、数字、排序一行里有好几个控件，不能整行包成一个 label（点名字会点到第一个控件）。
                       排序、选项多的单选放不进右边，换到名字下面占满一行（stack） -->
                  <svelte:element
                    this={["radio", "number", "order"].includes(f.type) ? "div" : "label"}
                    class="row field"
                    class:stack={f.type === "order" || f.type === "textarea" || (f.type === "radio" && f.options.length > 3)}
                    class:off={groupOff(g.head, n)}
                  >
                    <span class="text">
                      <span class="title">{f.label}</span>
                      {@render desc(f)}
                    </span>
                    {#if f.type === "checkbox"}
                      <!-- 值存成字符串 "true" / "false"，和别的设置项一样 -->
                      <input
                        id="opt-{k}"
                        type="checkbox"
                        class="switch"
                        checked={form[k] === "true"}
                        onchange={(e) => (form[k] = e.currentTarget.checked ? "true" : "false")}
                      />
                    {:else if f.type === "radio"}
                      <div class="choices" role="radiogroup" aria-label={f.label}>
                        {#each f.options as o (o.value)}
                          <label class="choice">
                            <input id="opt-{k}-{o.value}" type="radio" name={k} value={o.value} checked={form[k] === o.value} onchange={() => (form[k] = o.value)} />
                            {o.label}
                          </label>
                        {/each}
                      </div>
                    {:else if f.type === "select"}
                      <select id="opt-{k}" bind:value={form[k]}>
                        {#each f.options as o (o.value)}
                          <option value={o.value}>{o.label}</option>
                        {/each}
                      </select>
                    {:else if f.type === "order"}
                      <div class="order" role="list" aria-label={L(`${f.label}（拖动排序，或选中后按 Alt+上下方向键）`, `${f.label} (drag to reorder, or select and press Alt+Up/Down)`)}>
                        {#each shownOf(f, k) as value, i (value)}
                          <div
                            id="order-{k}-{value}"
                            role="button"
                            aria-roledescription={L("可拖动的项", "draggable item")}
                            aria-label={labelOf(f, value)}
                            data-key={k}
                            data-value={value}
                            tabindex="0"
                            class:dragging={dragging?.k === k && dragging.value === value}
                            onpointerdown={(e) => startDrag(e, f, k, value)}
                            onkeydown={(e) => onOrderKey(e, f, k, value, i)}
                            animate:flip={{ duration: moveMs() }}
                          >
                            <span class="grip" aria-hidden="true">⋮⋮</span>
                            <span class="n">{i + 1}</span>
                            <span class="item">{labelOf(f, value)}</span>
                          </div>
                        {:else}
                          <span class="desc">{L("暂无已启用的项", "Nothing turned on")}</span>
                        {/each}
                      </div>
                    {:else if f.type === "number"}
                      <div class="stepper">
                        <button type="button" title={L("减小", "Decrease")} aria-label={L(`${f.label}：减小`, `Decrease ${f.label}`)} onclick={() => setNumber(f, k, Number(form[k] ?? 0) - (f.step ?? 1))}>−</button>
                        <input
                          id="opt-{k}"
                          type="number"
                          aria-label={f.label}
                          value={form[k] ?? ""}
                          min={f.min}
                          max={f.max}
                          step={f.step ?? 1}
                          onchange={(e) => {
                            setNumber(f, k, e.currentTarget.valueAsNumber);
                            // 超出范围被收住、或填的不是数字时，存的值没变，页面不会重写输入框：这里摆回存着的值
                            e.currentTarget.value = form[k] ?? "";
                          }}
                        />
                        {#if f.unit}<span class="unit">{f.unit}</span>{/if}
                        <button type="button" title={L("增大", "Increase")} aria-label={L(`${f.label}：增大`, `Increase ${f.label}`)} onclick={() => setNumber(f, k, Number(form[k] ?? 0) + (f.step ?? 1))}>+</button>
                      </div>
                    {:else if f.type === "folder"}
                      <div class="folder">
                        <input
                          id="opt-{k}"
                          type="text"
                          aria-label={f.label}
                          bind:value={form[k]}
                          placeholder={f.placeholder ?? ""}
                          autocomplete="off"
                          spellcheck="false"
                        />
                        <button type="button" id="pick-{k}" onclick={() => pickFolder(f, k)}>{L("浏览…", "Browse…")}</button>
                      </div>
                    {:else if f.type === "textarea"}
                      <textarea id="opt-{k}" rows="4" bind:value={form[k]} placeholder={f.placeholder ?? ""} spellcheck="false"></textarea>
                    {:else}
                      <input
                        id="opt-{k}"
                        class="wide"
                        type={f.type === "password" ? "password" : "text"}
                        bind:value={form[k]}
                        placeholder={f.placeholder ?? ""}
                        autocomplete="off"
                        spellcheck="false"
                      />
                    {/if}
                  </svelte:element>
                {/each}
              </div>
            {/each}
            {#if g.head?.repeat}
              <button type="button" id="add-{g.head.key}" class="add" onclick={() => addCopy(g)}>{L(`＋ 添加 ${g.head.label}`, `+ Add ${g.head.label}`)}</button>
            {/if}
          {/each}
        {/if}
      </div>
      <div class="toasts"><Toast bind:notice /></div>
    </div>
    <!-- 表单和插件自己的设置页共用这一对按钮：「取消」不存、关窗口；「保存」两样都存、窗口留着 -->
    {#if m.settings.length || m.settingsPage}
      <footer>
        <button type="button" id="cancel" onclick={() => appWindow.close()}>{L("取消", "Cancel")}</button>
        <button type="submit" id="save" class="primary" disabled={!form}>{L("保存", "Save")}</button>
      </footer>
    {/if}
  </form>
</TitleBar>

<style>
  form {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  /* 内容和右下角的提示卡片：提示盖在内容上、底边在按钮那一行上面 */
  .main {
    flex: 1;
    min-height: 0;
    position: relative;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 16px 20px;
  }
  /* 还在等设置页的高度：先排版但不显示（iframe 照常加载） */
  .waiting {
    visibility: hidden;
  }
  .page {
    display: block;
    width: 100%;
    border: 0;
    background: transparent;
  }
  .field.off {
    opacity: 0.45;
  }
  /* 一行：名字和说明占满左边，控件靠右；排序、选项多的单选放不进右边，换到名字下面占满一行
     （照 Windows 11 设置、PowerToys 的设置卡片） */
  .row.stack {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
  }
  input.wide {
    flex: none;
    width: 240px;
    max-width: 50%;
  }
  /* 文件夹：文本框加「选择…」按钮，和文本框一样靠右、宽 240px 起 */
  .folder {
    flex: none;
    display: flex;
    gap: 6px;
    width: 340px;
    max-width: 60%;
  }
  .folder input {
    flex: 1;
    min-width: 0;
  }
  .folder button {
    flex: none;
  }
  textarea {
    resize: vertical;
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: var(--pk-fs-small);
  }
  select {
    flex: none;
    max-width: 50%;
  }
  .choices {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px 16px;
  }
  .stack .choices {
    justify-content: flex-start;
  }
  /* 可以加多个的组：标题行的「删除」、卡片下面的「再加一个」 */
  .remove {
    flex: none;
    padding: 2px 10px;
    font-size: var(--pk-fs-small);
  }
  .add {
    display: block;
    width: 100%;
    margin-top: 10px;
    padding: 8px 0;
    border: 1px dashed var(--pk-input-border);
    border-radius: var(--pk-radius-lg);
    background: transparent;
    color: var(--pk-text-muted);
  }
  .add:hover {
    color: var(--pk-text);
    background: var(--pk-hover);
  }
  .add + .card {
    margin-top: 10px;
  }
  .choice {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    cursor: pointer;
  }
  .choice input {
    margin: 0;
    accent-color: var(--pk-accent);
  }
  /* 排序：一列，整行按住拖 */
  .order {
    position: relative;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .order [data-value] {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 10px;
    border-radius: var(--pk-radius);
    background: var(--pk-bg-soft);
    cursor: grab;
    touch-action: none;
  }
  .order [data-value]:hover {
    background: var(--pk-hover);
  }
  .order .dragging {
    cursor: grabbing;
    background: var(--pk-hover);
    box-shadow: var(--pk-shadow-popup);
  }
  .order [data-value]:focus-visible {
    outline: 2px solid color-mix(in srgb, var(--pk-accent) 40%, transparent);
    outline-offset: 1px;
  }
  .order .grip {
    color: var(--pk-text-muted);
    letter-spacing: -3px;
  }
  .order .n {
    width: 16px;
    color: var(--pk-text-muted);
    font-size: var(--pk-fs-small);
  }
  .order .item {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stepper {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .stepper button {
    width: 30px;
    padding: 4px 0;
  }
  .stepper input {
    width: 64px;
    text-align: center;
  }
  /* 数字框自带的上下小箭头不要，用两边的 − + */
  .stepper input::-webkit-inner-spin-button {
    appearance: none;
  }
  .unit {
    color: var(--pk-text-muted);
    font-size: var(--pk-fs-small);
    margin-right: 4px;
  }
  footer {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    padding: 10px 20px;
    background: var(--pk-bg);
    border-top: 1px solid var(--pk-line);
  }
</style>
