# 插件格式与宿主接口

> 写插件只看这一份。代码里的对应位置：格式校验在 `src-tauri/src/plugins.rs`，`window.helper` 在 `src-tauri/src/protocol.rs`。
> 完整示例：`examples/hello-plugin`（常用接口各有一个按钮）；自带插件 `builtin-plugins/web-search`（`over`、`mainHide`、`setFeatures`、自己的设置页）、
> `builtin-plugins/tools`（`files`、`openPath`，整个插件十来行）；
> 随安装包带的大插件 `plugins/translate`（自动运行、`fetch` 调外部接口、分组设置项、用基座的样式变量和深色）；
> `plugins/calc`（`regex` 加 `exclude`、按 `where` 分自动运行区和完整页面、用 `db` 存数据）；
> `plugins/convert`（正则由单位表生成、汇率先显示存下的再更新、`onDetach` 带走页面状态）；
> `plugins/memo`（`files` 存一条一个文件、`saveFile` 导出、`over` 收选中的文字、用 npm 包时怎么打包）。

## 插件是什么

一个文件夹（或把这个文件夹打成的 zip），里面有 `plugin.json` 和网页文件。
在「设置 → 插件」里导入；同 id 再导入一次就是更新（旧文件整个换掉，插件存的数据保留）。
zip 里最外层只有一个文件夹也可以（右键「压缩」出来的那种）。

插件页面在面板里打开（iframe，默认宽 680 像素，可用 `width` 改），能用的网页能力和普通网页一样；访问本软件和系统的能力只走 `window.helper`。
每个插件有自己的网页地址（Windows 上是 `http://plugin.<id>.localhost/`），所以 localStorage、IndexedDB 这些浏览器存储各插件互不相通；
删除插件时一起清掉。要随插件数据一起导出、看得见的，用 `helper.db`。
插件自己的文件用相对地址读（`fetch("data/x.json")`）。数据多的时候不要拆成几千个小文件（导入、删除都慢），
打成一个大文件、用到哪段读哪段：请求带上 `Range: bytes=起-止`（或 `bytes=起-`），本软件只读那一段、回 206
（翻译插件的词典就是这样，见 `plugins/translate/lib/dict.js`）；网页文件（.html）总是整个给。
面板里打开后，用户按 Ctrl+D（或点标题栏的「分离」按钮）可以把它变成**独立窗口**，见下面「独立窗口」。

插件的功能出现在四个地方：
- **文字面板**：选中文字后按唤起键，列出能处理这段文字的功能（见下面 `cmds` 的 `regex`、`over`）。
  声明了 `autoRun` 的功能会「自动运行」：文字面板顶部的「自动运行区」自动打开最合适的一个，
  即这段文字能交给的功能里排在最前、声明了 `autoRun` 的那个（`regex` 命中的排在 `over` 前面）。
  用户只有一个总开关（「设置 → 面板 → 自动运行」，默认开），不逐个选功能。
  自动运行时面板不再显示「选中的文本 N 个字」那一行（结果就是标题，插件自己把原文显示出来）；插件调 `outPlugin` 收起自动运行区后那一行回来。
- **选中文件时的面板**：在资源管理器、桌面上选中文件或文件夹后按唤起键，列出能处理文件的功能（见下面 `cmds` 的 `files`）；处理文字的功能不出现。
- **我的面板**：没选中文字、也没选中文件时按唤起键出现，是用户自己固定的功能图标。
- **搜索**：我的面板顶部的搜索框，按关键字、正则找功能；打的字也当作任意文字，能处理文字的功能（`over`）也列出来（照 uTools）。
  关键字和本机应用的名字同一套匹配规则：从开头打、从中间某个词（汉字一字一段）打、拼音全拼 / 首字母都行（打「稿纸」「gz」能找到关键字「计算稿纸」）。
  命中的应用和功能画成图标格（一排 4 个，关键字命中的在前，正则、`over` 命中的在后）；文件搜索的结果一行一条在最下面。
插件权限全部放开、宿主接口不做权限检查——只导入信得过的插件。

## plugin.json

