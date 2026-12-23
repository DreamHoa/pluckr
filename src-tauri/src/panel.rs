//! 面板：本软件的主窗口。启动时建好藏着，唤起时只是显示，保证快。
//!
//! 唤起流程：唤起键（鼠标钩子 / 快捷键）→ request() 丢给处理线程 → 取选中的文字或文件 → 发 panel-open 给网页
//! → 网页按内容排好版、调 panel_layout → layout() 按鼠标位置放好、显示、拿焦点。
//! 藏起：窗口不在前台了（lib.rs 的窗口事件）或 hide()；网页收到 panel-hidden 就清空、关掉插件。
//! 唤起那一下按鼠标位置摆；进入一个插件时挪到这块屏幕的正中（照 uTools：超级面板在鼠标旁，插件在居中的主窗口里打开）。
//! 其余内容变大变小（换视图、插件改高度）都以面板当前的左上角为准，超出屏幕才往回挪刚好够的距离。
//! 打开插件后用户可以按住标题栏拖走面板，拖到哪就从哪展开；下次唤起照旧在鼠标旁。
//! 内存：面板藏着的时间远多于显示的时间，藏起一阵后让它的 WebView2 把内存让出来，唤起时恢复（见 memory）。

use crate::plugins::{self, Hit};
use crate::AppState;
use serde::Serialize;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, PhysicalPosition, PhysicalSize};

pub const LABEL: &str = "panel";
/// 面板离鼠标的距离（逻辑像素）
const GAP: f64 = 12.0;
/// 面板离屏幕（工作区）边缘至少留这么多（逻辑像素）：靠边时不紧贴着边（10、20 都显得太挤）
const MARGIN: f64 = 30.0;

/// 处理线程收的请求：(是不是键盘唤起（要先等修饰键松开再取文字）, 按下的时刻)
static TX: OnceLock<Sender<(bool, Instant)>> = OnceLock::new();
/// 这次唤起按下的时刻，面板显示时记一笔总用时
static PRESSED: Mutex<Option<Instant>> = Mutex::new(None);
/// 这次唤起时鼠标在哪（物理像素）；面板之后变大变小都以它为准
static ANCHOR: Mutex<(i32, i32)> = Mutex::new((0, 0));

/// 唤起时选中的东西：文字，或文件（资源管理器、桌面上选中的）。都空 = 没选中
#[derive(Default)]
pub struct Selection {
    pub text: String,
    /// 选中的文件、文件夹的完整路径；有文件时不看 text
    pub files: Vec<String>,
}

/// 交给网页和插件的一个选中的文件（插件在 onEnter 的 files 里收到）
#[derive(Serialize, Clone)]
struct PickedFile {
    path: String,
    /// 路径的最后一段
    name: String,
}

/// 文件名或文件夹名；取不出来的（如 D:\）用整个路径
fn file_name(path: &str) -> &str {
    let name = path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default();
    if name.is_empty() || name.ends_with(':') { path } else { name }
}

/// 发给网页的 panel-open
#[derive(Serialize, Clone)]
struct Open {
    /// 选中的文字；文字和文件都空 = 显示我的面板
    text: String,
    /// 选中的文件
    files: Vec<PickedFile>,
    /// 能处理这段文字（或这些文件）的功能
    features: Vec<Hit>,
    /// 自动运行的功能：「划词后直接显示结果」总开关开着、并且有会自动运行的功能能处理这段文字才有（见 plugins::pick_auto）
    auto: Option<Hit>,
    /// 我的面板的图标
    pins: Vec<Hit>,
    /// 直接进入的功能（插件功能快捷键）
    feature: Option<Hit>,
}

