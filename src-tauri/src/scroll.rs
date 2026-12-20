//! 滚动模式（鼠标滚轮坏了时代替滚轮）：按「系统 - 滚动模式」的快捷键进入，鼠标上下移动 = 滚轮滚动，
//! 左右移动 = 横向滚动；指针停在原地，右下方显示一个带上下箭头的小圆标（照 Chrome / Edge 的中键自动滚动）。
//! 再按一次快捷键、按 Esc、按任意鼠标键都退出；退出用的那一下点击不交给程序（同 Chrome）。
//!
//! 做法照 TrackballScroll（https://github.com/Seelge/TrackballScroll）：低级鼠标钩子吞掉移动（指针就不动），
//! 把移动的距离换成滚轮事件（SendInput）发出去，系统交给指针下面的窗口。和它的差别：它攒够 10 像素才按整格（120）发、
//! 每 100 毫秒发一批；这里每批移动立刻按小步发（和精确式触摸板一样），更顺。一批里横竖哪个动得多只滚哪个（同它的「优先轴」），
//! 上下滚时手抖不会带出横向滚动。
//!
//! 资源：只在滚动模式里有一个线程，装着鼠标钩子、临时登记的 Esc 热键和圆标窗口；退出时线程结束，三样都撤掉。平时什么都不装。
//! 圆标是分层窗口（同 shadow.rs），鼠标穿得过去、不抢焦点，不用网页。
//! 以管理员身份运行的窗口收不到普通权限程序模拟的滚轮（UIPI），和面板的限制一样。

// 画圆标、换算滚动量的函数只有 Windows 上的线程用（单元测试在哪都跑）
#![cfg_attr(not(windows), allow(dead_code))]

use crate::settings::ScrollSpeed;
use crate::shadow::{gaussian, Bitmap};

/// 自带插件 system 里这个功能的代码（builtin-plugins/system/plugin.json）
pub const CODE: &str = "scroll";

/// 鼠标移动十像素滚多少（滚轮一格 = 120）。浏览器一格滚约 100 像素，所以慢档 12 ≈ 页面和指针走得一样远（像触摸板，内容跟着手走），
/// 中档 2 倍、快档 4 倍（每像素 5 / 12 / 24 试过，连慢档都太快）
fn units_per_10px(speed: ScrollSpeed) -> i32 {
    match speed {
        ScrollSpeed::Slow => 12,
        ScrollSpeed::Medium => 24,
        ScrollSpeed::Fast => 48,
    }
}

/// 一批移动（dx、dy 像素，往右、往下为正）换成一次滚轮：(横向?, 滚动量)；不够一个单位的零头留在 rest（横、竖各一份，
/// 单位是十分之一）下次接着攒，没东西可发返回 None。鼠标往下 = 页面往下滚 = 滚轮往回转（负数）；往右 = 横向往右（正数）。
/// 横竖哪个动得多只滚哪个，另一个方向的零头清掉；一样多时按竖着
fn wheel_for(dx: i32, dy: i32, per_10px: i32, rest: &mut (i32, i32)) -> Option<(bool, i32)> {
    if dx == 0 && dy == 0 {
        return None;
    }
    let horizontal = dx.abs() > dy.abs();
    let (moved, kept, other) = if horizontal { (dx, &mut rest.0, &mut rest.1) } else { (-dy, &mut rest.1, &mut rest.0) };
    *other = 0;
    let total = moved * per_10px + *kept;
    let units = total / 10;
    *kept = total - units * 10;
    (units != 0).then_some((horizontal, units))
}

/// 圆标的样子：直径 26 的圆（CSS 像素，含 1 像素边），底色 --pk-bg、边 --pk-edge、
/// 投影 --pk-shadow-popup（0 6px 20px），中间 14 × 18 的框里上下两个三角（--pk-accent）和一个点（--pk-text-muted）。
/// 数值照 src/theme.css（改一处要改两处）
struct Palette {
    bg: [f32; 3],
    edge: [f32; 3],
    edge_alpha: f32,
    accent: [f32; 3],
    dot: [f32; 3],
}

