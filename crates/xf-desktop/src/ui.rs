//! egui 界面骨架。
//!
//! 这一轮只做"能跑起来的最小窗口"：把引擎已有的状态（连接态、选中线路、延迟、日志、累计时长）
//! 直接渲染出来，确认渲染链路通了再补样式与三页布局。
//!
//! 中文必须显式装字体：egui 自带字体不含 CJK，不装就是一片豆腐块。

use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::runtime::Handle;
use tokio::sync::Mutex;
use xf_core::config::TunnelMode;

use crate::engine::Engine;

/// 常见中文字体，按优先级尝试（ttf 优先：egui 的字体加载器不认 ttc 字体集合）。
const CJK_FONTS: [&str; 3] = [
    "C:\\Windows\\Fonts\\simhei.ttf",
    "C:\\Windows\\Fonts\\msyhl.ttc",
    "C:\\Windows\\Fonts\\simsun.ttc",
];

fn install_cjk_font(ctx: &egui::Context) {
    for path in CJK_FONTS {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let mut fonts = egui::FontDefinitions::default();
        fonts
            .font_data
            .insert("cjk".to_owned(), egui::FontData::from_owned(bytes));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "cjk".to_owned());
        ctx.set_fonts(fonts);
        return;
    }
}

pub struct XfApp {
    engine: Arc<Mutex<Engine>>,
    runtime: Handle,
    busy: Arc<AtomicBool>,
    games: Vec<xf_core::catalog::Game>,
    query: String,
    selected_game: Option<String>,
    page: Page,
    port_input: String,
    tun_mode: bool,
    tray: Option<crate::tray::Tray>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Library,
    Settings,
}

impl XfApp {
    pub fn new(
        engine: Arc<Mutex<Engine>>,
        runtime: Handle,
        games: Vec<xf_core::catalog::Game>,
        initial_port: u32,
        initial_tun: bool,
        tray: Option<crate::tray::Tray>,
    ) -> Self {
        Self {
            engine,
            runtime,
            busy: Arc::new(AtomicBool::new(false)),
            games,
            query: String::new(),
            selected_game: None,
            page: Page::Library,
            port_input: initial_port.to_string(),
            tun_mode: initial_tun,
            tray,
        }
    }

    fn spawn_save_settings(&self, port: u32, tun: bool) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let engine = self.engine.clone();
        let busy = self.busy.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let result = guard
                .update_settings(|settings| {
                    settings.mixed_port = port;
                    settings.mode = if tun {
                        "tun".to_string()
                    } else {
                        "system".to_string()
                    };
                })
                .await;
            if let Err(error) = result {
                guard.push_log("error", &format!("保存设置失败: {error}"));
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    fn spawn_connect(&self, tunnel: TunnelMode) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let engine = self.engine.clone();
        let busy = self.busy.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            if let Err(error) = guard.connect(tunnel, false).await {
                guard.push_log("error", &format!("建连失败: {error}"));
            } else {
                let _ = guard.measure_all(5000).await;
                let _ = guard.select_fastest().await;
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    fn spawn_quit(&self, ctx: egui::Context) {
        let engine = self.engine.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            // 退出前一定要断开：否则系统代理和内核都会留在系统里。
            let _ = guard.disconnect().await;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        });
    }

    fn spawn_select(&self, name: String) {
        if self.busy.load(Ordering::SeqCst) {
            return;
        }
        let engine = self.engine.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            if let Err(error) = guard.select_node(&name).await {
                guard.push_log("error", &format!("切换节点失败: {error}"));
            }
        });
    }

    fn spawn_disconnect(&self) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let engine = self.engine.clone();
        let busy = self.busy.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let _ = guard.disconnect().await;
            busy.store(false, Ordering::SeqCst);
        });
    }
}

