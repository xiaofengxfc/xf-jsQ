//! 应用图标：`public/icon-192.png` 在编译期嵌进 exe。
//!
//! 窗口图标与托盘图标都从这里取。以前托盘是按 exe 路径去读 `public/icon-192.png`，
//! 装机目录里少了这一层就退回一块纯色方块，看起来就是"没有图标"；
//! 嵌进 exe 之后，图标不再依赖安装包里的文件布局。

use std::io::Cursor;
use std::sync::OnceLock;

use png::ColorType;

const ICON_PNG: &[u8] = include_bytes!("../../../public/icon-192.png");

struct Bitmap {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// 解出来的 RGBA 位图。同一份图被窗口和托盘各取一次，解码只做一次。
fn bitmap() -> Option<&'static Bitmap> {
    static CACHE: OnceLock<Option<Bitmap>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut reader = png::Decoder::new(Cursor::new(ICON_PNG)).read_info().ok()?;
            let mut buffer = vec![0_u8; reader.output_buffer_size()?];
            let info = reader.next_frame(&mut buffer).ok()?;
            buffer.truncate(info.buffer_size());
            let rgba = match info.color_type {
                ColorType::Rgba => buffer,
                // 托盘和窗口都要 RGBA；不带的格式在这里补齐，不引入额外解码依赖。
                ColorType::Rgb => buffer
                    .chunks_exact(3)
                    .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 0xff])
                    .collect(),
                _ => return None,
            };
            Some(Bitmap {
                width: info.width,
                height: info.height,
                rgba,
            })
        })
        .as_ref()
}

/// egui 窗口图标：任务栏与标题栏左上角显示的就是它。
pub fn window_icon() -> Option<eframe::egui::IconData> {
    let bitmap = bitmap()?;
    Some(eframe::egui::IconData {
        rgba: bitmap.rgba.clone(),
        width: bitmap.width,
        height: bitmap.height,
    })
}

/// 托盘图标：缩到 32×32 就够，系统还会按 DPI 再缩放。
pub fn tray_icon() -> Option<tray_icon::Icon> {
    let bitmap = bitmap()?;
    let target = 32_u32;
    let mut rgba = Vec::with_capacity((target * target * 4) as usize);
    for y in 0..target {
        for x in 0..target {
            let sx = (x * bitmap.width / target).min(bitmap.width.saturating_sub(1));
            let sy = (y * bitmap.height / target).min(bitmap.height.saturating_sub(1));
            let offset = ((sy * bitmap.width + sx) * 4) as usize;
            if offset + 4 <= bitmap.rgba.len() {
                rgba.extend_from_slice(&bitmap.rgba[offset..offset + 4]);
            } else {
                rgba.extend_from_slice(&[0x2f, 0x6b, 0xff, 0xff]);
            }
        }
    }
    tray_icon::Icon::from_rgba(rgba, target, target).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 图标必须是能解出像素的真 PNG：解不出来时窗口/托盘就会显示空白图标，
    /// 而这正是打包后用户看到的问题。
    #[test]
    fn embedded_icon_decodes() {
        let bitmap = bitmap().expect("public/icon-192.png 应能解码");
        assert_eq!(bitmap.width, bitmap.height, "图标应当是正方形");
        assert_eq!(
            bitmap.rgba.len() as u32,
            bitmap.width * bitmap.height * 4,
            "每个像素都要有 RGBA 四字节"
        );
        assert!(bitmap.rgba.chunks_exact(4).any(|pixel| pixel[3] > 0));
    }

    #[test]
    fn window_icon_matches_bitmap_size() {
        let icon = window_icon().expect("窗口图标应可用");
        assert_eq!(icon.width, 192);
        assert_eq!(icon.height, 192);
    }

    #[test]
    fn tray_icon_is_square_32() {
        assert!(tray_icon().is_some(), "托盘图标应能构造");
    }
}