```json
{
  "id": "calc",
  "name": "计算稿纸",
  "version": "1.0.0",
  "description": "一句话介绍",
  "logo": "logo.png",
  "main": "index.html",
  "height": 424,
  "features": [
    {
      "code": "calc",
      "explain": "打开计算稿纸",
      "cmds": ["calc", "计算", { "type": "regex", "label": "计算", "match": "^[\\d+\\-*/().\\s]+$" }]
    },
    {
      "code": "search",
      "explain": "用 Bing 搜",
      "cmds": [{ "type": "over", "label": "Bing 搜索", "maxLength": 500 }]
    }
  ],
  "settings": [{ "key": "apiKey", "label": "DeepL 密钥", "type": "password" }]
}
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `id` | 是 | 小写字母、数字、`-`（`-` 不能在开头结尾），最长 63 个字。也是安装后的文件夹名和插件网页地址的主机名 |
| `name` | 是 | 显示名 |
| `version` / `description` | 否 | 设置页里显示 |
| `logo` | 否 | 图标，插件文件夹里的相对路径；面板、搜索结果和设置页里显示。建议画成铺满的方块（64 × 64 画布，和自带插件一样）：基座统一切成连续曲线的圆角方块（squircle），四角画什么都会被切掉；圆形图标在这个形状里面，不受影响。面板的图标格里会加投影和顶部高光，都跟着图标的形状走。没写就显示名字首字的彩色方块 |
| `main` | 是 | 入口网页，插件文件夹里的相对路径（不许 `..`、不许绝对路径） |
| `height` | 否 | 插件区高度（像素），默认 424。打开后可用 `helper.setHeight` 改 |
| `width` | 否 | 打开这个插件时面板的宽度（像素），默认 680；分离成独立窗口时窗口也这么宽 |
| `settingsPage` | 否 | 插件自己的设置页，插件文件夹里的相对路径。写了以后插件的设置窗口里显示这个页面（在 `settings` 生成的表单上面），适合表单生成不了的设置（例如网页搜索的引擎列表）。窗口底部的「取消」「保存」它也用：改动先留在页面里，用户点「保存」时本软件调页面用 `helper.onSave` 登记的函数去存，点「取消」、关窗口就不存。页面里宿主接口照样能用，`onEnter` 收到的 `where` 是 `"settings"`；`setHeight` 改的是这块的高度，`outPlugin` 关掉设置窗口 |
| `features` | 是 | 至少一个功能，见下 |
| `settings` | 否 | 要用户填的设置项，见下 |

### 中英文（界面语言）

本软件的界面有中文、英文两种（设置 → 通用 → 语言；没选过时按 Windows 的显示语言定）。给人看的字段可以写成
`{ "zh": "中文", "en": "English" }`，本软件读插件时换成当前语言的那一句；只写一种（普通字符串）也行，两种界面都显示它。
缺当前语言时先用 `en`、再用 `zh`、都没有用第一个。能这么写的字段：`name`、`description`、`explain`、`cmds` 里的 `label`、
设置项的 `label`、`description`、`placeholder`、`unit`、`options` 的 `label`，以及设置项的 `default`（例如翻译插件的「译成」默认跟界面语言走）。
`cmds` 里的关键字（普通字符串）不分语言，两种界面下都能搜到，想让中英文都能搜就两种都写上。`helper.setFeatures` 交的功能列表也可以这么写（存的是原样，换了语言不用重存）。
插件页面里的字由插件自己按 `helper.lang`（`"zh"` / `"en"`）挑；页面打开时定好，换了语言下次打开才变。

### features：功能和触发方式

一个插件可以有多个功能，面板和搜索结果都按功能列出，每个功能最多出一条。

- `code`：功能代号，插件里靠它区分是哪个功能被打开；同一插件内不能重复。
- `explain`：说明。我的面板的图标、设置页的下拉框里用它当名字（没写就用 `code`）。`cmds` 里有关键字的功能，当前语言的 `explain` 也当关键字搜（照 Raycast 按标题搜），不用再抄进 `cmds`。
- `mainHide`：可不写，默认 `false`。`true` = 打开时**不显示插件页面**（照 uTools）：面板保持原样，插件页面在后台加载、收到 `onEnter`，
  做完自己调 `hideMainWindow`（收起面板）或 `outPlugin`（只结束自己）；5 秒还没收尾就被卸掉。从插件功能快捷键打开时面板不弹出来。
  适合点了就做完的功能（网页搜索、打开设置）。这种功能不能分离成独立窗口。
- `autoRun`：可不写，默认 `false`。`true` = 这个功能能「自动运行」（例如查词典、计算）。只对有 `regex` 或 `over` 的功能有意义。
  **只给结果就显示在面板里、不做别的事的功能写**：不打开浏览器等别的程序、不把文字发到网上（所以翻译、网页搜索都不写）。
  什么文字都收的（`over`）写了会让每次划词都自动运行它，一般也不该写。
- `autoRunSetting`：可不写。给要往外发内容、又想能自动运行的功能用（例如翻译）：写本插件 `settings` 里一个 `checkbox` 设置项的 `key`，
  用户在插件设置里把这个开关打开了，这个功能才和写了 `autoRun` 的一样参加「自动运行」；开关默认是关的，所以不会不知不觉把选中的文字发出去。
  开关的说明里要写清楚打开后会把什么发到哪。
- `cmds`：怎么触发，至少一条（四种写法照 uTools）：
  - 字符串 = 关键字，**只用于搜索**（不分大小写），和应用名称同一套匹配规则：输入是关键字（或其中某一段、拼音）的开头就命中；三个字以上时包含也算。
    例如关键字 `hello`，输入 `hel`、`ell` 都命中，`el` 不命中。
  - `{ "type": "regex", "label": "显示名", "match": "正则", "exclude": "正则" }`：搜索的输入、或选中的文字（去掉首尾空白）里能找到符合 `match` 的部分、
    且找不到符合 `exclude`（可不写）的部分就命中，显示 `label`。`exclude` 用来去掉长得像但不是的（例如计算稿纸排除 `2026-11-08` 这种日期）。
    正则语法是 Rust `regex`（不支持回溯引用、环视；不要写成 `/…/i` 那种带斜杠的形式）。要求整段符合请自己写 `^…$`。正则写错会在导入时报错。
  - `{ "type": "over", "label": "显示名", "exclude": "正则", "minLength": 1, "maxLength": 10000 }`：选中的文字、搜索框里打的字，
    任意文字都命中，除非字数（去掉首尾空白后按字算）不在 `minLength`–`maxLength` 之间、或符合 `exclude`。后三项都可以不写，默认 1、10000、不排除。
  - `{ "type": "files", "label": "显示名" }`：选中文件或文件夹后唤起面板就命中（选了几个、是什么文件都收），显示 `label`；
    选中的文件在 `onEnter` 的 `files` 里。uTools 的 `files` 还能按文件 / 文件夹、扩展名、个数筛选，这里还没做。
    只有 `files` 这一种触发方式的功能，不出现在我的面板的「添加」和快捷键的下拉框里（那两处打开时没有文件可交）。
- 搜索里：关键字 > 正则 > `over`。文字面板里：默认正则命中的排在 `over` 命中的前面（更具体的在前），用户拖动排过的照用户的。
- 插件可以在运行时换掉自己的功能列表（`helper.setFeatures`，见下），本软件存下来，以后匹配就用换过的，不再看这里写的。

### settings：要用户填的设置

每项 `{ "key": "…", "label": "…", "type": "text" | "textarea" | "password" | "checkbox" | "radio" | "select" | "number" | "folder" | "order" | "section", "placeholder": "…", "description": "…" }`，`type` 默认 `text`；`textarea` 是多行文字（一行一项的列表这类），画在名字下面、占满一行。
插件的设置是一个单独的窗口（照 uTools），会照着生成表单，底部「取消」「保存」。打开它的地方：设置 → 插件 → 某插件的「设置」；
面板里打开插件后标题栏上的齿轮；插件独立窗口标题栏上的齿轮（插件写了 `settings` 或 `settingsPage` 才有）。
`password` 显示成 ●●●；`checkbox` 是开关，值是字符串 `"true"` / `"false"`（没动过的不出现）。
- `radio`：几个选项选一个，写 `"options": [{ "value": "…", "label": "…" }, …]`（至少两个，value 不重复），值是选中那项的 `value`。
  选项不多时排在名字右边，超过 3 个换到名字下面。
- `select`：和 `radio` 一样，画成下拉框。选项多（如译文语言）时用它。
- `number`：数字，两边有 − + 按钮，可写 `min`、`max`、`step`（默认 1）、`unit`（数字后面的单位，如 `"像素"`），值是数字的文字形式（如 `"16"`），插件用 `Number()` 转。
- `folder`：文件夹路径：文本框加右侧的「浏览…」按钮，点了弹出系统的选文件夹对话框，选好填进文本框（点「取消」不改值）；也可以直接打字、粘贴。值是路径文字，空 = 没选（插件自己定默认文件夹，用 `description` / `placeholder` 说明，如手机互传的「留空保存到下载文件夹」）。路径存不存在不检查，由插件用的时候处理。
- `order`：给几项排先后（例如几家服务的显示顺序），写法同 `radio` 的 `options`（value 不能带逗号），一列排开，整行按住上下拖（键盘：选中后 Alt + ↑ / ↓）；
  值是排好的 value 用逗号连起来（如 `"baidu,google,deepl"`），没存过的项（插件新版本加的）显示在最后，插件读的时候自己照这个规矩补上。
  选项可写 `"enabledBy": "某个开关的 key"`（checkbox 或带开关的 section）：那个开关关着时这一项不列出来（例如只给开着的服务排序），它在排好的顺序里的位置不动。
- `default`：`radio`、`select`、`number`、`order` 可写（数字、文字都行；`order` 写逗号连起来的 value），用户没保存过时表单显示它，`helper.getSettings()` 也返回它。默认值只写在这里，插件代码里不用再写一份。
`placeholder` 可不写，是输入框里的灰色提示（例如示例网址），开关不显示。`description` 可不写，是名字下面的小字：只说「这是干嘛的」，设置窗口默认宽度下不超过两行。
`help` 可不写，是这一项的详细说明（`section` 也能写）：三五句，讲原理、限制、怎么申请密钥这类写不进两行 `description` 的内容，可写 `{ "zh": …, "en": … }`。写了，`description` 末尾就有「了解更多」，点了在旁边弹出一张小卡片，只显示这一项的说明；点别处、按 Esc 关。不留总的说明页。例子见 `plugins/translate/plugin.json`。

`section` 是分组：把它后面的设置项（到下一个 `section` 为止）放进一张卡片，`label` 是卡片标题（必填）。
`section` 可以不写 `key`；写了就是标题上的开关（值同 `checkbox`），关着时这一组的输入框变灰（只是变灰，值照样保存）。
第一个 `section` 前面的设置项放进一张没有标题的卡片。例子见 `plugins/translate/plugin.json`（每家翻译服务一组）。

带开关的 `section`（写了 `key`）关着时，组里的设置项默认变淡；写 `"collapse": true` 则收起不显示（如文件搜索的「高级」）。
可以加多个的组（如几个 OpenAI 兼容服务）：带开关的 `section` 写 `"repeat": true`，`"nameKey"` 写组里哪个文字项是名称。
设置窗口里这一组的卡片下面有「＋ 添加 …」（后面是这一组的名字），加出来的每张卡片右上角能「删除」（plugin.json 里写的那一个不能删）。
第 n 个（n 从 2 起）的设置键是原名加 `#n`，如 `apiKeyOn#2`、`apiKey#2`，`helper.getSettings()` 照样一项一项返回；
卡片标题用填的名称，没填是 `label`（第二个起是「label 2」这样）。`password` 项在副本里同样加密。
`order` 的选项 `enabledBy` 指向这种组的开关时，排序里每一个各占一项，value 是原 value 加 `#n`（如 `"openai#2"`），名字用名称。
key 里不能带 `#`。
值存在本机设置文件里（数据文件夹下的 `settings.json`）：`password` 项用 Windows DPAPI 按当前用户加密后保存（加密失败时不保存并报错），其它项是明文。插件用 `helper.getSettings()` 读，拿到的都是明文。

