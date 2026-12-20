// 官网动效：标题逐词进场、首屏演示循环、滚到才出现、稿纸逐行出结果、卡片聚光、代码逐字打出。
// 不依赖库；只动 transform / opacity，减少动态效果（prefers-reduced-motion）时停在最终状态。
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ── 标题拆成词（中文按字），逐个浮上来；中英文各自从头计时 ──
(function splitTitle() {
  // 渐变字（.grad）拆开后每个词自己带渐变：父元素的 background-clip:text 盖不到做了 transform 的子元素
  const walk = (node, ctx, grad = false) => {
    for (const n of [...node.childNodes]) {
      if (n.nodeType === 3) {
        const frag = document.createDocumentFragment();
        const parts = /[\u4e00-\u9fff]/.test(n.textContent) ? n.textContent.match(/[\u4e00-\u9fff][，。]?|[^\u4e00-\u9fff]+/g) : n.textContent.split(/(\s+)/);
        for (const part of parts || []) {
          if (!part) continue;
          if (/^\s+$/.test(part)) { frag.append(part); continue; }
          const s = document.createElement("span");
          s.className = grad ? "w grad" : "w"; s.textContent = part; s.style.setProperty("--d", `${0.12 + ctx.i++ * ctx.step}s`);
          frag.append(s);
        }
        n.replaceWith(frag);
      } else if (n.nodeType === 1 && n.tagName !== "BR") {
        const g = n.classList.contains("grad");
        if (g) n.classList.remove("grad");
        walk(n, ctx, grad || g);
      }
    }
  };
  for (const part of $$(".split > .en, .split > .zh")) walk(part, { i: 0, step: part.classList.contains("zh") ? 0.05 : 0.09 });
})();

// ── 语言切换 ──
for (const b of $$(".lang")) b.addEventListener("click", () => {
  const lang = document.documentElement.lang === "zh" ? "en" : "zh";
  document.documentElement.lang = lang; localStorage.setItem("lang", lang);
  if (!reduce) play(0);
});

// ── 导航往下滚时收窄 ──
const onScrollNav = () => document.documentElement.classList.toggle("scrolled", scrollY > 40);
addEventListener("scroll", onScrollNav, { passive: true }); onScrollNav();

// ── 滚到才出现；稿纸逐行出结果；代码逐字打出 ──
const io = new IntersectionObserver((entries) => {
  for (const e of entries) {
    if (!e.isIntersecting) continue;
    e.target.classList.add("in");
    io.unobserve(e.target);
    if (e.target.id === "plugins") typeCode($("#code"));
    if ($("#sheet", e.target)) fillSheet($("#sheet"));
  }
}, { threshold: 0.2 });
$$(".reveal").forEach((el) => io.observe(el));

async function fillSheet(sheet) {
  for (const line of sheet.children) { await sleep(reduce ? 0 : 380); line.classList.add("in"); }
}

const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
function highlight(src) {
  return esc(src).replace(/"[^"\n]*"?(\s*:)?|\btrue\b/g, (m, colon) =>
    m === "true" ? `<span class="v">${m}</span>` : `<span class="${colon ? "k" : "s"}">${colon ? m.slice(0, -colon.length) : m}</span>${colon || ""}`);
}
async function typeCode(pre) {
  const src = pre.dataset.src;
  if (reduce) { pre.innerHTML = highlight(src); return; }
  for (let n = 0; n <= src.length; n += 2) { pre.innerHTML = highlight(src.slice(0, n)); await sleep(14); }
  pre.innerHTML = highlight(src);
}

// ── 卡片聚光跟着鼠标 ──
for (const c of $$(".spot")) {
  c.addEventListener("pointermove", (e) => {
    const r = c.getBoundingClientRect();
    c.style.setProperty("--mx", `${e.clientX - r.left}px`); c.style.setProperty("--my", `${e.clientY - r.top}px`);
  });
}

// ── 首屏演示 ──
const stage = $("#stage"), cursor = $("#cursor"), press = $("#press");
// 舞台按 1180×600 设计，整体缩放；手机上换成 600×520 的窄舞台（记事本挪到左边，见 style.css），字不至于缩得太小
const narrow = matchMedia("(max-width: 700px)");
let W = 1180, H = 600;
function fitStage() {
  [W, H] = narrow.matches ? [600, 520] : [1180, 600];
  const w = stage.parentElement.clientWidth, s = Math.min(1, w / W);
  stage.style.width = `${W}px`; stage.style.transform = `scale(${s})`; stage.style.marginBottom = `${H * s - H}px`;
}
addEventListener("resize", fitStage); fitStage();
narrow.addEventListener("change", () => { fitStage(); if (!reduce && gen) play(0); });

