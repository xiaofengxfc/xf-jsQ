//! 设置页：连接参数、关于、检查更新。

use super::{format_size, truncate, Snapshot, UpdateRelease, UpdateState, XfApp};
use crate::theme::*;
use eframe::egui;
use egui::RichText;

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    let busy = app.op_busy.load(std::sync::atomic::Ordering::SeqCst);

    card(ui, 20.0, |ui| {
        section_title(ui, "连接");
        ui.add_space(14.0);

        egui::Grid::new("settings-grid")
            .num_columns(2)
            .spacing([24.0, 14.0])
            .show(ui, |ui| {
                ui.label(RichText::new("代理端口").size(12.5).color(MUTED));
                ui.allocate_ui_with_layout(
                    egui::Vec2::new(220.0, 32.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        text_field(ui, &mut app.port_input, "1024-65535");
                    },
                );
                ui.end_row();

                ui.label(RichText::new("接管方式").size(12.5).color(MUTED));
                ui.horizontal(|ui| {
                    for (tun, title, detail) in [
                        (false, "系统代理", "不用管理员权限，浏览器与商店先走"),
                        (true, "TUN", "全局接管，需要管理员权限"),
                    ] {
                        let active = app.tun_mode == tun;
                        let button =
                            egui::Button::new(RichText::new(title).size(12.5).color(if active {
                                PRIMARY_DARK
                            } else {
                                MUTED
                            }))
                            .fill(if active { PRIMARY_SOFT } else { SURFACE_SOFT })
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if active { PRIMARY } else { BORDER },
                            ))
                            .rounding(egui::Rounding::same(8.0))
                            .min_size(egui::Vec2::new(0.0, 30.0));
                        if ui.add(button).on_hover_text(detail).clicked() {
                            app.tun_mode = tun;
                        }
                    }
                });
                ui.end_row();

                ui.label(RichText::new("严格全局").size(12.5).color(MUTED));
                ui.horizontal(|ui| {
                    toggle_chip(ui, "所有流量走节点", &mut app.strict_global);
                    hint(ui, "开启后连国内视频/下载也不直连（规则代理不受影响）");
                });
                ui.end_row();

                ui.label(RichText::new("测速地址").size(12.5).color(MUTED));
                ui.allocate_ui_with_layout(
                    egui::Vec2::new(320.0, 32.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        text_field(
                            ui,
                            &mut app.test_url_input,
                            "https://www.gstatic.com/generate_204",
                        );
                    },
                );
                ui.end_row();
            });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if primary_button(ui, "保存设置", !busy).clicked() {
                app.save_settings();
            }
            ui.add_space(8.0);
            hint(ui, "改端口后旧端口会释放，正在用代理的程序需要重连一次。");
        });
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 规则
    card(ui, 20.0, |ui| {
        section_title(ui, "自定义规则");
        ui.add_space(6.0);
        hint(
            ui,
            "每行一条：类型,值,目标。目标只能是 DIRECT（直连）或 GAME（走节点）；支持 DOMAIN / DOMAIN-SUFFIX / DOMAIN-KEYWORD / IP-CIDR / IP-CIDR6 / PROCESS-NAME / GEOSITE / GEOIP。规则排在私网之后、国内直连清单之前，按输入顺序生效。",
        );
        ui.add_space(10.0);
        multiline_field(
            ui,
            &mut app.custom_rules_input,
            "DOMAIN-SUFFIX,example.com,DIRECT\nPROCESS-NAME,game.exe,GAME",
            5,
        );
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 规则测试
    card(ui, 20.0, |ui| {
        section_title(ui, "规则测试");
        ui.add_space(6.0);
        hint(
            ui,
            "按当前设置生成规则表，判断一个域名/IP 会命中哪条规则（GeoSite/GeoIP 需内核数据库，只作提示）。",
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::Vec2::new(320.0, 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    text_field(ui, &mut app.rule_test_input, "例如 github.com 或 1.1.1.1");
                },
            );
            ui.add_space(8.0);
            if primary_button(ui, "测试", !busy && !app.rule_test_input.trim().is_empty()).clicked()
            {
                app.test_rule();
            }
        });
        if let Some(result) = app.rule_test_result.clone() {
            ui.add_space(10.0);
            ui.label(RichText::new(result).size(12.5).color(MUTED));
        }
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 关于
    let (core_path, elevated) = match app.engine.try_lock() {
        Ok(guard) => (
            guard
                .core_exe()
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_else(|error| error),
            xf_win::admin::is_elevated(),
        ),
        Err(_) => ("正在读取…".to_string(), xf_win::admin::is_elevated()),
    };
    let data_dir = app.store.data_dir().to_string_lossy().to_string();
    card(ui, 18.0, |ui| {
        section_title(ui, "关于");
        ui.add_space(12.0);
        // 两列网格：标签一列、值一列，值左对齐。右对齐到卡片最右边时，
        // 窗口一宽就得横跨半屏去找对应的值。
        let mut rows: Vec<(&str, String)> = vec![
            ("程序版本", env!("CARGO_PKG_VERSION").to_string()),
            (
                "内核版本",
                snapshot
                    .and_then(|item| item.core_version.clone())
                    .unwrap_or_else(|| "未连接".to_string()),
            ),
            (
                "管理员权限",
                if elevated {
                    "已获得"
                } else {
                    "未获得（TUN 需要）"
                }
                .to_string(),
            ),
            ("数据目录", truncate(&data_dir, 48)),
            ("内核路径", truncate(&core_path, 48)),
        ];
        if let Some(snapshot) = snapshot {
            rows.push((
                "当前模式",
                if snapshot.mode_tun {
                    "TUN"
                } else {
                    "系统代理"
                }
                .to_string(),
            ));
            // 显示内核实际监听的端口：配置端口被占时内核会换一个，按界面上的端口
            // 去配别的软件会连不上。
            rows.push(("代理端口", snapshot.mixed_port.to_string()));
        }
        egui::Grid::new("about-grid")
            .num_columns(2)
            .spacing([26.0, 9.0])
            .show(ui, |ui| {
                for (label, value) in rows {
                    ui.label(RichText::new(label).size(12.5).color(MUTED));
                    ui.label(RichText::new(value).size(12.5).color(TEXT));
                    ui.end_row();
                }
            });
    });

    ui.add_space(12.0);

    // ---------------------------------------------------------------- 更新
    card(ui, 18.0, |ui| {
        section_title(ui, "检查更新");
        ui.add_space(6.0);
        let state = app.update_state.clone();
        match &state {
            UpdateState::Idle => hint(ui, "从 GitHub 取最新版本号与更新日志。"),
            UpdateState::Checking => hint(ui, "正在检查…"),
            UpdateState::Latest => hint(ui, "已经是最新版本。"),
            UpdateState::Failed(error) => {
                ui.label(
                    RichText::new(format!("检查失败: {error}"))
                        .size(12.5)
                        .color(DANGER),
                );
            }
            UpdateState::Available(release) => show_available(app, ui, release),
            UpdateState::Downloading {
                release,
                downloaded,
                total,
            } => show_downloading(ui, release, *downloaded, *total),
            UpdateState::Downloaded { release, path } => {
                ui.horizontal(|ui| {
                    pill(ui, &format!("v{}", release.version), SUCCESS, SUCCESS_SOFT);
                    hint(ui, "安装包已下载完成");
                });
                ui.add_space(8.0);
                hint(
                    ui,
                    &format!(
                        "将启动安装程序并退出当前程序（{}）",
                        truncate(&path.to_string_lossy(), 60)
                    ),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, "立即安装", true).clicked() {
                        app.install_update();
                    }
                    ui.add_space(6.0);
                    if ghost_button(ui, "查看更新日志", true).clicked() {
                        app.reopen_update_popup();
                    }
                });
            }
            UpdateState::Installing { version } => {
                hint(ui, &format!("正在退出并启动 v{version} 的安装程序…"));
            }
        }
        if matches!(
            state,
            UpdateState::Idle
                | UpdateState::Checking
                | UpdateState::Latest
                | UpdateState::Failed(_)
        ) {
            ui.add_space(10.0);
            let busy_update = app.update_busy.load(std::sync::atomic::Ordering::SeqCst);
            if ghost_button(ui, "检查更新", !busy_update).clicked() {
                app.check_update();
            }
        }
    });
}