/// 程序启动时调一次（要在装鼠标钩子、设快捷键之前）：起处理线程。取文字要等剪贴板，不能放在钩子或界面线程里
pub fn start(app: AppHandle) {
    let (tx, rx) = channel();
    if TX.set(tx).is_err() {
        return;
    }
    // 开机自启后多半一直藏着：启动一阵后也降一次
    memory::lower_later(&app);
    std::thread::spawn(move || {
        #[cfg(windows)]
        crate::selection::init_thread();
        for (from_keyboard, pressed) in rx {
            // 面板已经在前台：再按唤起键就是关掉（不去取自己窗口里的文字）
            if is_active(&app) {
                hide(&app);
                continue;
            }
            wake(&app);
            let sel = grab(&app, from_keyboard);
            // 只记个数，不记文字和路径
            let ms = pressed.elapsed().as_millis();
            if sel.files.is_empty() {
                crate::log!(Debug, "唤起面板：取到文字 {} 字（按下后 {ms} 毫秒）", sel.text.chars().count());
            } else {
                crate::log!(Debug, "唤起面板：取到文件 {} 个（按下后 {ms} 毫秒）", sel.files.len());
            }
            *PRESSED.lock().unwrap() = Some(pressed);
            open(&app, sel, None);
        }
    });
}

/// 唤起键按下后、取选中文字之前调：取文字要等模拟复制（约 0.1 秒），这段时间先让藏着的网页醒过来。
/// 面板藏久了（内存目标降过、或系统内存紧张时被换出），网页的内存要按页读回来；放在取文字的同时做，
/// 等内容到了，排版、显示走的就是已经读回来的内存。网页收到 panel-wake 只量一下页面，碰一遍事件和排版那几条路
fn wake(app: &AppHandle) {
    memory::restore(app);
    let _ = app.emit_to(LABEL, "panel-wake", ());
}

/// 唤起键按下了（鼠标钩子回调里也会调：只往通道里放一个值，马上返回）
pub fn request(from_keyboard: bool) {
    if let Some(tx) = TX.get() {
        let _ = tx.send((from_keyboard, Instant::now()));
    }
}

#[cfg(windows)]
fn grab(app: &AppHandle, from_keyboard: bool) -> Selection {
    if from_keyboard {
        crate::selection::wait_modifiers_released();
    }
    crate::selection::get(app)
}

#[cfg(not(windows))]
fn grab(_app: &AppHandle, _from_keyboard: bool) -> Selection {
    Selection::default()
}

fn is_active(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL)
        .is_some_and(|w| w.is_visible().unwrap_or(false) && crate::is_foreground(&w.as_ref().window()))
}

/// 在鼠标处打开面板：选中了文字或文件 = 列出能处理它的功能，都没有 = 我的面板；feature = 直接进入某个功能
pub fn open(app: &AppHandle, sel: Selection, feature: Option<Hit>) {
    // 本机应用清单旧了就在后台重读，这次搜索先用旧的
    crate::apps::refresh_if_stale(app);
    let state = app.state::<AppState>();
    let (disabled, auto_run, saved, order) = {
        let s = state.settings.lock().unwrap();
        (s.disabled_plugins.clone(), s.auto_run, s.plugin_settings.clone(), s.text_order.clone())
    };
    let Selection { text, files } = sel;
    // 自动运行只对文字
    let (features, auto) = {
        let list = state.plugins.lock().unwrap();
        if files.is_empty() {
            let mut hits = plugins::match_text(&list, &disabled, &text);
            // 自动运行的按默认规则挑（认格式的优先），不跟用户拖的先后：把「翻译」拖到「查词典」前面，选中单词时自动显示的仍是词典
            let auto = if auto_run { plugins::pick_auto(&hits, &saved) } else { None };
            plugins::sort_text_hits(&mut hits, &order);
            (hits, auto)
        } else {
            (plugins::match_files(&list, &disabled), None)
        }
    };
    let files = files.into_iter().map(|path| PickedFile { name: file_name(&path).to_string(), path }).collect();
    if let Ok(p) = app.cursor_position() {
        *ANCHOR.lock().unwrap() = (p.x as i32, p.y as i32);
    }
    let payload = Open { text, files, features, auto, pins: pins(app), feature };
    // 先恢复内存再让网页干活
    memory::restore(app);
    let _ = app.emit_to(LABEL, "panel-open", payload);
}

/// 我的面板的图标：设置里固定的功能和本机应用，插件删了、停用了、应用卸载了的不显示；
/// 最多 MAX_PINS 个（以前固定得多的，多出来的留在设置里、不显示）
pub fn pins(app: &AppHandle) -> Vec<Hit> {
    let state = app.state::<AppState>();
    // 先取出来、放开设置锁：find_entry 自己要锁设置
    let pinned = state.settings.lock().unwrap().panel_pins.clone();
    pinned.iter().filter_map(|f| state.find_entry(&f.plugin, &f.code)).take(crate::settings::MAX_PINS).collect()
}

