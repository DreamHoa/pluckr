<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/hero-dark.png">
  <img alt="Pluckr" src="docs/readme/hero-light.png">
</picture>

# Pluckr

[English](README.md) | **简体中文**

[![Release](https://img.shields.io/github/v/release/DreamHoa/pluckr)](https://github.com/DreamHoa/pluckr/releases/latest)
[![License](https://img.shields.io/github/license/DreamHoa/pluckr)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
[![Website](https://img.shields.io/badge/Website-dreamhoa.github.io%2Fpluckr-2563eb)](https://dreamhoa.github.io/pluckr/?lang=zh)

**选中即摘，轻拨直达。** Windows 上的划词工具。

选中一段文字，按一下鼠标**后退键**，鼠标旁边弹出一个小面板：

- **选中算式**：结果已经算好，点一下就复制。
- **选中单词**：直接显示词典释义，离线可用。
- **选中句子**：翻译后一键贴回，替换原文。

没选中文字时按同一个键，显示固定的常用功能和搜索框，可以搜应用和功能。

<p align="center"><img src="docs/readme/demo-zh.gif" width="760" alt="选中算式，按鼠标后退键，结果出现在鼠标旁边"></p>

https://github.com/user-attachments/assets/3bbec9de-b620-4053-aa6a-1dc4e054f05a

## 功能

| &nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; | |
|---|---|
| <img src="docs/readme/icons/calc.svg" width="18" height="18" align="top">&nbsp;**计⁠算⁠稿⁠纸** | 选中算式直接出结果，点结果复制；也能打开稿纸一行一行算。 |
| <img src="docs/readme/icons/translate.svg" width="18" height="18" align="top">&nbsp;**词⁠典** | 离线英汉词典（ECDICT，约 76 万词条），拼错的词自动纠正。 |
| <img src="docs/readme/icons/translate.svg" width="18" height="18" align="top">&nbsp;**翻⁠译** | DeepL、谷歌翻译、微软翻译、阿里翻译、百度翻译和 OpenAI 兼容接口（可添加多个），使用自己的 API 密钥。译文一键贴回替换原文。 |

<table>
  <tr>
    <td width="33%"><img src="docs/readme/zh-formula.png" alt="算式结果"></td>
    <td width="33%"><img src="docs/readme/zh-dictionary.png" alt="查词典"></td>
    <td width="33%"><img src="docs/readme/zh-search.png" alt="搜索应用和功能"></td>
  </tr>
  <tr align="center">
    <td>算式结果</td>
    <td>查词典</td>
    <td>搜索应用和功能</td>
  </tr>
</table>

### 顺手的小功能

| &nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; | |
|---|---|
| <img src="docs/readme/icons/web-search.svg" width="18" height="18" align="top">&nbsp;**搜⁠索** | 搜本机应用（中文名支持拼音）和插件功能。「文件搜索」插件按名称搜本机文件（由 Everything 提供）；在它的设置里打开「在面板搜索中显示文件」，面板搜索框也会列出文件。 |
| <img src="docs/readme/icons/memo.svg" width="18" height="18" align="top">&nbsp;**备⁠忘⁠录** | Markdown 实时预览，支持表格和图片；「记到备忘录」把选中的文字存成一条。一条一个 `.md` 文件，删除的 30 天内可恢复。 |
| <img src="docs/readme/icons/phone-transfer.svg" width="18" height="18" align="top">&nbsp;**手⁠机⁠互⁠传** | 在局域网里把手机上的文字、照片、文件发到电脑，或取走电脑剪贴板里的内容。安卓用自带的 App，iPhone 用快捷指令。 |
| <img src="docs/readme/icons/system.svg" width="18" height="18" align="top">&nbsp;**滚⁠动⁠模⁠式** | 按快捷键后，移动鼠标就是滚动，适合滚轮坏了的鼠标。 |
| <img src="docs/readme/icons/tools.svg" width="18" height="18" align="top">&nbsp;**插⁠件** | 插件就是一个文件夹，里面一个 `plugin.json` 加网页。可以导入文件夹或 `.zip`。 |
| <img src="docs/readme/icons/pluckr.svg" width="18" height="18" align="top">&nbsp;**键⁠盘⁠和⁠文⁠件** | 面板可以直接用方向键、Enter、Esc 操作；选中文件时可以复制路径、复制文件名。 |

Pluckr 是一个很小的原生程序（Tauri 2 + Rust，使用系统自带的 WebView2），功能都做成插件，插件页面打开时才加载。

界面有简体中文和英文，默认跟随 Windows 的显示语言。

## 安装

要求：Windows 10 或 11，64 位。缺 WebView2 时安装程序会自动安装。

1. 到 [Releases](../../releases) 下载 `Pluckr_x.y.z_x64-setup.exe`。
2. 运行安装程序。需要管理员权限：软件装给这台电脑的所有用户，勾选「文件搜索」时还要安装后台服务。
   安装程序没有代码签名，Windows SmartScreen 可能提示「Windows 已保护你的电脑」，点击「**更多信息**」→「**仍要运行**」即可。
3. 最后一页点击「启动 Pluckr」，Pluckr 会在任务栏右下角的通知区域运行。在任意地方选中文字，按鼠标后退键即可。

Pluckr 默认开机时启动，可在 设置 → 通用 →「开机时启动」中关闭。

升级时直接运行新版安装程序覆盖安装，设置、插件和备忘录都会保留。

## 用法

| 想做的事 | 操作 |
|---|---|
| 处理选中的文字 | 选中文字，按鼠标后退键；用方向键或鼠标选功能，按 Enter 打开。 |
| 打开常用功能或搜索 | 没选中文字时按鼠标后退键，直接输入。 |
| 更换唤起键 | 设置 → 面板 → 激活快捷键，也可以用键盘快捷键。 |
| 给功能设快捷键 | 设置 → 快捷键。 |
| 把插件变成独立窗口 | 在插件里按 Ctrl+D。 |
| 暂停 Pluckr | 右键托盘图标 → 暂停。全屏程序和设置里排除的程序会自动忽略。 |

## 隐私

- 翻译时，要翻译的文字只发给开启的翻译服务，使用自己的密钥；不开启「划词后自动翻译」就不会自动发送。
- 不保存翻译历史。日志不记录平时的键盘输入、选中的文字、剪贴板内容和密钥；但可能包含设置的快捷键、文件路径和文件名、局域网地址，分享日志前请先检查。
- API 密钥用 Windows DPAPI 按当前用户加密保存；加密失败时不保存设置。
- 手机互传默认开启：监听 53320 端口，安装程序为专用网络添加防火墙规则。除下载安卓 App 外，请求都要带密钥；传输使用明文 HTTP，建议只在可信的网络中使用。不需要时在 设置 → 插件 中停用「手机互传」。
- 插件可以使用宿主的全部接口，只导入信任的插件。

数据保存在 `%APPDATA%\io.github.dreamhoa.pluckr`（设置 → 通用 里有打开按钮）。

## 编写插件

见 [docs/plugin-format.md](docs/plugin-format.md) 和最小示例 [examples/hello-plugin](examples/hello-plugin)。

## 从源码构建

在 Windows 上，安装 [Node.js](https://nodejs.org) 24、[Rust](https://rustup.rs)（stable）和 [Tauri 的前置依赖](https://tauri.app/start/prerequisites/)：

```powershell
npm ci
node plugins/translate/build-dict.mjs   # 下载并打包词典数据（不在仓库里）
npx tauri build --bundles nsis          # 安装包在 src-tauri/target/release/bundle/nsis/
```

测试：在 `src-tauri/` 里运行 `cargo test`；先运行 `npm run build`，再运行 `node --test "plugins/*/test/*.test.mjs" "src/test/*.test.mjs"`。
页面测试使用 Chrome 或 Edge，找不到时用环境变量 `PLUCKR_BROWSER` 指定浏览器路径，并确认汇总里没有跳过的测试。

安卓 App 在 [android/](android/)（Kotlin，不依赖第三方库）。仓库里已有构建好的 `src-tauri/phone/pluckr.apk`，只构建电脑端时不需要安卓工具。
要重新构建，安装 JDK 21 和 Android SDK（平台 37），设置 `ANDROID_HOME`，运行 `android/build.sh`
（或在 `android/` 里运行 `gradlew.bat assembleRelease`，再把 `app/build/outputs/apk/release/app-release.apk` 复制到 `src-tauri/phone/pluckr.apk`）。
没有自己的签名密钥时用 Android 调试密钥签名；要用自己的密钥，把 `PLUCKR_ANDROID_SIGNING` 设为一个 properties 文件（`storeFile`、`storePassword`、`keyAlias`、`keyPassword`）。签名不同的包不能覆盖安装官方 App，要先卸载。

## 第三方组件

- voidtools 的 [Everything](https://www.voidtools.com)：文件搜索引擎（MIT 式许可，随附 `everything/License.txt`）
- [ECDICT](https://github.com/skywind3000/ECDICT)：词典数据（MIT）
- [WordNet 3.0](https://wordnet.princeton.edu)：近义词（WordNet 许可，随词典数据附带）
- Project Nayuki 的 [QR Code generator](https://github.com/nayuki/QR-Code-generator)（MIT）
- [Tauri](https://tauri.app)、[Svelte](https://svelte.dev)、[CodeMirror](https://codemirror.net)，以及 [`src-tauri/Cargo.lock`](src-tauri/Cargo.lock)、[`package-lock.json`](package-lock.json) 中列出的包

详见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)，安装目录里也有一份。

## 许可证

Pluckr 是自由软件，以 [GNU 通用公共许可证 第 3 版（GPL-3.0）](LICENSE) 发布：可以使用、研究、修改和分享；发布修改后的版本时，必须以同样的许可证公开源代码。
