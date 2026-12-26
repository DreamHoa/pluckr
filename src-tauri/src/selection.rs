//! 取当前选中的文字或文件（只在 Windows）。思路照 Pot 的 selection 库：
//! 先用 UI Automation 读（不碰剪贴板）；读不到再模拟一次复制，读完把剪贴板原样放回。
//! - 资源管理器、桌面上选中的是文件：模拟复制后剪贴板里是文件列表（CF_HDROP），就当作选中了文件。
//! - 终端里改发 Ctrl+Insert：终端的 Ctrl+C 在没选中文字时会中断正在跑的命令，Ctrl+Insert 只复制。
//! - 前台程序慢，等到上限还没写进剪贴板：面板先出来，后台接着盯一会儿，晚到了也把用户原来的内容放回（watch_late，判断在 late_copy.rs）。
//! - 放回剪贴板照 AutoHotkey 的 ClipboardAll：复制前把所有格式整份存下（图片、文件列表、矢量图等也算），读完全部放回。
//!
//! 反过来把文字贴回原来的窗口（宿主接口 pasteText，照 Pot 的「翻译后替换」）也在这里：paste。

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};
use crate::clipboard::{copied_files, open_clipboard};
use crate::late_copy::{Look, Next, Watch};
use crate::panel::Selection;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, POINT};
use windows::Win32::Graphics::Gdi::{DeleteEnhMetaFile, GetEnhMetaFileBits, SetEnhMetaFileBits, HENHMETAFILE};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationTextPattern, UIA_TextPatternId,
};
use windows::core::Interface;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_INSERT, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SetForegroundWindow, WindowFromPoint,
};

/// 终端窗口的类名：cmd / PowerShell 的控制台、Windows Terminal、mintty（Git Bash）、ConEmu、PuTTY
const TERMINAL_CLASSES: [&str; 5] =
    ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS", "mintty", "VirtualConsoleClass", "PuTTY"];

/// 读剪贴板前，等目标程序把选中内容写进剪贴板的上限。没选中时剪贴板不会变，这段时间就是白等，
/// 所以不能长；Pot 固定等 100 毫秒，这里一样（剪贴板一变就不再等）
const COPY_WAIT_MS: u64 = 100;

/// 过了上面的上限，后台再盯多久（毫秒），隔多久看一次
const LATE_WAIT_MS: u64 = 1000;
const LATE_STEP_MS: u64 = 15;
/// 到点时内容刚来、还没写完，最多再等这么久
const LATE_SETTLE_MS: u64 = 200;

/// UI Automation 等前台程序回应的上限。系统默认连接 2 秒、每次调用 20 秒，前台程序卡住时面板就跟着卡；
/// 超时就走模拟复制，所以设短（IUIAutomation2 的超时设置，Windows 8 起有）
const UIA_TIMEOUT_MS: u32 = 300;

thread_local! {
    /// UI Automation 客户端对象：建一次就在这个线程里一直复用（微软文档的建议），不必每次唤起都新建
    static UIA: Option<IUIAutomation> = unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(uia2) = uia.cast::<IUIAutomation2>() {
            let _ = uia2.SetConnectionTimeout(UIA_TIMEOUT_MS);
            let _ = uia2.SetTransactionTimeout(UIA_TIMEOUT_MS);
        }
        Some(uia)
    };
}

/// 调用 get 的线程先调一次：初始化 COM，顺带建好 UI Automation 对象，第一次唤起不用等它
pub fn init_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    UIA.with(|_| ());
}

/// 唤起键按下那一刻的前台窗口（用户原来在用的那个）：贴回文字时贴给它。0 = 没有（从托盘、插件快捷键打开的面板不记）
static SOURCE: AtomicIsize = AtomicIsize::new(0);

/// 取出记下的原窗口并作废：面板藏起时调（下次唤起重新记）；贴回时先取出来再藏面板
pub fn take_source() -> isize {
    SOURCE.swap(0, Relaxed)
}

pub fn get(app: &AppHandle) -> Selection {
    SOURCE.store(unsafe { GetForegroundWindow() }.0 as isize, Relaxed);
    match by_automation() {
        Some(text) if !text.trim().is_empty() => Selection { text, files: Vec::new() },
        _ => by_clipboard(app).unwrap_or_default(),
    }
}

/// 键盘唤起时用：等手松开 Ctrl / Alt / Shift / Win（最多 0.5 秒），否则模拟的 Ctrl+C 会变成 Alt+Ctrl+C 之类
pub fn wait_modifiers_released() {
    let mods = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    for _ in 0..50 {
        // 最高位 = 现在按着
        if mods.iter().all(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) } >= 0) {
            return;
        }
        sleep(Duration::from_millis(10));
    }
}

