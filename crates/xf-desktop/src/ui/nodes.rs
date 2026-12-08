//! 节点页：搜索、测速、选择线路。

use super::{truncate, Snapshot, XfApp};
use crate::theme::*;
use eframe::egui;
use egui::RichText;

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    let page_height = ui.available_height();
    let page_top = ui.cursor().top();
    let Some(snapshot) = snapshot else {
        card(ui, 20.0, |ui| {
            empty_state(ui, "正在读取引擎状态…", "第一次启动需要几百毫秒")
        });
        return;
    };
    let busy = app.op_busy.load(std::sync::atomic::Ordering::SeqCst);
    let keyword = app.node_query.trim().to_lowercase();
    let rows: Vec<&super::NodeRow> = snapshot
        .nodes
        .iter()
        .filter(|row| {
            keyword.is_empty()
                || row.name.to_lowercase().contains(&keyword)
                || row.region.to_lowercase().contains(&keyword)
        })
        .collect();

    card(ui, 16.0, |ui| {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::Vec2::new(240.0, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    text_field(ui, &mut app.node_query, "搜索节点 / 区域");
                },
            );
            ui.add_space(8.0);
            let middle = (ui.available_width() - 196.0).max(60.0);
            ui.allocate_ui_with_layout(
                egui::Vec2::new(middle, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    hint(
                        ui,
                        &format!(
                            "{} 个节点 · {} 个可用",
                            snapshot.nodes.len(),
                            snapshot
                                .nodes
                                .iter()
                                .filter(|row| row.latency.is_some())
                                .count()
                        ),
                    );
                },
            );
            ui.allocate_ui_with_layout(
                egui::Vec2::new(188.0, 34.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let testing = snapshot.test_running;
                    let label = if testing {
                        format!("测速中 {}/{}", snapshot.tested, snapshot.total)
                    } else {
                        "全部测速".to_string()
                    };
                    if ghost_button(ui, &label, !busy && !testing && !snapshot.nodes.is_empty())
                        .clicked()
                    {
                        app.measure();
                    }
                    if snapshot.connected && ghost_button(ui, "自动选择", !busy).clicked() {
                        app.choose_node(None);
                    }
                },
            );
        });
        if !snapshot.connected {
            ui.add_space(6.0);
            hint(
                ui,
                "未连接时选中的线路会作为下次建连的偏好；连接后立刻切换。",
            );
        }
        if snapshot.test_running {
            ui.add_space(8.0);
            let fraction = if snapshot.total == 0 {
                0.0
            } else {
                snapshot.tested as f32 / snapshot.total as f32
            };
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(ui.available_width())
                    .desired_height(6.0)
                    .fill(PRIMARY)
                    .rounding(egui::Rounding::same(3.0)),
            );
        }
    });

    ui.add_space(12.0);

    card(ui, 10.0, |ui| {
        // 页面内容在 ScrollArea 里，`available_height()` 给的是整个视口，
        // 这里要的是「扣掉工具栏之后剩下的」，否则列表卡片会把整页顶出滚动条。
        let height = (page_height - (ui.cursor().top() - page_top) - 20.0).max(240.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if rows.is_empty() {
                    empty_state(ui, "没有匹配的节点", "换个关键词，或先导入订阅");
                }
                for row in rows {
                    let current = snapshot
                        .selected
                        .as_deref()
                        .map(|name| name == row.name)
                        .unwrap_or(false);
                    let response = egui::Frame::none()
                        .fill(if current {
                            PRIMARY_SOFT
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .rounding(egui::Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                // 定宽：延迟数字长短不一，不定宽整列就跟着抖。
                                // 测过但没通写「不可用」，没测过只写「--」——两者混在一起
                                // 会让人以为测速坏了。
                                let (label, fg, bg) = match row.latency {
                                    Some(value) if value < 100.0 => (
                                        xf_core::catalog::format_latency(row.latency),
                                        SUCCESS,
                                        SUCCESS_SOFT,
                                    ),
                                    Some(value) if value < 200.0 => (
                                        xf_core::catalog::format_latency(row.latency),
                                        WARN,
                                        WARN_SOFT,
                                    ),
                                    Some(_) => (
                                        xf_core::catalog::format_latency(row.latency),
                                        DANGER,
                                        DANGER_SOFT,
                                    ),
                                    None if row.tested => {
                                        ("不可用".to_string(), DANGER, DANGER_SOFT)
                                    }
                                    None => ("--".to_string(), FAINT, SURFACE_SOFT),
                                };
                                pill_fixed(ui, &label, fg, bg, 64.0);
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(
                                        RichText::new(truncate(&row.name, 42))
                                            .size(13.0)
                                            .color(if current { PRIMARY_DARK } else { TEXT }),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {} · {}",
                                            if row.region.is_empty() {
                                                "未知区域"
                                            } else {
                                                row.region.as_str()
                                            },
                                            row.kind,
                                            row.server
                                        ))
                                        .size(11.5)
                                        .color(FAINT),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if current {
                                            pill(ui, "当前线路", PRIMARY, PRIMARY_SOFT);
                                        } else if connected_hint(snapshot) {
                                            pill(ui, "切换", MUTED, SURFACE_SOFT);
                                        } else {
                                            pill(ui, "设为偏好", MUTED, SURFACE_SOFT);
                                        }
                                    },
                                );
                            });
                        })
                        .response;
                    if response
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                        && !current
                    {
                        app.choose_node(Some(row.name.clone()));
                    }
                }
            });
    });
}

fn connected_hint(snapshot: &Snapshot) -> bool {
    snapshot.connected
}
