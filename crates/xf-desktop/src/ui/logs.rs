//! 日志页：程序日志与内核日志，可按错误过滤、复制。

use super::{LogSource, Snapshot, XfApp};
use crate::theme::*;
use eframe::egui;
use egui::RichText;

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    card(ui, 16.0, |ui| {
        ui.horizontal(|ui| {
            for (source, title) in [(LogSource::App, "程序日志"), (LogSource::Core, "内核日志")]
            {
                let active = app.log_source == source;
                let button = egui::Button::new(RichText::new(title).size(12.5).color(if active {
                    PRIMARY_DARK
                } else {
                    MUTED
                }))
                .fill(if active { PRIMARY_SOFT } else { SURFACE_SOFT })
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    if active { PRIMARY } else { BORDER },
                ))
                .rounding(egui::Rounding::same(9.0));
                if ui.add(button).clicked() {
                    app.log_source = source;
                }
            }
            ui.add_space(10.0);
            let mut only_errors = app.log_only_errors;
            if ui
                .checkbox(&mut only_errors, RichText::new("只看错误").size(12.0))
                .changed()
            {
                app.log_only_errors = only_errors;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                hint(
                    ui,
                    &if app.log_source == LogSource::App {
                        format!(
                            "最近 {} 行",
                            snapshot.map(|item| item.logs.len()).unwrap_or(0)
                        )
                    } else {
                        format!(
                            "最近 {} 行",
                            snapshot.map(|item| item.core_logs.len()).unwrap_or(0)
                        )
                    },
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
        let height = ui.available_height().max(260.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(height)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if lines.is_empty() {
                    empty_state(ui, "暂时没有日志", "连接、测速、切换节点都会留下记录");
                }
                for (level, line) in lines {
                    let color = match level.as_str() {
                        "error" => DANGER,
                        "switch" => PRIMARY,
                        _ => MUTED,
                    };
                    ui.label(RichText::new(line).size(11.5).monospace().color(color));
                }
            });
    });
}
