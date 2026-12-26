//! 读 Windows 剪贴板的入口：打开剪贴板（被别的程序占着时稍等再试）、复制的文件列表，
//! 和手机互传要的「剪贴板里现在是什么」（`read`）。取选中的文字、贴回去、存下再放回剪贴板见 selection.rs。
//! - `read` 一次打开按 文件 → 文字 → 图片 读完：有的程序（Total Commander、VS Code）复制文件时还附带路径文字，
//!   文件优先手机才拿到文件；一次读完，中途不会被别的程序改掉。图片字节在打开时拷出来，关掉以后再编码，不让别的程序等。
//! - `exclusive`：本软件里几处动剪贴板的排队用的锁。划词（模拟复制、读完放回）、贴回（放进文字、粘贴、放回）整段拿着它，
//!   别处（插件的 readClipboard / copyText、复制文件路径、手机互传）读、写剪贴板也先拿它：写进去的文字不会被划词放回时盖掉、
//!   不会被当成选中的内容，也读不到划词临时放进去的。只读写文字的用 `read_text` / `write_text`，已经带锁。
//!   只在非界面线程上等它：拿着它的线程可能要界面线程应答，界面线程又等它就卡死了。
//!   例外：划词没等到内容、在后台接着盯的那一秒（selection.rs 的 watch_late）不拿着，真要放回时才拿。

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt;

static EXCLUSIVE: Mutex<()> = Mutex::new(());

/// 拿着的期间本软件别处不动剪贴板（见文件开头）
pub fn exclusive() -> MutexGuard<'static, ()> {
    EXCLUSIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// 读剪贴板里的文字。会等锁，别在界面线程调；已经拿着 exclusive 的不能调（会等自己）
pub fn read_text(app: &AppHandle) -> Result<String, String> {
    let _clipboard = exclusive();
    app.clipboard().read_text().map_err(|e| e.to_string())
}

/// 把文字放进剪贴板。要求同 read_text
pub fn write_text(app: &AppHandle, text: &str) -> Result<(), String> {
    let _clipboard = exclusive();
    app.clipboard().write_text(text).map_err(|e| e.to_string())
}

/// 读到的剪贴板
#[derive(Debug, Clone)]
// 开发机（Linux）上读不了剪贴板，只有测试造得出这些
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Clip {
    Empty,
    Text(String),
    /// 文件列表里的路径（文件夹、不存在的由用的人过滤）
    Files(Vec<PathBuf>),
    /// PNG 字节
    Image(Vec<u8>),
}

#[cfg(windows)]
pub use win::{copied_files, open_clipboard, read};

#[cfg(windows)]
mod win {
    use super::Clip;
    use std::path::PathBuf;
    use std::thread::sleep;
    use std::time::Duration;
    use windows::core::w;
    use windows::Win32::Foundation::{HGLOBAL, HWND};
    use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    /// 复制文件时剪贴板里的文件列表
    const CF_HDROP: u32 = 15;
    const CF_DIBV5: u32 = 17;
    use super::BMP_HEAD;