fn by_automation() -> Option<String> {
    unsafe {
        let uia = UIA.with(Clone::clone)?;
        let element = uia.GetFocusedElement().ok()?;
        let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let ranges = pattern.GetSelection().ok()?;
        if ranges.Length().ok()? < 1 {
            return None;
        }
        Some(ranges.GetElement(0).ok()?.GetText(-1).ok()?.to_string())
    }
}

fn by_clipboard(app: &AppHandle) -> Option<Selection> {
    // 问窗口句柄要界面线程应答，放在拿锁之前
    let owner = panel_hwnd(app);
    // 从存下到放回，本软件别处不读、不写剪贴板（clipboard::exclusive）
    let _clipboard = crate::clipboard::exclusive();
    // 存不下原来的剪贴板就不模拟复制，免得把用户的剪贴板弄丢
    let (saved, mut sent_to) = original(owner)?;
    let source = window_pid(unsafe { GetForegroundWindow() });
    let before = unsafe { GetClipboardSequenceNumber() };
    let terminal = foreground_is_terminal();
    crate::log!(Debug, "读不到界面文字，模拟复制（终端 {terminal}，剪贴板原有 {} 种格式）", saved.len());
    send_copy(terminal);
    // 等目标程序把选中内容写进剪贴板；剪贴板没变就当没选中。按截止时间算，不按次数算：
    // Windows 上 sleep 可能睡得比要的久（系统计时精度常是 15 毫秒左右），按次数会等出好几倍
    let start = Instant::now();
    let changed = loop {
        if unsafe { GetClipboardSequenceNumber() } != before {
            break true;
        }
        if start.elapsed() >= Duration::from_millis(COPY_WAIT_MS) {
            break false;
        }
        sleep(Duration::from_millis(5));
    };
    if !changed {
        crate::log!(Debug, "剪贴板 {COPY_WAIT_MS} 毫秒内没变，当作没选中");
        if source != 0 {
            sent_to.push(source);
        }
        watch_late(app, saved, before, sent_to);
        return None;
    }
    crate::log!(Debug, "剪贴板 {} 毫秒后有变化", start.elapsed().as_millis());
    sleep(Duration::from_millis(30)); // 程序可能分几次写入不同格式
    // 复制的是文件就不读文字
    let files = copied_files();
    let text = if files.is_empty() { app.clipboard().read_text().unwrap_or_default() } else { String::new() };
    restore(&saved, owner);
    if !sent_to.is_empty() {
        // 上一次唤起的模拟复制没等到，还可能再来一次写入
        watch_late(app, saved, unsafe { GetClipboardSequenceNumber() }, sent_to);
    }
    Some(Selection { text, files })
}

/// 放回时要有个窗口当剪贴板的主人（OpenClipboard 传空的话，文档说 SetClipboardData 会失败），用面板窗口
fn panel_hwnd(app: &AppHandle) -> Option<HWND> {
    app.get_webview_window(crate::panel::LABEL).and_then(|w| w.hwnd().ok())
}

/// 窗口所属程序的进程号；没有这个窗口返回 0
fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// 剪贴板的一份存底：每种格式和它的内容（见 snapshot）
type Saved = Vec<(u32, Vec<u8>)>;