const LIGHT: Palette = Palette {
    bg: [251.0, 252.0, 255.0],
    edge: [15.0, 35.0, 80.0],
    edge_alpha: 0.1,
    accent: [37.0, 99.0, 235.0],
    dot: [91.0, 107.0, 130.0],
};
const DARK: Palette = Palette {
    bg: [20.0, 27.0, 43.0],
    edge: [148.0, 180.0, 255.0],
    edge_alpha: 0.14,
    accent: [96.0, 165.0, 250.0],
    dot: [148.0, 163.0, 184.0],
};
const DIAMETER: f32 = 26.0;
const SHADOW_Y: f32 = 6.0;
const SHADOW_BLUR: f32 = 20.0;
const SHADOW_ALPHA: f32 = 0.16;
/// 圆标离指针多远（CSS 像素）：右下方，避开指针本身（Windows 的箭头约 13 × 21）
pub const GAP: f32 = 16.0;

/// 画圆标：px = 一个 CSS 像素合几个物理像素（屏幕缩放 × 显示比例）。left / top = 圆的外框左上角在位图里的位置
pub fn render(px: f32, dark: bool) -> Bitmap {
    let pal = if dark { &DARK } else { &LIGHT };
    let d = (DIAMETER * px).round() as usize;
    let margin = |v: f32| (v * px).ceil() as usize;
    let (left, top) = (margin(SHADOW_BLUR), margin(SHADOW_BLUR - SHADOW_Y));
    let (width, height) = (d + 2 * left, d + top + margin(SHADOW_BLUR + SHADOW_Y));
    let radius = d as f32 / 2.0;
    let (cx, cy) = (left as f32 + radius, top as f32 + radius);
    let mut acc = vec![[0f32; 4]; width * height];

    // 投影：圆往下挪 6，模糊（标准差 = 模糊半径的一半，同浏览器）
    let mut mask = coverage(width, height, |x, y| (x - cx).hypot(y - cy - SHADOW_Y * px) <= radius);
    let mut tmp = vec![0f32; width * height];
    gaussian(&mut mask, &mut tmp, width, height, SHADOW_BLUR * px / 2.0);
    paint(&mut acc, &mask, [0.0; 3], SHADOW_ALPHA);
    // 底、边
    paint(&mut acc, &coverage(width, height, |x, y| (x - cx).hypot(y - cy) <= radius), pal.bg, 1.0);
    let ring = coverage(width, height, |x, y| {
        let r = (x - cx).hypot(y - cy);
        r <= radius && r > radius - px
    });
    paint(&mut acc, &ring, pal.edge, pal.edge_alpha);
    // 三角和点：14 × 18 的框放在圆正中，坐标按设计稿的 SVG
    let at = |x: f32, y: f32| (cx + (x - 7.0) * px, cy + (y - 9.0) * px);
    let up = [at(7.0, 1.0), at(11.0, 6.0), at(3.0, 6.0)];
    let down = [at(7.0, 17.0), at(3.0, 12.0), at(11.0, 12.0)];
    let arrows = coverage(width, height, |x, y| in_triangle(up, x, y) || in_triangle(down, x, y));
    paint(&mut acc, &arrows, pal.accent, 1.0);
    let dot = coverage(width, height, |x, y| (x - cx).hypot(y - cy) <= 1.6 * px);
    paint(&mut acc, &dot, pal.dot, 1.0);

    let q = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u32;
    let pixels = acc.iter().map(|a| q(a[3]) << 24 | q(a[2]) << 16 | q(a[1]) << 8 | q(a[0])).collect();
    Bitmap { width, height, left, top, pixels }
}

/// 每个像素被形状盖住多少（0～1）：每像素取 4 × 4 个点，算落在形状里的比例（抗锯齿）
fn coverage(width: usize, height: usize, inside: impl Fn(f32, f32) -> bool) -> Vec<f32> {
    const N: usize = 4;
    (0..width * height)
        .map(|i| {
            let (px, py) = ((i % width) as f32, (i / width) as f32);
            let hits = (0..N * N)
                .filter(|k| inside(px + ((k % N) as f32 + 0.5) / N as f32, py + ((k / N) as f32 + 0.5) / N as f32))
                .count();
            hits as f32 / (N * N) as f32
        })
        .collect()
}