## 宿主接口 `window.helper`

本软件会在插件的每个网页里自动注入 `window.helper`，插件自己的脚本一开始就能用。
除 `onEnter` 和下面写明的外都返回 Promise；失败时 reject 一个 `Error`。

| 接口 | 作用 |
|---|---|
| `helper.onEnter(cb)` | 插件被打开时调用 `cb({ code, text, type, files, where, state })`（`state` 只在分离成独立窗口后才有，见 `onDetach`）：`code` 是哪个功能；`text` 从文字面板打开（含自动运行）是选中的文字，从搜索打开是输入的文字，从我的面板、插件快捷键打开是空的；`files` 是选中的文件和文件夹 `[{ path, name }]`（`path` 完整路径，`name` 是它的最后一段，即带扩展名的文件名或文件夹名），不是选中文件打开的就是空数组；`type` 是怎么找到这个功能的（照 uTools）：`"keyword"` 搜索框里关键字命中（`text` 是打的字，例如关键字的开头，一般不当正文用）、`"regex"` 正则命中（选中的文字或搜索框里的字）、`"over"` 选中的任意文字、`"files"` 选中的文件、`"direct"` 我的面板、插件快捷键直接打开；`where` 是在哪里打开的：`"auto"` 自动运行区（面板顶部一条，适合只显示结果）、`"panel"` 面板、`"window"` 独立窗口、`"settings"` 插件自己的设置页（`settingsPage`）。注册晚了也会立刻补发最近一次。独立窗口开着时，用户再从面板打开这个插件，会在窗口里再调一次 `cb`（带上这次的文字），页面不重新加载 |
| `helper.onDetach(cb)` | 分离成独立窗口前调用 `cb()`，它返回的东西（能转成 JSON 的值，可以是 Promise）带到新窗口，在那边 `onEnter` 的 `state` 里交还；只在内存里传，不写硬盘；**最多等 0.5 秒**，没登记、超时、出错都是没有 `state`。用来带走不想重做的结果（例如翻译插件已经翻好的译文，分离后不再发一次请求）。分离仍会照常调 `onPluginOut` |
| `helper.onSave(cb)` | 只在插件自己的设置页（`settingsPage`）里用：用户点设置窗口底部的「保存」时调用 `cb()`，在这里把改动存起来（`db`、`setFeatures` 等）。`cb` 可以返回 Promise，本软件等它完成（最多 10 秒），再存表单、弹「已保存」；`cb` 出错（throw 或 reject）就不往下存，弹「保存失败：」加它的说明（例如「有填错的，改好再保存」），提示留到用户关掉。保存后窗口不关，可以接着改 |
| `helper.onPluginOut(cb)` | 插件页面要被关掉前调用 `cb()`：面板藏起（点别处、Esc、唤起键、`hideMainWindow`）、返回上一页、分离成独立窗口、关独立窗口、`outPlugin` 都算。`cb` 可以返回 Promise（例如 `() => helper.db.set(...)`），本软件等它完成再关，**最多等 0.5 秒**；可以登记多个。插件被删除、停用、重新导入时、退出本软件时不调 |
| `helper.lang` | 不是函数，是打开页面时本软件的界面语言：`"zh"` 或 `"en"`。插件页面上的字按它挑（见上面「中英文」）；页面的 `<html lang>` 也已设成它 |
| `helper.readClipboard()` | 读剪贴板文字 |
| `helper.copyText(text)` | 把文字写进剪贴板 |
| `helper.fetch(url, options)` | 由本软件代发网络请求，**没有跨域限制**（DeepL 这类不许网页直接调的接口也能用）。`options` 可写 `method`（默认 `GET`）、`headers`（`{ 名字: 值 }`）、`body`（字符串，JSON 请先 `JSON.stringify`；二进制用 `ArrayBuffer` 或 `Uint8Array`）、`timeout`（毫秒，默认 15000，范围 1000–120000，解析域名、连接、发送、等回应每一步各算）、`responseType`（写 `"arraybuffer"` 收二进制，如图片、发音）。返回 `{ status, headers, text }`：`headers` 是 `{ 小写名字: 值 }`（同名的几行用「, 」连起来）；`text` 按回应头 `Content-Type` 里的 charset 解码（GBK 等也认，没写或不认识的按 UTF-8）；`responseType` 是 `"arraybuffer"` 时没有 `text`，换成 `body`（ArrayBuffer）。回应超过 20 MB 就停下、reject。状态码不是 2xx 也正常返回，连不上、超时才 reject（说明文字来自系统）。代理跟随系统设置。日志只记主机名、大小、用时，不记网址参数、请求头和内容。只接受 `http://`、`https://` |
| `helper.fetchStream(url, options, onChunk)` | 和 `helper.fetch` 一样发请求（`options` 相同，没有 `responseType`），但回应到一段就调一次 `onChunk(这一段文字)`，不等收完——给大模型这类一个字一个字往外吐的接口用。全部收完才返回 `{ status, headers }`（没有 `text`，要整段的自己把各段拼起来）。文字按 `Content-Type` 里的 charset 解码，一个字被切在两段中间时会等下一段拼好再给。一段不一定是完整的一行，SSE 这类按行的格式要自己攒到换行再解析。中途不能取消 |
| `helper.pasteText(text)` | 把文字贴进用户原来在用的窗口：收起面板，让唤起面板前的那个窗口回到前台，模拟粘贴（那里选中着文字就是替换，没选中就在光标处插入），贴完把剪贴板原样放回。原窗口回不到前台时不贴，文字留在剪贴板里并报错。独立窗口里没有「原来的窗口」，不要用 |
| `helper.openUrl(url)` | 用默认浏览器打开网址，只接受 `http://`、`https://` 开头的。本软件以管理员身份运行时，浏览器仍是普通权限 |
| `helper.openPath(path)` | 用系统默认方式打开文件、文件夹，或启动程序（和在「运行」里输入一样，如 `"notepad.exe"`、`"C:\\资料\\报告.docx"`）。不等它打开完就返回，打不开只记日志。本软件以管理员身份运行时，打开的程序仍是普通权限 |
| `helper.hideMainWindow()` | 藏起面板。面板一藏起来（这个接口、点别处、Esc 都算）插件就会关掉，下次唤起是新的；要留的状态存进 `db`（可以在 `onPluginOut` 里存）。独立窗口里调用只藏面板，不影响窗口 |
| `helper.copyButton(text, options)` | 返回一个「复制」按钮（`<button>`，自己放进页面）：点了把 `text` 写进剪贴板，按钮上的字变成「已复制」，1.5 秒后换回来，宽度不变。`text` 是文字，或点的时候才算的函数（返回空就什么也不做）。`options` 都可以不写：`id`；`label` 按钮的字（默认「复制」/ Copy）；`onCopied` 复制好以后接着做的。不返回 Promise |
| `helper.copyOnClick(element, text)` | 让一段文字点一下就复制（如划词直接出的结果），键盘 Tab 到它按回车或空格也一样：指针变成手形、悬停提示「点击复制」，复制后旁边出一下「已复制」。`text` 同上。不返回 Promise |
| `helper.confirm(anchor, options)` | 删除、清空这类操作前的二次确认：在控件 `anchor`（被点的按钮、被右键的那一项）旁弹出确认气泡（照 Ant Design 的 Popconfirm，和本软件设置里删除插件的一个样子）。`options`：`title` 问的那句话；`description` 补充一句（可不写）；`okText` 执行按钮的字（默认「确定」/ OK）；`danger: true` 执行按钮用红色；`buttons` 不止一个执行按钮时用，代替 `okText`：`[{ text, value, primary }]`，排在「取消」右边（例如「不保存」「保存」）；`cancelText`（默认「取消」/ Cancel）。返回 Promise：点了执行按钮是 `true`（用 `buttons` 时是那个按钮的 `value`），点「取消」、按 Esc、点气泡外面是 `null`。打开时焦点在执行按钮上，回车就执行；同一时间只开一个。不用和本软件通信，不需要等面板 |
| `helper.outPlugin()` | 退出插件，回到打开它之前的那一页（自动运行区里调用则是收起自动运行区；独立窗口里调用是关掉窗口） |
| `helper.setHeight(px)` | 改插件区高度，范围 40–900（自动运行区里调用改的是自动运行区的高度，默认 120；独立窗口里不管，大小由用户拉） |
| `helper.getSettings()` | 读用户在设置窗口给本插件填的值，返回 `{ key: 值 }`（值都是文字）；没填过的：写了 `default` 的返回 `default`，没写的不出现 |
| `helper.getFeatures()` | 读本插件现在的功能列表（格式同 plugin.json 的 `features`；换过的就是换过的那份） |
| `helper.setFeatures(features)` | 换掉本插件的**整个**功能列表（参考 uTools 的 `setFeature`；这里一次给全部）。规则和 plugin.json 里的一样，不合规矩的整个拒绝（reject）；可以是空列表。存在本软件的设置文件里（不用插件运行就能匹配），删除插件时一起清；重新导入插件不会清。功能没了的快捷键暂不生效 |
| `helper.openSettings()` | 打开本软件的设置窗口，并收起面板（自带插件「打开设置」用） |
| `helper.scrollMode()` | 收起面板，进入滚动模式（已在滚动模式里则退出）（自带插件「滚动模式」用） |
| `helper.db.get(key)` | 读本插件存的数据，没有返回 `null`。数据文件在但读不了（被别的程序占着等）时报错（reject），不当成没有；`set`、`remove` 同样报错、不写，原来的数据不动 |
| `helper.db.set(key, value)` | 存数据，`value` 是任意能转成 JSON 的值 |
| `helper.db.remove(key)` | 删一条数据 |
| `helper.files.list({ dir, withText })` | 列出本插件文件夹里的文件（`dir` 写子文件夹，如 `".trash"`；不写是最外层；不往下一层找）：`[{ name, size, modified }]`，`name` 不带 `dir`，`modified` 是毫秒时间戳；`withText: true` 时每项多一个 `text`（按 UTF-8 读出的内容；超过 4 MB、读不了、不是 UTF-8 编码的是 `null`），几百个文件一次拿全，不用一个一个 `read`。文件夹还没有就是空列表 |
| `helper.files.read(name)` | 读一个文件的文字（UTF-8）；不是 UTF-8 编码的报错，不给乱码 |
| `helper.files.write(name, text, { create })` | 写一个文件（没有就新建）：先写临时文件再换上，写到一半断电不会留下半个文件。`create: true` 只新建：已有同名的（Windows 上不分大小写）就不写、返回 `false`，写成了返回 `true`；判断和写是一步完成的，别的程序同时新建同名文件也不会被盖掉 |
| `helper.files.writeBytes(name, data)` | 同 `write`，写的是二进制（`ArrayBuffer` 或 `Uint8Array`，例如粘贴进来的图片） |
| `helper.files.copyIn(path, name)` | 把外面的文件（完整路径，如 `helper.openFile` 选的）复制进来叫 `name`，由宿主直接复制，内容不经过网页 |
| `helper.files.copyOut(name, path)` | 把 `name` 复制到外面（完整路径；所在文件夹没有就建，同名的盖掉），例如导出时带上图片 |
| `helper.files.url(name)` | 页面里能直接用的地址（如 `<img src>`），同步返回，不调宿主：`/__data__/<name>`（每段转义好）。插件文件夹里因此不能有叫 `__data__` 的东西 |
| `helper.files.rename(from, to)` | 改名，也用来挪进、挪出子文件夹（目标的子文件夹没有就建）；`to` 已存在就报错（不盖掉）。只差大小写的照改 |
| `helper.files.trash(name)` | 移到 Windows 回收站（用户能还原） |
| `helper.files.remove(name)` | 直接删掉，不进回收站 |
| `helper.files.reveal(name)` | 在文件资源管理器里打开所在文件夹并选中它；`name` 不写就只打开文件夹 |
| `helper.saveFile({ name, text, filters })` | 弹出系统的「另存为」：`name` 是默认文件名，`filters` 可写 `[{ name: "Markdown", extensions: ["md"] }]`。用户选好位置后把 `text` 写进去，返回保存的完整路径；点「取消」返回 `null`。对话框开着时面板不会因为失去焦点收起 |
| `helper.openFile({ filters, multiple })` | 弹出系统的「打开」：`filters` 同 `saveFile`，`multiple: true` 可以多选。返回选中的 `[{ path, name }]`（完整路径、文件名），点「取消」返回空数组；只给路径，要用内容就 `files.copyIn`。对话框开着时面板不收起 |
| `helper.fileSearch.search({ query, type, sort, offset })` | 按名称搜本机的文件和文件夹（后台的 Everything，见「自带插件」的文件搜索；文件搜索插件停用时报错）。`query` 原样交给 Everything，它的搜索语法都能用（`*.pdf`、`ext:docx`、`D:\资料\ 报告`）；`type`：`all`（默认）/ `folder` / `doc` / `pic` / `audio` / `video` / `zip` / `exe`（Everything 的筛选器）；`sort`：`modified`（默认，修改时间从新到旧）/ `name` / `size`（从大到小）；`offset`：从第几条起（默认 0，翻页用）。返回 `{ status, total, items }`：`status` 是 `ready`，或还不能搜时的 `starting` / `indexing`（过一会儿再搜）/ `failed`（引擎起不来，不用再试）/ `notInstalled`（安装时没选文件搜索、索引服务没装，要 `repair` 装上，界面上叫「安装」）/ `noService`（服务装了但没在运行，要 `repair`，界面上叫「修复」）；`total` 一共命中多少；`items` 从 `offset` 起最多 200 条 `{ path, name, dir, folder, size, modified, highlight, runnable }`（`size` 字节、文件夹没有；`modified` 毫秒；`highlight` 是 Everything 标的高亮，命中的部分用 `*` 包起来、名字里本来的 `*` 写成 `**`；`runnable` = 能以管理员身份运行） |
| `helper.fileSearch.status()` | 不搜，只问现在能不能搜：返回上面的 `status` |
| `helper.fileSearch.repair()` | 让 Everything 服务跑起来（没装就装上，装了就启动），会弹一次 UAC；用户点「否」报错 |
| `helper.fileSearch.open(path, how)` | 对一个文件动手：`how` = `open`（默认，打开）/ `admin`（以管理员身份运行，只有 `runnable` 的行）/ `locate`（打开文件所在的位置并选中它）。不收起面板，要收起自己调 `hideMainWindow` |
| `helper.phoneStatus()` | 手机互传（`phone-transfer`）的状态，页面显示用：`{ enabled, running, error, name, host, ip, port, key, saveDir, apk }`。`enabled` 插件没停用且设置里开了；`running` 服务在监听；`error` 开了但没起来的原因（端口被占用等，已按界面语言写好），否则 `null`；`name` 设备名，`host` = `<name>.local`；`ip` 本机局域网 IPv4（默认路由那块网卡，没有网络是 `null`）；`port`；`key` 密钥（开启后自动生成 8 位）；`saveDir` 实际生效的保存文件夹（设置里留空时是「下载」文件夹的完整路径）；`apk` 安装包里带没带安卓 App（`GET /app` 给手机下载）。任何插件都能调，没有手机互传时返回的也是按默认值算出来的 |
| `helper.fileSearch.iconUrl(path)` | 文件的系统图标的地址（同步返回），放进 `<img src>`；取不到时图片加载失败 |

