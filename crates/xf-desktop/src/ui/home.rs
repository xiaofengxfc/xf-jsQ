//! 首页：连接状态、实时速率、加速范围。

use super::{now_ms, truncate, Snapshot, XfApp};
use crate::engine::AccelTarget;
use crate::theme::*;
use eframe::egui;
use egui::{RichText, Vec2};

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    let connected = snapshot.map(|item| item.connected).unwrap_or(false);
    let node_count = snapshot.map(|item| item.nodes.len()).unwrap_or(0);
    let now = now_ms();
    let connected_since = snapshot.and_then(|item| item.connected_since).unwrap_or(0);
    let session_ms = xf_core::catalog::accel_uptime(connected, connected_since, now);
    let settled = snapshot.map(|item| item.usage_ms).unwrap_or(0);
    let total_ms = xf_core::catalog::total_accel_ms(settled, connected, connected_since, now);
    let net = snapshot
        .map(|item| item.net.clone())
        .filter(|item| !item.is_empty())
        .unwrap_or_else(|| "识别中…".to_string());
    let exit = snapshot.and_then(|item| item.selected.clone());
    let latency = exit.as_ref().and_then(|name| {
        snapshot.and_then(|item| {
            item.nodes
                .iter()
                .find(|row| &row.name == name)
                .and_then(|row| row.latency)
        })
    });

    // ---------------------------------------------------------------- 主卡片
    card(ui, 20.0, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    status_pill(ui, connected);
                    if connected {
                        ui.add_space(4.0);
                        let target = snapshot
                            .map(|item| item.target_label.clone())
                            .unwrap_or_else(|| "全局加速".to_string());
                        pill(ui, &target, PRIMARY, PRIMARY_SOFT);
                    }
                });
                ui.add_space(10.0);
                if connected {
                    let name = exit.clone().unwrap_or_else(|| "自动选择中".to_string());
                    ui.label(
                        RichText::new(truncate(&name, 34))
                            .size(19.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!(
                            "出口节点 · {}",
                            xf_core::catalog::format_latency(latency)
                        ))
                        .size(12.5)
                        .color(MUTED),
                    );
                } else {
                    ui.label(
                        RichText::new(if node_count == 0 {
                            "还没有导入订阅".to_string()
                        } else {
                            "点右侧按钮开始加速".to_string()
                        })
                        .size(19.0)
                        .strong()
                        .color(TEXT),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!("可用节点 {node_count} 个 · {net}"))
                            .size(12.5)
                            .color(MUTED),
                    );
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = app.op_busy.load(std::sync::atomic::Ordering::SeqCst);
                let label = if connected {
                    "停止加速"
                } else {
                    "开始加速"
                };
                let button =
                    egui::Button::new(RichText::new(label).size(14.0).color(egui::Color32::WHITE))
                        .fill(if connected {
                            DANGER
                        } else if busy {
                            egui::Color32::from_rgb(0xB4, 0xC6, 0xEC)
                        } else {
                            PRIMARY
                        })
                        .stroke(egui::Stroke::NONE)
                        .rounding(egui::Rounding::same(10.0))
                        .min_size(Vec2::new(112.0, 38.0));
                if ui.add_enabled(!busy, button).clicked() {
                    if connected {
                        app.disconnect();
                    } else {
                        app.connect(AccelTarget::Global);
                    }
                }
                ui.add_space(8.0);
                if ghost_button(ui, "测速", !busy && connected).clicked() {
                    app.measure();
                }
            });
        });
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 四个数字
    card(ui, 18.0, |ui| {
        let columns = 4;
        let width = (ui.available_width() - 12.0 * (columns as f32 - 1.0)) / columns as f32;
        ui.horizontal(|ui| {
            for (index, (value, label)) in [
                (
                    xf_core::catalog::format_duration(session_ms),
                    "本次已加速".to_string(),
                ),
                (
                    xf_core::catalog::format_total_duration(total_ms),
                    "累计加速".to_string(),
                ),
                (
                    rate(snapshot.map(|item| item.down_bps).unwrap_or(0)),
                    "下行".to_string(),
                ),
                (
                    rate(snapshot.map(|item| item.up_bps).unwrap_or(0)),
                    "上行".to_string(),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                if index > 0 {
                    ui.add_space(12.0);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(1.0, 38.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, egui::Rounding::ZERO, BORDER);
                    ui.add_space(12.0);
                }
                ui.allocate_ui_with_layout(
                    Vec2::new(width, 40.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.label(RichText::new(value).size(19.0).strong().color(TEXT));
                        ui.label(RichText::new(label).size(12.0).color(MUTED));
                    },
                );
            }
        });
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 加速范围
    card(ui, 18.0, |ui| {
        section_title(ui, "加速范围");
        ui.add_space(2.0);
        hint(
            ui,
            "全局加速让整台机器走代理；单游戏加速只放行那一款游戏的流量。",
        );
        ui.add_space(12.0);
        let scope_global = snapshot.map(|item| item.scope_global).unwrap_or(true);
        ui.horizontal(|ui| {
            for (global, title, detail) in [
                (true, "全局加速", "整机流量走节点，适合浏览器与商店"),
                (false, "单游戏加速", "只加速选中的游戏，其余直连"),
            ] {
                let active = connected && scope_global == global;
                let width = (ui.available_width() - 12.0) / 2.0;
                let response = egui::Frame::none()
                    .fill(if active { PRIMARY_SOFT } else { SURFACE_SOFT })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if active { PRIMARY } else { BORDER },
                    ))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(egui::Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.set_width(width - 30.0);
                        ui.label(RichText::new(title).size(14.0).strong().color(if active {
                            PRIMARY_DARK
                        } else {
                            TEXT
                        }));
                        ui.add_space(2.0);
                        ui.label(RichText::new(detail).size(12.0).color(MUTED));
                    })
                    .response;
                if response.interact(egui::Sense::click()).clicked() {
                    if global {
                        if !connected || !scope_global {
                            app.connect(AccelTarget::Global);
                        }
                    } else {
                        app.page = super::Page::Library;
                    }
                }
            }
        });
    });

    if node_count == 0 {
        ui.add_space(12.0);
        card(ui, 18.0, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("先导入订阅，才能加速")
                            .size(14.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.add_space(2.0);
                    hint(
                        ui,
                        "订阅里带着节点列表；导入一次之后每 5 分钟会自动重新测速。",
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "去导入订阅", true).clicked() {
                        app.page = super::Page::Subscriptions;
                    }
                });
            });
        });
    }
}

/// 字节速率：界面上只出现 B/s、KB/s、MB/s 三档，不显示小数。
fn rate(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let value = bytes as f64;
    if value >= MB {
        format!("{:.1} MB/s", value / MB)
    } else if value >= KB {
        format!("{:.0} KB/s", value / KB)
    } else {
        format!("{:.0} B/s", value)
    }
}