    /// 剪贴板被别的程序占着时稍等再试
    pub fn open_clipboard(owner: Option<HWND>) -> bool {
        (0..10).any(|_| {
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return true;
            }
            sleep(Duration::from_millis(10));
            false
        })
    }

    /// 剪贴板里的文件、文件夹的完整路径；剪贴板里不是文件就是空的
    pub fn copied_files() -> Vec<String> {
        if !open_clipboard(None) {
            return Vec::new();
        }
        let files = unsafe { hdrop() };
        let _ = unsafe { CloseClipboard() };
        files
    }

    /// 剪贴板里现在是什么：文件 → 文字 → 图片（见文件开头）
    pub fn read() -> Clip {
        enum Raw {
            Files(Vec<String>),
            Text(String),
            Png(Vec<u8>),
            Dib(Vec<u8>),
        }
        if !open_clipboard(None) {
            return Clip::Empty;
        }
        let raw = unsafe {
            let files = hdrop();
            if !files.is_empty() {
                Some(Raw::Files(files))
            } else if let Some(text) = bytes(CF_UNICODETEXT).map(|b| utf16(&b)).filter(|t| !t.is_empty()) {
                Some(Raw::Text(text))
            } else if let Some(png) = bytes(RegisterClipboardFormatW(w!("PNG"))) {
                // 注册格式「PNG」（浏览器、截图工具常带）原样用
                Some(Raw::Png(png))
            } else {
                // 前面留出 BMP 文件头的 14 字节，补头时不用再抄一份（4K 截图一份约 33 MB）
                bytes_at(CF_DIB, BMP_HEAD).or_else(|| bytes_at(CF_DIBV5, BMP_HEAD)).map(Raw::Dib)
            }
        };
        let _ = unsafe { CloseClipboard() };
        match raw {
            None => Clip::Empty,
            Some(Raw::Files(f)) => Clip::Files(f.into_iter().map(PathBuf::from).collect()),
            Some(Raw::Text(t)) => Clip::Text(t),
            Some(Raw::Png(png)) => Clip::Image(super::trim_png(png)),
            Some(Raw::Dib(bmp)) => match dib_to_png(bmp) {
                Ok(png) => Clip::Image(png),
                Err(e) => {
                    crate::log!(Warn, "剪贴板图片转 PNG 失败：{e}");
                    Clip::Empty
                }
            },
        }
    }

    /// 文件列表（剪贴板已打开时调）
    unsafe fn hdrop() -> Vec<String> {
        let mut files = Vec::new();
        unsafe {
            if let Ok(h) = GetClipboardData(CF_HDROP) {
                let drop = HDROP(h.0);
                // 序号传 0xFFFFFFFF = 问一共几个；缓冲区传空 = 问这一个路径多长（不含结尾的 0）
                for i in 0..DragQueryFileW(drop, u32::MAX, None) {
                    let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                    let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                    files.push(String::from_utf16_lossy(&buf[..n]));
                }
            }
        }
        files
    }

    /// 某个格式的原始字节（剪贴板已打开时调）；没有这个格式就是 None
    unsafe fn bytes(format: u32) -> Option<Vec<u8>> {
        unsafe { bytes_at(format, 0) }
    }

    /// 同 bytes，但前面先空出 offset 个字节
    unsafe fn bytes_at(format: u32, offset: usize) -> Option<Vec<u8>> {
        unsafe {
            let g = HGLOBAL(GetClipboardData(format).ok()?.0);
            let p = GlobalLock(g);
            if p.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(p as *const u8, GlobalSize(g));
            let mut v = Vec::with_capacity(offset + data.len());
            v.resize(offset, 0);
            v.extend_from_slice(data);
            let _ = GlobalUnlock(g);
            Some(v)
        }
    }

    /// CF_UNICODETEXT 的字节：UTF-16，到第一个 0 为止（内存块可能比文字长）
    fn utf16(bytes: &[u8]) -> String {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|&u| u != 0).collect();
        String::from_utf16_lossy(&units)
    }

    /// DIB 补上文件头成 .bmp 的样子，交给 WIC 解码，再编成 PNG（编码部分和应用图标共用，见 apps.rs 的 encode_png）。
    /// bmp 的前 BMP_HEAD 字节是空出来的文件头位置，后面是 DIB
    fn dib_to_png(mut bmp: Vec<u8>) -> Result<Vec<u8>, String> {
        let head = super::bmp_head(&bmp[BMP_HEAD..]).ok_or("DIB header")?;
        bmp[..BMP_HEAD].copy_from_slice(&head);
        let _com = crate::apps::Com::init();
        let e = |e: windows::core::Error| e.to_string();
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(e)?;
            let stream = wic.CreateStream().map_err(e)?;
            stream.InitializeFromMemory(&bmp).map_err(e)?;
            let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).map_err(e)?;
            let frame = decoder.GetFrame(0).map_err(e)?;
            // 32 位不带透明度的（BI_RGB）转成 BGRA 时透明度补满，不会变成全透明
            let src = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame).map_err(e)?;
            crate::apps::encode_png(&wic, &src).map_err(e)
        }
    }
}