`db` 每个插件一个文件（数据文件夹下 `data/<id>.json`），适合存少量数据；删除插件时一起删。

`files` 管的是插件自己的文件夹（数据文件夹下 `data/<id>/`），删除插件时一起删。`name` 是这个文件夹里的相对路径，子文件夹用 `/` 分段
（如 `"笔记.md"`、`".trash/笔记.md"`，最多 4 段），跑不出这个文件夹；每一段不能带 `\`，不能带 Windows 文件名不许的字符（`:` `*` `?` `"` `<` `>` `|`），
不能是 `.`、`..`、`con`、`aux` 这类保留名，结尾不能是点或空格，最长 200 个字，不合规矩的直接报错。适合用户看得见、愿意自己拷走的数据（例如备忘录一条一个 `.md`）。

## 样子和按键（本软件自动做，插件不用写）

- **样式**：插件的每个网页里还会注入本软件的样式（和面板同一份，`src/theme.css`）：
  - 颜色、圆角、字体做成 `--pk-*` 变量（如 `--pk-bg`、`--pk-text`、`--pk-text-muted`、`--pk-accent`、`--pk-bg-soft`、`--pk-radius`，全部名字见那个文件开头）。
    插件写样式时用这些变量，就和面板一个样子，换深浅色也跟着变。
  - 按钮、输入框、滚动条等有一套默认样子，放在 CSS 层（`@layer pk-base`）里：插件自己写的任何样式都会压过它，不想要就直接写自己的。
    勾选框写 `class="switch"`（`<input type="checkbox" class="switch">`）就画成开关，和本软件设置里的一个样子。
