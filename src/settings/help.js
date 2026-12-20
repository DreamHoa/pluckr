// 设置窗口各项的「了解更多」卡片里的文字（src/MoreLink.svelte）。只在这里写一份，按 id 取；中英文写在一起：[中文, English]。
// 每条三五句，只讲这一项：原理、限制、隐私；写法照 Windows 设置的说明（陈述句，不用「你」，不用口语）。页面上的短说明在 Settings.svelte 里。插件设置项的说明写在它自己的 plugin.json（见 docs/plugin-format.md）。
import { L } from "../i18n.svelte.js";

const HELP = {
  "panel-key": [
    "选中文字后按下，面板列出可处理该文字的功能；未选中文字时按下，打开「我的面板」。「我的面板」最多添加 8 个功能：点击「添加」加入，拖动图标调整顺序，右键图标移除。点击录入框后按下组合键，或将鼠标停在此窗口上按下后退键或前进键。设为鼠标侧键后，该键在浏览器中不再执行后退或前进。点击 × 清除后，从托盘图标打开面板。",
    "With text selected, the panel lists features that can handle it. With nothing selected, it opens My panel, which holds up to 8 features: click Add to add one, drag icons to reorder, and right-click an icon to remove it. Click the box, then press a key combination, or press the mouse back or forward button over this window. A mouse side button used here no longer goes back or forward in browsers. After clearing it with ×, open the panel from the tray icon.",
  ],
  override: [
    "用于已被其他应用占用的快捷键。开启后，Pluckr 通过键盘钩子优先接收该组合键，原应用不再收到；其他按键不受影响。部分游戏、反作弊软件或安全软件可能将键盘钩子视为异常。Win+L、Ctrl+Alt+Del 等系统快捷键无法强制使用。",
    "For shortcuts already used by another app. When on, Pluckr receives the key combination first through a keyboard hook, and the other app no longer gets it. Other keys aren't affected. Some games, anti-cheat tools and security software may flag keyboard hooks. System shortcuts such as Win+L and Ctrl+Alt+Del can't be overridden.",
  ],
  fullscreen: [
    "全屏应用（游戏、视频等）在前台时，激活快捷键和功能快捷键不响应。鼠标侧键和强制使用的快捷键会传递给该应用；未强制使用的快捷键已向 Windows 注册，该应用仍无法收到。如需临时停用全部快捷键，右键托盘图标并选择「暂停」，重启 Pluckr 后恢复。",
    "While a full-screen app such as a game or video is in the foreground, the activation shortcut and feature shortcuts don't respond. Mouse side buttons and overridden shortcuts pass through to that app. Other shortcuts are registered with Windows, so the app still doesn't receive them. To turn off all shortcuts temporarily, right-click the tray icon and select Pause. They turn back on when Pluckr restarts.",
  ],
  excluded: [
    "列表中的应用在前台时，激活快捷键和功能快捷键不响应，规则同「全屏模式下忽略快捷键」。应用名称为任务管理器「详细信息」页中的名称，如 mstsc.exe，不区分大小写。",
    "While an app on this list is in the foreground, the activation shortcut and feature shortcuts don't respond, the same as Ignore shortcuts in fullscreen mode. Use the name from the Details tab in Task Manager, such as mstsc.exe. Names aren't case-sensitive.",
  ],
  "auto-run": [
    "选中文字打开面板时，可即时得出结果的功能（如查词典、计算稿纸）在面板顶部显示结果。仅限结果显示在面板内、不打开浏览器、不向网络发送文字的功能。翻译需要将文字发送给翻译服务，默认不自动运行；如需启用，在翻译插件设置中开启「划词后自动翻译」。",
    "When the panel opens with text selected, features with instant results, such as Dictionary and Calculator, show them at the top. Only features that show results in the panel without opening a browser or sending text online qualify. Translation sends text to a translation service, so it's off by default. To enable it, turn on Translate on selection in the Translate plugin settings.",
  ],
  plugins: [
    "插件为文件夹或 .zip 压缩包，可用按钮导入或拖放到此窗口，支持一次导入多个。重新导入同一插件即为更新，插件数据保留；删除插件时，插件数据一并删除。插件拥有与 Pluckr 相同的权限（读取剪贴板、访问网络、运行程序），请只导入来源可信的插件。内置插件随 Pluckr 安装，可停用，不可删除。",
    "A plugin is a folder or a .zip file. Import it with the buttons or drag it into this window; several can be imported at once. Importing the same plugin again updates it and keeps its data. Removing a plugin also deletes its data. Plugins have the same permissions as Pluckr, including clipboard, network access and running programs, so only import plugins from trusted sources. Built-in plugins come with Pluckr and can be turned off but not removed.",
  ],
  shortcuts: [
    "按下快捷键直接打开对应功能。快捷键须包含 Ctrl、Alt 或 Win（F1–F24 可单独使用）。插件停用或功能已不存在时，快捷键标记为「暂不生效」，设置保留。与其他应用冲突时，请更换快捷键或开启「强制使用」。",
    "Press the shortcut to open the feature directly. Shortcuts must include Ctrl, Alt or Win (F1–F24 can be used alone). If the plugin is turned off or the feature no longer exists, the shortcut is marked (inactive) and kept. If it conflicts with another app, choose a different shortcut or turn on Override.",
  ],
  admin: [
    "开启后，在以管理员身份运行的窗口（如任务管理器）中也可打开面板、获取选中的文字、使用快捷键。开机时启动不显示用户账户控制提示；手动启动时，Windows 会请求确认一次。开启后不支持将文件拖放到设置窗口，插件也以管理员权限运行。重启软件后生效。",
    "When on, the panel, text selection and shortcuts also work in windows running as administrator, such as Task Manager. No User Account Control prompt appears at startup; when started manually, Windows asks for confirmation once. Drag and drop into the settings window isn't available, and plugins also run as administrator. Takes effect after the app restarts.",
  ],
  log: [
    "日志文件为 Pluckr.log，点击「打开」进入所在文件夹，排查问题时可提供给开发者。日志不记录按键、选中的文字、剪贴板内容和填写的密钥。默认级别为「警告」，排查问题时可设为「调试」。",
    "The log file is Pluckr.log. Click Open to go to its folder; the file can be sent to the developer for troubleshooting. The log doesn't record keystrokes, selected text, clipboard contents or API keys. The default level is Warning; set it to Debug for troubleshooting.",
  ],
  data: [
    "存放设置、已导入的插件和插件数据。插件设置中的密钥已加密，仅本机当前 Windows 账户可以解密；更换电脑或账户后需重新填写。",
    "Contains settings, imported plugins and plugin data. API keys in plugin settings are encrypted and can only be decrypted by the current Windows account on this PC. On another PC or account, enter them again.",
  ],
};

/** 取一条说明（按现在的界面语言） */
export const helpText = (id) => L(...HELP[id]);
