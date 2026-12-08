//! 开发者自检：把每一页按真实渲染结果截成 PNG（`--capture <目录>`）。
//!
//! 界面是自绘的，样式改完只能看真图；这个模式逐帧切页、取 egui 自己截的
//! 视口截图落盘，和用户在窗口里看到的是同一份渲染结果。

use super::Page;
use std::path::{Path, PathBuf};

pub struct Capture {
    dir: PathBuf,
    pages: Vec<Page>,
    index: usize,
    requested: bool,
}

impl Capture {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            pages: Page::ALL.to_vec(),
            index: 0,
            requested: false,
        }
    }

    /// 帧首：这一帧该画哪一页；返回 None 表示正在等截图或已经截完。
    pub fn page(&mut self) -> Option<Page> {
        if self.requested {
            return None;
        }
        self.pages.get(self.index).copied()
    }

    /// 帧末：画面已经画好，请视口截一张。
    pub fn request(&mut self) {
        self.requested = true;
    }

    /// 收到截图：落盘，进入下一页。返回 true 表示全部截完。
    pub fn take(&mut self, image: &eframe::egui::ColorImage) -> bool {
        let name = format!("{}.png", file_stem(self.pages[self.index]));
        let path = self.dir.join(name);
        if let Err(error) = save_png(&path, image) {
            eprintln!("截图失败 {}: {error}", path.display());
        } else {
            println!(
                "截图 {} {}x{}",
                path.display(),
                image.width(),
                image.height()
            );
        }
        self.requested = false;
        self.index += 1;
        self.index >= self.pages.len()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

fn file_stem(page: Page) -> &'static str {
    match page {
        Page::Home => "home",
        Page::Library => "library",
        Page::Nodes => "nodes",
        Page::Subscriptions => "subscriptions",
        Page::Settings => "settings",
        Page::Logs => "logs",
    }
}

fn save_png(
    path: &Path,
    image: &eframe::egui::ColorImage,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        image.width() as u32,
        image.height() as u32,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let bytes: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_array())
        .collect();
    writer.write_image_data(&bytes)?;
    Ok(())
}
