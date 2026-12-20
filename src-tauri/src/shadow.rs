//! 面板的投影：面板后面紧贴一个只画投影、鼠标直接穿过去的窗口。
//!
//! 为什么不在网页里画：CSS 投影要在窗口四周留透明边，Windows 把透明边也算面板窗口，贴着面板点一下不算「点了别处」，
//! 面板不收起，后面的程序也收不到这一下。系统自带的窗口阴影（Tauri 的 shadow）在 Windows 11 上把圆角固定成 8（面板是 16），
//! Windows 10 是直角。
//!
//! 做法：分层窗口（WS_EX_LAYERED + UpdateLayeredWindow，每个像素自带透明度），WS_EX_TRANSPARENT 让鼠标整个穿过去，
//! WS_EX_NOACTIVATE 不抢焦点，WS_EX_TOOLWINDOW 不进任务栏和 Alt+Tab；z 序紧贴在面板下面一层，跟着面板显示、挪动、改大小。
//! 面板藏起时销毁窗口（投影位图跟着还给系统），下次显示再建。Win32 调用都在界面线程：面板排版时用 run_on_main_thread 排进
//! Tauri 挪面板的同一个消息队列（排在挪、改大小之后），拖动时的 Moved 事件本来就在界面线程。
//! 只在大小、缩放、深浅变了时重画位图（几毫秒），只挪位置时不重画。
//!
//! 投影的值照 src/theme.css 的 --pk-shadow-window（改一处要改两处）。

use tauri::AppHandle;

/// 一层投影：CSS box-shadow 的 x、y 偏移和模糊半径（CSS 像素），颜色和不透明度
struct Layer {
    x: f32,
    y: f32,
    blur: f32,
    rgb: [f32; 3],
    alpha: f32,
}

/// 浅色：0 18px 44px rgba(15,35,80,.14), 0 2px 8px rgba(15,35,80,.06)
const LIGHT: &[Layer] = &[
    Layer { x: 0.0, y: 18.0, blur: 44.0, rgb: [15.0, 35.0, 80.0], alpha: 0.14 },
    Layer { x: 0.0, y: 2.0, blur: 8.0, rgb: [15.0, 35.0, 80.0], alpha: 0.06 },
];
/// 深色：0 24px 56px rgba(0,0,0,.5)
const DARK: &[Layer] = &[Layer { x: 0.0, y: 24.0, blur: 56.0, rgb: [0.0, 0.0, 0.0], alpha: 0.5 }];
/// 面板的圆角（CSS 像素，--pk-radius-lg）
const RADIUS: f32 = 16.0;

/// 画好的投影
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    /// 面板左上角在位图里的位置
    pub left: usize,
    pub top: usize,
    /// 自上而下一行行，每个像素 0xAARRGGBB、颜色已乘过透明度（UpdateLayeredWindow 要的格式）
    pub pixels: Vec<u32>,
}

/// 画投影：面板大小 w × h（物理像素），px = 一个 CSS 像素合几个物理像素（屏幕缩放 × 显示比例）。
/// 和浏览器画 box-shadow 一样：面板形状（圆角矩形）挪开偏移量，做标准差为模糊半径一半的高斯模糊；几层时写在前面的盖在上面
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn render(w: usize, h: usize, px: f32, dark: bool) -> Bitmap {
    let layers = if dark { DARK } else { LIGHT };
    // 每边留多宽：模糊半径以外剩不到 2.5%，乘上不透明度就看不见了
    let (mut l, mut t, mut r, mut b) = (0f32, 0f32, 0f32, 0f32);
    for s in layers {
        l = l.max(s.blur - s.x);
        r = r.max(s.blur + s.x);
        t = t.max(s.blur - s.y);
        b = b.max(s.blur + s.y);
    }
    let [l, t, r, b] = [l, t, r, b].map(|v| (v * px).ceil().max(0.0) as usize);
    let (width, height) = (w + l + r, h + t + b);
    // 每个像素：已乘透明度的 b、g、r 和透明度
    let mut acc = vec![[0f32; 4]; width * height];
    let mut mask = vec![0f32; width * height];
    let mut tmp = vec![0f32; width * height];
    for s in layers.iter().rev() {
        let (x0, y0) = (l as f32 + s.x * px, t as f32 + s.y * px);
        rounded_rect(&mut mask, width, x0, y0, w as f32, h as f32, RADIUS * px);
        gaussian(&mut mask, &mut tmp, width, height, s.blur * px / 2.0);
        for (a, m) in acc.iter_mut().zip(&mask) {
            let k = m.clamp(0.0, 1.0) * s.alpha;
            for (c, v) in a.iter_mut().take(3).enumerate() {
                *v = s.rgb[2 - c] / 255.0 * k + *v * (1.0 - k);
            }
            a[3] = k + a[3] * (1.0 - k);
        }
    }
    let q = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u32;
    let pixels = acc.iter().map(|a| q(a[3]) << 24 | q(a[2]) << 16 | q(a[1]) << 8 | q(a[0])).collect();
    Bitmap { width, height, left: l, top: t, pixels }
}

