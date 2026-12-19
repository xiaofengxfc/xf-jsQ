//! 订阅页：导入、刷新、删除。

use super::{interval_label, truncate, XfApp};
use crate::theme::*;
use eframe::egui;
use egui::{Color32, RichText};

struct SubscriptionRow {
    id: u32,
    name: String,
    url: String,
    format: String,
    imported_at: String,
    count: usize,
    quota_lines: Vec<String>,
}

pub fn show(app: &mut XfApp, ui: &mut egui::Ui) {
    if !app.subs_loaded {
        app.reload_subs();
    }
    let busy = app.sub_busy.load(std::sync::atomic::Ordering::SeqCst);

    card(ui, 18.0, |ui| {
        section_title(ui, "导入订阅");
        ui.add_space(4.0);
        hint(
            ui,
            "粘贴机场提供的订阅链接即可。Clash YAML 与 Base64 节点列表都认，导入后立刻可用。",
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 110.0).max(200.0);
            ui.allocate_ui_with_layout(
                egui::Vec2::new(width, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    text_field(
                        ui,
                        &mut app.sub_url,
                        "https://example.com/api/v1/client/subscribe?token=…",
                    );
                },
            );
            ui.add_space(6.0);
            let label = if busy { "处理中…" } else { "导入" };
            if primary_button(ui, label, !busy && !app.sub_url.trim().is_empty()).clicked() {
                app.import_subscription();
            }
        });
        if let Some((message, error)) = &app.sub_message {
            ui.add_space(8.0);
            ui.label(
                RichText::new(message)
                    .size(12.5)
                    .color(if *error { DANGER } else { MUTED }),
            );
        }
    });

    ui.add_space(12.0);

    card(ui, 16.0, |ui| {
        ui.horizontal(|ui| {
            section_title(ui, "自动更新订阅");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                hint(
                    ui,
                    &if app.auto_update_subscription {
                        format!(
                            "每 {}自动检查并刷新",
                            interval_label(app.subscription_update_interval)
                        )
                    } else {
                        "已关闭".to_string()
                    },
                );
            });
        });
        ui.add_space(4.0);
        hint(
            ui,
            "到点自动刷新所有订阅；节点没有变化时只更新流量与到期信息，不打断当前连接。",
        );
        ui.add_space(10.0);
        let mut enabled = app.auto_update_subscription;
        if toggle_chip(ui, "自动更新", &mut enabled).clicked() {
            app.set_auto_subscription_update(enabled, app.subscription_update_interval);
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::new(8.0, 8.0);
            ui.label(RichText::new("更新间隔").size(12.0).color(MUTED));
            for minutes in [30u64, 60, 360, 720, 1440] {
                let mut active = app.subscription_update_interval == minutes;
                if toggle_chip(ui, &interval_label(minutes), &mut active).clicked() {
                    app.set_auto_subscription_update(app.auto_update_subscription, minutes);
                }
            }
        });
    });

    ui.add_space(12.0);

    card(ui, 16.0, |ui| {
        ui.horizontal(|ui| {
            section_title(ui, "已导入");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                hint(
                    ui,
                    &format!(
                        "{} 条订阅 · {} 个节点",
                        app.subs.len(),
                        app.subs
                            .iter()
                            .map(|entry| entry.nodes.len())
                            .sum::<usize>()
                    ),
                );
            });
        });
        ui.add_space(10.0);
        if app.subs.is_empty() {
            empty_state(
                ui,
                "还没有订阅",
                "在上面粘贴链接导入一条，节点会出现在「节点」页",
            );
            return;
        }
        let entries: Vec<SubscriptionRow> = app
            .subs
            .iter()
            .map(|entry| SubscriptionRow {
                id: entry.id,
                name: entry.name.clone(),
                url: entry.url.clone(),
                format: entry.format.clone(),
                imported_at: entry.imported_at.clone(),
                count: entry.nodes.len(),
                quota_lines: xf_core::format::quota_lines(&entry.quota),
            })
            .collect();
        for SubscriptionRow {
            id,
            name,
            url,
            format,
            imported_at,
            count,
            quota_lines,
        } in entries
        {
            egui::Frame::none()
                .fill(SURFACE_SOFT)
                .rounding(egui::Rounding::same(12.0))
                .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(bold(truncate(&name, 22), 14.0, TEXT));
                                pill(
                                    ui,
                                    &if format.is_empty() {
                                        "订阅".to_string()
                                    } else {
                                        format.clone()
                                    },
                                    MUTED,
                                    Color32::WHITE,
                                );
                                pill(ui, &format!("{count} 节点"), PRIMARY, PRIMARY_SOFT);
                            });
                            ui.add_space(3.0);
                            ui.label(RichText::new(truncate(&url, 64)).size(11.5).color(FAINT));
                            for line in &quota_lines {
                                ui.label(RichText::new(line.clone()).size(12.0).color(MUTED));
                            }
                            if !imported_at.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "导入于 {}",
                                        xf_core::format::format_import_time(&imported_at)
                                    ))
                                    .size(11.0)
                                    .color(FAINT),
                                );
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if danger_button(ui, "删除", !busy).clicked() {
                                app.remove_subscription(id, name.clone());
                            }
                            ui.add_space(6.0);
                            if ghost_button(ui, "改名", !busy).clicked() {
                                app.sub_rename_id = Some(id);
                                app.sub_rename_input = name.clone();
                            }
                            ui.add_space(6.0);
                            if ghost_button(ui, "刷新", !busy).clicked() {
                                app.refresh_subscription(id);
                            }
                        });
                    });
                    if app.sub_rename_id == Some(id) {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let width = (ui.available_width() - 200.0).max(160.0);
                            ui.allocate_ui_with_layout(
                                egui::Vec2::new(width, 34.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    text_field(ui, &mut app.sub_rename_input, "订阅名称");
                                },
                            );
                            ui.add_space(6.0);
                            if primary_button(ui, "保存名称", true).clicked() {
                                app.rename_subscription(id);
                            }
                            ui.add_space(6.0);
                            if ghost_button(ui, "取消", true).clicked() {
                                app.sub_rename_id = None;
                                app.sub_rename_input.clear();
                            }
                        });
                    }
                });
            ui.add_space(8.0);
        }
    });

    if !app.subs.is_empty() {
        ui.add_space(12.0);
        card(ui, 16.0, |ui| {
            hint(
                ui,
                "刷新会重新下载节点并覆盖这一条：刷新与测速撞上时会先停掉当前测速，下完新节点再重新测速；节点名变了以后，之前锁定的线路会自动回到自动选择。",
            );
        });
    }
}
