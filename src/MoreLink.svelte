<!-- 短说明末尾的「了解更多」：点了在它旁边弹出一张带小箭头的卡片，只讲这一项（照 WinUI 的 Teaching tip / Flyout）。
     点别处、按 Esc 关（焦点回到「了解更多」上）；下面放不下就放上面，横向挪到不出窗口；盖在内容上面，不占版面、不推动内容。
     text：卡片里的文字（三五句），设置窗口的在 src/settings/help.js，插件设置项的在 plugin.json 的 help。
     位置算法和卡片的样子和确认气泡共用（src/popup.js、theme.css 的 .pk-pop）；「了解更多」这几个字的样子在 form.css 的 .more -->
<script>
  import { tick } from "svelte";
  import { L } from "./i18n.svelte.js";
  import { placeAt } from "./popup.js";

  let { text, id = undefined } = $props();
  let open = $state(false);
  let button;
  let card = $state();

  const place = () => placeAt(card, button);

  async function show() {
    open = true;
    await tick();
    place();
    card.focus();
  }

  function close(giveFocusBack) {
    open = false;
    if (giveFocusBack) button.focus();
  }

  const outside = (e) => open && !button.contains(e.target) && !card?.contains(e.target) && close(false);
  // 捕获阶段先接：Esc 只关卡片，不再往下传给页面上别的 Esc 处理
  function key(e) {
    if (!open || e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    close(true);
  }
</script>

<svelte:window onpointerdown={outside} onkeydowncapture={key} onresize={() => open && place()} onscrollcapture={() => open && place()} />

<!-- 设置项那一行整个是 label：点按钮、点卡片都不能传到行里的控件（会把开关点了），所以两处都 preventDefault -->
<button
  {id}
  bind:this={button}
  type="button"
  class="more"
  aria-expanded={open}
  onclick={(e) => {
    e.preventDefault();
    open ? close(true) : show();
  }}
>{L("了解更多", "Learn more")}</button
>
{#if open}
  <div
    bind:this={card}
    class="pk-pop"
    role="dialog"
    aria-label={L("了解更多", "Learn more")}
    tabindex="-1"
    onclick={(e) => e.preventDefault()}
  >{text}</div>
{/if}