/// 圆角矩形盖住每个像素的多少（0～1，边上按距离抗锯齿）
fn rounded_rect(out: &mut [f32], width: usize, x0: f32, y0: f32, w: f32, h: f32, radius: f32) {
    let rad = radius.min(w / 2.0).min(h / 2.0);
    let (cx, cy) = (x0 + w / 2.0, y0 + h / 2.0);
    let (hx, hy) = (w / 2.0 - rad, h / 2.0 - rad);
    for (i, v) in out.iter_mut().enumerate() {
        let qx = ((i % width) as f32 + 0.5 - cx).abs() - hx;
        let qy = ((i / width) as f32 + 0.5 - cy).abs() - hy;
        let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
        *v = (0.5 - d).clamp(0.0, 1.0);
    }
}

/// 高斯模糊，用三次方框模糊近似（每次 O(像素数)，和模糊半径无关）；位图外面当 0。滚动模式的圆标（scroll.rs）也用
pub(crate) fn gaussian(buf: &mut [f32], tmp: &mut [f32], width: usize, height: usize, sigma: f32) {
    if sigma < 0.5 {
        return;
    }
    for size in boxes(sigma) {
        let r = (size - 1) / 2;
        box_pass(buf, tmp, height, width, width, 1, r); // 横着：每行一条线
        box_pass(tmp, buf, width, height, 1, width, r); // 竖着：每列一条线
    }
}

/// 三个方框的宽（奇数），叠起来的方差等于 sigma²（Kovesi 的「用方框近似高斯」）
fn boxes(sigma: f32) -> [usize; 3] {
    let n = 3.0;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i64;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wl = wl.max(1);
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0)).round() as i64;
    [0, 1, 2].map(|i| (if i < m { wl } else { wl + 2 }) as usize)
}

/// 沿一个方向做一次方框模糊：lines 条线，每条 len 个像素；line_step = 相邻两条线的起点差，step = 线上相邻像素的下标差
fn box_pass(src: &[f32], dst: &mut [f32], lines: usize, len: usize, line_step: usize, step: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let at = |k: usize| line * line_step + k * step;
        let mut sum: f32 = (0..=r.min(len - 1)).map(|k| src[at(k)]).sum();
        for k in 0..len {
            dst[at(k)] = sum * norm;
            if k + r + 1 < len {
                sum += src[at(k + r + 1)];
            }
            if k >= r {
                sum -= src[at(k - r)];
            }
        }
    }
}

