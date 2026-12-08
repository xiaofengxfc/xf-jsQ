//! 屏幕工作区（去掉任务栏的那块）尺寸，单位是界面排版用的逻辑点。
//!
//! 界面的第一帧要靠它决定窗口多大。以前这里读 egui 的 `monitor_size` 再除一次缩放比：
//! 首帧拿到的是物理像素（2560×1600），再除 1.5 得到 1707 点，看起来没错，
//! 但某些后端首帧给的就是逻辑点，于是又除了一次，窗口被放大到屏幕外。
//! 直接问系统要工作区、自己按 DPI 换算，结果才稳定。

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};

/// 主屏工作区尺寸（逻辑点）。取不到时返回 None，调用方保留默认窗口大小。
pub fn work_area_points() -> Option<(f32, f32)> {
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rect as *mut RECT as *mut _, 0) };
    if ok == 0 {
        return None;
    }
    let width = (rect.right - rect.left) as f32;
    let height = (rect.bottom - rect.top) as f32;
    if width < 320.0 || height < 240.0 {
        return None;
    }
    // DPI 感知进程拿到的是物理像素：150% 缩放时 2560 宽要换算成 1707 点，
    // 否则按「屏幕尺寸的九成」算出来的窗口会比屏幕还大。
    let dpi = unsafe { GetDpiForSystem() } as f32;
    let scale = if dpi > 48.0 { dpi / 96.0 } else { 1.0 };
    Some((width / scale, height / scale))
}

#[cfg(test)]
mod tests {
    use super::work_area_points;

    /// 真实机器上要能取到一块像样的屏幕；取到物理像素没换算的话这个值会大得离谱。
    #[test]
    fn work_area_is_plausible() {
        let Some((width, height)) = work_area_points() else {
            return;
        };
        assert!(
            width >= 320.0 && height >= 240.0,
            "屏幕尺寸不合理: {width}x{height}"
        );
        assert!(
            width <= 10000.0 && height <= 10000.0,
            "像是没按 DPI 换算: {width}x{height}"
        );
    }
}