/// 正在后台盯着的那次模拟复制，最多一个。要和 clipboard::exclusive 一起拿时，先拿那个
struct Pending {
    id: u32,
    saved: Saved,
    watch: Watch,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// 用户原来的剪贴板内容，和可能还欠着一次写入的程序；拿着 clipboard::exclusive 时调。
/// 上一次模拟复制还在后台盯着的，从这里接手（后台那个随即停下）：用它存的那份，不把晚到的选中内容当成用户原来的
fn original(owner: Option<HWND>) -> Option<(Saved, Vec<u32>)> {
    let Some(mut p) = PENDING.lock().unwrap().take() else {
        return Some((snapshot()?, Vec::new()));
    };
    let mut sent_to = p.watch.sent_to().to_vec();
    let now = look(&sent_to);
    if !p.watch.saved_still_good(now) {
        return Some((snapshot()?, sent_to));
    }
    if p.watch.changed(now) {
        crate::log!(Debug, "上一次的选中内容晚到了，先放回原来的");
        sent_to = p.watch.still_owed(now.owner);
        restore_if(&p.saved, owner, || unsafe { GetClipboardSequenceNumber() } == now.seq);
    }
    Some((p.saved, sent_to))
}

/// 模拟复制没等到内容：saved 是用户原来的，before 是现在的剪贴板序号，复制键发给了 sent_to 这些程序。
/// 起一个线程盯 LATE_WAIT_MS，晚到了就放回；盯的时候不占着 clipboard::exclusive
fn watch_late(app: &AppHandle, saved: Saved, before: u32, sent_to: Vec<u32>) {
    static ID: AtomicU32 = AtomicU32::new(0);
    let id = ID.fetch_add(1, Relaxed);
    // 模拟的那次按键也留有「按过」的记录，先读掉
    user_copied(&[]);
    *PENDING.lock().unwrap() = Some(Pending { id, saved, watch: Watch::new(before, sent_to) });
    let app = app.clone();
    std::thread::spawn(move || {
        let start = Instant::now();
        loop {
            sleep(Duration::from_millis(LATE_STEP_MS));
            let mut pending = PENDING.lock().unwrap();
            // 又唤起了一次或贴回，已经接手
            let Some(p) = pending.as_mut().filter(|p| p.id == id) else {
                return;
            };
            let now = look(p.watch.sent_to());
            let next = p.watch.next(now);
            let limit = LATE_WAIT_MS + if p.watch.landed() { LATE_SETTLE_MS } else { 0 };
            match next {
                Next::Restore => {
                    drop(pending); // 要先拿 clipboard::exclusive
                    if !put_back(&app, id, now, start) {
                        return;
                    }
                }
                Next::Wait if start.elapsed() < Duration::from_millis(limit) => {}
                Next::Wait => {
                    *pending = None;
                    return;
                }
                Next::Leave => {
                    crate::log!(Debug, "没等到选中内容之后剪贴板变了，是别的程序或用户自己复制的，不动");
                    *pending = None;
                    return;
                }
            }
        }
    });
}

/// 晚到的内容写完了（now 是这时的情形）：放回原来的。返回还要不要接着盯：连着唤起过几次的，每次的复制都可能晚到
fn put_back(app: &AppHandle, id: u32, now: Look, start: Instant) -> bool {
    let owner = panel_hwnd(app);
    let _clipboard = crate::clipboard::exclusive();
    let mut pending = PENDING.lock().unwrap();
    let Some(p) = pending.take_if(|p| p.id == id) else {
        return false;
    };
    // 等锁、打开剪贴板的工夫里又变了就不放回
    if !restore_if(&p.saved, owner, || unsafe { GetClipboardSequenceNumber() } == now.seq) {
        return false;
    }
    crate::log!(Debug, "选中内容晚到了（{} 毫秒后），已放回原来的剪贴板", COPY_WAIT_MS + start.elapsed().as_millis() as u64);
    let left = p.watch.still_owed(now.owner);
    if left.is_empty() {
        return false;
    }
    let watch = Watch::new(unsafe { GetClipboardSequenceNumber() }, left);
    *pending = Some(Pending { watch, ..p });
    true
}

fn look(sent_to: &[u32]) -> Look {
    Look {
        seq: unsafe { GetClipboardSequenceNumber() },
        owner: unsafe { GetClipboardOwner() }.map_or(0, window_pid),
        user_copied: user_copied(sent_to),
    }
}

/// 从上次调用到现在，用户可能自己复制过：按过 Ctrl+C / X / Insert、Shift+Delete，或在 sent_to 这些程序的窗口上点过鼠标
fn user_copied(sent_to: &[u32]) -> bool {
    // 最高位 = 现在按着，最低位 = 上次查过以后按过（两次查之间按下又松开的也不漏）。每个键每次都要查，才对得上「上次」
    let [ctrl, shift, c, x, insert, delete, left, right] =
        [VK_CONTROL, VK_SHIFT, VIRTUAL_KEY(b'C' as u16), VIRTUAL_KEY(b'X' as u16), VK_INSERT, VK_DELETE, VK_LBUTTON, VK_RBUTTON]
            .map(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) } != 0);
    let clicked = || {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.is_ok() && sent_to.contains(&window_pid(unsafe { WindowFromPoint(p) }))
    };
    (ctrl && (c || x || insert)) || (shift && delete) || ((left || right) && clicked())
}

fn foreground_is_terminal() -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(GetForegroundWindow(), &mut buf) } as usize;
    TERMINAL_CLASSES.contains(&String::from_utf16_lossy(&buf[..n]).as_str())
}