- **深色**：页面里写了 `<meta name="color-scheme" content="light dark">` 才跟着深色走（变量换成深色那套）；
  没写的一直是浅色，免得插件自己写死的深色文字在深色底上看不清。深浅由用户在「设置 → 面板 → 主题」选（默认跟随 Windows）。
- **Esc**：插件页面拿着焦点时按 Esc，本软件照面板自己的 Esc 处理：插件里 = 返回打开它之前的那一页，自动运行区里 = 关掉面板，独立窗口、设置窗口里什么都不做（防误触，关窗口用右上角 ×）。
  插件想自己用 Esc（例如关掉自己的弹出菜单），在 `keydown` 里调 `event.preventDefault()` 就不会被转交；输入法正在选字时的 Esc 也不转交。
- **Ctrl+D**：同样转交给本软件，面板里 = 分离成独立窗口（自动运行区、独立窗口里不管）。插件想自己用 Ctrl+D 就 `preventDefault()`。

## 独立窗口

照 uTools 的「分离为独立窗口」：面板里打开插件后按 Ctrl+D 或点标题栏右边的「分离」按钮，插件变成常规窗口
（标题栏是插件图标和名字，能拖、拉大小、最小化 / 最大化 / 关闭，在任务栏里有一项，点别处不消失），面板随之收起。
- 每个插件最多一个窗口。窗口开着时，再从面板（点功能、我的面板、搜索、插件功能快捷键）打开这个插件，会直接把窗口拿到前面，
  并调一次 `onEnter`（带上这次的文字）；文字面板顶部的自动运行区不受影响，照常在面板里。
