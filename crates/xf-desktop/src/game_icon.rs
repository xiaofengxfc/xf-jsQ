//! 游戏库图标：读清单里的 `icon`（`/game-covers/xxx.jpg`），裁成方形并缓存成纹理。
//!
//! 封面是商店图（宽 230、长宽不固定），列表里要的是方形小图，所以按短边居中裁一刀再
//! 缩到目标像素；纹理按「路径 + 像素尺寸」缓存，分辨率变了（换屏 / 改 DPI）会重新生成。

use eframe::egui::{self, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 资源目录往上找几层：开发时 exe 在 `target/debug`，仓库根在上两层。
const ROOT_SEARCH_DEPTH: usize = 3;

#[derive(Default)]
pub struct GameIcons {
    roots: Vec<PathBuf>,
    textures: HashMap<String, Option<TextureHandle>>,
}

impl GameIcons {
    pub fn new() -> Self {
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            let mut dir = exe.parent().map(Path::to_path_buf);
            let mut depth = 0;
            while let Some(current) = dir {
                roots.push(current.join("public"));
                roots.push(current.join("resources").join("public"));
                if depth >= ROOT_SEARCH_DEPTH {
                    break;
                }
                dir = current.parent().map(Path::to_path_buf);
                depth += 1;
            }
        }
        // 仓库里直接跑（cargo run）时的兜底路径。
        roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("..\\..\\public"));
        Self {
            roots,
            textures: HashMap::new(),
        }
    }

    /// 取一枚方形图标纹理；清单没写图标或文件缺失时返回 None，由调用方退回首字母色块。
    pub fn texture(&mut self, ctx: &egui::Context, icon: &str, px: u32) -> Option<TextureHandle> {
        if icon.trim().is_empty() || px == 0 {
            return None;
        }
        let key = format!("{icon}@{px}");
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let loaded = load_texture(ctx, &self.roots, icon, px);
        self.textures.insert(key, loaded.clone());
        loaded
    }
}

fn load_texture(
    ctx: &egui::Context,
    roots: &[PathBuf],
    icon: &str,
    px: u32,
) -> Option<TextureHandle> {
    let relative = icon.trim_start_matches(['/', '\\']);
    let path = roots
        .iter()
        .map(|root| root.join(relative))
        .find(|candidate| candidate.is_file())?;
    let source = image::open(&path).ok()?.to_rgba8();
    let (width, height) = source.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let side = width.min(height);
    let square =
        image::imageops::crop_imm(&source, (width - side) / 2, (height - side) / 2, side, side)
            .to_image();
    let resized = image::imageops::resize(&square, px, px, image::imageops::FilterType::Lanczos3);
    let pixels =
        egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], resized.as_raw());
    Some(ctx.load_texture(
        format!("game-icon:{relative}@{px}"),
        pixels,
        TextureOptions::LINEAR,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 仓库里就有封面：解析路径 + 裁剪 + 缩放这条链路必须能跑通，
    /// 否则界面上永远只有首字母色块。
    #[test]
    fn loads_a_real_cover_from_the_repo() {
        let ctx = egui::Context::default();
        let mut icons = GameIcons::new();
        let texture = icons.texture(&ctx, "/game-covers/steam-107410.jpg", 64);
        assert!(texture.is_some(), "仓库里的封面应当能读出来");
        assert_eq!(texture.unwrap().size(), [64, 64], "图标必须是方形");
    }

    /// 没有封面的条目（清单里 icon 为空）不能报错，交给首字母色块兜底。
    #[test]
    fn missing_icon_is_none() {
        let ctx = egui::Context::default();
        let mut icons = GameIcons::new();
        assert!(icons.texture(&ctx, "", 32).is_none());
        assert!(icons
            .texture(&ctx, "/game-covers/not-a-real-file.jpg", 32)
            .is_none());
    }
}
