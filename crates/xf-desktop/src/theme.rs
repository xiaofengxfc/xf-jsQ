//! 视觉底座：浅色主题的配色、字号、间距，以及界面里重复出现的几个小控件。
//!
//! 目标是「现代、简洁、干净」：白卡片浮在浅灰底上，只有一个主色（蓝），
//! 层级靠字号、字重与灰度区分，线框只用来分隔而不做装饰。
//!
//! 字重说明：egui 的 `RichText::strong()` 只把颜色加深，不会加粗。真正的粗体要另装
//! 一份粗体字体，再用 `bold()` / `bold_family()` 指定，所以标题、大数字都走这条路径。

use eframe::egui;
use egui::{
    Color32, FontFamily, FontId, FontSelection, Response, RichText, Rounding, Stroke, TextStyle,
    Ui, Vec2,
};

// ---------------------------------------------------------------- 配色

/// 控件描边色：滚动条把手取的就是这个色，所以它要浅——深色把手在浅色界面上很扎眼。
/// 文字颜色走 `override_text_color`，不受这里影响。
pub const WIDGET_FG: Color32 = Color32::from_rgb(0xB4, 0xBE, 0xCE);

/// 页面底色。
pub const BG: Color32 = Color32::from_rgb(0xF4, 0xF6, 0xFA);
/// 卡片/面板。
pub const SURFACE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 卡片里的次级底（输入框、选中行）。
pub const SURFACE_SOFT: Color32 = Color32::from_rgb(0xF7, 0xF9, 0xFC);
/// 分隔线 / 卡片描边。
pub const BORDER: Color32 = Color32::from_rgb(0xE4, 0xE8, 0xF2);
/// 主文字。
pub const TEXT: Color32 = Color32::from_rgb(0x10, 0x18, 0x28);
/// 次文字。
pub const MUTED: Color32 = Color32::from_rgb(0x5C, 0x66, 0x7A);
/// 更浅的说明文字。
pub const FAINT: Color32 = Color32::from_rgb(0x92, 0x9C, 0xAD);
/// 主色。
pub const PRIMARY: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
pub const PRIMARY_DARK: Color32 = Color32::from_rgb(0x1D, 0x4E, 0xD8);
pub const PRIMARY_SOFT: Color32 = Color32::from_rgb(0xEA, 0xF1, 0xFF);
pub const SUCCESS: Color32 = Color32::from_rgb(0x12, 0xB7, 0x6A);
pub const SUCCESS_SOFT: Color32 = Color32::from_rgb(0xE7, 0xF8, 0xEF);
pub const WARN: Color32 = Color32::from_rgb(0xF7, 0x90, 0x09);
pub const WARN_SOFT: Color32 = Color32::from_rgb(0xFF, 0xF4, 0xE5);
pub const DANGER: Color32 = Color32::from_rgb(0xF0, 0x44, 0x38);
pub const DANGER_SOFT: Color32 = Color32::from_rgb(0xFE, 0xEC, 0xEA);

/// 首字母色块的备选底色：改动它会影响整个列表的观感，选的是低饱和的常用品牌色。
pub const TILE_COLORS: [Color32; 8] = [
    Color32::from_rgb(0x3B, 0x82, 0xF6),
    Color32::from_rgb(0x8B, 0x5C, 0xF6),
    Color32::from_rgb(0xEC, 0x48, 0x99),
    Color32::from_rgb(0xF9, 0x73, 0x16),
    Color32::from_rgb(0x10, 0xB9, 0x81),
    Color32::from_rgb(0x0E, 0xA5, 0xE9),
    Color32::from_rgb(0x63, 0x66, 0xF1),
    Color32::from_rgb(0x84, 0xCC, 0x16),
];

/// 内容区最大宽度：窗口拉大后正文不要跟着拉成一整行长句。
pub const CONTENT_MAX_WIDTH: f32 = 1120.0;

// ---------------------------------------------------------------- 字体

const BOLD_FAMILY: &str = "xf-bold";

/// 粗体字族。用法：`RichText::new(..).family(bold_family())`，或直接 `bold()`。
pub fn bold_family() -> FontFamily {
    FontFamily::Name(BOLD_FAMILY.into())
}

/// 粗体文字：标题、大数字、关键值。
pub fn bold(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text.into())
        .family(bold_family())
        .size(size)
        .color(color)
}

/// 界面字体候选：(文件名, 字体集合内的序号)。雅黑是 Windows 的界面标准字，
/// 比黑体（simhei）细一档、拉丁字母也规整；等线是找不到雅黑时的后备。
const UI_FONTS: [(&str, u32); 3] = [("msyh.ttc", 0), ("Deng.ttf", 0), ("simhei.ttf", 0)];
const UI_BOLD_FONTS: [(&str, u32); 2] = [("msyhbd.ttc", 0), ("Dengb.ttf", 0)];