- 分离是在新窗口里**重新加载**这个插件页面（Tauri 不能把页面挪到别的窗口），`onEnter` 再收到一次打开时的 `code` 和 `text`，`where` 是 `"window"`。
  面板里正在编辑的内容要想带过去，在 `onPluginOut` 里存进 `db`：分离时先等面板里这份存完，再开窗口（例如计算稿纸的草稿）。
- 插件被删除、停用、重新导入时，它的窗口会被关掉。
- 窗口开着时多占一个网页渲染进程的内存，关掉就释放。

## 自带插件

随安装包带的插件放在仓库 `builtin-plugins/`，打包时带进安装目录（`tauri.conf.json` 的 `resources`），本软件从那里读：
`system`（打开设置）、`web-search`（网页搜索）、`tools`（小工具：选中文件后复制路径、复制文件名；选中网址、路径时打开；打开记事本）。
翻译（`translate`）、计算稿纸（`calc`）、备忘录（`memo`）、换算（`convert`）、文件搜索（`file-search`，用 `helper.fileSearch`；它启用时本软件在后台开着 Everything，见 `src-tauri/src/everything.rs`）、手机互传（`phone-transfer`，用 `helper.phoneStatus`；设置里开了，本软件就在局域网里开 HTTP 服务收手机发来的内容，见 `src-tauri/src/phone.rs`）的源码在仓库 `plugins/`，打包时也放进安装目录的 `builtin-plugins/`，同样是自带插件。和导入的插件同一套格式和接口，区别只有：不能删除（能停用）、不能被同 id 的导入覆盖
（导入时报「和自带插件同名」；以前导入过的同 id 插件启动时清掉，用自带的）。插件存的数据、改过的功能列表照常在数据文件夹里。
`system` 是本软件自己的功能，不在设置的插件列表里显示，也不能停用。

## 插件里怎么调接口（原理，一般不用管）

插件 iframe → `postMessage` → 面板页面（或独立窗口页面）→ Rust 的 `host_call`。几个页面共用 `src/bridge.js`。
面板页面只接受自己打开的 iframe 发来的消息（当前打开的插件、自动运行区，以及 `mainHide` 的功能在后台跑的那个看不见的），独立窗口、插件设置窗口只接受它自己那个 iframe 的；
`outPlugin`、`setHeight`、`escape`（插件里按了 Esc）、`detach`（插件里按了 Ctrl+D）由页面自己处理，
`fetch` 转给 Rust 的 `host_fetch`（异步，在后台线程里等网络；内容按字节收发，和页面之间用 base64 传，文字在页面里按 charset 解码），
其余转给 `host_call`（在后台线程跑，不卡界面；同一页面发来的排队一个接一个，插件先存的先落盘）。
插件页面要被关掉前，页面先发 `out` 给插件、等它回 `outDone`（`onPluginOut` 跑完）或等满 0.5 秒再卸掉（`bridge.js` 的 `leave`）。
