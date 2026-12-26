<script>
  // 保存、操作的结果提示：右下角浮起的小卡片（设置窗口、插件设置窗口、面板共用；外框 .toasts 和卡片的样子在 toast.css）。
  // 成功的 3 秒后自己消失；出错的、带按钮的留着，等用户点 × 关（面板里下一次按键、点击也会收掉，见 Panel.svelte）。
  // notice = { ok, text, action?: { label, fn } }，null = 不显示；换一个新的 notice 就重新计时
  import Icon from "./Icon.svelte";
  import { L } from "./i18n.svelte.js";

  let { notice = $bindable(null) } = $props();

  $effect(() => {
    if (!notice?.ok || notice.action) return;
    const timer = setTimeout(() => (notice = null), 3000);
    return () => clearTimeout(timer);
  });
</script>

{#if notice}
  <div id={notice.ok ? "toast-ok" : "toast-error"} class="toast" class:error={!notice.ok} role={notice.ok ? "status" : "alert"}>
    <span class="mark">{notice.ok ? "✓" : "!"}</span>
    <span class="msg">{notice.text}</span>
    {#if notice.action}
      <button id="toast-action" class="small" onclick={notice.action.fn}>{notice.action.label}</button>
    {/if}
    <button class="icon-btn" onclick={() => (notice = null)} title={L("关闭提示", "Dismiss")}><Icon name="close" size={14} /></button>
  </div>
{/if}