/// 字体所在目录：系统字体目录 + 当前用户装到「设置 → 字体」里的字体。
/// Windows 不一定装在 C:，所以先认 WINDIR，再退回默认路径。
fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(root) = std::env::var("WINDIR") {
        dirs.push(std::path::Path::new(&root).join("Fonts"));
    }
    dirs.push(std::path::PathBuf::from("C:\\Windows\\Fonts"));
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        dirs.push(std::path::Path::new(&local).join("Microsoft\\Windows\\Fonts"));
    }
    dirs
}

fn read_font(candidates: &[(&str, u32)]) -> Option<egui::FontData> {
    for dir in font_dirs() {
        for (name, index) in candidates {
            let Ok(bytes) = std::fs::read(dir.join(name)) else {
                continue;
            };
            let mut data = egui::FontData::from_owned(bytes);
            data.index = *index;
            return Some(data);
        }
    }
    None
}

/// 装中文字体并注册粗体字族。
///
/// 中文放在 Proportional 的最前面：中英混排时两段文字才会是同一套字重与基线。
/// Monospace 把中文放在最后当兜底，日志里的英文、数字仍走等宽的 Hack。
pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions(
        read_font(&UI_FONTS),
        read_font(&UI_BOLD_FONTS),
    ));
}

/// 字体表。粗体字族一定会被注册：界面上到处在用 `bold()`，
/// 少一个字体文件就让整个界面在开屏时崩掉是不划算的，缺字时退回普通字体。
fn font_definitions(
    regular: Option<egui::FontData>,
    bold: Option<egui::FontData>,
) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut bold_list = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    if let Some(regular) = regular {
        fonts.font_data.insert("cjk".to_owned(), regular);
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "cjk".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("cjk".to_owned());
        bold_list.insert(0, "cjk".to_owned());
        if let Some(bold) = bold {
            fonts.font_data.insert("cjk-bold".to_owned(), bold);
            bold_list.insert(0, "cjk-bold".to_owned());
        }
    }
    fonts.families.insert(bold_family(), bold_list);
    fonts
}

// ---------------------------------------------------------------- 主题

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::light();

    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = SURFACE_SOFT;
    visuals.faint_bg_color = SURFACE_SOFT;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = PRIMARY_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, PRIMARY);
    visuals.hyperlink_color = PRIMARY;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_rounding = Rounding::same(16.0);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 8.0),
        blur: 24.0,
        spread: 0.0,
        color: Color32::from_black_alpha(24),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 4.0),
        blur: 16.0,
        spread: 0.0,
        color: Color32::from_black_alpha(20),
    };
    visuals.menu_rounding = Rounding::same(12.0);

    let widgets = &mut visuals.widgets;
    // 静默控件：卡片里的说明文字、分隔用的线。
    widgets.noninteractive.bg_fill = SURFACE;
    widgets.noninteractive.weak_bg_fill = SURFACE;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, WIDGET_FG);
    widgets.noninteractive.rounding = Rounding::same(8.0);

    // 普通按钮 / 输入框。
    widgets.inactive.bg_fill = SURFACE;
    widgets.inactive.weak_bg_fill = SURFACE;
    widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    widgets.inactive.fg_stroke = Stroke::new(1.0_f32, WIDGET_FG);
    widgets.inactive.rounding = Rounding::same(8.0);
    widgets.inactive.expansion = 0.0;

    widgets.hovered.bg_fill = SURFACE_SOFT;
    widgets.hovered.weak_bg_fill = SURFACE_SOFT;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0xC9, 0xD3, 0xE6));
    widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x8C, 0x97, 0xAA));
    widgets.hovered.rounding = Rounding::same(8.0);
    widgets.hovered.expansion = 0.0;

    widgets.active.bg_fill = PRIMARY_SOFT;
    widgets.active.weak_bg_fill = PRIMARY_SOFT;
    widgets.active.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
    widgets.active.fg_stroke = Stroke::new(1.0_f32, PRIMARY_DARK);
    widgets.active.rounding = Rounding::same(8.0);
    widgets.active.expansion = 0.0;

    widgets.open.bg_fill = SURFACE;
    widgets.open.weak_bg_fill = SURFACE;
    widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER);
    widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT);
    widgets.open.rounding = Rounding::same(8.0);

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(14.0, 7.0);
    style.spacing.menu_margin = egui::Margin::same(8.0);
    style.spacing.window_margin = egui::Margin::same(16.0);
    style.spacing.indent = 18.0;
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.bar_inner_margin = 3.0;
    style.spacing.scroll.floating = true;
    style.spacing.icon_width = 16.0;
    style.animation_time = 0.12;
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(13.5, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(12.0, FontFamily::Monospace),
        ),
    ]
    .into();

    ctx.set_style(style);
}

