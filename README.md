<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/hero-dark.png">
  <img alt="Pluckr" src="docs/readme/hero-light.png">
</picture>

# Pluckr

**English** | [简体中文](README.zh-CN.md)

[![Release](https://img.shields.io/github/v/release/DreamHoa/pluckr)](https://github.com/DreamHoa/pluckr/releases/latest)
[![License](https://img.shields.io/github/license/DreamHoa/pluckr)](LICENSE)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
[![Website](https://img.shields.io/badge/Website-dreamhoa.github.io%2Fpluckr-2563eb)](https://dreamhoa.github.io/pluckr/?lang=en)

**Pluck it. Right here.** Text selection tools for Windows.

Select some text and press the mouse **Back** button. A small panel opens next to the pointer:

- **Select a formula** and the result is already there. Click it to copy.
- **Select a word** and see its dictionary entry, offline.
- **Select a sentence** and translate it, then paste the translation back over the original.

With nothing selected, the same button opens your pinned tools and a search box for apps and features.

<p align="center"><img src="docs/readme/demo-en.gif" width="760" alt="Select a formula, press the mouse Back button, and the result appears next to the pointer"></p>

https://github.com/user-attachments/assets/cebe1cd1-a360-4f5c-a3eb-bdb16a2597fa

## Features

| &nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; | |
|---|---|
| <img src="docs/readme/icons/calc.svg" width="18" height="18" align="top">&nbsp;**Calculator** | Select a formula to see the result; click the result to copy it. Open the scratchpad to work line by line. |
| <img src="docs/readme/icons/translate.svg" width="18" height="18" align="top">&nbsp;**Dictionary** | Offline English–Chinese dictionary (ECDICT, ~760,000 entries) with spelling correction. |
| <img src="docs/readme/icons/translate.svg" width="18" height="18" align="top">&nbsp;**Translate** | DeepL, Google, Microsoft, Alibaba, Baidu and any OpenAI-compatible API (you can add several). Uses your own API keys. Paste the translation back over the selection with one click. |

<table>
  <tr>
    <td colspan="2" align="center"><img src="docs/readme/en-translate.png" alt="Translate"><br>Translate</td>
  </tr>
  <tr>
    <td width="50%" align="center"><img src="docs/readme/en-formula.png" alt="Formula result"><br>Formula result</td>
    <td width="50%" align="center"><img src="docs/readme/en-search.png" alt="Search apps and features"><br>Search apps and features</td>
  </tr>
</table>

### Handy extras

| &nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; | |
|---|---|
| <img src="docs/readme/icons/web-search.svg" width="18" height="18" align="top">&nbsp;**Search** | Search installed apps (including pinyin for Chinese names) and plugin features. The File search plugin finds files on this PC by name, powered by Everything; turn on **Show files in panel search** in its settings to include files in the panel too. |
| <img src="docs/readme/icons/memo.svg" width="18" height="18" align="top">&nbsp;**Memo** | Markdown notes with live preview, tables and images. **Add to Memo** saves the selection as a note. One `.md` file per note; deleted notes can be restored for 30 days. |
| <img src="docs/readme/icons/phone-transfer.svg" width="18" height="18" align="top">&nbsp;**Phone&nbsp;transfer** | Send text, photos and files from your phone to the PC, or get the PC's clipboard on your phone, over the local network. Android app included; iPhone uses a Shortcut. |
| <img src="docs/readme/icons/system.svg" width="18" height="18" align="top">&nbsp;**Scroll&nbsp;mode** | A shortcut that turns mouse movement into scrolling, useful when the scroll wheel doesn't work. |
| <img src="docs/readme/icons/tools.svg" width="18" height="18" align="top">&nbsp;**Plugins** | A plugin is a folder with a `plugin.json` and a web page. Import a folder or a `.zip`. |
| <img src="docs/readme/icons/pluckr.svg" width="18" height="18" align="top">&nbsp;**Keyboard&nbsp;and&nbsp;files** | The panel works with the keyboard (arrow keys, Enter, Esc). With files selected, it offers **Copy path** and **Copy name**. |

Pluckr is a small native host (Tauri 2 + Rust, using the system's WebView2) with features built as plugins. Plugin pages load only when you open them.

The interface is available in English and Simplified Chinese and follows the Windows display language by default.

## Install

Requirements: Windows 10 or 11, 64-bit. The installer sets up WebView2 if it's missing.

1. Download `Pluckr_x.y.z_x64-setup.exe` from [Releases](../../releases).
2. Run it. Setup needs administrator rights because it installs for all users and, if selected, the file search service.
   The installer isn't code-signed, so Windows SmartScreen may show "Windows protected your PC". Click **More info**, then **Run anyway**.
3. On the last page, click **Launch Pluckr**. Pluckr runs in the notification area. Select text anywhere and press the mouse Back button.

Pluckr starts with Windows by default. To change this, go to Settings → General → Run at startup.

To upgrade, run the new installer over the old one. Settings, plugins and Memo notes are kept.

## Usage

| To | Do this |
|---|---|
| Act on selected text | Select text, press the mouse Back button. Use the arrow keys or the mouse to pick an action, Enter to open it. |
| Open pinned tools or search | Press the mouse Back button with nothing selected, then type. |
| Change the activation key | Settings → Panel → Activation shortcut. A keyboard shortcut works too. |
| Assign a shortcut to a feature | Settings → Shortcuts. |
| Open a plugin in its own window | Press Ctrl+D inside the plugin. |
| Pause Pluckr | Right-click the tray icon → Pause. Full-screen apps and apps you exclude in Settings are ignored automatically. |

## Privacy

- Translation sends the text you translate only to the services you turn on, with your own keys. Nothing is translated automatically unless you enable it.
- Pluckr doesn't keep translation history. Its log doesn't record your typing, selected text, clipboard contents or keys. It can contain shortcuts you set, file paths and names, and local network addresses, so check it before sharing.
- API keys are encrypted with Windows DPAPI for the current user. If encryption fails, the settings aren't saved.
- Phone transfer is on by default: Pluckr listens on port 53320 and setup adds a Windows Firewall rule for private networks. Requests need a key, except downloading the Android app. Traffic is plain HTTP, so use it on networks you trust. To stop it, turn off the Phone transfer plugin in Settings → Plugins.
- Plugins run with full access to the host API. Only import plugins you trust.

Data lives in `%APPDATA%\io.github.dreamhoa.pluckr` (Settings → General has a button to open it).

## Writing plugins

See [docs/plugin-format.md](docs/plugin-format.md) (in Chinese) and the minimal example in [examples/hello-plugin](examples/hello-plugin).

## Building from source

On Windows, with [Node.js](https://nodejs.org) 24, [Rust](https://rustup.rs) (stable) and the [Tauri prerequisites](https://tauri.app/start/prerequisites/):

```powershell
npm ci
node plugins/translate/build-dict.mjs   # downloads and packs the dictionary data (not stored in the repository)
npx tauri build --bundles nsis          # installer in src-tauri/target/release/bundle/nsis/
```

Tests: `cargo test` in `src-tauri/`, and `node --test "plugins/*/test/*.test.mjs" "src/test/*.test.mjs"` after `npm run build`.
Page tests use Chrome or Edge; set `PLUCKR_BROWSER` to the browser's path if it isn't found, and check that the summary shows no skipped tests.

The Android app is in [android/](android/) (Kotlin, no third-party libraries). A built copy is already in `src-tauri/phone/pluckr.apk`, so you only need the Android tools to change the app.
To rebuild it, install JDK 21 and the Android SDK (platform 37), set `ANDROID_HOME`, and run `android/build.sh`
(or `gradlew.bat assembleRelease` in `android/`, then copy `app/build/outputs/apk/release/app-release.apk` to `src-tauri/phone/pluckr.apk`).
Without your own signing key the build is signed with the Android debug key; set `PLUCKR_ANDROID_SIGNING` to a properties file (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`) to use one. A build signed with a different key can't be installed over the official app; uninstall it first.

## Third-party components

- [Everything](https://www.voidtools.com) by voidtools — file search engine (MIT-style license, shipped as `everything/License.txt`)
- [ECDICT](https://github.com/skywind3000/ECDICT) — dictionary data (MIT)
- [WordNet 3.0](https://wordnet.princeton.edu) — synonyms (WordNet license, shipped with the dictionary data)
- [QR Code generator](https://github.com/nayuki/QR-Code-generator) by Project Nayuki (MIT)
- [Tauri](https://tauri.app), [Svelte](https://svelte.dev), [CodeMirror](https://codemirror.net) and the packages listed in [`src-tauri/Cargo.lock`](src-tauri/Cargo.lock) and [`package-lock.json`](package-lock.json)

Details are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), which is also installed with the program.

## License

Pluckr is free software under the [GNU General Public License v3.0](LICENSE). You may use, study, change and share it; if you distribute a modified version, you must release its source code under the same license.