function local(el) { // 元素在舞台里的位置（未缩放的坐标）
  const s = stage.getBoundingClientRect(), r = el.getBoundingClientRect(), k = s.width / W;
  return { x: (r.left - s.left) / k, y: (r.top - s.top) / k, w: r.width / k, h: r.height / k };
}
const vis = (sel) => $$(sel).find((e) => e.offsetParent !== null); // 当前语言下看得见的那个
let cx = W - 200, cy = H - 80;
async function moveTo(x, y, ms = 800) {
  cursor.style.transitionDuration = `${ms}ms`; cursor.style.transform = `translate(${x}px, ${y}px)`; cx = x; cy = y;
  await sleep(ms);
}
async function pressBack() {
  // 提示放在指针左下，面板在右下，不挡住面板
  press.style.left = `${Math.max(8, cx - 112)}px`; press.style.top = `${cy + 14}px`;
  press.classList.add("on"); await sleep(450);
}
function showPanel(p) {
  p.style.left = `${Math.min(cx + 6, W - 350)}px`; p.style.top = `${Math.min(cy + 26, H - p.offsetHeight - 16)}px`;
  p.classList.add("on");
  setTimeout(() => press.classList.remove("on"), 500);
}
async function selectText(el, ms = 500) {
  const r = local(el);
  await moveTo(r.x - 2, r.y + r.h * 0.35, 900);
  el.style.setProperty("--sd", `${ms}ms`); el.classList.add("on");
  await moveTo(r.x + r.w, r.y + r.h * 0.35, ms);
}
async function pointAt(el, ms = 600) { const r = local(el); await moveTo(r.x + r.w / 2, r.y + r.h / 2, ms); }
async function click(el, cls = "hit") { el.classList.add(cls); await sleep(160); el.classList.remove(cls); }

const scenes = [
  // 算式：选中 → 侧键 → 结果 → 点结果复制
  async (live) => {
    await selectText($("#t-calc"), 650); if (!live()) return;
    await sleep(250); await pressBack(); showPanel($("#p-calc")); await sleep(1300); if (!live()) return;
    await pointAt($("#calc-res .res")); await click($("#calc-res"), "press-in");
    $("#calc-toast").classList.add("on"); await sleep(1800);
  },
  // 单词：选中 → 侧键 → 词典
  async (live) => {
    await selectText($("#t-word"), 450); if (!live()) return;
    await sleep(250); await pressBack(); showPanel($("#p-dict")); await sleep(1600); if (!live()) return;
    await pointAt(vis("#p-dict .syn b")); await sleep(1700);
  },
  // 句子：选中 → 侧键 → 点「翻译」→ 点「贴回」，原文换成译文
  async (live) => {
    const t = $("#t-tr"); await selectText(t, 900); if (!live()) return;
    await sleep(250); await pressBack(); const p = $("#p-tr"); showPanel(p); await sleep(900); if (!live()) return;
    await pointAt($("#tr-tile")); $("#tr-tile").classList.add("on"); await sleep(350); p.classList.add("tr"); await sleep(1300); if (!live()) return;
    await pointAt(vis("#tr-paste")); await click($("#tr-paste")); await sleep(150);
    p.classList.remove("on"); t.classList.add("done"); await sleep(2200);
  },
];
const steps = $$("#steps button");
let gen = 0;
function reset() {
  $$(".pk:not(.static)", stage).forEach((p) => p.classList.remove("on", "tr"));
  $$(".sel", stage).forEach((s) => { s.style.setProperty("--sd", "0s"); s.classList.remove("on", "done"); });
  $$(".toast", stage).forEach((t) => t.classList.remove("on"));
  $("#tr-tile").classList.remove("on");
  press.classList.remove("on");
}
async function play(i) {
  const my = ++gen, live = () => my === gen;
  while (live()) {
    reset();
    steps.forEach((b) => b.classList.remove("on"));
    void stage.offsetWidth;
    steps[i].style.setProperty("--dur", ["6.2s", "5.8s", "7.6s"][i]); steps[i].classList.add("on");
    await scenes[i](live);
    if (!live()) return;
    reset(); await sleep(450);
    i = (i + 1) % scenes.length;
  }
}
steps.forEach((b, i) => b.addEventListener("click", () => play(i)));
cursor.style.transform = `translate(${cx}px, ${cy}px)`;
if (reduce) { const r = local($("#t-calc")); $("#t-calc").classList.add("on"); cx = r.x + r.w; cy = r.y + 8; cursor.style.transform = `translate(${cx}px, ${cy}px)`; showPanel($("#p-calc")); steps[0].classList.add("on"); }
else {
  // 舞台露出来再开始，免得在屏幕外播完第一段
  const so = new IntersectionObserver(([e]) => { if (e.isIntersecting) { so.disconnect(); setTimeout(() => play(0), 600); } }, { threshold: 0.35 });
  so.observe(stage);
}