/// 白底圆角卡片。内容自己排版，卡片只负责底色、描边、阴影与内边距。
pub fn card<R>(ui: &mut Ui, padding: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(14.0))
        .shadow(egui::epaint::Shadow {
            offset: Vec2::new(0.0, 1.0),
            blur: 3.0,
            spread: 0.0,
            color: Color32::from_black_alpha(12),
        })
        .inner_margin(egui::Margin::same(padding))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// 卡片里的小标题。
pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(bold(text, 14.5, TEXT));
}

/// 说明文字。
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(MUTED));
}

/// 药丸小标签：状态、范围、区域都用它。
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    pill_sized(ui, text, fg, bg, 0.0)
}

/// 定宽胶囊：给列表里的延迟这类需要上下对齐的列用。
pub fn pill_fixed(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, width: f32) -> Response {
    pill_sized(ui, text, fg, bg, width)
}

fn pill_sized(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, width: f32) -> Response {
    let font = FontId::new(11.5, bold_family());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), fg);
    let size = Vec2::new((galley.size().x + 20.0).max(width), 22.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(11.0), bg);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, fg);
    response
}

/// 带圆点半的状态标签，比纯文字更容易一眼看出连接与否。
pub fn status_pill(ui: &mut Ui, connected: bool) -> Response {
    let (fg, bg, text) = if connected {
        (SUCCESS, SUCCESS_SOFT, "代理中")
    } else {
        (MUTED, Color32::from_rgb(0xF0, 0xF2, 0xF7), "未代理")
    };
    let font = FontId::new(12.0, bold_family());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 36.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(12.0), bg);
    let dot = rect.left_center() + Vec2::new(14.0, 0.0);
    if connected {
        ui.painter().circle_filled(
            dot,
            6.0,
            Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 30),
        );
    }
    ui.painter().circle_filled(dot, 3.5, fg);
    ui.painter().galley(
        rect.left_center() + Vec2::new(23.0, -galley.size().y / 2.0),
        galley,
        fg,
    );
    response
}

/// 主按钮（蓝底白字）。
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let button = egui::Button::new(
        RichText::new(text)
            .family(bold_family())
            .size(13.5)
            .color(Color32::WHITE),
    )
    .fill(if enabled {
        PRIMARY
    } else {
        Color32::from_rgb(0xB4, 0xC6, 0xEC)
    })
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(9.0))
    .min_size(Vec2::new(0.0, 36.0));
    ui.add_enabled(enabled, button)
}

/// 次按钮（白底描边）。
pub fn ghost_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let button =
        egui::Button::new(
            RichText::new(text)
                .size(13.5)
                .color(if enabled { TEXT } else { FAINT }),
        )
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(9.0))
        .min_size(Vec2::new(0.0, 36.0));
    ui.add_enabled(enabled, button)
}

/// 危险操作按钮（浅红底）。
pub fn danger_button(ui: &mut Ui, text: &str) -> Response {
    let button = egui::Button::new(RichText::new(text).size(12.5).color(DANGER))
        .fill(DANGER_SOFT)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xFA, 0xC3, 0xBF)))
        .rounding(Rounding::same(8.0));
    ui.add(button)
}

/// 只有文字、没有边框的链接式按钮。
pub fn link_button(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let button = egui::Button::new(RichText::new(text).size(12.5).color(color))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(7.0));
    ui.add(button)
}

/// 开关式小胶囊：取代默认的复选框，跟界面里的按钮保持同一套形状。
pub fn toggle_chip(ui: &mut Ui, text: &str, on: &mut bool) -> Response {
    let active = *on;
    let label = RichText::new(text)
        .size(12.0)
        .color(if active { PRIMARY_DARK } else { MUTED });
    let button = egui::Button::new(label)
        .fill(if active { PRIMARY_SOFT } else { SURFACE_SOFT })
        .stroke(Stroke::new(1.0_f32, if active { PRIMARY } else { BORDER }))
        .rounding(Rounding::same(8.0))
        .min_size(Vec2::new(0.0, 26.0));
    let response = ui.add(button);
    if response.clicked() {
        *on = !*on;
    }
    response
}