/// 启动时调一次：关掉面板窗口的系统打开 / 关闭动画（DWMWA_TRANSITIONS_FORCEDISABLED）。
/// tao 给无边框窗口也带着标题栏样式，Windows 11 就给面板放淡入淡出；投影窗口没有动画，两边对不上（打开时投影先出来、关掉时投影先没）。
/// 关掉后唤起即出、收起即消失，和 PowerToys Run、Flow Launcher 一样（它们的窗口没有标题栏样式，系统本来就不放动画）
pub fn prepare(app: &AppHandle) {
    #[cfg(windows)]
    {
        use tauri::Manager;
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
        if let Some(hwnd) = app.get_webview_window(crate::panel::LABEL).and_then(|w| w.hwnd().ok()) {
            let off: i32 = 1;
            let r = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const i32 as _, 4) };
            if let Err(e) = r {
                crate::log!(Warn, "关掉面板的系统动画失败：{e}");
            }
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// 面板排好版、显示后调：按面板现在的位置大小摆好投影。px 见 render，dark = 面板此刻是深色
pub fn place(app: &AppHandle, px: f64, dark: bool) {
    #[cfg(windows)]
    {
        let app2 = app.clone();
        let _ = app.run_on_main_thread(move || win::place(&app2, Some((px as f32, dark))));
    }
    #[cfg(not(windows))]
    let _ = (app, px, dark);
}

/// 面板被拖动了（Moved 事件，已经在界面线程）：投影跟过去，不重画
pub fn follow(app: &AppHandle) {
    #[cfg(windows)]
    win::place(app, None);
    #[cfg(not(windows))]
    let _ = app;
}

/// 面板藏起：投影窗口跟着销毁
pub fn hide(app: &AppHandle) {
    #[cfg(windows)]
    {
        let _ = app.run_on_main_thread(win::destroy);
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(windows)]
pub(crate) mod win {
    use std::sync::Mutex;
    use tauri::{AppHandle, Manager};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, IsWindowVisible, RegisterClassW, SetWindowPos,
        UpdateLayeredWindow, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    struct Shadow {
        /// 投影窗口（HWND 不能跨线程放，存成整数；只在界面线程用）
        hwnd: isize,
        /// 现在这张位图是按什么画的：面板宽、高，px × 1000，深浅
        key: (i32, i32, u32, bool),
        /// 面板左上角在投影窗口里的位置
        left: i32,
        top: i32,
    }

    /// 投影窗口；None = 没建（面板藏着）
    static SHADOW: Mutex<Option<Shadow>> = Mutex::new(None);
    /// 最近一次排版给的 px 和深浅：拖动时跟过去用
    static STYLE: Mutex<(f32, bool)> = Mutex::new((1.0, false));

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    /// 摆好投影；style = None 只是挪位置（拖动），面板藏着就不管
    pub fn place(app: &AppHandle, style: Option<(f32, bool)>) {
        let Some(panel) = app.get_webview_window(crate::panel::LABEL).and_then(|w| w.hwnd().ok()) else {
            return;
        };
        let (px, dark) = match style {
            Some(s) => {
                *STYLE.lock().unwrap() = s;
                s
            }
            None => *STYLE.lock().unwrap(),
        };
        let mut rc = RECT::default();
        if !unsafe { IsWindowVisible(panel) }.as_bool() || unsafe { GetWindowRect(panel, &mut rc) }.is_err() {
            return;
        }
        let mut shadow = SHADOW.lock().unwrap();
        if style.is_none() && shadow.is_none() {
            return;
        }
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let key = (w, h, (px * 1000.0).round() as u32, dark);
        if shadow.as_ref().is_none_or(|s| s.key != key) {
            let hwnd = match shadow.as_ref() {
                Some(s) => HWND(s.hwnd as _),
                None => match create() {
                    Some(h) => h,
                    None => return,
                },
            };
            let bmp = super::render(w.max(1) as usize, h.max(1) as usize, px, dark);
            let (left, top) = (bmp.left as i32, bmp.top as i32);
            if let Err(e) = upload(hwnd, &bmp, POINT { x: rc.left - left, y: rc.top - top }) {
                crate::log!(Warn, "画面板投影失败：{e}");
            }
            *shadow = Some(Shadow { hwnd: hwnd.0 as isize, key, left, top });
        }
        let s = shadow.as_ref().unwrap();
        // 插到面板正下面一层（两个都是置顶窗口），顺带显示；不抢焦点
        let _ = unsafe {
            SetWindowPos(
                HWND(s.hwnd as _),
                Some(panel),
                rc.left - s.left,
                rc.top - s.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
    }

    pub fn destroy() {
        if let Some(s) = SHADOW.lock().unwrap().take() {
            let _ = unsafe { DestroyWindow(HWND(s.hwnd as _)) };
        }
    }

    fn create() -> Option<HWND> {
        layered(w!("pluckr-shadow"), "面板投影")
    }

    /// 建一个只显示位图的置顶窗口：鼠标穿得过去、不抢焦点、不进任务栏和 Alt+Tab（滚动模式的圆标也用）。
    /// 窗口属于调用它的线程，那个线程要跑消息循环。class 是窗口类名（e2e 按它找窗口），what 写日志用
    pub(crate) fn layered(class: PCWSTR, what: &str) -> Option<HWND> {
        let inst = unsafe { GetModuleHandleW(None) }.ok()?;
        // 同一个类第二次登记会失败，不影响用
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
        unsafe { RegisterClassW(&wc) };
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        match unsafe { CreateWindowExW(ex, class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None) } {
            Ok(h) => Some(h),
            Err(e) => {
                crate::log!(Warn, "建{what}窗口失败：{e}");
                None
            }
        }
    }

    /// 把位图交给分层窗口，同时挪到 at（UpdateLayeredWindow 会复制一份，交完自己这份就释放）
    pub(crate) fn upload(hwnd: HWND, bmp: &super::Bitmap, at: POINT) -> windows::core::Result<()> {
        let (w, h) = (bmp.width as i32, bmp.height as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // 负数 = 自上而下
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let dib = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            std::ptr::copy_nonoverlapping(bmp.pixels.as_ptr(), bits as *mut u32, bmp.pixels.len());
            let old = SelectObject(dc, dib.into());
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let r = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&at),
                Some(&SIZE { cx: w, cy: h }),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(dc);
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(b: &Bitmap, x: usize, y: usize) -> u32 {
        b.pixels[y * b.width + x] >> 24
    }

    #[test]
    fn margins_follow_offset_and_blur() {
        // 浅色：最宽的一层 y 偏移 18、模糊 44 → 上 26、下 62、左右 44
        let b = render(320, 200, 1.0, false);
        assert_eq!((b.left, b.top), (44, 26));
        assert_eq!((b.width, b.height), (320 + 88, 200 + 26 + 62));
        // 放大 1.5 倍（150% 屏幕）边跟着放大
        let b = render(480, 300, 1.5, false);
        assert_eq!((b.left, b.top), (66, 39));
    }

    #[test]
    fn shadow_falls_below_and_fades_out() {
        let b = render(320, 200, 1.0, false);
        let cx = b.left + 160;
        let below = alpha(&b, cx, b.top + 200 + 12);
        let above = alpha(&b, cx, b.top - 12);
        // 往下偏：面板下面比上面同样距离的地方深
        assert!(below > above, "下 {below}，上 {above}");
        assert!(below >= 8, "面板正下方要看得见：{below}");
        // 四角最外面基本透明
        for (x, y) in [(0, 0), (b.width - 1, 0), (0, b.height - 1), (b.width - 1, b.height - 1)] {
            assert!(alpha(&b, x, y) <= 1, "({x}, {y}) = {}", alpha(&b, x, y));
        }
        // 左右对称
        let y = b.top + 100;
        assert!(alpha(&b, b.left - 10, y).abs_diff(alpha(&b, b.left + 320 + 9, y)) <= 1);
    }

    #[test]
    fn dark_is_stronger_and_colors_are_premultiplied() {
        let light = render(320, 200, 1.0, false);
        let dark = render(320, 200, 1.0, true);
        let at = |b: &Bitmap| alpha(b, b.left + 160, b.top + 200 + 12);
        assert!(at(&dark) > at(&light));
        // 预乘：每个颜色分量不超过透明度
        for p in light.pixels.iter().chain(&dark.pixels) {
            let a = p >> 24;
            assert!((p >> 16 & 0xff) <= a && (p >> 8 & 0xff) <= a && (p & 0xff) <= a);
        }
    }

    #[test]
    fn boxes_match_sigma() {
        // 三个方框叠起来的方差 = Σ(w² - 1) / 12，要接近 sigma²
        for sigma in [2.0f32, 11.0, 22.0, 42.0] {
            let v: f32 = boxes(sigma).iter().map(|&w| ((w * w) as f32 - 1.0) / 12.0).sum();
            assert!((v.sqrt() - sigma).abs() < 0.6, "sigma {sigma}: {}", v.sqrt());
        }
    }
}
