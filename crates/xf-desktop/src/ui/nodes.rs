//! 节点页：搜索、测速、选择线路。

use super::{truncate, Snapshot, XfApp};
use crate::theme::*;
use eframe::egui;
use egui::RichText;

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    if !app.subs_loaded {
        app.reload_subs();
    }
    let page_height = ui.available_height();
    let page_top = ui.cursor().top();
    let Some(snapshot) = snapshot else {
        card(ui, 20.0, |ui| {
            empty_state(ui, "正在读取引擎状态…", "第一次启动需要几百毫秒")
        });
        return;
    };
    let busy = app.op_busy.load(std::sync::atomic::Ordering::SeqCst);
    let active_subscription = app
        .node_subscription
        .filter(|id| app.subs.iter().any(|sub| sub.id == *id))
        .or_else(|| app.subs.first().map(|sub| sub.id));
    app.node_subscription = active_subscription;
    let scoped: Vec<&super::NodeRow> = snapshot
        .nodes
        .iter()
        .filter(|row| {
            active_subscription
                .map(|id| row.subscription_id == id)
                .unwrap_or(true)
        })
        .collect();
    let items: Vec<xf_core::nodes::NodeSortItem> = scoped
        .iter()
        .map(|row| xf_core::nodes::NodeSortItem {
            name: row.name.clone(),
            kind: row.kind.clone(),
            server: row.server.clone(),
            latency: row.latency,
        })
        .collect();
    let order = xf_core::nodes::order_nodes(
        &items,
        &app.node_query,
        app.node_only_available,
        app.node_sort_latency,
        &app.favorite_nodes,
    );
    let rows: Vec<&super::NodeRow> = order
        .into_iter()
        .filter_map(|index| scoped.get(index).copied())
        .collect();

    if !app.subs.is_empty() {
        let options: Vec<(u32, String)> = app
            .subs
            .iter()
            .map(|sub| (sub.id, sub.name.clone()))
            .collect();
        let mut chosen = None;
        card(ui, 12.0, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(8.0, 8.0);
                subscription_label(ui);
                for (id, name) in &options {
                    let active = Some(*id) == active_subscription;
                    if subscription_chip(ui, name, active).clicked() {
                        chosen = Some(*id);
                    }
                }
            });
        });
        if let Some(id) = chosen {
            app.node_subscription = Some(id);
        }
        ui.add_space(12.0);
    }

    card(ui, 16.0, |ui| {
        let inner = ui.available_width();
        let count_text = format!(
            "{} 个节点 · {} 个可用",
            scoped.len(),
            scoped.iter().filter(|row| row.latency.is_some()).count()
        );
        let narrow = inner < 620.0;
        if narrow {
            // 窄窗口：搜索框单独一行，统计与按钮放下一行，计数不会被按钮挤掉。
            text_field(ui, &mut app.node_query, "搜索节点 / 类型 / 地址");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                hint(ui, &count_text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                    if snapshot.connected || snapshot.selected.is_some() {
                        ui.add_space(6.0);
                        if ghost_button(ui, "自动选择", !busy).clicked() {
                            app.choose_node(None);
                        }
                    }
                });
            });
        } else {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::Vec2::new(240.0, 34.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        text_field(ui, &mut app.node_query, "搜索节点 / 类型 / 地址");
                    },
                );
                ui.add_space(8.0);
                hint(ui, &count_text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                    if snapshot.connected || snapshot.selected.is_some() {
                        ui.add_space(6.0);
                        if ghost_button(ui, "自动选择", !busy).clicked() {
                            app.choose_node(None);
                        }
                    }
                });
            });
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            toggle_chip(ui, "延迟优先", &mut app.node_sort_latency);
            ui.add_space(6.0);
            toggle_chip(ui, "仅显示可用", &mut app.node_only_available);
            ui.add_space(8.0);
            hint(ui, "搜索匹配名称 / 类型 / 地址；收藏的节点固定在最前");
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
                    if active_subscription.is_some() && scoped.is_empty() {
                        empty_state(ui, "该订阅没有节点", "在顶部切换到其他订阅");
                    } else {
                        empty_state(ui, "没有匹配的节点", "换个关键词，或先导入订阅");
                    }
                }
                for row in rows {
                    let current = snapshot
                        .selected
                        .as_deref()
                        .map(|name| name == row.name)
                        .unwrap_or(false);
                    let favorite = app.favorite_nodes.iter().any(|name| name == &row.name);
                    let mut star_clicked = false;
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
                                    Some(value) if value.round() < 100.0 => (
                                        xf_core::format::format_latency(row.latency),
                                        SUCCESS,
                                        SUCCESS_SOFT,
                                    ),
                                    Some(value) if value.round() < 200.0 => (
                                        xf_core::format::format_latency(row.latency),
                                        WARN,
                                        WARN_SOFT,
                                    ),
                                    Some(_) => (
                                        xf_core::format::format_latency(row.latency),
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
                                        RichText::new(truncate(&row.name, 24))
                                            .size(13.0)
                                            .color(if current { PRIMARY_DARK } else { TEXT }),
                                    );
                                    ui.label(
                                        RichText::new(format!("{} · {}", row.kind, row.server))
                                            .size(11.5)
                                            .color(FAINT),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let star = ghost_button(
                                            ui,
                                            if favorite { "★" } else { "☆" },
                                            true,
                                        )
                                        .on_hover_text(if favorite {
                                            "取消收藏"
                                        } else {
                                            "收藏节点（固定在最前）"
                                        });
                                        if star.clicked() {
                                            star_clicked = true;
                                        }
                                        ui.add_space(4.0);
                                        if current {
                                            pill(
                                                ui,
                                                if snapshot.connected {
                                                    "当前线路"
                                                } else {
                                                    "已设偏好"
                                                },
                                                PRIMARY,
                                                SURFACE,
                                            );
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
                    if star_clicked {
                        app.toggle_favorite(&row.name);
                    } else if response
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

fn subscription_label(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(34.0, 32.0), egui::Sense::hover());
    let galley = ui.painter().layout_no_wrap(
        "订阅".to_string(),
        egui::FontId::new(13.0, bold_family()),
        TEXT,
    );
    ui.painter().galley(
        egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        TEXT,
    );
}

fn subscription_chip(ui: &mut egui::Ui, name: &str, active: bool) -> egui::Response {
    let name_color = if active { PRIMARY_DARK } else { MUTED };
    let name_font = egui::FontId::new(
        13.0,
        if active {
            bold_family()
        } else {
            egui::FontFamily::Proportional
        },
    );
    let name_galley = ui
        .painter()
        .layout_no_wrap(truncate(name, 20), name_font, name_color);
    let width = 12.0 + name_galley.size().x + 12.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, 32.0), egui::Sense::click());
    let (fill, border) = if active {
        (PRIMARY_SOFT, PRIMARY)
    } else if response.hovered() {
        (SURFACE_SOFT, egui::Color32::from_rgb(0xC9, 0xD3, 0xE6))
    } else {
        (SURFACE, BORDER)
    };
    ui.painter().rect(
        rect,
        egui::Rounding::same(11.0),
        fill,
        egui::Stroke::new(1.0_f32, border),
    );
    ui.painter().galley(
        egui::pos2(
            rect.left() + 12.0,
            rect.center().y - name_galley.size().y / 2.0,
        ),
        name_galley,
        name_color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
