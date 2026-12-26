<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { tick } from "svelte";
  import { flip } from "svelte/animate";
  import Icon from "../Icon.svelte";
  import FeatureIcon, { pluginUrl } from "../FeatureIcon.svelte";
  import { enter, leave, listenPlugins, clampHeight, detachState } from "../bridge.js";
  import { moveMs, slotAt } from "../motion.js";
  import { logError } from "../logger.js";
  import Toast from "../Toast.svelte";
  import { gridEnd, step as searchStep } from "../searchLayout.js";
  import { L } from "../i18n.svelte.js";

  // 面板的三个视图：text = 文字面板（带选中文字唤起），home = 我的面板（顶部是搜索框，打了字就是搜索结果），
  // plugin = 打开的插件。null = 藏着。各部分多宽多高只写在下面的样式里（打开插件时的宽、高由插件定：plugin.json 的 width、height）；
  // 排好版后量出 <main> 的实际大小，交给 Rust 摆窗口（panel_layout）
  const AUTO_HEIGHT = 120;
  // 图标网格一行几个（键盘 ↑↓ 一次跳一行），和样式里的 .grid 一致
  const COLS = 4;
  // 我的面板最多几个（两行），和 Rust 的 settings::MAX_PINS 一致；满了「添加」不显示
  const MAX_PINS = 8;

  let view = $state(null);
  let main;

  // 文字面板（选中的是文件时也用这个视图：files 非空，text 是空的）
  let text = $state("");
  let files = $state([]); // 选中的文件 [{ path, name }]
  let features = $state([]);
  let auto = $state(null); // 自动运行的功能（Hit）
  let autoHeight = $state(AUTO_HEIGHT);
  let autoFrame = $state();
  // 我的面板
  let pins = $state([]);
  let picking = $state(false); // 「＋」打开的功能列表
  // 「全部 ›」打开的全部功能页（照 Windows 11 开始菜单「已固定 / 全部」）：按插件分组的图标格，和「＋」用同一份 pickList
  let browsing = $state(false);
  let pickList = $state([]);
  let menu = $state(null); // 右键菜单 { items: [{ id, label, keys, run }], x, y, sel 键盘选中第几项 }
  // 菜单放在哪：靠右边超出面板就往左挪（按菜单画出来的宽度，中英文宽度不同）；
  // 靠下边超出面板就把面板撑高（窗口大小跟着 <main> 走），菜单不被裁掉
  let menuEl = $state();
  let menuHeight = $state(0);
  const menuX = $derived(menu ? Math.max(4, Math.min(menu.x, window.innerWidth - (menuEl?.offsetWidth ?? 0) - 4)) : 0);
  let query = $state("");
  let results = $state([]);
  // 搜索结果里图标格有几个（排在最前；后面是文件），见 src/searchLayout.js
  const gridCount = $derived(gridEnd(results));
  // results 是哪次输入的结果：输入变了、新结果还没回来时不拿旧结果执行；这期间按的 Enter 等新结果回来再打开第一个（照 macOS 聚焦搜索）
  let resultsFor = null;
  let enterQueued = false;
  let input = $state();
  // 键盘选中、或鼠标停着的那一项（-1 = 没选；鼠标移开就取消）
  let selected = $state(0);
  // 打开的插件 = 一条 Hit（某插件的某个功能），见 plugins.rs
  let openHit = $state(null);
  let enterText = "";
  let enterFiles = [];
  // 带着选中的文字或文件打开的：收起时页面还没加载完，也要先把内容送到（bridge 的 leave）
  let carrying = false;
  let backTo = null; // 关掉插件后回到哪个视图
  let openSeq = $state(0); // 每打开一次加一，同一个插件再次打开也重新加载
  let pluginHeight = $state(0);
  let frame = $state();
  // 不显示页面的功能（mainHide，如网页搜索、打开设置）：在看不见的 iframe 里跑，插件自己 hideMainWindow / outPlugin，
  // 超过 HIDDEN_WAIT 还没收尾就卸掉。{ hit, text, files, seq }
  const HIDDEN_WAIT = 5000;
  let hiddenRun = $state(null);
  let hiddenFrame = $state();
  let hiddenSeq = 0;
  let hiddenTimer;

  const charCount = $derived([...text.trim()].length);
  const pickable = $derived(
    pickList.filter((h) => !pins.some((p) => p.plugin_id === h.plugin_id && p.code === h.code)),
  );
  // 全部功能页按插件分组：[{ name, items: [{ hit, i }] }]，i 是在 pickList 里的序号（键盘选中用）
  const groups = $derived(
    pickList.reduce((out, hit, i) => {
      const last = out.at(-1);
      if (last?.id === hit.plugin_id) last.items.push({ hit, i });
      else out.push({ id: hit.plugin_id, name: hit.plugin_name, items: [{ hit, i }] });
      return out;
    }, []),
  );
  // 键盘能选的那一组和它一行几个
  const nav = $derived(
    view === "text"
      ? [features, COLS]
      : view === "home" && browsing
        ? [pickList, COLS]
        : view === "home" && picking
        ? [pickable, 1]
        : view === "home" && query.trim()
          ? [results, 1]
          : view === "home"
            ? [pins, COLS]
            : [[], 1],
  );

  // 量 <main>（含边框）的实际大小交给 Rust。show = 这次唤起的第一次，量完顺带显示。
  // 刚进入一个插件：请 Rust 挪到屏幕正中，每次打开只挪一次（之后用户拖到哪就在哪）；Rust 真摆了才算挪过
  let centered = -1;
  function layout(show) {
    if (!view) return;
    const r = main.getBoundingClientRect();
    const seq = openSeq;
    const center = view === "plugin" && centered !== seq;
    // dark：宿主画的投影（src-tauri/src/shadow.rs）跟着深浅换
    const dark = matchMedia("(prefers-color-scheme: dark)").matches;
    invoke("panel_layout", { width: Math.ceil(r.width), height: Math.ceil(r.height), show, center, dark }).then((done) => {
      if (done && center) centered = seq;
    });
  }

  // 之后内容变大变小（换视图、搜索结果、插件改高度……）自动再量
  $effect(() => {
    const ro = new ResizeObserver(() => layout(false));
    ro.observe(main);
    return () => ro.disconnect();
  });

  // Rust 取完选中的文字或文件后发来：有文字或文件 = 文字面板，都没有 = 我的面板；feature = 直接进入（插件功能快捷键）
  listen("panel-open", async (e) => {
    const p = e.payload;
    await closeAll();
    // 快捷键打开不显示页面的功能：面板不弹出来，只在后台跑
    if (p.feature?.main_hide) {
      runHidden(p.feature, "", []);
      return;
    }
    text = p.text;
    files = p.files;
    features = p.features;
    auto = p.auto;
    pins = p.pins;
    view = text.trim() || files.length ? "text" : "home";
    selected = view === "text" ? 0 : -1;
    // Rust 已经问过这个插件有没有独立窗口（lib.rs 的 open_feature），这里同步打开，免得先闪一下我的面板
    if (p.feature) open(p.feature, false);
    // 面板藏着时网页不渲染、尺寸监听不触发，所以等这次的内容排进页面后直接量一次再显示
    tick().then(() => {
      layout(true);
      if (view === "home") input?.focus();
    });
  });

  // 唤起键刚按下、Rust 还在取选中文字时发来：量一下页面，让藏久了的网页先把内存读回来（见 panel.rs 的 wake）
  listen("panel-wake", () => main?.getBoundingClientRect());

  // 面板一藏起来（点别处、Esc、再按唤起键、插件让它藏），Rust 都会发 panel-hidden：统一在这里清空，
  // 下次唤起一定是新的；打开的插件、自动运行区也跟着卸掉，释放内存
  listen("panel-hidden", closeAll);

  // 先让开着的插件存好（bridge 的 leave，面板已经藏起来了，用户看不到在等）再清空。
  // 排成一串：上一次还没关完又唤起，等它关完再开
  let closing = Promise.resolve();
  function closeAll() {
    closing = closing.then(async () => {
      await Promise.all([
        view === "plugin" && leave(frame, carrying),
        auto && leave(autoFrame),
        hiddenRun && leave(hiddenFrame, !!hiddenRun.text.trim() || hiddenRun.files.length > 0),
      ]);
      reset();
    });
    return closing;
  }

  function reset() {
    generation++;
    view = null;
    text = "";
    files = [];
    features = [];
    auto = null;
    autoHeight = AUTO_HEIGHT;
    picking = false;
    browsing = false;
    menu = null;
    query = "";
    results = [];
    resultsFor = null;
    enterQueued = false;
    notice = null;
    selected = 0;
    openHit = null;
    hiddenRun = null;
    clearTimeout(hiddenTimer);
  }

  function runHidden(hit, t, f) {
    clearTimeout(hiddenTimer);
    hiddenRun = { hit, text: t, files: f, seq: ++hiddenSeq };
    const seq = hiddenSeq;
    hiddenTimer = setTimeout(() => {
      if (hiddenRun?.seq === seq) endHidden();
    }, HIDDEN_WAIT);
  }

  async function endHidden() {
    const f = hiddenFrame;
    await leave(f);
    if (hiddenFrame === f) hiddenRun = null;
  }

  // 鼠标真的动了（屏幕坐标和上一个鼠标事件不同）才跟着改选中项：面板藏起再出现、内容变了时，
  // 浏览器会按上次记下的鼠标位置补发事件（鼠标其实没动，甚至不在面板上），以前会把键盘选中的那项改掉或清掉、回车没反应。
  // 在捕获阶段记位置，按下也算（点「添加」后列表在鼠标下面展开，补发的就是点的那个位置）
  let lastPointer = "";
  let pointerMoved = false;
  for (const type of ["mousemove", "mousedown"])
    window.addEventListener(
      type,
      (e) => {
        const at = `${e.screenX},${e.screenY}`;
        pointerMoved = at !== lastPointer;
        lastPointer = at;
      },
      true,
    );
  // 鼠标移上去选中的是第几项（-1 = 现在的选中不是鼠标选的）。只有鼠标在才高亮：
  // 鼠标选的那项，鼠标移走就取消；键盘、默认选中的不受鼠标移出影响。列表一换（换视图、搜索结果变了、面板藏起）就作废
  let byMouse = -1;
  $effect(() => {
    nav;
    byMouse = -1;
  });
  function hover(i) {
    if (pointerMoved) selected = byMouse = i;
  }
  function unhover(i) {
    if (byMouse !== i) return;
    if (selected === i) selected = -1;
    byMouse = -1;
  }

  // 图标格、结果行的按钮（id 都是 tile- 开头），和别的按钮（返回、清空、全部、添加……）区分开
  const isTile = (el) => !!el?.id?.startsWith("tile-");
  // Tab 到一格就选中它：回车打开的、方向键接着走的都是焦点所在的这一格。鼠标按下带来的焦点不算，鼠标选中只看 hover
  function focusTile(e, i) {
    if (!e.currentTarget.matches(":focus-visible")) return;
    selected = i;
    byMouse = -1;
  }
  // 方向键换了选中项以后：滚到看得见；焦点本来在某一格上的跟过去（在搜索框里的不动，还要接着打字）
  function reveal() {
    byMouse = -1; // 键盘接管：鼠标移出不再取消
    tick().then(() => {
      const el = main.querySelector(".active");
      el?.scrollIntoView({ block: "nearest" });
      if (isTile(document.activeElement)) el?.focus({ preventScroll: true });
    });
  }

  const hide = () => invoke("panel_hide");

  // 没做成的事在面板底部浮起一张卡片说一声（和设置窗口的是同一个 Toast）。它会盖住最下面一排，所以不一直留着：
  // 点 ×，或者下一次按键、点击就收掉（onKeydown、svelte:window 的 onclickcapture：先收旧的，再轮到这次点击做的事）
  let notice = $state(null);
  let noticeHeight = $state(0);
  function showFailure(e) {
    const text = String(e?.message ?? e);
    logError(`面板操作失败：${text}`);
    if (view) notice = { ok: false, text };
  }
  /** 用户自己点的操作都走这里：没做成就说明原因，返回 undefined。等的时候面板藏起过就不说了（人已经走了） */
  async function tryInvoke(cmd, args) {
    const gen = generation;
    try {
      return await invoke(cmd, args);
    } catch (e) {
      if (gen === generation) showFailure(e);
      else logError(`面板操作失败：${e?.message ?? e}`);
    }
  }

  function toHome() {
    view = "home";
    selected = -1;
    tick().then(() => input?.focus());
  }

  // 面板每清空一次（reset）加一：打开插件要等 Rust 回话、等自动运行区收尾，等的时候面板藏起过，那次打开就作废
  let generation = 0;
  // 正在打开的是第几代（-1 = 没在打开）：同一代里再点一次、再按一次 Enter 不重复打开
  let opening = -1;

  // checkWindow：先问这个插件有没有独立窗口。不问时整段同步跑完
  async function open(hit, checkWindow = true) {
    if (hit.kind === "app" || hit.kind === "file") return runApp(hit, "open");
    menu = null;
    const gen = generation;
    if (opening === gen) return;
    noteLaunch(hit);
    picking = false;
    browsing = false;
    const t = view === "text" ? text : view === "home" ? query.trim() : "";
    const f = view === "text" ? $state.snapshot(files) : [];
    // 不显示页面：面板保持原样，插件在后台跑完自己收起面板
    if (hit.main_hide) {
      runHidden(hit, t, f);
      return;
    }
    opening = gen;
    try {
      // 这个插件已经开成独立窗口：交给那个窗口（带上这次的文字），Rust 顺带收起面板
      if (
        checkWindow &&
        (await invoke("focus_plugin_window", { plugin: hit.plugin_id, code: hit.code, text: t, kind: hit.kind, files: f }))
      )
        return;
      if (gen !== generation) return;
      // 换到插件这一页，文字面板的自动运行区会被卸掉
      if (view === "text" && auto) await leave(autoFrame);
      if (gen !== generation) return;
      backTo = view === "plugin" ? null : view;
      enterText = t;
      enterFiles = f;
      carrying = view === "text";
      pluginHeight = hit.height;
      openHit = hit;
      openSeq++;
      view = "plugin";
    } finally {
      if (opening === gen) opening = -1;
    }
  }

  // 打开的插件分离成独立窗口（Ctrl+D、标题栏的「分离」按钮），Rust 建好窗口后收起面板。
  // 面板里这份先存好，窗口里重新加载时读到的才是最新的。
  // detaching：正在分离的那个页面，等它存的时候又按了一次 Ctrl+D 不再开一个窗口
  let detaching = null;
  async function detach() {
    if (view !== "plugin" || !openHit || detaching === frame) return;
    const f = (detaching = frame);
    try {
      await detachFrame(f);
    } finally {
      if (detaching === f) detaching = null;
    }
  }
  async function detachFrame(f) {
    const handoff = await detachState(f); // 插件要带到窗口里的（helper.onDetach）
    await leave(f);
    if (frame !== f) return; // 等的时候面板已经藏起、插件已经卸掉
    // 窗口和面板一样宽
    const width = Math.ceil(main.getBoundingClientRect().width);
    const enter = { code: openHit.code, text: enterText, type: openHit.kind, files: enterFiles, state: handoff };
    await tryInvoke("open_plugin_window", { plugin: openHit.plugin_id, enter, width });
  }

  // Esc 和 ← 都走这里：退一层，退到底就藏起面板
  async function back() {
    if (view === "plugin") {
      const f = frame;
      await leave(f, carrying);
      if (frame !== f) return; // 等的时候已经关了（又按了一次 Esc、面板藏起）
      openHit = null;
      if (backTo === "text") view = "text";
      else toHome();
    } else if (picking) {
      picking = false;
      toHome();
    } else if (browsing) {
      browsing = false;
      toHome();
    } else if (view === "home" && query) {
      query = "";
      results = [];
      enterQueued = false; // 等着结果的那次回车一起作废
      toHome(); // 点「清空」的：按钮随即消失，焦点要放回搜索框
    } else {
      hide();
    }
  }

  async function onInput() {
    menu = null;
    const q = query;
    if (!q.trim()) {
      results = [];
      resultsFor = null;
      enterQueued = false;
      selected = -1;
      return;
    }
    const found = await invoke("search_plugins", { query: q });
    if (q !== query || view !== "home") return; // 等结果期间输入变了（或被清空了），丢掉旧结果
    results = found;
    resultsFor = q;
    selected = 0;
    if (enterQueued) {
      enterQueued = false;
      if (results[0]) open(results[0]);
    }
  }

  // 「＋」和「全部」都用全部功能的列表；等列表的时候面板藏起过（reset），这份就作废，不把下一次唤起带进这一页
  async function loadFeatures() {
    const gen = generation;
    const list = await invoke("panel_features");
    if (gen !== generation || view !== "home") return false;
    pickList = list;
    selected = -1;
    return true;
  }

  // 两页只开一页：连点「＋」和「全部」时两次加载都会回来，后到的那页为准（不然显示的是一页、键盘操作的是另一页）
  async function startPicking() {
    if (await loadFeatures()) [picking, browsing] = [true, false];
  }

  async function startBrowsing() {
    if (await loadFeatures()) [picking, browsing] = [false, true];
  }

  async function pin(hit) {
    const gen = generation;
    const list = await tryInvoke("pin_feature", { plugin: hit.plugin_id, code: hit.code });
    if (!list) return;
    pins = list;
    // 等的时候面板藏起过、或已经打开了插件：只更新图标，不回我的面板
    if (gen !== generation || view !== "home") return;
    picking = false;
    toHome();
  }

  async function unpin(hit) {
    menu = null;
    pins = (await tryInvoke("unpin_feature", { plugin: hit.plugin_id, code: hit.code })) ?? pins;
    input?.focus(); // 刚才的焦点在菜单或移除了的图标上，都没了
  }

  // 从搜索框打开的（应用或功能）记一次，下次同一档里排前面（src-tauri/src/lib.rs 的 rank_search）。只在 open、runApp 里调
  function noteLaunch(hit) {
    if (view === "home" && !picking && query.trim()) invoke("count_launch", { plugin: hit.plugin_id, code: hit.code });
  }

  // 本机应用和文件（文件搜索插件勾了「在面板搜索中显示文件」才有）能怎么打开（照 PowerToys Run）：open 打开；
  // 有文件位置的应用（商店应用没有）还能 admin 以管理员身份运行（Ctrl+Shift+Enter）、locate 打开文件所在的位置（Ctrl+Shift+E）；
  // 文件都能 locate、copy 复制路径（Ctrl+Shift+C，照 Windows 11 资源管理器），是程序的才能 admin（has_path，见 plugins.rs 的 Hit）。
  // 点击、右键菜单、快捷键都走 runApp，能不能只看这里
  const appWays = (hit) =>
    hit.kind === "file" ? ["open", ...(hit.has_path ? ["admin"] : []), "locate", "copy"] : hit.has_path ? ["open", "admin", "locate"] : ["open"];
  function runApp(hit, how) {
    menu = null;
    if (!appWays(hit).includes(how)) return;
    // 文件不计打开次数（按 Everything 的修改时间排）
    if (hit.kind === "file") return void tryInvoke("open_file_hit", { path: hit.code, how });
    // 打开文件所在的位置不算打开了这个应用
    if (how !== "locate") noteLaunch(hit);
    tryInvoke("open_app", { id: hit.code, name: hit.label, how });
  }

  // 右键菜单：我的面板的图标只有「移除」；搜索结果里的应用照 PowerToys Run 的那几项，商店应用没有文件位置就不给后两项
  function showMenu(items, x, y) {
    menu = { items, x, y, sel: -1 };
  }
  const pinItems = (hit) => [{ id: "menu-unpin", label: L("从我的面板移除", "Remove from My panel"), run: () => unpin(hit) }];
  // 全部功能页的图标：已固定的能移除，没固定的、我的面板没满时能添加（照开始菜单「全部」里的「固定到开始屏幕」）
  function allItems(hit) {
    if (pins.some((p) => keyOf(p) === keyOf(hit))) return pinItems(hit);
    if (pins.length >= MAX_PINS) return [];
    return [{ id: "menu-pin", label: L("添加到我的面板", "Add to My panel"), run: () => pin(hit) }];
  }
  function appItems(hit) {
    const ways = {
      open: { label: L("打开", "Open"), keys: "Enter" },
      admin: { label: L("以管理员身份运行", "Run as administrator"), keys: "Ctrl+Shift+Enter" },
      locate: { label: L("打开文件所在的位置", "Open file location"), keys: "Ctrl+Shift+E" },
      copy: { label: L("复制路径", "Copy path"), keys: "Ctrl+Shift+C" },
    };
    const items = appWays(hit).map((how) => ({ id: `menu-${how}`, ...ways[how], run: () => runApp(hit, how) }));
    // 文件不能钉到我的面板
    if (hit.kind === "app" && pins.length < MAX_PINS && !pins.some((p) => keyOf(p) === keyOf(hit)))
      items.push({ id: "menu-pin", label: L("添加到我的面板", "Add to My panel"), run: () => pin(hit) });
    return items;
  }

  // 拖动排序（照 uTools 超级面板、手机桌面）：我的面板的图标，和选中文字后列出的功能（照 PopClip；选中文件时不能拖）。
  // 按住图标移动超过 DRAG_START 像素才算拖，不然还是点击；
  // 拖着的图标跟着鼠标走，经过别的图标时其它图标滑开让位（animate:flip），松手存新顺序。
  // 用鼠标事件自己做，不用网页的拖放（和插件设置里的排序一样）。图标是 <img>，按住拖会触发浏览器自带的「拖图片」，
  // 它一开始就发 pointercancel 把这里的拖动结束掉，所以图标上的 dragstart 要拦掉
  const DRAG_START = 4;
  let drag = $state(null); // { key, dx, dy }：拖着的那个、它离自己排版位置的偏移
  let dragged = false; // 刚拖完：松手后浏览器补发的那次 click 不算打开
  const keyOf = (hit) => hit.plugin_id + "/" + hit.code;
  // group：pins = 我的面板，text = 选中文字后的功能
  function startDrag(e, hit, group) {
    if (e.button !== 0) return;
    const get = () => (group === "pins" ? pins : features);
    const set = (list) => (group === "pins" ? (pins = list) : (features = list));
    const tile = e.currentTarget;
    const grid = tile.parentElement;
    const key = keyOf(hit);
    const [x0, y0] = [e.clientX, e.clientY];
    // 起点：按下时它的排版位置；之后它换了格子，偏移要扣掉排版位置的变化，图标才一直贴着鼠标
    const [left0, top0] = [tile.offsetLeft, tile.offsetTop];
    let last = e;
    // 鼠标拖到自动运行区（iframe）上面时，移动、松手的事件会交给 iframe 里的页面，这里收不到；捕获住，一直交给这个图标
    tile.setPointerCapture(e.pointerId);
    const place = () => {
      if (!drag) return;
      drag.dx = last.clientX - x0 - (tile.offsetLeft - left0);
      drag.dy = last.clientY - y0 - (tile.offsetTop - top0);
    };
    const move = (ev) => {
      last = ev;
      if (!drag) {
        if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < DRAG_START) return;
        drag = { key, dx: 0, dy: 0 };
        menu = null;
        selected = -1;
      }
      const to = slotAt(grid, "[data-sort]", ev.clientX, ev.clientY);
      const from = get().findIndex((p) => keyOf(p) === key);
      if (to >= 0 && to !== from) {
        const list = [...get()];
        list.splice(to, 0, ...list.splice(from, 1));
        set(list);
        tick().then(place);
      }
      place();
    };
    // 松手、系统打断了这次拖动、窗口失焦，都算拖完
    const ends = ["pointerup", "pointercancel", "blur"];
    const up = () => {
      window.removeEventListener("pointermove", move);
      ends.forEach((type) => window.removeEventListener(type, up));
      if (!drag) return;
      drag = null;
      dragged = true;
      setTimeout(() => (dragged = false));
      const order = get().map((p) => ({ plugin: p.plugin_id, code: p.code }));
      if (group === "pins") tryInvoke("reorder_pins", { order }).then((list) => list && (pins = list));
      else tryInvoke("reorder_text_features", { order });
    };
    window.addEventListener("pointermove", move);
    ends.forEach((type) => window.addEventListener(type, up));
  }

  function onKeydown(e) {
    // 输入法正在选字：回车、方向键、Esc 都是给输入法的
    if (e.isComposing) return;
    if (!["Control", "Shift", "Alt", "Meta"].includes(e.key)) notice = null;
    if (e.key === "Escape") {
      e.preventDefault();
      if (menu) menu = null;
      else back();
      return;
    }
    // 菜单开着：↑↓ 选、Enter 执行（照 Windows 的右键菜单）
    if (menu && ["ArrowDown", "ArrowUp", "Enter"].includes(e.key)) {
      e.preventDefault();
      const n = menu.items.length;
      if (e.key === "ArrowDown") menu.sel = (menu.sel + 1) % n;
      else if (e.key === "ArrowUp") menu.sel = menu.sel <= 0 ? n - 1 : menu.sel - 1;
      else {
        const item = menu.items[menu.sel];
        menu = null;
        item?.run();
      }
      return;
    }
    const plainEnter = e.key === "Enter" && !e.ctrlKey && !e.shiftKey && !e.altKey;
    // 焦点在图标格以外的按钮上（清空、返回、全部、添加……）：回车按的是这个按钮，不打开选中的那一项
    if (plainEnter && e.target.closest?.("button") && !isTile(e.target)) return;
    // 结果还是上一次输入的：Enter 记下、等新结果回来再打开第一个；以管理员身份运行这类快捷键、菜单键不作用在旧结果上
    if (view === "home" && !picking && query.trim() && resultsFor !== query) {
      if (plainEnter || (e.ctrlKey && e.shiftKey) || e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
        e.preventDefault();
        if (plainEnter) enterQueued = true;
        return;
      }
    }
    const cur = view === "home" && !picking ? nav[0][selected] : null;
    if ((cur?.kind === "app" || cur?.kind === "file") && e.ctrlKey && e.shiftKey && !e.altKey && (e.key === "Enter" || e.code === "KeyE" || e.code === "KeyC")) {
      e.preventDefault();
      runApp(cur, e.key === "Enter" ? "admin" : e.code === "KeyE" ? "locate" : "copy");
      return;
    }
    // 菜单键、Shift+F10：给键盘选中的那项开右键菜单，放在它下面
    if (cur && (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10"))) {
      const items = browsing ? allItems(cur) : !query.trim() ? pinItems(cur) : cur.kind === "app" || cur.kind === "file" ? appItems(cur) : null;
      const r = main.querySelector(".active")?.getBoundingClientRect();
      if (items?.length && r) {
        e.preventDefault();
        showMenu(items, r.left + 24, r.bottom);
        menu.sel = 0;
      }
      return;
    }
    // 焦点在插件页面里时由注入的脚本转告（bridge 的 detach），这里管焦点在面板自己身上时
    if (e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey && e.code === "KeyD" && view === "plugin") {
      e.preventDefault();
      detach();
      return;
    }
    // 搜索结果：图标格里 ←→ 走一个、↑↓ 走一排，和下面一段连着走（src/searchLayout.js）；下面一段里 ←→ 留给搜索框挪光标
    if (view === "home" && !picking && query.trim() && e.key.startsWith("Arrow")) {
      const to = searchStep(gridCount, results.length, selected, e.key);
      if (to !== null) {
        e.preventDefault();
        selected = to;
        reveal();
      }
      return;
    }
    // 全部功能页分组了，各组最后一排不满：↑↓ 按位置走到上一排 / 下一排横向最近的那个
    if (view === "home" && browsing && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      selected = rowStep(selected, e.key === "ArrowDown" ? 1 : -1);
      reveal();
      return;
    }
    const [list, cols] = nav;
    if (!list.length) return;
    const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols }[e.key];
    // 列表（一行一个）里 ←→ 留给输入框挪光标
    if (step && (cols > 1 || e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      if (selected < 0) selected = 0;
      else selected = Math.min(Math.max(selected + step, 0), list.length - 1);
      reveal();
    } else if (e.key === "Enter" && list[selected]) {
      e.preventDefault();
      if (picking) pin(list[selected]);
      else open(list[selected]);
    }
  }

  function rowStep(i, dir) {
    const tiles = [...main.querySelectorAll(".all .tile")].map((t) => t.getBoundingClientRect());
    if (i < 0 || !tiles[i]) return tiles.length ? 0 : -1;
    const cur = tiles[i];
    const next = tiles.filter((r) => (dir > 0 ? r.top > cur.top + 1 : r.top < cur.top - 1));
    if (!next.length) return i;
    const top = dir > 0 ? Math.min(...next.map((r) => r.top)) : Math.max(...next.map((r) => r.top));
    let best = i;
    tiles.forEach((r, j) => {
      if (r.top === top && (best === i || Math.abs(r.left - cur.left) < Math.abs(tiles[best].left - cur.left))) best = j;
    });
    return best;
  }

  // 窗口拿到焦点时，我的面板把光标放回搜索框
  window.addEventListener("focus", () => {
    if (view === "home") input?.focus();
  });

  // 宿主接口（src/bridge.js）：只接受打开的插件和自动运行区这两个 iframe 发来的消息；
  // 只和面板有关的（outPlugin、setHeight、插件里按了 Esc / Ctrl+D）在这里处理
  listenPlugins((source) => {
    let hit, inAuto;
    if (hiddenRun && hiddenFrame && source === hiddenFrame.contentWindow) {
      // 看不见的页面：只认收尾，改高度、Esc、分离都不管；它自己没地方说，打不开、没复制成由面板说
      return {
        hit: hiddenRun.hit,
        local: { outPlugin: endHidden, setHeight: () => {}, escape: () => {}, detach: () => {} },
        failed: (method, e) => ["openUrl", "openPath", "copyText"].includes(method) && showFailure(e),
      };
    }
    if (view === "plugin" && openHit && frame && source === frame.contentWindow) {
      [hit, inAuto] = [openHit, false];
    } else if (view === "text" && auto && autoFrame && source === autoFrame.contentWindow) {
      [hit, inAuto] = [auto, true];
    } else {
      return null;
    }
    const local = {
      outPlugin: () => (inAuto ? leave(autoFrame).then(() => (auto = null)) : back()),
      setHeight: ({ height }) => {
        if (inAuto) autoHeight = clampHeight(height);
        else pluginHeight = clampHeight(height);
      },
      // 和面板自己的 Esc 一样：插件里 = 返回上一页；自动运行区在文字面板里 = 关掉面板
      escape: () => {
        back();
      },
      // 自动运行区只是个结果条，不分离
      detach: () => {
        if (!inAuto) detach();
      },
    };
    return { hit, local };
  });
</script>

<!-- 不要网页自带的右键菜单（刷新、另存为……）；我的面板的图标有自己的右键菜单 -->
<svelte:window onkeydown={onKeydown} oncontextmenu={(e) => e.preventDefault()} onclickcapture={() => (notice = null)} onclick={() => (menu = null)} />

<!-- 图标网格：文字面板的功能、我的面板的图标 -->
{#snippet grid(list, group)}
  <!-- group：pins = 我的面板，最后是「添加」（满了不显示）；text = 选中文字后的功能；files = 选中文件后的功能，不能拖。前两种能拖动排序 -->
  {@const withAdd = group === "pins"}
  {@const sortable = group !== "files"}
  <div class="grid" class:pins={withAdd} class:sortable>
    {#each list as hit, i (keyOf(hit))}
      <button
        id="tile-{hit.plugin_id}-{hit.code}"
        class="tile"
        class:active={i === selected}
        class:dragging={drag?.key === keyOf(hit)}
        data-sort={sortable ? "" : undefined}
        style:transform={drag?.key === keyOf(hit) ? `translate(${drag.dx}px, ${drag.dy}px)` : null}
        animate:flip={{ duration: drag?.key === keyOf(hit) ? 0 : moveMs() }}
        title={`${hit.plugin_name} - ${hit.label}`}
        onpointerdown={(e) => sortable && startDrag(e, hit, group)}
        ondragstart={(e) => e.preventDefault()}
        onclick={() => !dragged && open(hit)}
        onmousemove={() => !drag && hover(i)}
        onfocus={(e) => focusTile(e, i)}
        onmouseleave={() => unhover(i)}
        oncontextmenu={(e) => {
          if (!withAdd) return;
          e.preventDefault();
          // 靠右边的图标：菜单往左放，免得超出面板（按菜单画出来的宽度挪，见 menuEl）
          showMenu(pinItems(hit), e.clientX, e.clientY);
        }}
      >
        <FeatureIcon {hit} size={38} gloss />
        <span class="name">{hit.label}</span>
      </button>
    {/each}
    {#if withAdd && list.length < MAX_PINS}
      <button id="pin-add" class="tile" title={L("添加到我的面板", "Add to My panel")} onclick={startPicking}>
        <span class="add"><Icon name="plus" size={18} /></span>
        <span class="name">{L("添加", "Add")}</span>
      </button>
    {/if}
  </div>
{/snippet}

<!-- 搜索结果里的应用和插件功能（图标格，和我的面板一样一排 4 个，不能拖；应用右键有打开方式、添加到我的面板）。图标格排在结果最前，序号就是在整个结果里的序号 -->
{#snippet searchGrid(list)}
  <div class="grid in-search">
    {#each list as hit, i (keyOf(hit))}
      <button
        id="tile-{hit.plugin_id}-{hit.code}"
        class="tile"
        class:active={i === selected}
        title={`${hit.plugin_name} - ${hit.label}`}
        onclick={() => open(hit)}
        onmousemove={() => hover(i)}
        onfocus={(e) => focusTile(e, i)}
        onmouseleave={() => unhover(i)}
        oncontextmenu={(e) => {
          if (hit.kind !== "app") return;
          e.preventDefault();
          selected = i;
          showMenu(appItems(hit), e.clientX, e.clientY);
        }}
      >
        <FeatureIcon {hit} size={38} gloss />
        <!-- 关键字命中的显示功能名（打 calc 显示「计算稿纸」，不显示打的关键字）；没写功能名的才显示关键字 -->
        <span class="name">{hit.kind === "keyword" && hit.explain ? hit.explain : hit.label}</span>
      </button>
    {/each}
  </div>
{/snippet}

<!-- 全部功能页：按插件分组的图标格，组名是插件名；点了打开，右键添加到 / 移出我的面板 -->
{#snippet allGrid()}
  <div class="all">
    {#each groups as g (g.id)}
      <p class="group">{g.name}</p>
      <div class="grid">
        {#each g.items as { hit, i } (keyOf(hit))}
          <button
            id="tile-{hit.plugin_id}-{hit.code}"
            class="tile"
            class:active={i === selected}
            title={`${hit.plugin_name} - ${hit.label}`}
            onclick={() => open(hit)}
            onmousemove={() => hover(i)}
            onfocus={(e) => focusTile(e, i)}
            onmouseleave={() => unhover(i)}
            oncontextmenu={(e) => {
              const items = allItems(hit);
              if (!items.length) return;
              selected = i;
              showMenu(items, e.clientX, e.clientY);
            }}
          >
            <FeatureIcon {hit} size={38} gloss />
            <span class="name">{hit.label}</span>
          </button>
        {/each}
      </div>
    {/each}
  </div>
{/snippet}

<!-- 右键菜单（我的面板、搜索结果、全部功能页共用） -->
{#snippet contextMenu()}
  {#if menu}
    <div class="menu" bind:this={menuEl} bind:offsetHeight={menuHeight} style:left={`${menuX}px`} style:top={`${menu.y}px`}>
      {#each menu.items as item, i (item.id)}
        <button id={item.id} class:active={i === menu.sel} onclick={item.run} onmousemove={() => (menu.sel = i)} onfocus={() => (menu.sel = i)}>
          <span>{item.label}</span>
          {#if item.keys}<span class="keys">{item.keys}</span>{/if}
        </button>
      {/each}
    </div>
  {/if}
{/snippet}

<!-- 一行一个的列表：搜索结果、「添加」里的功能 -->
{#snippet rows(list, onpick, base = 0)}
  <ul>
    {#each list as hit, j (hit.plugin_id + "/" + hit.code)}
      {@const i = base + j}
      <li class:show-all={hit.show_all}>
        <button
          id="tile-{hit.plugin_id}-{hit.code}"
          class:active={i === selected}
          onclick={() => onpick(hit)}
          onmousemove={() => hover(i)}
          onfocus={(e) => focusTile(e, i)}
          onmouseleave={() => unhover(i)}
          title={hit.kind === "file" ? hit.explain : null}
          oncontextmenu={(e) => {
            if (hit.kind !== "app" && hit.kind !== "file") return;
            e.preventDefault();
            selected = i;
            showMenu(appItems(hit), e.clientX, e.clientY);
          }}
        >
          {#if hit.show_all}
            <span class="label">{hit.label}</span>
          {:else}
            <FeatureIcon {hit} size={26} />
            <span class="label">{hit.label}</span>
            <span class="from">{hit.plugin_name}</span>
          {/if}
        </button>
      </li>
    {/each}
  </ul>
{/snippet}

<main
  bind:this={main}
  style:width={view === "plugin" && openHit ? `${openHit.width}px` : null}
  style:min-height={menu ? `${menu.y + menuHeight + 6}px` : notice ? `${noticeHeight + 70}px` : null}
>
  {#if view === "text"}
    <!-- 自动运行时结果就是标题：结果里已经有原文，不再重复这一行；
         插件收起自动运行区（如词典里没有这个词）后这一行回来 -->
    {#if !auto}
      <header>
        {#if files.length}
          <span class="chip">{L(`已选 ${files.length} 个文件`, files.length === 1 ? "1 file" : `${files.length} files`)}</span>
          <!-- 一行放不下的由样式截断，名字不用全列 -->
          <span class="preview">{files.slice(0, 10).map((f) => f.name).join(L("、", ", "))}</span>
        {:else}
          <span class="chip">{L(`已选 ${charCount} 字`, charCount === 1 ? "1 character" : `${charCount} characters`)}</span>
          <span class="preview">{text.trim()}</span>
        {/if}
      </header>
    {/if}
    {#if auto}
      <iframe
        class="auto"
        bind:this={autoFrame}
        title={auto.plugin_name}
        style:height={`${autoHeight}px`}
        src={pluginUrl(auto.plugin_id, auto.main)}
        onload={() => enter(autoFrame, { code: auto.code, text, type: auto.kind }, "auto")}
      ></iframe>
    {/if}
    {#if features.length}
      {@render grid(features, files.length ? "files" : "text")}
    {:else}
      <p class="empty">{files.length ? L("没有可处理这些文件的功能", "No features for these files") : L("没有可处理此文字的功能", "No features for this text")}</p>
    {/if}
  {:else if view === "home" && picking}
    <header>
      <button class="round" onclick={back} title={L("返回（Esc）", "Back (Esc)")}><Icon name="back" /></button>
      <b>{L("添加到我的面板", "Add to My panel")}</b>
    </header>
    {#if pickable.length}
      {@render rows(pickable, pin)}
    {:else}
      <p class="empty">{L("所有可用功能均已在我的面板中", "All available features are on My panel")}</p>
    {/if}
  {:else if view === "home" && browsing}
    <header>
      <button class="round" onclick={back} title={L("返回（Esc）", "Back (Esc)")}><Icon name="back" /></button>
      <b>{L("全部功能", "All features")}</b>
      <span class="from">{L(`${pickList.length} 个`, pickList.length === 1 ? "1 feature" : `${pickList.length} features`)}</span>
    </header>
    {#if pickList.length}
      {@render allGrid()}
    {:else}
      <p class="empty">{L("没有可用的功能", "No features available")}</p>
    {/if}
    {@render contextMenu()}
  {:else if view === "home"}
    <div class="search">
      <Icon name="search" size={18} />
      <input bind:this={input} bind:value={query} oninput={onInput} placeholder={L("搜索应用和功能", "Search apps and features")} spellcheck="false" />
      {#if query}
        <button class="round" onclick={back} title={L("清空（Esc）", "Clear (Esc)")}><Icon name="close" size={14} /></button>
      {/if}
    </div>
    {#if query.trim()}
      {#if results.length}
        <!-- 应用和所有插件功能是图标格（最好的在最前、默认选中）、细线、文件一行一条；一起滚，平常放得下不滚 -->
        <div class="results">
          {#if gridCount}{@render searchGrid(results.slice(0, gridCount))}{/if}
          {#if gridCount < results.length}
            {#if gridCount}<div class="divider"></div>{/if}
            {@render rows(results.slice(gridCount), open, gridCount)}
          {/if}
        </div>
      {:else}
        <p class="empty">{L("未找到相关应用或功能", "No matching apps or features")}</p>
      {/if}
    {:else}
      <p class="section">
        {L("我的面板", "My panel")}
        <button id="pin-all" class="more" onclick={startBrowsing}>{L("全部", "All")}<Icon name="chevron" size={12} /></button>
      </p>
      {@render grid(pins, "pins")}
    {/if}
    {@render contextMenu()}
  {:else if view === "plugin" && openHit}
    <!-- 打开插件后按住标题栏（按钮以外）可以拖动面板 -->
    <header data-tauri-drag-region="deep" title={L("按住拖动", "Drag to move")}>
      <button class="round" onclick={back} title={L("返回（Esc）", "Back (Esc)")}><Icon name="back" /></button>
      <FeatureIcon hit={openHit} size={22} />
      <b class="label">{openHit.label}</b>
      {#if openHit.plugin_name !== openHit.label}
        <span class="from">{openHit.plugin_name}</span>
      {/if}
      {#if openHit.has_settings}
        <button id="plugin-settings" class="round gear" onclick={() => tryInvoke("open_plugin_settings", { id: openHit.plugin_id })} title={L("设置", "Settings")}><Icon name="settings" size={15} /></button>
      {/if}
      <button id="plugin-detach" class="round detach" onclick={detach} title={L("在新窗口中打开（Ctrl+D）", "Open in new window (Ctrl+D)")}><Icon name="detach" size={16} /></button>
    </header>
    {#key openSeq}
      <iframe
        bind:this={frame}
        title={openHit.plugin_name}
        style:height={`${pluginHeight}px`}
        src={pluginUrl(openHit.plugin_id, openHit.main)}
        onload={() => enter(frame, { code: openHit.code, text: enterText, type: openHit.kind, files: enterFiles }, "panel")}
      ></iframe>
    {/key}
  {/if}
  {#if notice}
    <div class="toasts" bind:offsetHeight={noticeHeight}><Toast bind:notice /></div>
  {/if}
</main>

{#if hiddenRun}
  {#key hiddenRun.seq}
    <iframe
      class="hidden-run"
      bind:this={hiddenFrame}
      title={hiddenRun.hit.plugin_name}
      src={pluginUrl(hiddenRun.hit.plugin_id, hiddenRun.hit.main)}
      onload={() =>
        enter(
          hiddenFrame,
          // snapshot：hiddenRun 是响应式的，里面的数组是代理对象，postMessage 传不了
          { code: hiddenRun.hit.code, text: hiddenRun.text, type: hiddenRun.hit.kind, files: $state.snapshot(hiddenRun.files) },
          "panel",
        )}
    ></iframe>
  {/key}
{/if}

<style>
  .hidden-run {
    display: none;
  }
  /* 窗口是透明的（tauri.conf.json），只为了圆角（Windows 10 不给窗口画圆角）：<main> 铺满窗口、四角外透明，
     只画圆角、细边框和顶边高光；投影由宿主在面板后面另开一个鼠标能穿过去的窗口画（src-tauri/src/shadow.rs）——
     网页自己画投影要在窗口四周留透明边，贴着面板点一下就不算点了别处。
     窗口大小 = 量出来的 <main>（含边框），见 layout() */
  :global(html, body) {
    height: 100%;
    overflow: hidden;
    background: transparent;
  }
  main {
    position: relative; /* 底部浮起的提示（.toasts）按它定位 */
    display: flex;
    flex-direction: column;
    /* 我的面板、文字面板一样宽，一行 4 个刚好；打开插件时的宽由插件定（上面的 style:width） */
    width: 320px;
    overflow: hidden;
    border: 1px solid var(--pk-edge);
    border-radius: var(--pk-radius-lg);
    background: var(--pk-panel-bg);
    box-shadow: inset 0 1px 0 var(--pk-highlight);
  }
  header,
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px;
    border-bottom: 1px solid var(--pk-line);
    box-sizing: border-box;
    flex: none;
  }
  header {
    height: 44px;
  }
  .search {
    height: 46px;
    padding: 0 16px;
    color: var(--pk-text-muted);
  }
  .chip {
    flex: none;
    font-size: var(--pk-fs-caption);
    padding: 1px 9px;
    border-radius: var(--pk-radius-pill);
    background: var(--pk-accent);
    color: var(--pk-on-accent);
  }
  .preview {
    min-width: 0;
    color: var(--pk-text-muted);
    font-size: var(--pk-fs-small);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    /* 光标画在文字起点、压在框的左边界上：内边距 0 时左半截被框切掉。留 2px 给它画、再往左挪 2px，文字位置不变 */
    padding: 0 0 0 2px;
    margin-left: -2px;
    font-size: var(--pk-fs-subtitle);
    background: transparent;
    color: var(--pk-text);
    caret-color: var(--pk-accent);
  }
  input::placeholder {
    color: var(--pk-text-muted);
  }
  button {
    font: inherit;
    color: inherit;
    border: none;
    background: none;
    padding: 0;
    cursor: pointer;
  }
  .round {
    flex: none;
    width: 26px;
    height: 26px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--pk-bg-soft);
    color: var(--pk-text-muted);
  }
  .round:hover {
    background: var(--pk-hover);
    color: var(--pk-accent-text);
  }
  iframe {
    border: none;
    width: 100%;
    display: block;
  }
  iframe.auto {
    border-bottom: 1px solid var(--pk-line); /* 线在插件要的高度之外：插件 setHeight 多少，里面就能显示多少 */
  }
  .section {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin: 0;
    padding: 6px 14px 0;
    font-size: var(--pk-fs-caption);
    color: var(--pk-text-muted);
  }
  /* 「全部 ›」（照 Windows 11 开始菜单「已固定」右边的「全部」）：蓝字，和「我的面板」同一行靠右 */
  .more {
    display: flex;
    align-items: center;
    gap: 2px;
    color: var(--pk-accent-text);
  }
  .more:hover {
    text-decoration: underline;
  }
  /* 全部功能页：四排半高（露出半排，看得出下面还有），多了在里面滚 */
  .all {
    max-height: calc(4.5 * 75px);
    overflow-y: auto;
    padding-bottom: 4px;
  }
  .all .grid {
    max-height: none;
    overflow: visible;
    padding-top: 2px;
  }
  .group {
    margin: 0;
    padding: 8px 14px 0;
    font-size: var(--pk-fs-caption);
    font-weight: 600;
    color: var(--pk-text-muted);
  }
  .grid {
    position: relative;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 2px;
    padding: 6px;
    /* 文字面板的功能多了在里面滚动：两行半，露出半行，看得出下面还有（一格高 75：上下内边距 12、图标 38、间距 5、名字 18、边框 2）。我的面板最多两行，不会滚 */
    max-height: calc(2.5 * 75px);
    overflow-y: auto;
  }
  /* 不滚动，拖着的图标拖出网格也不被裁掉 */
  .grid.pins {
    overflow: visible;
  }
  .grid.sortable .tile {
    touch-action: none;
  }
  /* 拖着的图标浮在别的上面 */
  .tile.dragging {
    position: relative;
    z-index: 1;
    background: var(--pk-hover);
    cursor: grabbing;
  }
  .tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    padding: 7px 2px 5px;
    border: 1px solid transparent;
    border-radius: var(--pk-radius);
    font-size: var(--pk-fs-caption);
    min-width: 0;
  }
  /* 选中的那一格浮起来一点：渐变底 + 蓝边 + 淡蓝投影 + 蓝字 */
  .tile.active,
  .tile:focus-visible {
    background: var(--pk-selected-bg);
    border-color: var(--pk-selected-edge);
    box-shadow: var(--pk-selected-shadow);
    color: var(--pk-selected-text);
    outline: none;
  }
  .name {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .add {
    width: 38px;
    height: 38px;
    box-sizing: border-box;
    border-radius: var(--pk-icon-radius);
    corner-shape: var(--pk-icon-corner);
    display: grid;
    place-items: center;
    border: 1px dashed var(--pk-input-border);
    background: var(--pk-bg-soft);
    color: var(--pk-text-muted);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 4px 6px 6px;
    max-height: calc(9 * 40px);
    overflow-y: auto;
  }
  li button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    height: 40px;
    padding: 0 8px;
    border-radius: var(--pk-radius);
    text-align: left;
  }
  li button.active {
    background: var(--pk-hover);
  }
  /* 文件后面的「显示所有结果（N）」（照 Windows 11 设置的搜索下拉框）：一行蓝字，和文件名左对齐 */
  li.show-all button {
    height: 32px;
    padding-left: 44px;
    color: var(--pk-accent-text);
    font-size: var(--pk-fs-small);
  }
  /* 搜索结果三段一起滚（src/searchLayout.js）：常见的「几个功能 + 5 个文件」放得下、不滚；各段自己不再限高 */
  .results {
    max-height: 480px;
    overflow-y: auto;
  }
  .results ul,
  .results .grid {
    max-height: none;
    overflow: visible;
  }
  .results .divider {
    height: 1px;
    margin: 2px 14px;
    background: var(--pk-line);
  }
  .label {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .from {
    margin-left: auto;
    flex: none;
    color: var(--pk-text-muted);
    font-size: var(--pk-fs-caption);
  }
  .gear,
  .detach {
    margin-left: auto;
  }
  .from ~ .gear,
  .from ~ .detach,
  .gear + .detach {
    margin-left: 4px;
  }
  /* 提示卡片：面板窄，占满一行；路径很长时最多四行 */
  .toasts {
    left: 12px;
    right: 12px;
    bottom: 12px;
    max-width: none;
    align-items: stretch;
  }
  .toasts :global(.toast) {
    gap: 8px;
    padding: 9px 4px 9px 10px;
    border-radius: var(--pk-radius);
  }
  .toasts :global(.mark) {
    width: 16px;
    height: 16px;
  }
  .toasts :global(.icon-btn) {
    width: 22px;
    height: 22px;
    margin-left: -2px;
  }
  .toasts :global(.msg) {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .empty {
    margin: 0;
    padding: 12px 14px;
    color: var(--pk-text-muted);
    font-size: var(--pk-fs-small);
  }
  .menu {
    position: fixed;
    display: flex;
    flex-direction: column;
    background: var(--pk-bg);
    border: 1px solid var(--pk-line);
    border-radius: var(--pk-radius-md);
    box-shadow: var(--pk-shadow-popup);
    padding: 5px;
  }
  .menu button {
    display: flex;
    justify-content: space-between;
    gap: 16px;
    padding: 8px 12px;
    font-size: var(--pk-fs-small);
    border-radius: var(--pk-radius-sm);
    white-space: nowrap;
    text-align: left;
  }
  .menu button:hover,
  .menu button.active {
    background: var(--pk-hover);
  }
  .keys {
    color: var(--pk-text-muted);
    font-size: var(--pk-fs-caption);
  }
</style>
