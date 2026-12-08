//! 游戏库：左侧列表挑游戏，右侧舞台看详情、选区服、开始加速或启动。

use super::{truncate, Snapshot, XfApp};
use crate::engine::AccelTarget;
use crate::games;
use crate::theme::*;
use eframe::egui;
use egui::{RichText, Vec2};
use xf_core::catalog::{self, Game};
use xf_core::regions::{self, Region};

pub fn show(app: &mut XfApp, ui: &mut egui::Ui, snapshot: Option<&Snapshot>) {
    let connected = snapshot.map(|item| item.connected).unwrap_or(false);
    let busy = app.op_busy.load(std::sync::atomic::Ordering::SeqCst);
    let rail_width = 286.0;
    let height = ui.available_height();

    ui.horizontal_top(|ui| {
        // ------------------------------------------------------------ 左侧列表
        ui.allocate_ui_with_layout(
            Vec2::new(rail_width, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                card(ui, 14.0, |ui| {
                    text_field(ui, &mut app.game_query, "搜索游戏");
                    ui.add_space(8.0);
                    let installed_only = app.installed_only;
                    let categories = catalog::categories_of(&app.games, installed_only);
                    // 当前分类被"只看已装"过滤掉时回退到「全部」，否则列表会是空的
                    // 而分类条上没有任何高亮，看不出是筛选造成的。
                    if !categories.contains(&app.game_category) {
                        app.game_category = catalog::ALL_CATEGORIES.to_string();
                    }
                    ui.horizontal_wrapped(|ui| {
                        for category in categories.iter() {
                            let active = app.game_category == *category;
                            let label = RichText::new(category).size(12.0).color(if active {
                                PRIMARY_DARK
                            } else {
                                MUTED
                            });
                            let button = egui::Button::new(label)
                                .fill(if active {
                                    PRIMARY_SOFT
                                } else {
                                    egui::Color32::TRANSPARENT
                                })
                                .stroke(egui::Stroke::NONE)
                                .rounding(egui::Rounding::same(8.0));
                            if ui.add(button).clicked() {
                                app.game_category = category.clone();
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let counts = catalog::library_counts(&app.games);
                        let left_width = (ui.available_width() - 172.0).max(80.0);
                        ui.allocate_ui_with_layout(
                            egui::Vec2::new(left_width, 22.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                hint(
                                    ui,
                                    &if app.detect_pending {
                                        "正在识别本机游戏…".to_string()
                                    } else {
                                        format!(
                                            "已安装 {} / 清单 {} 款",
                                            counts.installed, counts.total
                                        )
                                    },
                                );
                            },
                        );
                        ui.allocate_ui_with_layout(
                            egui::Vec2::new(172.0, 26.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                toggle_chip(ui, "只看已装", &mut app.installed_only);
                                ui.add_space(6.0);
                                if link_button(ui, "刷新", PRIMARY).clicked() {
                                    app.detect_pending = true;
                                    app.spawn_detect();
                                }
                            },
                        );
                    });
                    divider(ui);
                    let query = app.game_query.clone();
                    let category = app.game_category.clone();
                    let matches: Vec<Game> =
                        catalog::filter_games(&app.games, &query, &category, app.installed_only)
                            .into_iter()
                            .cloned()
                            .collect();
                    if matches.is_empty() {
                        empty_state(ui, "没有匹配的游戏", "换个关键词，或关掉「只看已装」");
                    }
                    let list_height = (height - 250.0).max(180.0);
                    egui::ScrollArea::vertical()
                        .max_height(list_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for game in &matches {
                                let selected =
                                    app.selected_game.as_deref() == Some(game.id.as_str());
                                let response = egui::Frame::none()
                                    .fill(if selected {
                                        PRIMARY_SOFT
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .rounding(egui::Rounding::same(10.0))
                                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            game_tile(app, ui, game, 30.0);
                                            ui.add_space(2.0);
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(truncate(&game.name, 12))
                                                        .size(13.0)
                                                        .color(if selected {
                                                            PRIMARY_DARK
                                                        } else {
                                                            TEXT
                                                        }),
                                                );
                                                ui.label(
                                                    RichText::new(&game.category)
                                                        .size(11.0)
                                                        .color(FAINT),
                                                );
                                            });
                                        });
                                    })
                                    .response;
                                if response.interact(egui::Sense::click()).clicked() {
                                    app.selected_game = Some(game.id.clone());
                                }
                                ui.add_space(1.0);
                            }
                        });
                });
            },
        );

        ui.add_space(14.0);

        // ------------------------------------------------------------ 右侧舞台
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let Some(id) = app.selected_game.clone() else {
                    card(ui, 20.0, |ui| {
                        empty_state(ui, "左边挑一款游戏", "列表只显示本机已安装的游戏");
                    });
                    return;
                };
                let Some(game) = catalog::game_by_id(&app.games, &id).cloned() else {
                    card(ui, 20.0, |ui| {
                        empty_state(ui, "这款游戏已经不在列表里", "刷新一下游戏库试试");
                    });
                    return;
                };
                show_stage(app, ui, snapshot, &game, connected, busy);
            },
        );
    });
}

/// 游戏图标：有官方封面就画封面（居中裁成方形），没有才退回首字母色块。
fn game_tile(app: &mut XfApp, ui: &mut egui::Ui, game: &Game, size: f32) {
    let ctx = ui.ctx().clone();
    let px = (size * ctx.pixels_per_point()).round().max(16.0) as u32;
    if let Some(texture) = app.icons.texture(&ctx, &game.icon, px) {
        let sized = egui::load::SizedTexture::new(texture.id(), Vec2::splat(size));
        ui.add(egui::Image::new(sized).rounding(egui::Rounding::same(size * 0.28)));
        return;
    }
    letter_tile(ui, &game.name, &game.short, size);
}

