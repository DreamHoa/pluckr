//! 托盘图标的图：只用浅色版（不跟着任务栏深浅换：深色版在深色任务栏上不清楚），按屏幕缩放挑一张正好大小的（不交给 Windows 缩放，缩放会糊）。
//! 图由 tools/icons.mjs 从 src-tauri/icons/source/ 生成到 icons/tray/，编译时打进程序（改了图要让本文件重新编译）。

use tauri::image::Image;

/// 有哪几种大小（像素）：100%～300% 缩放下的托盘图标大小
const SIZES: [u32; 6] = [16, 20, 24, 32, 40, 48];

/// 某个大小的图
fn image(size: u32) -> Image<'static> {
    match size {
        16 => tauri::include_image!("icons/tray/16.png"),
        20 => tauri::include_image!("icons/tray/20.png"),
        24 => tauri::include_image!("icons/tray/24.png"),
        32 => tauri::include_image!("icons/tray/32.png"),
        40 => tauri::include_image!("icons/tray/40.png"),
        _ => tauri::include_image!("icons/tray/48.png"),
    }
}

/// 系统要的托盘图标大小 → 用哪一张：不小于它的最小一张，都比它小就用最大的
fn pick(want: u32) -> u32 {
    SIZES.into_iter().find(|&s| s >= want).unwrap_or(SIZES[SIZES.len() - 1])
}

/// 现在该用的图（建托盘时用）
pub fn current() -> Image<'static> {
    image(pick(wanted()))
}

#[cfg(windows)]
fn wanted() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    // SM_CXSMICON = 小图标的大小，托盘就用这个（100% 是 16，150% 是 24）
    unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32
}

#[cfg(not(windows))]
fn wanted() -> u32 {
    32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_smallest_size_not_below_the_wanted_one() {
        assert_eq!(pick(16), 16);
        assert_eq!(pick(18), 20);
        assert_eq!(pick(24), 24);
        assert_eq!(pick(30), 32);
        assert_eq!(pick(64), 48);
    }

    #[test]
    fn every_size_has_a_picture_of_that_size() {
        for s in SIZES {
            let img = image(s);
            assert_eq!((img.width(), img.height()), (s, s), "size={s}");
        }
    }
}