impl eframe::App for XfApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 引擎状态在别的线程里变，界面按 500ms 节奏刷新就够。
        ctx.request_repaint_after(std::time::Duration::from_millis(500));

        // 点 × 不退出：收进托盘，加速继续跑。没有托盘时保持默认行为（真退出）。
        if self.tray.is_some() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if let Some(command) = self.tray.as_ref().and_then(|tray| tray.poll()) {
            match command {
                crate::tray::TrayCommand::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                crate::tray::TrayCommand::Disconnect => self.spawn_disconnect(),
                crate::tray::TrayCommand::Elevate => {
                    if let Ok(exe) = std::env::current_exe() {
                        let path = exe.to_string_lossy().to_string();
                        if xf_win::admin::restart_elevated(&path, "") {
                            // 新实例已经拉起，当前这个必须退掉，否则两个实例抢端口。
                            self.spawn_quit(ctx.clone());
                        }
                    }
                }
                crate::tray::TrayCommand::Quit => {
                    self.spawn_quit(ctx.clone());
                }
            }
        }

        let snapshot = self.engine.try_lock().ok().map(|guard| Snapshot {
            connected: guard.connected,
            selected: guard.selected.clone(),
            nodes: guard
                .latencies
                .iter()
                .map(|item| (item.name.clone(), item.avg))
                .collect(),
            usage_ms: guard.usage().total_ms,
            connected_since: guard.connected_since(),
            logs: guard
                .logs
                .iter()
                .rev()
                .take(40)
                .rev()
                .map(|line| format!("[{}] {}", line.level, line.line))
                .collect(),
            core_logs: guard
                .core_logs()
                .iter()
                .rev()
                .take(40)
                .rev()
                .map(|line| format!("[{}] {}", line.level, line.line))
                .collect(),
        });

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            // 托盘提示同步连接状态，菜单项按状态启用。
            if let (Some(tray), Some(state)) = (self.tray.as_mut(), snapshot.as_ref()) {
                tray.sync(state.connected, state.selected.as_deref());
            }
            ui.horizontal(|ui| {
                ui.heading("XF Accelerator");
                ui.separator();
                if ui
                    .selectable_label(self.page == Page::Library, "游戏库")
                    .clicked()
                {
                    self.page = Page::Library;
                }
                if ui
                    .selectable_label(self.page == Page::Settings, "设置")
                    .clicked()
                {
                    self.page = Page::Settings;
                }
                ui.add_space(16.0);
                match &snapshot {
                    Some(state) if state.connected => {
                        ui.colored_label(egui::Color32::from_rgb(0x25, 0x63, 0xeb), "加速中");
                    }
                    _ => {
                        ui.label("未加速");
                    }
                }
                ui.add_space(8.0);
                if let Some(state) = &snapshot {
                    ui.label(format!(
                        "出口：{}",
                        state
                            .selected
                            .clone()
                            .unwrap_or_else(|| "自动选择".to_string())
                    ));
                    ui.label(format!(
                        "累计 {}",
                        xf_core::catalog::format_total_duration(state.usage_ms)
                    ));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let busy = self.busy.load(Ordering::SeqCst);
                    let connected = snapshot
                        .as_ref()
                        .map(|state| state.connected)
                        .unwrap_or(false);
                    if connected {
                        if ui.add_enabled(!busy, egui::Button::new("断开")).clicked() {
                            self.spawn_disconnect();
                        }
                    } else if ui
                        .add_enabled(!busy, egui::Button::new("开始加速"))
                        .clicked()
                    {
                        // 按设置页选的模式建连，不能写死系统代理。
                        let mode = if self.tun_mode {
                            TunnelMode::Tun
                        } else {
                            TunnelMode::System
                        };
                        self.spawn_connect(mode);
                    }
                });
            });
        });

        egui::SidePanel::left("library")
            .min_width(260.0)
            .show(ctx, |ui| {
                ui.heading("游戏库");
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("搜索游戏")
                        .desired_width(f32::INFINITY),
                );
                // 清单是几百款的静态数据：按关键词过滤后再渲染，默认只出已安装的游戏；
                // 本机还没扫过安装状态时退化成全量，免得空列表让人以为没数据。
                let installed_only = self.games.iter().any(|game| game.installed);
                let matches = xf_core::catalog::filter_games(
                    &self.games,
                    &self.query,
                    xf_core::catalog::ALL_CATEGORIES,
                    installed_only,
                );
                ui.weak(format!("{} 款", matches.len()));
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for game in matches.iter().take(200) {
                        let selected = self.selected_game.as_deref() == Some(game.id.as_str());
                        if ui.selectable_label(selected, &game.name).clicked() {
                            self.selected_game = Some(game.id.clone());
                        }
                    }
                });
            });

        egui::SidePanel::right("logs")
            .min_width(360.0)
            .show(ctx, |ui| {
                ui.heading("日志");
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if let Some(state) = &snapshot {
                            for line in &state.logs {
                                ui.monospace(line);
                            }
                            if !state.core_logs.is_empty() {
                                ui.separator();
                                ui.weak("内核");
                                for line in &state.core_logs {
                                    ui.monospace(line);
                                }
                            }
                        }
                    });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.page == Page::Settings {
                ui.heading("设置");
                ui.add_space(8.0);
                egui::Grid::new("settings-grid")
                    .num_columns(2)
                    .spacing([12.0, 10.0])
                    .show(ui, |ui| {
                        ui.label("本地代理端口");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.port_input)
                                .desired_width(120.0)
                                .hint_text("1024-65535"),
                        );
                        ui.end_row();
                        ui.label("加速模式");
                        ui.checkbox(&mut self.tun_mode, "TUN（需要管理员权限）");
                        ui.end_row();
                    });
                let parsed_port: Option<u32> = self.port_input.trim().parse().ok();
                let port_valid =
                    matches!(parsed_port, Some(port) if (1024..=65535).contains(&port));
                if !port_valid {
                    ui.colored_label(
                        egui::Color32::from_rgb(0xc0, 0x5a, 0x4a),
                        "端口需在 1024-65535 之间",
                    );
                }
                ui.add_space(8.0);
                let busy = self.busy.load(Ordering::SeqCst);
                if ui
                    .add_enabled(port_valid && !busy, egui::Button::new("保存并重新建连"))
                    .clicked()
                {
                    if let Some(port) = parsed_port {
                        self.spawn_save_settings(port, self.tun_mode);
                    }
                }
                ui.weak("改动会立即落盘到 settings.json；已连接时会按新设置重建内核。");
                return;
            }
            if let Some(id) = &self.selected_game {
                if let Some(game) = xf_core::catalog::game_by_id(&self.games, id) {
                    ui.heading(&game.name);
                    ui.label(format!(
                        "{} · {}",
                        game.category,
                        if game.installed {
                            "已安装"
                        } else {
                            "未检测到安装"
                        }
                    ));
                    ui.add_space(8.0);
                }
            }
            ui.heading("节点");
            let Some(state) = &snapshot else {
                ui.label("正在读取引擎状态…");
                return;
            };
            // 已加速时长按连接时刻实时算，不受状态轮询间隔影响。
            if let Some(since) = state.connected_since {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_millis() as i64)
                    .unwrap_or(0);
                ui.label(format!(
                    "本次已加速 {}",
                    xf_core::catalog::format_duration(now - since)
                ));
                ui.add_space(4.0);
            }
            if state.nodes.is_empty() {
                ui.label("还没有测速数据，点「开始加速」后会自动测速");
                return;
            }
            for (name, avg) in &state.nodes {
                let tone = xf_core::catalog::latency_tone(*avg);
                let color = match tone {
                    "good" => egui::Color32::from_rgb(0x3a, 0xa6, 0x75),
                    "mid" => egui::Color32::from_rgb(0xd8, 0x86, 0x2c),
                    "bad" => egui::Color32::from_rgb(0xc0, 0x5a, 0x4a),
                    _ => egui::Color32::GRAY,
                };
                let current = state.selected.as_deref() == Some(name.as_str());
                let row = ui.horizontal(|ui| {
                    ui.colored_label(color, xf_core::catalog::format_latency(*avg));
                    let clicked = ui
                        .selectable_label(current, name)
                        .on_hover_text("点击切换到这条线路")
                        .clicked();
                    if current {
                        ui.weak("当前线路");
                    }
                    clicked
                });
                if row.inner && !current && state.connected {
                    self.spawn_select(name.clone());
                }
            }
        });
    }
}

impl XfApp {
    pub fn install_fonts(&self, ctx: &egui::Context) {
        install_cjk_font(ctx);
    }
}

/// 一帧要用的只读快照：避免界面线程长期持有引擎锁。
struct Snapshot {
    connected: bool,
    selected: Option<String>,
    nodes: Vec<(String, Option<f64>)>,
    usage_ms: i64,
    connected_since: Option<i64>,
    logs: Vec<String>,
    core_logs: Vec<String>,
}
