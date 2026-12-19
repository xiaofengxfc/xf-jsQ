//! 首页：连接状态 + 两种加速模式（全局代理 / 规则代理）。

use super::{now_ms, truncate, Snapshot, XfApp};
use crate::engine::AccelTarget;
use crate::theme::*;
use eframe::egui;
use egui::{Color32, RichText, Vec2};

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    let connected = snapshot.map(|item| item.connected).unwrap_or(false);
    let ready = snapshot.is_some();
    let node_count = snapshot.map(|item| item.nodes.len()).unwrap_or(0);
    let now = now_ms();
    let connected_since = snapshot.and_then(|item| item.connected_since).unwrap_or(0);
    let session_ms = xf_core::format::accel_uptime(connected, connected_since, now);
    let settled = snapshot.map(|item| item.usage_ms).unwrap_or(0);
    let total_ms = xf_core::format::total_accel_ms(settled, connected, connected_since, now);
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
    let busy = app.busy();
    let rule_active = snapshot.map(|item| item.rule).unwrap_or(false);
    let global_active = connected && !rule_active;

    // ---------------------------------------------------------------- 状态卡
    card(ui, 20.0, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    status_pill(ui, connected);
                    if connected {
                        ui.add_space(4.0);
                        let target = snapshot
                            .map(|item| item.target_label.clone())
                            .unwrap_or_else(|| "全局代理".to_string());
                        pill(ui, &target, PRIMARY, PRIMARY_SOFT);
                    }
                });
                ui.add_space(10.0);
                if connected {
                    let name = exit.clone().unwrap_or_else(|| "自动选择中".to_string());
                    let name_limit = ((ui.available_width() - 130.0) / 20.0)
                        .floor()
                        .clamp(8.0, 34.0) as usize;
                    ui.label(bold(truncate(&name, name_limit), 20.0, TEXT));
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(format!(
                            "出口节点 · {} · {} · 活跃连接 {}",
                            xf_core::format::format_latency(latency),
                            net,
                            snapshot.map(|item| item.connections).unwrap_or(0)
                        ))
                        .size(12.5)
                        .color(MUTED),
                    );
                } else {
                    ui.label(bold(
                        if !ready {
                            "正在读取引擎状态…"
                        } else if busy {
                            "正在启动代理，请稍候…"
                        } else if node_count == 0 {
                            "还没有导入订阅"
                        } else {
                            "选一种代理模式即可开始"
                        },
                        19.0,
                        TEXT,
                    ));
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(if ready {
                            if busy {
                                "正在清理后台测速并拉起内核…".to_string()
                            } else {
                                format!("节点 {node_count} 个 · {net}")
                            }
                        } else {
                            "正在加载本地数据".to_string()
                        })
                        .size(12.5)
                        .color(MUTED),
                    );
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if connected {
                    let button = egui::Button::new(
                        RichText::new("停止代理")
                            .family(bold_family())
                            .size(13.5)
                            .color(DANGER),
                    )
                    .fill(SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER))
                    .rounding(egui::Rounding::same(9.0))
                    .min_size(Vec2::new(104.0, 36.0));
                    if ui.add_enabled(!busy, button).clicked() {
                        app.disconnect();
                    }
                }
            });
        });
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 模式选择
    card(ui, 20.0, |ui| {
        section_title(ui, "代理模式");
        ui.add_space(2.0);
        hint(
            ui,
            "点一下模式就开始代理；已连接时点另一种会切换并重建连接。",
        );
        ui.add_space(14.0);
        let width = (ui.available_width() - 12.0) / 2.0;
        ui.horizontal(|ui| {
            let global_card = mode_card(
                ui,
                width,
                "全局代理",
                "所有流量走节点",
                global_active,
                !busy && node_count > 0,
                "不做规则分流，所有流量交给节点",
            );
            ui.add_space(12.0);
            let rule_card = mode_card(
                ui,
                width,
                "规则代理",
                "国内站点直连，其余走节点",
                connected && rule_active,
                !busy && node_count > 0,
                "按国内域名清单与 GEOSITE/GeoIP 数据库直连国内站点，其余走节点",
            );
            // 点模式卡就直接建连：这里才是界面唯一的「开始加速」入口。
            if global_card.clicked() && !busy && node_count > 0 && !global_active {
                app.connect(AccelTarget::Global);
            }
            if rule_card.clicked() && !busy && node_count > 0 && !(connected && rule_active) {
                app.connect(AccelTarget::Rule);
            }
        });
        if node_count == 0 {
            ui.add_space(10.0);
            hint(ui, "先导入订阅：没有节点时两种模式都不可用。");
        }
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 四个数字
    card(ui, 18.0, |ui| {
        let inner = ui.available_width();
        // 最小窗口下四列放不下「29 小时 12 分钟」：折成 2×2，别让最后一列被裁掉。
        let columns = if inner < 640.0 { 2 } else { 4 };
        let gap = 16.0;
        let cell_width = ((inner - gap * (columns as f32 - 1.0)) / columns as f32).max(80.0);
        let items: [(String, &str); 4] = [
            (xf_core::format::format_duration(session_ms), "本次已代理"),
            (xf_core::format::format_total_duration(total_ms), "累计代理"),
            (
                rate(snapshot.map(|item| item.down_bps).unwrap_or(0)),
                "下行",
            ),
            (rate(snapshot.map(|item| item.up_bps).unwrap_or(0)), "上行"),
        ];
        let row_count = items.len().div_ceil(columns);
        for (row_index, chunk) in items.chunks(columns).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (index, (value, label)) in chunk.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(gap / 2.0);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(1.0_f32, 42.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, egui::Rounding::ZERO, BORDER);
                        ui.add_space(gap / 2.0);
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(cell_width, 44.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(cell_width);
                            ui.label(bold(value, 21.0, TEXT));
                            ui.add_space(2.0);
                            ui.label(RichText::new(*label).size(12.0).color(MUTED));
                        },
                    );
                }
            });
            if row_index + 1 < row_count {
                ui.add_space(12.0);
            }
        }
    });
}

/// 一张可点的模式卡：选中态用主色描边 + 浅蓝底。两张卡高度固定，并排时不参差。
fn mode_card(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    detail: &str,
    active: bool,
    enabled: bool,
    hover: &str,
) -> egui::Response {
    let fill = if active {
        PRIMARY_SOFT
    } else if enabled {
        SURFACE_SOFT
    } else {
        Color32::from_rgb(0xF7, 0xF8, 0xFB)
    };
    let stroke = if active { PRIMARY } else { BORDER };
    let response = egui::Frame::none()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, stroke))
        .rounding(egui::Rounding::same(12.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            // 卡片在水平布局里创建，内容要显式竖排，否则标题与说明会挤成一行。
            ui.vertical(|ui| {
                ui.set_width(width - 34.0);
                ui.set_min_height(60.0);
                ui.horizontal(|ui| {
                    ui.label(bold(title, 14.5, if active { PRIMARY_DARK } else { TEXT }));
                    if active {
                        ui.add_space(6.0);
                        pill(ui, "当前", PRIMARY_DARK, SURFACE);
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new(detail).size(12.0).color(MUTED));
            });
        })
        .response;
    response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hover)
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