/// 左侧导航项：选中项用浅蓝底 + 左侧竖条，不做边框。
pub fn nav_item(ui: &mut Ui, label: &str, active: bool, badge: Option<&str>) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), egui::Sense::click());
    let bg = if active {
        PRIMARY_SOFT
    } else if response.hovered() {
        Color32::from_rgb(0xF2, 0xF5, 0xFA)
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::same(10.0), bg);
    }
    if active {
        let bar = egui::Rect::from_min_size(
            rect.left_top() + Vec2::new(1.0, 10.0),
            Vec2::new(3.0, rect.height() - 20.0),
        );
        ui.painter().rect_filled(bar, Rounding::same(2.0), PRIMARY);
    }
    let color = if active { PRIMARY_DARK } else { MUTED };
    let font = FontId::new(
        13.5,
        if active {
            bold_family()
        } else {
            FontFamily::Proportional
        },
    );
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let pos = rect.left_center() + Vec2::new(16.0, -galley.size().y / 2.0);
    ui.painter().galley(pos, galley, color);
    // 右侧数量角标：节点/订阅这类列表一眼能看出有多少条。
    if let Some(text) = badge {
        let badge_font = FontId::new(11.0, FontFamily::Proportional);
        let badge_color = if active { PRIMARY_DARK } else { FAINT };
        let badge_galley = ui
            .painter()
            .layout_no_wrap(text.to_string(), badge_font, badge_color);
        let right = rect.right() - 14.0;
        ui.painter().galley(
            egui::Pos2::new(
                right - badge_galley.size().x,
                rect.center().y - badge_galley.size().y / 2.0,
            ),
            badge_galley,
            badge_color,
        );
    }
    response
}

/// 首字母色块：清单里没有图标文件，用它保持列表整齐。
pub fn letter_tile(ui: &mut Ui, name: &str, short: &str, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let letter = if short.trim().is_empty() {
        name.chars()
            .next()
            .map(|item| item.to_string())
            .unwrap_or_default()
    } else {
        short.trim().to_string()
    };
    let color = tile_color(name);
    ui.painter()
        .rect_filled(rect, Rounding::same(size * 0.28), color);
    // 顶部一层很淡的高光，避免大片纯色显得平板。
    ui.painter().rect_filled(
        egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), rect.height() * 0.5)),
        Rounding {
            nw: size * 0.28,
            ne: size * 0.28,
            sw: 0.0,
            se: 0.0,
        },
        Color32::from_white_alpha(18),
    );
    let font = FontId::new(size * 0.42, bold_family());
    let galley = ui.painter().layout_no_wrap(letter, font, Color32::WHITE);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    response
}

pub fn tile_color(seed: &str) -> Color32 {
    let mut hash: u32 = 2166136261;
    for byte in seed.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16777619);
    }
    TILE_COLORS[(hash % TILE_COLORS.len() as u32) as usize]
}

pub fn divider(ui: &mut Ui) {
    ui.add_space(6.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::ZERO, BORDER);
    ui.add_space(6.0);
}

/// 输入框：统一高度与圆角。
pub fn text_field(ui: &mut Ui, value: &mut String, hint_text: &str) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(RichText::new(hint_text).size(12.5).color(FAINT))
            .font(FontSelection::FontId(FontId::new(
                13.0,
                FontFamily::Proportional,
            )))
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10.0, 7.0)),
    )
    .on_hover_cursor(egui::CursorIcon::Text)
}

/// 空状态：一块安静的区域，说明「为什么这里是空的、下一步点哪」。
pub fn empty_state(ui: &mut Ui, title: &str, detail: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).size(13.5).color(MUTED));
        if !detail.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(detail).size(12.0).color(FAINT));
        }
    });
    ui.add_space(24.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 粗体字族必须始终存在：标题、大数字都走它，缺了就整屏崩。
    #[test]
    fn bold_family_is_always_registered() {
        let fonts = font_definitions(None, None);
        let family = fonts.families.get(&bold_family()).expect("粗体字族要注册");
        assert!(!family.is_empty());
    }

    /// 有中文字体时：正文以它开头，粗体字族里至少也有它兜底。
    #[test]
    fn cjk_font_leads_proportional() {
        let fonts = font_definitions(Some(egui::FontData::from_static(b"placeholder")), None);
        assert_eq!(fonts.families[&FontFamily::Proportional][0], "cjk");
        assert!(fonts.families[&bold_family()].contains(&"cjk".to_owned()));
    }

    /// 无头渲染一帧：字体表缺字族时 egui 会 panic，这条把开屏崩溃挡在测试里。
    #[test]
    fn renders_one_frame_with_bold_text() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        apply(&ctx);
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label(bold("代理", 21.0, TEXT));
                ui.label(RichText::new("日志 128 ms").monospace());
            });
        });
        assert!(!output.shapes.is_empty(), "应当画出文字");
    }
}