fn show_stage(
    app: &mut XfApp,
    ui: &mut egui::Ui,
    snapshot: Option<&Snapshot>,
    game: &Game,
    connected: bool,
    busy: bool,
) {
    let regions = regions::game_regions_for(&game.id, None);
    let saved_region = app
        .settings
        .game_regions
        .get(&game.id)
        .cloned()
        .unwrap_or_default();
    let global_install = app
        .exes
        .get(&game.id)
        .map(|path| regions::is_global_install_path(&path.to_string_lossy()))
        .unwrap_or(false);
    let region: Option<Region> = regions::pick_region(&regions, &saved_region)
        .cloned()
        .or_else(|| {
            regions
                .iter()
                .find(|item| item.id == regions::default_region_id(&regions, global_install))
                .cloned()
        });
    let node_names: Vec<&str> = snapshot
        .map(|item| item.nodes.iter().map(|row| row.name.as_str()).collect())
        .unwrap_or_default();
    let plan = regions::region_plan(region.as_ref(), &node_names);

    card(ui, 22.0, |ui| {
        // 左栏的高度是固定的，右侧舞台跟着撑满，两块卡片底部才不会一高一低。
        ui.set_min_height(ui.available_height());
        ui.horizontal(|ui| {
            game_tile(app, ui, game, 64.0);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.label(bold(&game.name, 21.0, TEXT));
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    pill(ui, &game.category, MUTED, SURFACE_SOFT);
                    if game.installed {
                        pill(ui, "已安装", SUCCESS, SUCCESS_SOFT);
                    } else {
                        pill(ui, "未检测到安装", WARN, WARN_SOFT);
                    }
                    if let Some(exe) = app.exes.get(&game.id) {
                        pill(ui, "可启动", PRIMARY, PRIMARY_SOFT);
                        let _ = exe;
                    }
                });
            });
        });

        if let Some(exe) = app.exes.get(&game.id) {
            ui.add_space(10.0);
            let path = exe.to_string_lossy().to_string();
            ui.label(RichText::new("安装位置").size(11.5).color(FAINT));
            ui.label(RichText::new(truncate(&path, 72)).size(12.0).color(MUTED))
                .on_hover_text(path);
        }

        if !regions.is_empty() {
            ui.add_space(14.0);
            section_title(ui, "区服");
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for item in &regions {
                    let active = region
                        .as_ref()
                        .map(|value| value.id == item.id)
                        .unwrap_or(false);
                    let candidates = regions::region_candidate_indices(item, &node_names).len();
                    let label = RichText::new(format!("{} · {} 节点", item.name, candidates))
                        .size(12.0)
                        .color(if active { PRIMARY_DARK } else { MUTED });
                    let button = egui::Button::new(label)
                        .fill(if active { PRIMARY_SOFT } else { SURFACE_SOFT })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if active { PRIMARY } else { BORDER },
                        ))
                        .rounding(egui::Rounding::same(9.0));
                    if ui.add(button).clicked() {
                        app.set_game_region(game.id.clone(), item.id.clone());
                    }
                }
            });
            if let Some(region) = &region {
                ui.add_space(8.0);
                let hint_text = match plan.mode {
                    regions::PlanMode::Direct => "该区服直连最快，不需要加速".to_string(),
                    regions::PlanMode::Fallback => {
                        "该区服没有对应区域的节点，将用延迟最低的线路".to_string()
                    }
                    regions::PlanMode::Auto => "自动选择延迟最低的线路".to_string(),
                    _ => format!(
                        "已匹配 {} 个该区服节点，优先按延迟选路",
                        plan.candidates.len()
                    ),
                };
                hint(ui, &hint_text);
                if regions::is_intl_region(region) {
                    ui.add_space(2.0);
                    hint(ui, "国际服客户端会走境外节点");
                }
            }
        }

        let can_accelerate = !node_names.is_empty() && plan.mode != regions::PlanMode::Direct;
        let accelerating_this = connected
            && snapshot
                .and_then(|item| item.target_game_id.as_deref())
                .map(|id| id == game.id)
                .unwrap_or(false);

        // 卡片撑满左栏高度，操作区贴到卡片底部：否则按钮下面留一大片空白，像没排完版。
        // reserve 是分隔线 + 按钮行 + 竖向间距的实测高度，「停止加速」出现时再多一行。
        let reserve = if accelerating_this { 136.0 } else { 82.0 };
        let rest = (ui.available_height() - reserve).max(0.0);
        ui.add_space(rest);
        divider(ui);
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            let label = if accelerating_this {
                "已在此游戏加速"
            } else {
                "只加速这款游戏"
            };
            if primary_button(ui, label, can_accelerate && !busy && !accelerating_this).clicked() {
                let profile =
                    games::profile_for(game, app.exes.get(&game.id).map(|path| path.as_path()));
                app.connect(AccelTarget::Game {
                    profile: Some(profile),
                    region_nodes: plan.candidates.clone(),
                });
            }
            ui.add_space(8.0);
            let can_launch = games::can_launch(
                game,
                app.exes.get(&game.id).map(|path| path.as_path()),
                app.settings.game_paths.get(&game.id),
            );
            if ghost_button(ui, "开始游戏", can_launch && !busy).clicked() {
                app.launch_game(game.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !can_accelerate {
                    hint(
                        ui,
                        if node_names.is_empty() {
                            "先导入订阅拿到节点"
                        } else {
                            "该区服不需要加速"
                        },
                    );
                }
            });
        });
        if accelerating_this {
            ui.add_space(8.0);
            if ghost_button(ui, "停止加速", !busy).clicked() {
                app.disconnect();
            }
        }
    });
}