/// 终端发 Ctrl+Insert，其它程序发 Ctrl+C
fn send_copy(terminal: bool) {
    if terminal { send_combo(VK_CONTROL, VK_INSERT) } else { send_combo(VK_CONTROL, VIRTUAL_KEY(b'C' as u16)) }
}

/// 粘贴：终端发 Shift+Insert（各家终端都认；Ctrl+V 在老控制台、PuTTY 里不是粘贴），其它程序发 Ctrl+V
fn send_paste(terminal: bool) {
    if terminal { send_combo(VK_SHIFT, VK_INSERT) } else { send_combo(VK_CONTROL, VIRTUAL_KEY(b'V' as u16)) }
}

/// 模拟按一下「修饰键 + 键」
fn send_combo(modifier: VIRTUAL_KEY, k: VIRTUAL_KEY) {
    let key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } },
    };
    // Insert 是方向键区的键，要带「扩展键」标记，否则会被当成小键盘的 0
    let ext = if k == VK_INSERT { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    let none = KEYBD_EVENT_FLAGS(0);
    let inputs = [key(modifier, none), key(k, ext), key(k, ext | KEYEVENTF_KEYUP), key(modifier, KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// 贴回时等原来的窗口回到前台的上限
const FOCUS_WAIT_MS: u64 = 500;
/// 发出粘贴键后等多久再把剪贴板放回：目标程序收到按键后才来读剪贴板，放早了它贴出来的是原来的内容
const PASTE_WAIT_MS: u64 = 300;

/// 把文字贴进用户原来的窗口（调之前面板已经藏起）：让原窗口回到前台 → 文字放进剪贴板 → 模拟粘贴 → 把剪贴板原样放回。
/// 原窗口里选中着文字就是替换，没选中就是在光标处插入。source = 唤起时记下的窗口（take_source），0 = 没记，
/// 这时贴给面板藏起后系统交还焦点的那个窗口。原窗口回不到前台就不贴（免得贴进不相干的窗口），文字留在剪贴板里
pub fn paste(app: &AppHandle, source: isize, text: &str) -> Result<(), String> {
    let panel = panel_hwnd(app);
    let source = HWND(source as *mut _);
    let want = (!source.is_invalid() && unsafe { IsWindow(Some(source)) }.as_bool()).then_some(source);
    if let Some(w) = want {
        unsafe {
            let _ = SetForegroundWindow(w);
        }
    }
    let start = Instant::now();
    let ready = loop {
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_invalid() && Some(fg) != panel && want.is_none_or(|w| w == fg) {
            break true;
        }
        if start.elapsed() >= Duration::from_millis(FOCUS_WAIT_MS) {
            break false;
        }
        sleep(Duration::from_millis(10));
    };
    // 从存下到放回，本软件别处不读、不写剪贴板（clipboard::exclusive）
    let _clipboard = crate::clipboard::exclusive();
    let saved = if ready { original(panel).map(|(saved, _)| saved) } else { None };
    app.clipboard().write_text(text.to_string()).map_err(|e| e.to_string())?;
    let ours = unsafe { GetClipboardSequenceNumber() };
    if !ready {
        crate::log!(Warn, "贴回：原来的窗口没回到前台，文字留在剪贴板里");
        return Err(crate::tr!("无法粘贴到原窗口，文字已复制，请手动粘贴", "Couldn't paste into the original window. The text has been copied; paste it manually"));
    }
    let terminal = foreground_is_terminal();
    send_paste(terminal);
    crate::log!(Debug, "贴回：发了粘贴键（终端 {terminal}，{} 字）", text.chars().count());
    match saved {
        Some(items) => {
            sleep(Duration::from_millis(PASTE_WAIT_MS));
            // 等的这段时间里别的程序往剪贴板放了新东西：留着它，不拿旧的盖掉
            if unsafe { GetClipboardSequenceNumber() } == ours {
                restore(&items, panel);
            } else {
                crate::log!(Debug, "贴回：剪贴板在等待粘贴时被别的程序改了，不放回");
            }
        }
        // 存不下原来的剪贴板（内容太大等）：不放回，贴的文字留在剪贴板里
        None => crate::log!(Debug, "贴回：原来的剪贴板存不下，不放回"),
    }
    Ok(())
}

/// 增强图元文件（Office 复制图表、表格时常带的矢量图）：是系统句柄，按它自己的办法转成字节存
const CF_ENHMETAFILE: u32 = 14;

/// 能整份存下来的格式：内存块，加上 CF_ENHMETAFILE（单独处理）。其余句柄格式不存：
/// CF_BITMAP 系统会从 CF_DIB 自动生成，CF_METAFILEPICT 会从 CF_ENHMETAFILE 自动生成（微软的格式转换表）；
/// 调色板、自绘这几种几乎碰不到；私有格式（0x200–0x3FF）是别的程序自己的句柄，存不了
fn storable(format: u32) -> bool {
    const HANDLE_FORMATS: [u32; 7] = [
        2,    // CF_BITMAP
        3,    // CF_METAFILEPICT
        9,    // CF_PALETTE
        0x80, // CF_OWNERDISPLAY
        0x82, // CF_DSPBITMAP
        0x83, // CF_DSPMETAFILEPICT
        0x8E, // CF_DSPENHMETAFILE
    ];
    !HANDLE_FORMATS.contains(&format) && !(0x200..=0x3FF).contains(&format)
}

/// 剪贴板里的东西加起来超过这么多就不存、也就不模拟复制：每次都要整份抄进内存、读完再抄回去，
/// 太大了面板要等、内存也跟着涨一截。一张 4K 截图的几种格式加起来约 70 MB，留足余量
const SNAPSHOT_MAX: usize = 256 * 1024 * 1024;

/// 剪贴板里所有能存的格式：(格式, 内容)。打不开剪贴板、内容超过 SNAPSHOT_MAX 返回 None；剪贴板是空的返回空列表
fn snapshot() -> Option<Saved> {
    if !open_clipboard(None) {
        return None;
    }
    let mut items = Vec::new();
    let mut format = 0;
    let mut total = 0usize;
    unsafe {
        loop {
            format = EnumClipboardFormats(format);
            if format == 0 {
                break;
            }
            if !storable(format) {
                continue;
            }
            let Ok(h) = GetClipboardData(format) else {
                continue;
            };
            // 先看大小再抄：超了就整个不存（只存一部分的话，放回去的就不是原样了）
            let emf = (format == CF_ENHMETAFILE).then_some(HENHMETAFILE(h.0));
            let size = match emf {
                Some(emf) => GetEnhMetaFileBits(emf, None) as usize,
                None => GlobalSize(HGLOBAL(h.0)),
            };
            total = total.saturating_add(size);
            if total > SNAPSHOT_MAX {
                let _ = CloseClipboard();
                crate::log!(Warn, "剪贴板里的内容超过 {} MB，存不下原样，这次不模拟复制", SNAPSHOT_MAX / 1024 / 1024);
                return None;
            }
            if let Some(emf) = emf {
                let mut bytes = vec![0u8; size];
                if !bytes.is_empty() && GetEnhMetaFileBits(emf, Some(&mut bytes)) as usize == bytes.len() {
                    items.push((format, bytes));
                }
                continue;
            }
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g);
            if p.is_null() {
                continue;
            }
            items.push((format, std::slice::from_raw_parts(p as *const u8, size).to_vec()));
            let _ = GlobalUnlock(g);
        }
        let _ = CloseClipboard();
    }
    Some(items)
}

/// 把 snapshot 存下的内容整份放回（原来是空的就清空）
fn restore(items: &[(u32, Vec<u8>)], owner: Option<HWND>) {
    restore_if(items, owner, || true);
}

/// 同 restore，但打开剪贴板后（别的程序写不进来了）先问 still：不对就不动，返回 false
fn restore_if(items: &[(u32, Vec<u8>)], owner: Option<HWND>, still: impl FnOnce() -> bool) -> bool {
    if !open_clipboard(owner) {
        crate::log!(Warn, "取完选中文字后打不开剪贴板，没能放回原来的内容");
        return false;
    }
    if !still() {
        let _ = unsafe { CloseClipboard() };
        return false;
    }
    unsafe {
        let _ = EmptyClipboard();
        for (format, bytes) in items {
            if *format == CF_ENHMETAFILE {
                // 放成功后句柄归系统管；失败才自己删
                let emf = SetEnhMetaFileBits(bytes);
                if !emf.is_invalid() && SetClipboardData(*format, Some(HANDLE(emf.0))).is_err() {
                    let _ = DeleteEnhMetaFile(Some(emf));
                }
                continue;
            }
            let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else {
                continue;
            };
            let p = GlobalLock(g);
            if p.is_null() {
                let _ = GlobalFree(Some(g));
                continue;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p as *mut u8, bytes.len());
            let _ = GlobalUnlock(g);
            // 放成功后这块内存归系统管；失败才自己释放
            if SetClipboardData(*format, Some(HANDLE(g.0))).is_err() {
                let _ = GlobalFree(Some(g));
            }
        }
        let _ = CloseClipboard();
    }
    true
}