/// 剪贴板里「PNG」格式的内存块可能比图片长（GlobalSize 向上取整），截到 IEND 块结束
#[cfg(any(windows, test))]
fn trim_png(mut bytes: Vec<u8>) -> Vec<u8> {
    if let Some(i) = bytes.windows(4).rposition(|w| w == b"IEND") {
        // IEND 后面还有 4 字节校验
        bytes.truncate((i + 8).min(bytes.len()));
    }
    bytes
}

/// BMP 文件头的长度
#[cfg(any(windows, test))]
const BMP_HEAD: usize = 14;

/// DIB（剪贴板里的位图，没有文件头）要补的 14 字节 BMP 文件头；头的大小、调色板、位域掩码都算进像素数据的起点。读不懂返回 None
#[cfg(any(windows, test))]
fn bmp_head(dib: &[u8]) -> Option<[u8; BMP_HEAD]> {
    let u32_at = |i: usize| dib.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let header = u32_at(0)? as usize;
    if header < 12 || header > dib.len() {
        return None;
    }
    let (bits, compression, used) = if header == 12 {
        (u16::from_le_bytes([*dib.get(10)?, *dib.get(11)?]) as u32, 0, 0)
    } else {
        (u16::from_le_bytes([*dib.get(14)?, *dib.get(15)?]) as u32, u32_at(16)?, u32_at(32)?)
    };
    let palette = (if bits <= 8 && used == 0 { 1u32 << bits } else { used }) as usize;
    let entry = if header == 12 { 3 } else { 4 };
    // 40 字节的头在 BI_BITFIELDS（3）/ BI_ALPHABITFIELDS（6）时，三个（四个）掩码接在头后面；更长的头自己带掩码
    let masks = if header == 40 && (compression == 3 || compression == 6) { if compression == 3 { 12 } else { 16 } } else { 0 };
    let offset = BMP_HEAD + header + masks + palette * entry;
    let mut out = [0u8; BMP_HEAD];
    out[..2].copy_from_slice(b"BM");
    out[2..6].copy_from_slice(&((BMP_HEAD + dib.len()) as u32).to_le_bytes());
    out[10..14].copy_from_slice(&(offset as u32).to_le_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_is_trimmed_after_iend_and_dib_gets_a_bmp_header() {
        let mut png = b"\x89PNG\r\n\x1a\n....IEND\xAE\x42\x60\x82".to_vec();
        let exact = png.len();
        png.extend_from_slice(&[0, 0, 0, 0, 0]);
        assert_eq!(trim_png(png).len(), exact);
        assert_eq!(trim_png(b"no end chunk".to_vec()), b"no end chunk");
        // 24 位、没有调色板的 BITMAPINFOHEADER：像素从 14 + 40 = 54 开始
        let mut dib = vec![0u8; 40 + 8];
        dib[0] = 40;
        dib[14] = 24;
        let head = bmp_head(&dib).unwrap();
        assert_eq!(&head[..2], b"BM");
        assert_eq!(u32::from_le_bytes(head[10..14].try_into().unwrap()), 54);
        assert_eq!(u32::from_le_bytes(head[2..6].try_into().unwrap()) as usize, 14 + dib.len(), "文件长度 = 头 + DIB");
        // 8 位、256 色调色板；BI_BITFIELDS 的 32 位（三个掩码接在 40 字节头后）
        let mut dib8 = vec![0u8; 40 + 1024];
        dib8[0] = 40;
        dib8[14] = 8;
        assert_eq!(u32::from_le_bytes(bmp_head(&dib8).unwrap()[10..14].try_into().unwrap()), 14 + 40 + 1024);
        let mut dib32 = vec![0u8; 40 + 12 + 4];
        dib32[0] = 40;
        dib32[14] = 32;
        dib32[16] = 3;
        assert_eq!(u32::from_le_bytes(bmp_head(&dib32).unwrap()[10..14].try_into().unwrap()), 14 + 40 + 12);
        assert!(bmp_head(&[1, 2]).is_none());
    }
}
