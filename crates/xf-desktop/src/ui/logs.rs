//! 日志页：程序日志与内核日志，可按错误过滤、复制。

use super::{LogSource, Snapshot, XfApp};
use crate::theme::*;
use eframe::egui;
use egui::RichText;

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    let page_height = ui.available_height();
    let page_top = ui.cursor().top();
    card(ui, 14.0, |ui| {
        ui.horizontal(|ui| {
            for (source, title) in [(LogSource::App, "程序日志"), (LogSource::Core, "内核日志")]
            {
                let active = app.log_source == source;
                let button = egui::Button::new(RichText::new(title).size(12.5).color(if active {
                    PRIMARY_DARK
                } else {
                    MUTED
                }))
                .fill(if active { PRIMARY_SOFT } else { SURFACE })
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    if active { PRIMARY } else { BORDER },
                ))
                .rounding(egui::Rounding::same(8.0))
                .min_size(egui::Vec2::new(0.0, 30.0));
                if ui.add(button).clicked() {
                    app.log_source = source;
                }
            }
            ui.add_space(8.0);
            toggle_chip(ui, "只看错误", &mut app.log_only_errors);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, "下载日志", true).clicked() {
                    app.download_logs();
                }
                ui.add_space(4.0);
                if ghost_button(ui, "复制全部", snapshot.is_some()).clicked() {
                    if let Some(snapshot) = snapshot {
                        let lines = if app.log_source == LogSource::App {
                            &snapshot.logs
                        } else {
                            &snapshot.core_logs
                        };
                        let text = lines
                            .iter()
                            .map(|(_, line)| line.clone())
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.output_mut(|output| output.copied_text = text);
                    }
                }
                ui.add_space(4.0);
                hint(
                    ui,
                    &format!(
                        "最近 {} 行",
                        snapshot
                            .map(|item| if app.log_source == LogSource::App {
                                item.logs.len()
                            } else {
                                item.core_logs.len()
                            })
                            .unwrap_or(0)
                    ),
                );
            });
        });
    });

    ui.add_space(12.0);

    let Some(snapshot) = snapshot else {
        card(ui, 20.0, |ui| empty_state(ui, "正在读取引擎状态…", ""));
        return;
    };
    let lines: Vec<(&String, &String)> = {
        let source = if app.log_source == LogSource::App {
            &snapshot.logs
        } else {
            &snapshot.core_logs
        };
        source
            .iter()
            .filter(|(level, _)| !app.log_only_errors || level == "error")
            .map(|(level, line)| (level, line))
            .collect()
    };

    card(ui, 12.0, |ui| {
        // 日志区高度＝视口高度减去上面已经用掉的部分，再扣掉卡片与浅底的内边距。
        let height = (page_height - (ui.cursor().top() - page_top) - 44.0).max(240.0);
        // 日志铺在浅底上：白底大卡片里全是等宽小字时，边界会糊在一起。
        egui::Frame::none()
            .fill(SURFACE_SOFT)
            .rounding(egui::Rounding::same(10.0))
            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(height)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if lines.is_empty() {
                            empty_state(ui, "暂时没有日志", "连接、测速、切换节点都会留下记录");
                        }
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (level, line) in lines {
                            let color = match level.as_str() {
                                "error" => DANGER,
                                "warn" | "warning" => WARN,
                                "switch" => PRIMARY,
                                _ => MUTED,
                            };
                            ui.label(RichText::new(line).size(11.5).monospace().color(color));
                        }
                    });
            });
    });
}