fn in_triangle([a, b, c]: [(f32, f32); 3], x: f32, y: f32) -> bool {
    let side = |(x1, y1): (f32, f32), (x2, y2): (f32, f32)| (x2 - x1) * (y - y1) - (y2 - y1) * (x - x1);
    let (s1, s2, s3) = (side(a, b), side(b, c), side(c, a));
    (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
}

/// 一层颜色盖到已画的上面（acc 是已乘过透明度的 b、g、r 和透明度，同 shadow::render）
fn paint(acc: &mut [[f32; 4]], cover: &[f32], rgb: [f32; 3], alpha: f32) {
    for (a, m) in acc.iter_mut().zip(cover) {
        let k = m * alpha;
        for (c, v) in a.iter_mut().take(3).enumerate() {
            *v = rgb[2 - c] / 255.0 * k + *v * (1.0 - k);
        }
        a[3] = k + a[3] * (1.0 - k);
    }
}

/// 进入 / 退出滚动模式（快捷键、面板里的「滚动模式」都走这里）
pub fn toggle(app: &tauri::AppHandle) {
    #[cfg(windows)]
    win::toggle(app);
    #[cfg(not(windows))]
    let _ = app;
}

/// 在滚动模式里就退出（按了本软件别的快捷键时）；why 写日志用
pub fn stop(why: &str) {
    #[cfg(windows)]
    win::stop(why);
    #[cfg(not(windows))]
    let _ = why;
}

#[cfg(windows)]
mod win {
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::Mutex;
    use std::thread::JoinHandle;
    use tauri::{AppHandle, Manager};
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_MOUSE, MOD_NOREPEAT, MOUSEEVENTF_HWHEEL,
        MOUSEEVENTF_WHEEL, MOUSEINPUT, VK_ESCAPE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, PeekMessageW, PostQuitMessage,
        PostThreadMessageW, SetWindowPos, SetWindowsHookExW, ShowWindow, UnhookWindowsHookEx, HC_ACTION, HWND_TOPMOST,
        MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WH_MOUSE_LL, WM_APP,
        WM_HOTKEY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONDOWN,
        WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
    };

    /// 钩子请线程把攒下的移动发出去
    const WM_FLUSH: u32 = WM_APP + 1;
    /// 钩子收到了鼠标键按下：藏起圆标，等松开
    const WM_CLICKED: u32 = WM_APP + 2;
    const ESC_ID: i32 = 1;

    /// 滚动模式的线程：(线程编号, 句柄)；None = 不在滚动模式
    static THREAD: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);
    // 下面这些给钩子回调用（回调里只做整数运算，不加锁）
    /// 在把移动换成滚动（按下鼠标键后到松开前是 false：移动照常放行，只等着吞掉那一下松开）
    static SCROLLING: AtomicBool = AtomicBool::new(false);
    /// 指针定在哪（物理像素）
    static ANCHOR_X: AtomicI32 = AtomicI32::new(0);
    static ANCHOR_Y: AtomicI32 = AtomicI32::new(0);
    /// 攒着还没发出去的移动（像素）
    static DX: AtomicI32 = AtomicI32::new(0);
    static DY: AtomicI32 = AtomicI32::new(0);
    /// 已经请线程发了、线程还没处理（一批只请一次，鼠标回报得再快也不会堆一串消息）
    static FLUSH_QUEUED: AtomicBool = AtomicBool::new(false);
    /// 退出用的那个键松开时的消息，要吞掉；0 = 没有
    static SWALLOW_UP: AtomicU32 = AtomicU32::new(0);

    pub fn toggle(app: &AppHandle) {
        if THREAD.lock().unwrap().is_some() {
            stop("又按了一次");
        } else {
            start(app);
        }
    }

    pub fn stop(why: &str) {
        // 先从锁里拿出来再等线程结束：线程退出时也要拿这把锁
        let Some((tid, handle)) = THREAD.lock().unwrap().take() else {
            return;
        };
        crate::log!(Info, "滚动模式：退出（{why}）");
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        let _ = handle.join();
    }

    fn start(app: &AppHandle) {
        let mut anchor = POINT::default();
        if unsafe { GetCursorPos(&mut anchor) }.is_err() {
            crate::log!(Warn, "滚动模式：取不到指针位置，不进入");
            return;
        }
        let state = app.state::<crate::AppState>();
        let speed = state.settings.lock().unwrap().scroll_speed;
        let units = super::units_per_10px(speed);
        let marker = marker(app, (anchor.x, anchor.y), state.zoom());
        ANCHOR_X.store(anchor.x, Relaxed);
        ANCHOR_Y.store(anchor.y, Relaxed);
        DX.store(0, Relaxed);
        DY.store(0, Relaxed);
        FLUSH_QUEUED.store(false, Relaxed);
        SWALLOW_UP.store(0, Relaxed);
        SCROLLING.store(true, Relaxed);
        let (ready_tx, ready_rx) = channel();
        let handle = std::thread::spawn(move || run(units, marker, ready_tx));
        match ready_rx.recv() {
            Ok(tid) => {
                *THREAD.lock().unwrap() = Some((tid, handle));
                crate::log!(Info, "滚动模式：进入（{speed:?}，每十像素 {units}）");
            }
            Err(_) => {
                SCROLLING.store(false, Relaxed);
                let _ = handle.join();
            }
        }
    }

    /// 画好圆标、算好位置：放在指针右下方，靠屏幕边时翻到另一边（和面板一样，panel::place）
    fn marker(app: &AppHandle, (x, y): (i32, i32), zoom: f64) -> Option<(super::Bitmap, POINT)> {
        let monitor = app.monitor_from_point(x as f64, y as f64).ok().flatten()?;
        let px = (monitor.scale_factor() * zoom) as f32;
        let dark = app.get_webview_window(crate::panel::LABEL).and_then(|w| w.theme().ok()) == Some(tauri::Theme::Dark);
        let bmp = super::render(px, dark);
        let d = (super::DIAMETER * px).round() as i32;
        let gap = (super::GAP * px).round() as i32;
        let (cx, cy) = crate::panel::place((x, y), (d, d), crate::panel::work_rect(&monitor), gap);
        let at = POINT { x: cx - bmp.left as i32, y: cy - bmp.top as i32 };
        Some((bmp, at))
    }

    /// 滚动模式的线程：装钩子、登记 Esc、显示圆标，跑消息循环到退出，再全部撤掉
    fn run(units: i32, marker: Option<(super::Bitmap, POINT)>, ready: Sender<u32>) {
        unsafe {
            let hook = match SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), None, 0) {
                Ok(h) => h,
                Err(e) => {
                    crate::log!(Error, "滚动模式：装鼠标钩子失败：{}", e.message());
                    return; // ready 丢掉，start 那边就知道没进成
                }
            };
            // 先建好消息队列，别处发来的退出消息才收得到
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let tid = GetCurrentThreadId();
            let esc = RegisterHotKey(None, ESC_ID, MOD_NOREPEAT, VK_ESCAPE.0 as u32).is_ok();
            if !esc {
                crate::log!(Warn, "滚动模式：Esc 被别的程序占着，只能再按一次快捷键或按鼠标键退出");
            }
            let window = marker.and_then(|(bmp, at)| show_marker(&bmp, at));
            let _ = ready.send(tid);
            let mut wheels = 0u32;
            let mut rest = (0, 0);
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                match msg.message {
                    WM_FLUSH => {
                        FLUSH_QUEUED.store(false, Relaxed);
                        if let Some((horizontal, delta)) = super::wheel_for(DX.swap(0, Relaxed), DY.swap(0, Relaxed), units, &mut rest) {
                            send_wheel(horizontal, delta);
                            wheels += 1;
                        }
                    }
                    WM_CLICKED => {
                        if let Some(h) = window {
                            let _ = ShowWindow(h, SW_HIDE);
                        }
                        crate::log!(Info, "滚动模式：退出（按了鼠标键）");
                    }
                    WM_HOTKEY if msg.wParam.0 == ESC_ID as usize => {
                        crate::log!(Info, "滚动模式：退出（Esc）");
                        break;
                    }
                    _ => {
                        DispatchMessageW(&msg);
                    }
                }
            }
            SCROLLING.store(false, Relaxed);
            let _ = UnhookWindowsHookEx(hook);
            if esc {
                let _ = UnregisterHotKey(None, ESC_ID);
            }
            if let Some(h) = window {
                let _ = DestroyWindow(h);
            }
            crate::log!(Info, "滚动模式：已撤掉钩子和圆标（这次发了 {wheels} 次滚轮）");
            // 自己退出的（Esc、鼠标键）要把自己从 THREAD 里拿掉；别处叫停的已经拿掉了
            let mut current = THREAD.lock().unwrap();
            if current.as_ref().is_some_and(|(t, _)| *t == tid) {
                *current = None;
            }
        }
    }

    fn show_marker(bmp: &super::Bitmap, at: POINT) -> Option<HWND> {
        let h = crate::shadow::win::layered(w!("pluckr-scroll"), "滚动模式圆标")?;
        if let Err(e) = crate::shadow::win::upload(h, bmp, at) {
            crate::log!(Warn, "画滚动模式圆标失败：{e}");
        }
        let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), at.x, at.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
        Some(h)
    }

    fn send_wheel(horizontal: bool, delta: i32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    mouseData: delta as u32,
                    dwFlags: if horizontal { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL },
                    ..Default::default()
                },
            },
        };
        unsafe {
            SendInput(&[input], size_of::<INPUT>() as i32);
        }
    }

    /// 钩子回调：系统每个鼠标事件都调，超时会被摘掉，所以只做整数运算和发线程消息（都在本线程，发完马上返回）
    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        unsafe {
            if code == HC_ACTION as i32 {
                let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                let msg = wparam.0 as u32;
                match msg {
                    // 吞掉移动，指针就停在原地；下一次移动的位置仍是「原地 + 这次的移动量」
                    WM_MOUSEMOVE if SCROLLING.load(Relaxed) => {
                        DX.fetch_add(info.pt.x - ANCHOR_X.load(Relaxed), Relaxed);
                        DY.fetch_add(info.pt.y - ANCHOR_Y.load(Relaxed), Relaxed);
                        if !FLUSH_QUEUED.swap(true, Relaxed) {
                            let _ = PostThreadMessageW(GetCurrentThreadId(), WM_FLUSH, WPARAM(0), LPARAM(0));
                        }
                        return LRESULT(1);
                    }
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN if SCROLLING.swap(false, Relaxed) => {
                        let up = match msg {
                            WM_LBUTTONDOWN => WM_LBUTTONUP,
                            WM_RBUTTONDOWN => WM_RBUTTONUP,
                            WM_MBUTTONDOWN => WM_MBUTTONUP,
                            _ => WM_XBUTTONUP,
                        };
                        SWALLOW_UP.store(up, Relaxed);
                        let _ = PostThreadMessageW(GetCurrentThreadId(), WM_CLICKED, WPARAM(0), LPARAM(0));
                        return LRESULT(1);
                    }
                    m if m == SWALLOW_UP.load(Relaxed) && m != 0 => {
                        SWALLOW_UP.store(0, Relaxed);
                        // 松开也吞掉之后才撤钩子，程序不会收到一个没有按下的松开
                        PostQuitMessage(0);
                        return LRESULT(1);
                    }
                    _ => {}
                }
            }
            CallNextHookEx(None, code, wparam, lparam)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_down_scrolls_down_and_bigger_axis_wins() {
        let k = units_per_10px(ScrollSpeed::Medium);
        let mut rest = (0, 0);
        // 往下 10 像素 = 滚轮往回转 24（负数）；往上相反
        assert_eq!(wheel_for(0, 10, k, &mut rest), Some((false, -24)));
        assert_eq!(wheel_for(0, -10, k, &mut rest), Some((false, 24)));
        // 往右 = 横向往右（正数）
        assert_eq!(wheel_for(5, 0, k, &mut rest), Some((true, 12)));
        // 干扰数据：上下为主、带一点横向抖动，只滚竖的；横的只多一点就滚横的
        assert_eq!(wheel_for(3, 4, k, &mut rest), Some((false, -9)));
        assert_eq!(wheel_for(-5, 4, k, &mut rest), Some((true, -12)));
        // 一样多按竖的；没动不发
        assert_eq!(wheel_for(4, -4, k, &mut rest), Some((false, 9)));
        assert_eq!(wheel_for(0, 0, k, &mut rest), None);
    }

    #[test]
    fn fractions_are_carried_not_lost() {
        let k = units_per_10px(ScrollSpeed::Slow);
        let mut rest = (0, 0);
        // 慢档每像素 1.2：一像素一像素地往下移 5 次，合起来正好 6，不多不少（零头没丢，也没每次都进位）
        let sent: i32 = (0..5).filter_map(|_| wheel_for(0, 1, k, &mut rest)).map(|(_, u)| u).sum();
        assert_eq!(sent, -6);
        assert_eq!(rest, (0, 0));
        // 不够一个单位不发，留着
        let k = 1;
        assert_eq!(wheel_for(0, 3, k, &mut rest), None);
        assert_eq!(wheel_for(0, 7, k, &mut rest), Some((false, -1)));
        // 换成横着滚：竖着的零头清掉，回来时从零攒
        assert_eq!(wheel_for(0, 5, k, &mut rest), None);
        assert_eq!(wheel_for(20, 0, k, &mut rest), Some((true, 2)));
        assert_eq!(rest.1, 0);
    }

    #[test]
    fn speeds_double_each_step_and_slow_follows_the_pointer() {
        let [s, m, f] = [ScrollSpeed::Slow, ScrollSpeed::Medium, ScrollSpeed::Fast].map(units_per_10px);
        assert_eq!((m, f), (2 * s, 4 * s));
        // 浏览器一格（120）滚约 100 像素：慢档移 100 像素滚约 100 像素
        assert_eq!(s * 10 * 100 / 120, 100);
    }

    fn pixel(b: &Bitmap, x: usize, y: usize) -> [u32; 4] {
        let p = b.pixels[y * b.width + x];
        [p >> 24, p >> 16 & 0xff, p >> 8 & 0xff, p & 0xff]
    }

    #[test]
    fn marker_layout_scales_with_px() {
        let b = render(1.0, false);
        assert_eq!((b.left, b.top), (20, 14));
        assert_eq!((b.width, b.height), (26 + 40, 26 + 14 + 26));
        let b = render(1.5, false);
        assert_eq!((b.left, b.top), (30, 21));
        assert_eq!(b.width, 39 + 60);
    }

    #[test]
    fn marker_draws_circle_arrows_and_dot() {
        for dark in [false, true] {
            let pal = if dark { &DARK } else { &LIGHT };
            let b = render(2.0, dark);
            let (cx, cy) = (b.left + 26, b.top + 26); // 圆心（直径 52）
            let rgb = |c: [f32; 3]| [255, c[0] as u32, c[1] as u32, c[2] as u32];
            // 圆里、箭头和点之外是底色
            assert_eq!(pixel(&b, cx + 16, cy), rgb(pal.bg), "dark={dark}");
            // 上箭头中间（设计稿坐标 (7, 4)）是强调色，中间的点是次要文字色
            assert_eq!(pixel(&b, cx, cy - 10), rgb(pal.accent), "dark={dark}");
            assert_eq!(pixel(&b, cx, cy), rgb(pal.dot), "dark={dark}");
            // 干扰数据：上箭头底边（设计稿 y = 6，第 cy - 6 行）和点的上沿（cy - 3.2）之间只差一两像素的那一行仍是底色
            assert_eq!(pixel(&b, cx, cy - 5), rgb(pal.bg), "dark={dark}");
            // 圆外：四角基本透明；正下方有投影（往下偏），正上方同样距离更淡
            assert!(pixel(&b, 0, 0)[0] <= 1);
            let below = pixel(&b, cx, b.top + 52 + 6)[0];
            let above = pixel(&b, cx, b.top - 6)[0];
            assert!(below > above && below > 0, "下 {below}，上 {above}");
        }
    }
}