fn show_available(app: &mut XfApp, ui: &mut egui::Ui, release: &UpdateRelease) {
    ui.horizontal(|ui| {
        pill(ui, &format!("v{}", release.version), SUCCESS, SUCCESS_SOFT);
        hint(
            ui,
            &if release.size > 0 {
                format!("安装包约 {}", format_size(release.size))
            } else {
                "有新版本可用".to_string()
            },
        );
    });
    if !release.notes.is_empty() {
        ui.add_space(8.0);
        for item in release.notes.iter().take(6) {
            ui.label(RichText::new(format!("· {item}")).size(12.0).color(MUTED));
        }
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if primary_button(ui, "立即更新", !release.url.is_empty()).clicked() {
            app.download_update(release.clone());
        }
        ui.add_space(6.0);
        if ghost_button(ui, "查看更新日志", true).clicked() {
            app.reopen_update_popup();
        }
        ui.add_space(6.0);
        if ghost_button(
            ui,
            "重新检查",
            !app.update_busy.load(std::sync::atomic::Ordering::SeqCst),
        )
        .clicked()
        {
            app.check_update();
        }
    });
}

fn show_downloading(ui: &mut egui::Ui, release: &UpdateRelease, downloaded: u64, total: u64) {
    ui.horizontal(|ui| {
        pill(ui, &format!("v{}", release.version), SUCCESS, SUCCESS_SOFT);
        hint(ui, "正在软件内下载安装包…");
    });
    ui.add_space(10.0);
    let total = if total > 0 { total } else { release.size };
    let fraction = if total > 0 {
        (downloaded as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ui.add(
        egui::ProgressBar::new(fraction)
            .desired_width(ui.available_width())
            .desired_height(8.0)
            .fill(PRIMARY)
            .rounding(egui::Rounding::same(4.0)),
    );
    ui.add_space(8.0);
    let detail = if total > 0 {
        format!(
            "{} / {} · {:.0}%",
            format_size(downloaded),
            format_size(total),
            fraction * 100.0
        )
    } else {
        format_size(downloaded)
    };
    hint(ui, &detail);
}