/// 网页排好版后调，大小是网页里的 CSS 像素（乘上显示比例才是逻辑像素）。show = 这次唤起第一次排版：放到鼠标旁，顺带显示并拿焦点；
/// center = 刚进入一个插件：放到这块屏幕工作区的正中；
/// 之后内容变了：左上角不动、只改大小，超出屏幕才往回挪；面板已经藏起来就不管（返回 false）
pub fn layout(app: &AppHandle, width: f64, height: f64, show: bool, center: bool, dark: bool) -> bool {
    let Some(win) = app.get_webview_window(LABEL) else {
        return false;
    };
    if !show && !win.is_visible().unwrap_or(false) {
        return false;
    }
    let now = if show { None } else { win.outer_position().ok().map(|p| (p.x, p.y)) };
    let (ax, ay) = *ANCHOR.lock().unwrap();
    let monitor = match now {
        Some(_) => win.current_monitor().ok().flatten(),
        None => app.monitor_from_point(ax as f64, ay as f64).ok().flatten(),
    };
    let scale = monitor.as_ref().map_or(1.0, |m| m.scale_factor());
    // 面板大小跟着显示比例变；离鼠标、离屏幕边的距离不变
    let px = scale * app.state::<AppState>().zoom();
    let size = ((width * px).round() as i32, (height * px).round() as i32);
    if let Some(m) = &monitor {
        let full = work_rect(m);
        let work = inset(full, (MARGIN * scale).round() as i32);
        let (x, y) = match now {
            _ if center => keep_inside(middle(size, full), size, work),
            Some(p) => keep_inside(p, size, work),
            None => place((ax, ay), size, work, (GAP * scale).round() as i32),
        };
        // 先挪再改大小：挪到缩放比例不同的屏幕上时，系统会按新比例改一次大小，之后再设成要的大小
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
    let _ = win.set_size(PhysicalSize::new(size.0.max(1) as u32, size.1.max(1) as u32));
    if show {
        let _ = win.show();
        crate::foreground::bring_to_front(&win);
        if let Some(t) = PRESSED.lock().unwrap().take() {
            crate::log!(Debug, "面板显示（按下后 {} 毫秒）", t.elapsed().as_millis());
        }
    }
    // 排在上面挪位置、改大小、显示之后（都在界面线程的同一个队列里）
    crate::shadow::place(app, px, dark);
    true
}

/// 插件弹出的系统对话框（helper.saveFile 的「另存为」）开着的个数：开着时面板失去焦点不收起（lib.rs 的 WindowEvent::Focused），
/// 不然一弹出对话框面板就藏起、插件跟着关掉
static DIALOGS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn dialog_open() -> bool {
    DIALOGS.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// 对话框开着的这段时间拿着它（hold_dialog），离开作用域（对话框关掉、出错）自动放掉
pub struct DialogOpen;

pub fn hold_dialog() -> DialogOpen {
    DIALOGS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    DialogOpen
}

impl Drop for DialogOpen {
    fn drop(&mut self) {
        DIALOGS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

pub fn hide(app: &AppHandle) {
    // 唤起时记下的原窗口作废（贴回文字的 pasteText 在藏面板之前已经取走了）
    #[cfg(windows)]
    crate::selection::take_source();
    if let Some(win) = app.get_webview_window(LABEL) {
        // 一次藏起会走到这里好几回（Esc 藏起后窗口失焦又来一次），只在真的从显示变成藏起时安排降内存
        let was_visible = win.is_visible().unwrap_or(false);
        let _ = win.hide();
        crate::shadow::hide(app);
        if was_visible {
            memory::lower_later(app);
        }
    }
    let _ = app.emit_to(LABEL, "panel-hidden", ());
}

/// 面板藏着时让它的 WebView2 少占内存：藏起 IDLE 这么久还没再唤起，就把内存目标设成「低」（WebView2 把用不到的内存让给系统，
/// 微软给「窗口不显示的程序」准备的接口 ICoreWebView2_19::MemoryUsageTargetLevel）；再唤起时先设回「正常」。
/// 不是一藏起就降：连着唤起几次时，每次都要把让出去的内存读回来，面板会慢。
/// 只管面板：设置窗口、插件独立窗口关掉就销毁，不用管。
#[cfg(windows)]
mod memory {
    use super::LABEL;
    use std::sync::Mutex;
    use std::time::Duration;
    use tauri::{AppHandle, Manager};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    const IDLE: Duration = Duration::from_secs(30);

    /// (第几次唤起, 现在是不是「低」)。放在一把锁里：「等够了要降」和「又唤起了要恢复」同时发生时不会降在唤起之后
    static STATE: Mutex<(u32, bool)> = Mutex::new((0, false));

    fn set(app: &AppHandle, level: COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL, when: impl Fn() -> bool + Send + 'static) {
        let Some(win) = app.get_webview_window(LABEL) else {
            return;
        };
        // WebView2 的接口要在界面线程调
        let _ = win.with_webview(move |w| {
            if !when() {
                return;
            }
            let r = unsafe {
                w.controller().CoreWebView2().and_then(|core| core.cast::<ICoreWebView2_19>()?.SetMemoryUsageTargetLevel(level))
            };
            match r {
                Ok(()) => crate::log!(Debug, "面板的内存目标设为 {}", level.0),
                // WebView2 太旧（没有这个接口）就照常用，只是省不了这部分内存
                Err(e) => crate::log!(Warn, "设置面板的内存目标失败：{e}"),
            }
        });
    }

    /// 面板藏起（或程序刚启动）时调：IDLE 之后还没再唤起就降。等的线程只睡觉，到点就退
    pub fn lower_later(app: &AppHandle) {
        let seq = STATE.lock().unwrap().0;
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(IDLE);
            set(&app, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, move || {
                let mut state = STATE.lock().unwrap();
                let idle = state.0 == seq && !state.1;
                state.1 |= idle;
                idle
            });
        });
    }

    /// 唤起时调：之前降过就恢复
    pub fn restore(app: &AppHandle) {
        let was_low = {
            let mut state = STATE.lock().unwrap();
            state.0 = state.0.wrapping_add(1);
            std::mem::replace(&mut state.1, false)
        };
        if was_low {
            set(app, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, || true);
        }
    }
}

#[cfg(not(windows))]
mod memory {
    pub fn lower_later(_app: &tauri::AppHandle) {}
    pub fn restore(_app: &tauri::AppHandle) {}
}

/// 插件独立窗口放在哪：面板所在屏幕的正中（和面板里进入插件一样）。size 是窗口的逻辑大小；面板不在了返回 None
pub fn centered(app: &AppHandle, size: (f64, f64)) -> Option<LogicalPosition<f64>> {
    let m = app.get_webview_window(LABEL)?.current_monitor().ok()??;
    let scale = m.scale_factor();
    let (x, y) = middle(((size.0 * scale).round() as i32, (size.1 * scale).round() as i32), work_rect(&m));
    Some(PhysicalPosition::new(x, y).to_logical(scale))
}

/// 屏幕的工作区（去掉任务栏），物理像素 (左, 上, 右, 下)
pub(crate) fn work_rect(m: &tauri::Monitor) -> (i32, i32, i32, i32) {
    let wa = m.work_area();
    (wa.position.x, wa.position.y, wa.position.x + wa.size.width as i32, wa.position.y + wa.size.height as i32)
}

/// 窗口放在工作区正中时的左上角
fn middle((w, h): (i32, i32), (left, top, right, bottom): (i32, i32, i32, i32)) -> (i32, i32) {
    (left + (right - left - w) / 2, top + (bottom - top - h) / 2)
}

/// 放在鼠标右下方，放不下就翻到左边 / 上边，还放不下就贴着工作区边缘。返回左上角（滚动模式的圆标也用）
pub(crate) fn place(anchor: (i32, i32), size: (i32, i32), work: (i32, i32, i32, i32), gap: i32) -> (i32, i32) {
    let ((ax, ay), (w, h), (_, _, right, bottom)) = (anchor, size, work);
    let x = if ax + gap + w <= right { ax + gap } else { ax - gap - w };
    let y = if ay + gap + h <= bottom { ay + gap } else { ay - gap - h };
    keep_inside((x, y), size, work)
}

/// 工作区四边各往里缩 m（窗口比缩完的还大时不缩，免得算出负的范围）
fn inset((left, top, right, bottom): (i32, i32, i32, i32), m: i32) -> (i32, i32, i32, i32) {
    if right - left <= 2 * m || bottom - top <= 2 * m {
        return (left, top, right, bottom);
    }
    (left + m, top + m, right - m, bottom - m)
}

/// 左上角挪到让整个窗口留在工作区里（放不下就贴左边 / 上边）
fn keep_inside((x, y): (i32, i32), (w, h): (i32, i32), (left, top, right, bottom): (i32, i32, i32, i32)) -> (i32, i32) {
    (x.min(right - w).max(left), y.min(bottom - h).max(top))
}

#[cfg(test)]
mod tests {
    use super::{file_name, inset, keep_inside, middle, place};

    const WORK: (i32, i32, i32, i32) = (0, 0, 1920, 1040);

    #[test]
    fn file_name_is_the_last_part_of_the_path() {
        assert_eq!(file_name(r"C:\资料\报告.docx"), "报告.docx");
        // 干扰数据：文件夹（结尾可能带 \）取的是文件夹名，不是空的
        assert_eq!(file_name(r"C:\资料\"), "资料");
        assert_eq!(file_name(r"\\server\share\a.txt"), "a.txt");
        // 盘符没有名字，用整个路径
        assert_eq!(file_name(r"D:\"), r"D:\");
    }

    #[test]
    fn panel_goes_bottom_right_of_cursor_and_flips_near_edges() {
        assert_eq!(place((100, 100), (400, 300), WORK, 12), (112, 112));
        // 干扰数据：右边差 1 像素放不下就翻到左边，正好放得下就不翻
        assert_eq!(place((1508, 100), (400, 300), WORK, 12), (1508 + 12, 112));
        assert_eq!(place((1509, 100), (400, 300), WORK, 12), (1509 - 12 - 400, 112));
        assert_eq!(place((100, 1000), (400, 300), WORK, 12), (112, 1000 - 12 - 300));
    }

    #[test]
    fn panel_stays_inside_work_area() {
        // 左右都放不下（窗口太宽、鼠标在中间）：贴左边
        assert_eq!(place((300, 100), (1800, 300), WORK, 12), (0, 112));
        // 比工作区还高：贴上边
        assert_eq!(place((100, 500), (400, 2000), WORK, 12), (112, 0));
        // 第二块屏（工作区不从 0 开始）
        assert_eq!(place((1930, 10), (400, 300), (1920, 0, 3840, 1040), 12), (1942, 22));
        assert_eq!(place((3830, 10), (400, 300), (1920, 0, 3840, 1040), 12), (3830 - 412, 22));
    }

    #[test]
    fn panel_keeps_a_margin_from_screen_edges() {
        let work = inset(WORK, 20);
        assert_eq!(work, (20, 20, 1900, 1020));
        // 靠右下角唤起、打开插件变大：停在离边 20 像素处，不紧贴着边
        assert_eq!(keep_inside((1500, 900), (680, 400), work), (1900 - 680, 1020 - 400));
        // 干扰数据：离边还远的不动
        assert_eq!(keep_inside((500, 300), (680, 400), work), (500, 300));
        // 工作区小到放不下两边的空：不缩
        assert_eq!(inset((0, 0, 35, 35), 20), (0, 0, 35, 35));
    }

    #[test]
    fn plugin_goes_to_the_middle_of_the_work_area() {
        assert_eq!(middle((680, 400), WORK), (620, 320));
        // 第二块屏、工作区不从 0 开始（任务栏在上边）
        assert_eq!(middle((680, 400), (1920, 40, 3840, 1080)), (2540, 360));
    }

    #[test]
    fn growing_panel_keeps_its_spot_unless_it_would_leave_the_screen() {
        assert_eq!(keep_inside((500, 300), (680, 400), WORK), (500, 300));
        // 干扰数据：差 1 像素超出右边、下边
        assert_eq!(keep_inside((1241, 300), (680, 400), WORK), (1240, 300));
        assert_eq!(keep_inside((500, 641), (680, 400), WORK), (500, 640));
        assert_eq!(keep_inside((-5, -5), (680, 400), WORK), (0, 0));
    }
}
