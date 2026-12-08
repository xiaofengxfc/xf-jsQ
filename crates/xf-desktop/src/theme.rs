//! 视觉底座：浅色主题的配色、字号、间距，以及界面里重复出现的几个小控件。
//!
//! 目标是「现代、简洁、干净」：白卡片浮在浅灰底上，只有一个主色（蓝），
//! 层级靠字号与灰度区分，线框只用来分隔而不做装饰。

use eframe::egui;
use egui::{
    Color32, FontFamily, FontId, FontSelection, Response, RichText, Rounding, Stroke, TextStyle,
    Ui, Vec2,
};

// ---------------------------------------------------------------- 配色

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
pub const MUTED: Color32 = Color32::from_rgb(0x66, 0x70, 0x85);
/// 更浅的说明文字。
pub const FAINT: Color32 = Color32::from_rgb(0x98, 0xA2, 0xB3);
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
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    widgets.noninteractive.rounding = Rounding::same(10.0);

    // 普通按钮 / 输入框。
    widgets.inactive.bg_fill = SURFACE;
    widgets.inactive.weak_bg_fill = SURFACE;
    widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    widgets.inactive.rounding = Rounding::same(10.0);
    widgets.inactive.expansion = 0.0;

    widgets.hovered.bg_fill = SURFACE_SOFT;
    widgets.hovered.weak_bg_fill = SURFACE_SOFT;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0xC9, 0xD3, 0xE6));
    widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    widgets.hovered.rounding = Rounding::same(10.0);
    widgets.hovered.expansion = 0.0;

    widgets.active.bg_fill = PRIMARY_SOFT;
    widgets.active.weak_bg_fill = PRIMARY_SOFT;
    widgets.active.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
    widgets.active.fg_stroke = Stroke::new(1.0_f32, PRIMARY_DARK);
    widgets.active.rounding = Rounding::same(10.0);
    widgets.active.expansion = 0.0;

    widgets.open.bg_fill = SURFACE;
    widgets.open.weak_bg_fill = SURFACE;
    widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER);
    widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT);
    widgets.open.rounding = Rounding::same(10.0);

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(14.0, 7.0);
    style.spacing.menu_margin = egui::Margin::same(8.0);
    style.spacing.window_margin = egui::Margin::same(16.0);
    style.spacing.indent = 18.0;
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = true;
    style.animation_time = 0.12;
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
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

/// 白底圆角卡片。内容自己排版，卡片只负责底色、描边与内边距。
pub fn card<R>(ui: &mut Ui, padding: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(14.0))
        .inner_margin(egui::Margin::same(padding))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// 卡片里的小标题。
pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(15.0).strong().color(TEXT));
}

/// 说明文字。
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(MUTED));
}

/// 药丸小标签：状态、范围、区域都用它。
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), fg);
    let size = Vec2::new(galley.size().x + 18.0, 22.0);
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
    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let size = Vec2::new(galley.size().x + 34.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(12.0), bg);
    let dot = rect.left_center() + Vec2::new(13.0, 0.0);
    ui.painter().circle_filled(dot, 3.5, fg);
    ui.painter().galley(
        rect.left_center() + Vec2::new(22.0, -galley.size().y / 2.0),
        galley,
        fg,
    );
    response
}

/// 主按钮（蓝底白字）。
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(text).size(14.0).color(Color32::WHITE))
        .fill(if enabled {
            PRIMARY
        } else {
            Color32::from_rgb(0xB4, 0xC6, 0xEC)
        })
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(10.0))
        .min_size(Vec2::new(0.0, 36.0));
    ui.add_enabled(enabled, button)
}

/// 次按钮（白底描边）。
pub fn ghost_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let button =
        egui::Button::new(
            RichText::new(text)
                .size(14.0)
                .color(if enabled { TEXT } else { FAINT }),
        )
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(10.0))
        .min_size(Vec2::new(0.0, 36.0));
    ui.add_enabled(enabled, button)
}

/// 危险操作按钮（浅红底）。
pub fn danger_button(ui: &mut Ui, text: &str) -> Response {
    let button = egui::Button::new(RichText::new(text).size(13.0).color(DANGER))
        .fill(DANGER_SOFT)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xFA, 0xC3, 0xBF)))
        .rounding(Rounding::same(9.0));
    ui.add(button)
}

/// 只有文字、没有边框的链接式按钮。
pub fn link_button(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let button = egui::Button::new(RichText::new(text).size(13.0).color(color))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(8.0));
    ui.add(button)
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
            rect.left_top() + Vec2::new(0.0, 9.0),
            Vec2::new(3.0, rect.height() - 18.0),
        );
        ui.painter().rect_filled(bar, Rounding::same(2.0), PRIMARY);
    }
    let color = if active { PRIMARY_DARK } else { MUTED };
    let font = FontId::new(14.0, FontFamily::Proportional);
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
    let font = FontId::new(size * 0.42, FontFamily::Proportional);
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

/// 一行「左侧标签 + 右侧值」，设置页与详情卡用。
pub fn kv_row(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(13.0).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).size(13.0).color(TEXT));
        });
    });
}

/// 输入框：统一高度与圆角。
pub fn text_field(ui: &mut Ui, value: &mut String, hint_text: &str) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(RichText::new(hint_text).size(13.0).color(FAINT))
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
        ui.label(RichText::new(title).size(14.0).color(MUTED));
        ui.add_space(4.0);
        ui.label(RichText::new(detail).size(12.5).color(FAINT));
    });
    ui.add_space(24.0);
}
