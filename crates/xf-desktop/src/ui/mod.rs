//! 界面外壳：左侧导航 + 右侧内容区。
//!
//! 页面本身在同目录的几个文件里，按「一页一件事」拆开：
//! 首页（连接与实时状态）、游戏库、节点、订阅、设置、日志。
//!
//! 状态读取刻意用 `try_lock`：常驻循环会长时间持有引擎锁跑测速，
//! 界面抢不到锁时继续显示上一帧的快照，而不是把窗口卡住或显示成空状态。

mod capture;
mod home;
mod library;
mod logs;
mod nodes;
mod settings;
mod subscriptions;

use crate::engine::{now_ms, AccelTarget, Engine, SharedStatus, TestIntent};
use crate::games::{self, Detection};
use crate::theme::{self, *};
use crate::tray::{Tray, TrayCommand};
use eframe::egui;
use egui::{Align2, Color32, RichText, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::Mutex;
use xf_core::catalog::Game;
use xf_core::settings::Settings;

/// 一页 = 侧栏一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Library,
    Nodes,
    Subscriptions,
    Settings,
    Logs,
}

impl Page {
    pub const ALL: [Page; 6] = [
        Page::Home,
        Page::Library,
        Page::Nodes,
        Page::Subscriptions,
        Page::Settings,
        Page::Logs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::Home => "代理",
            Page::Library => "游戏库",
            Page::Nodes => "节点",
            Page::Subscriptions => "订阅",
            Page::Settings => "设置",
            Page::Logs => "日志",
        }
    }
}

/// 节点列表行：延迟、区域、地址都在这一格里备齐，页面只管排版。
#[derive(Clone)]
pub struct NodeRow {
    pub name: String,
    pub kind: String,
    pub server: String,
    pub region: String,
    pub latency: Option<f64>,
    /// 这一轮测过没有：测过但没通要显示「不可用」，没测过只显示「--」。
    pub tested: bool,
}

/// 引擎状态的一次快照。
#[derive(Clone)]
pub struct Snapshot {
    pub connected: bool,
    pub target_label: String,
    /// 正在加速的游戏 id（只加速某款游戏时才有）。判定"是不是这款在加速"用它，
    /// 不能拿 target_label 做字符串包含：名字互相包含的游戏会串味。
    pub target_game_id: Option<String>,
    pub scope_global: bool,
    pub rule: bool,
    pub selected: Option<String>,
    pub nodes: Vec<NodeRow>,
    pub usage_ms: i64,
    pub connected_since: Option<i64>,
    pub core_version: Option<String>,
    pub mode_tun: bool,
    pub mixed_port: u16,
    pub net: String,
    pub down_bps: u64,
    pub up_bps: u64,
    pub test_running: bool,
    pub tested: usize,
    pub total: usize,
    pub alive: usize,
    pub logs: Vec<(String, String)>,
    pub core_logs: Vec<(String, String)>,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

/// 关窗口之前要做的事：普通退出，还是先退掉再以管理员重启。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShutdownKind {
    Exit,
    Elevate,
}

/// 退出收尾：断开代理是异步的，断完（或等太久）才真的关窗口。
pub struct Shutdown {
    kind: ShutdownKind,
    started: Instant,
    done: Arc<AtomicBool>,
}

/// 收尾是否可以关窗口了：断开完成，或等太久——内核卡住时不能把用户困在窗口里。
pub fn shutdown_ready(done: bool, elapsed: Duration) -> bool {
    done || elapsed >= Duration::from_secs(8)
}

/// 关窗口请求要不要转成「收进托盘」。
///
/// 有托盘时点 × 只藏窗口；但退出/提权是自己发的关窗口请求，
/// 再按托盘那条拦一次就变成「点退出只是把窗口藏起来，进程还在」。
pub fn cancels_close(has_tray: bool, closing: bool) -> bool {
    has_tray && !closing
}

pub enum UpdateState {
    Idle,
    Checking,
    Latest,
    Available {
        version: String,
        url: String,
        size: u64,
        notes: Vec<String>,
    },
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LogSource {
    App,
    Core,
}

pub struct XfApp {
    pub engine: Arc<Mutex<Engine>>,
    pub runtime: Handle,
    pub shared: Arc<SharedStatus>,
    /// 和引擎同一个数据目录：`--data-dir` 指定目录时，订阅导入/删除与游戏扫描
    /// 必须跟着走，不能各自去读默认的 %APPDATA%。
    pub store: crate::store::DataStore,
    pub settings: Settings,
    pub page: Page,
    pub snapshot: Option<Snapshot>,

    /// 游戏库：清单 + 本机扫描结果。
    pub games: Vec<Game>,
    pub exes: HashMap<String, PathBuf>,
    pub installed: usize,
    pub steam_apps: usize,
    pub selected_game: Option<String>,
    pub game_query: String,
    pub game_category: String,
    /// 只显示已安装（默认开）——《我的游戏》的默认视图。
    pub installed_only: bool,
    pub detect_pending: bool,
    detect_tx: Sender<Detection>,
    detect_rx: Receiver<Detection>,

    pub node_query: String,

    pub sub_url: String,
    pub sub_message: Option<(String, bool)>,
    /// 订阅列表缓存：`nodes.json` 里带着全部节点，每帧重读太浪费。
    pub subs: Vec<crate::store::SubscriptionEntry>,
    pub subs_loaded: bool,
    sub_busy_prev: bool,

    pub port_input: String,
    pub tun_mode: bool,
    /// 全局代理要不要也按国内清单分流（规则代理恒分流）。
    pub split_china: bool,
    pub test_url_input: String,
    pub auto_interval_input: String,

    pub log_source: LogSource,
    pub log_only_errors: bool,

    pub update_state: UpdateState,

    pub toast: Option<Toast>,

    /// 建连/断开/改设置这类会动到内核的操作。
    pub op_busy: Arc<AtomicBool>,
    /// 订阅网络请求。
    pub sub_busy: Arc<AtomicBool>,
    /// 更新检查。
    pub update_busy: Arc<AtomicBool>,

    /// 游戏库图标纹理（按路径与像素尺寸缓存）。
    pub icons: crate::game_icon::GameIcons,

    /// 开发者自检：逐页截图（`--capture <目录>`）。
    capture: Option<capture::Capture>,

    /// 正在退出（或准备提权重启）：这期间点 × 不再收进托盘。
    shutdown: Option<Shutdown>,

    tray: Option<Tray>,
}

impl XfApp {
    pub fn new(
        engine: Arc<Mutex<Engine>>,
        runtime: Handle,
        shared: Arc<SharedStatus>,
        settings: Settings,
        tray: Option<Tray>,
        store: crate::store::DataStore,
    ) -> Self {
        let (detect_tx, detect_rx) = channel();
        let mut app = Self {
            engine,
            runtime,
            shared,
            store,
            port_input: u32::from(settings.mixed_port()).to_string(),
            tun_mode: settings.tun_enabled(),
            split_china: settings.split_china,
            test_url_input: settings.test_url.clone(),
            auto_interval_input: settings.full_test_interval.to_string(),
            settings,
            page: Page::Home,
            snapshot: None,
            games: Vec::new(),
            exes: HashMap::new(),
            installed: 0,
            steam_apps: 0,
            selected_game: None,
            game_query: String::new(),
            game_category: xf_core::catalog::ALL_CATEGORIES.to_string(),
            installed_only: true,
            detect_pending: true,
            detect_tx,
            detect_rx,
            node_query: String::new(),
            sub_url: String::new(),
            sub_message: None,
            subs: Vec::new(),
            subs_loaded: false,
            sub_busy_prev: false,
            log_source: LogSource::App,
            log_only_errors: false,
            update_state: UpdateState::Idle,
            toast: None,
            op_busy: Arc::new(AtomicBool::new(false)),
            sub_busy: Arc::new(AtomicBool::new(false)),
            update_busy: Arc::new(AtomicBool::new(false)),
            icons: crate::game_icon::GameIcons::new(),
            capture: None,
            shutdown: None,

            tray,
        };

        app.spawn_detect();
        app.spawn_tick_loop();
        app.spawn_startup_test();
        app.reload_subs();
        app
    }

    /// 重新读一次订阅列表（导入/刷新/删除之后调用）。
    pub fn reload_subs(&mut self) {
        self.subs = self.store.load_subscriptions();
        self.subs_loaded = true;
    }

    /// 区服偏好：只落盘，下次加速时生效——已连接时换区服要整份配置重建，
    /// 悄悄断开用户正在用的连接比「请重新点一次加速」更让人意外。
    pub fn set_game_region(&mut self, game_id: String, region_id: String) {
        self.settings
            .game_regions
            .insert(game_id.clone(), region_id.clone());
        let engine = self.engine.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            // 只存设置，不重建连接：这里断一次会打断用户正在玩的游戏。
            guard.persist_settings(|settings| {
                settings.game_regions.insert(game_id, region_id);
            });
        });
        self.toast("区服已保存，重新点「只加速这款游戏」生效", false);
    }

    /// 启动游戏：没连上就先按这款游戏建连，再交给 Steam / explorer 拉起。
    pub fn launch_game(&mut self, game: Game) {
        if self.busy() {
            return;
        }
        self.op_busy.store(true, Ordering::SeqCst);
        let engine = self.engine.clone();
        let busy = self.op_busy.clone();
        let exe = self.exes.get(&game.id).cloned();
        let saved = self.settings.game_paths.get(&game.id).cloned();
        let tunnel = if self.tun_mode {
            xf_core::config::TunnelMode::Tun
        } else {
            xf_core::config::TunnelMode::System
        };
        let regions = xf_core::regions::game_regions_for(&game.id, None);
        let saved_region = self
            .settings
            .game_regions
            .get(&game.id)
            .cloned()
            .unwrap_or_default();
        let region = xf_core::regions::pick_region(&regions, &saved_region).cloned();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            if !guard.connected {
                let node_names: Vec<String> =
                    guard.nodes.iter().map(|node| node.name.clone()).collect();
                let refs: Vec<&str> = node_names.iter().map(String::as_str).collect();
                let plan = xf_core::regions::region_plan(region.as_ref(), &refs);
                let target = AccelTarget::Game {
                    profile: Some(games::profile_for(&game, exe.as_deref())),
                    region_nodes: plan.candidates,
                };
                if let Err(error) = guard.connect_scoped(tunnel, target).await {
                    notify_call(format!("建连失败: {error}"), true);
                    busy.store(false, Ordering::SeqCst);
                    return;
                }
                // 建连后立刻起一轮测速，首批测完就选线；不必等整轮跑完再启动游戏。
                let intent = if guard.settings.auto_select {
                    TestIntent::Refresh
                } else {
                    TestIntent::MeasureOnly
                };
                if let Err(error) = guard.start_test(intent).await {
                    guard.push_log("warn", &format!("测速未能启动: {error}"));
                }
            }
            match games::launch(&game, exe.as_deref(), saved.as_ref()) {
                Ok(message) => notify_call(message, false),
                Err(error) => notify_call(error, true),
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    pub fn install_fonts(&self, ctx: &egui::Context) {
        theme::install_fonts(ctx);
        theme::apply(ctx);
    }

    /// 界面自检：逐页截图到目录，截完自动关窗口。
    pub fn start_capture(&mut self, dir: PathBuf) {
        std::fs::create_dir_all(&dir).ok();
        self.capture = Some(capture::Capture::new(dir));
    }

    // ------------------------------------------------------------ 后台任务

    /// 常驻循环：心跳、自动测速、内核自愈都在 `Engine::tick` 里。
    fn spawn_tick_loop(&self) {
        let engine = self.engine.clone();
        self.runtime.spawn(async move {
            loop {
                {
                    let mut guard = engine.lock().await;
                    let now = now_ms();
                    guard.tick(now).await;
                }
                tokio::time::sleep(Duration::from_millis(1000)).await;
            }
        });
    }

    /// 启动后先测一遍延迟：没有数据时"建连选最快"无从判断，界面上一整列都是 `--`，
    /// 用户点加速只能落在上次记住的那条线路上——这就是"开了加速不选最低延迟节点"。
    ///
    /// 未连接时的测速走临时内核（`ensure_test_client`），测完自己停掉，不碰系统代理；
    /// 期间用户点了加速，`connect_scoped` 会把这一轮作废并按新数据重新开始。
    fn spawn_startup_test(&self) {
        let engine = self.engine.clone();
        self.runtime.spawn(async move {
            // 先把窗口画出来：拉起内核 + 扫全表会占住几秒。
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let mut guard = engine.lock().await;
            if guard.connected || guard.nodes.is_empty() {
                return;
            }
            // 只填延迟、不改用户的线路偏好：偏好留给建连时的 `initial_node` 决定。
            if let Err(error) = guard.start_test(TestIntent::MeasureOnly).await {
                guard.push_log("warn", &format!("启动测速未能开始: {error}"));
            }
        });
    }

    pub fn spawn_detect(&self) {
        let store = self.store.clone();
        let settings = self.settings.clone();
        let tx = self.detect_tx.clone();
        std::thread::spawn(move || {
            let result = games::detect(&store, &settings);
            let _ = tx.send(result);
        });
    }

    fn poll_detect(&mut self) {
        loop {
            match self.detect_rx.try_recv() {
                Ok(detection) => {
                    self.games = detection.games;
                    self.exes = detection.exes;
                    self.installed = detection.installed;
                    self.steam_apps = detection.steam_apps;
                    self.detect_pending = false;
                    if self.selected_game.is_none() {
                        self.selected_game = self
                            .games
                            .iter()
                            .find(|game| game.installed)
                            .or_else(|| self.games.first())
                            .map(|game| game.id.clone());
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.detect_pending = false;
                    break;
                }
            }
        }
    }

    // ------------------------------------------------------------ 动作

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    fn busy(&self) -> bool {
        self.op_busy.load(Ordering::SeqCst)
    }

    pub fn connect(&mut self, target: AccelTarget) {
        if self.busy() {
            return;
        }
        self.op_busy.store(true, Ordering::SeqCst);
        let engine = self.engine.clone();
        let busy = self.op_busy.clone();
        let tunnel = if self.tun_mode {
            xf_core::config::TunnelMode::Tun
        } else {
            xf_core::config::TunnelMode::System
        };
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let result = guard.connect_or_switch(tunnel, target).await;
            match result {
                Ok(()) => {
                    // 刚连上就起一轮测速：首批（上次最快的几条）测完立刻选线，
                    // 不必等全部节点测完——整轮在常驻循环里逐拍补测，界面不会被占住。
                    // 建连时已经按"区内最快 → 记住的线路"选过一条，这里只在自动选择
                    // 开着的时候才改成实测最快；锁定过的线路不动。
                    let intent = if guard.settings.auto_select {
                        TestIntent::Refresh
                    } else {
                        TestIntent::MeasureOnly
                    };
                    if let Err(error) = guard.start_test(intent).await {
                        guard.push_log("warn", &format!("测速未能启动: {error}"));
                    }
                }
                Err(error) => {
                    // 建连失败必须让用户看见：TUN 没管理员权限、端口全占、内核起不来
                    // 以前只写日志，界面毫无反应，看起来像"点了没生效"。
                    guard.push_log("error", &format!("建连失败: {error}"));
                    notify_call(format!("建连失败: {error}"), true);
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    pub fn disconnect(&mut self) {
        if self.busy() {
            return;
        }
        self.op_busy.store(true, Ordering::SeqCst);
        // 先让正在跑的测速收手：它持有引擎锁，不打断就得等整轮测完才能断开。
        self.shared.cancel_test();
        let engine = self.engine.clone();
        let busy = self.op_busy.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let _ = guard.disconnect().await;
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// 开始退出流程：先断开代理（还原系统代理、停掉内核），断完再关窗口。
    ///
    /// 以前是"点退出就先关窗口、断开丢给后台"，进程一没，系统代理就指着没人监听的端口，
    /// 表现成"退出后所有网站都打不开"。
    fn begin_shutdown(&mut self, ctx: &egui::Context, kind: ShutdownKind) {
        if self.shutdown.is_some() {
            return;
        }
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        // 退出时同样先打断后台测速：否则断开任务排不到锁，8 秒后窗口强关，
        // 系统代理和内核都留在原地——就是"退出后所有网站打不开"的那条路径。
        self.shared.cancel_test();
        let engine = self.engine.clone();
        let ctx_wake = ctx.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let _ = guard.disconnect().await;
            flag.store(true, Ordering::SeqCst);
            // 断开任务跑在 tokio 线程上，叫醒界面来收尾。
            ctx_wake.request_repaint();
        });
        self.shutdown = Some(Shutdown {
            kind,
            started: Instant::now(),
            done,
        });
        ctx.request_repaint();
    }

    fn closing(&self) -> bool {
        self.shutdown.is_some()
    }

    pub fn measure(&mut self) {
        if self.busy() {
            return;
        }
        // 手动测速是新的操作：清掉上一次断开时留下的取消标记。
        self.shared.clear_cancel();
        let engine = self.engine.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            // 只起一轮就返回：进度由 shared 显示，整轮在常驻循环里逐拍推进，
            // 按钮不必禁用几十秒，界面也不会因为抢不到引擎锁而停在上一帧。
            if let Err(error) = guard.start_test(TestIntent::MeasureOnly).await {
                guard.push_log("error", &format!("测速失败: {error}"));
                notify_call(format!("测速失败: {error}"), true);
            }
        });
    }

    pub fn choose_node(&mut self, name: Option<String>) {
        let engine = self.engine.clone();
        let connected = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.connected)
            .unwrap_or(false);
        match name {
            None => {
                self.runtime.spawn(async move {
                    let mut guard = engine.lock().await;
                    // 用户点「自动选择」：先解锁再挑最快。顺序反了的话
                    // select_fastest 会因为"还锁着"直接返回旧线路，按钮等于没反应。
                    let _ = guard.auto_select().await;
                });
            }
            Some(name) => {
                if self.busy() {
                    return;
                }
                let busy = self.op_busy.clone();
                if connected {
                    busy.store(true, Ordering::SeqCst);
                }
                self.runtime.spawn(async move {
                    let mut guard = engine.lock().await;
                    if guard.connected {
                        if let Err(error) = guard.select_node(&name).await {
                            guard.push_log("error", &format!("切换节点失败: {error}"));
                        }
                    } else {
                        guard.prefer_node(Some(&name));
                        // 没连着时选线只是记住偏好：日志要写清楚它下次才生效。
                        guard.push_log(
                            "switch",
                            &format!("已选择线路: {name}（未连接，下次加速生效）"),
                        );
                    }
                    busy.store(false, Ordering::SeqCst);
                });
            }
        }
    }

    pub fn import_subscription(&mut self) {
        if self.sub_busy.load(Ordering::SeqCst) {
            return;
        }
        let url = self.sub_url.trim().to_string();
        if url.is_empty() {
            self.sub_message = Some(("请先填写订阅链接".to_string(), true));
            return;
        }
        self.sub_busy.store(true, Ordering::SeqCst);
        self.sub_message = Some(("正在导入…".to_string(), false));
        let engine = self.engine.clone();
        let busy = self.sub_busy.clone();
        let store = self.store.clone();
        self.runtime.spawn(async move {
            let outcome = match crate::subscriptions::import(&store, &url).await {
                Ok(report) => {
                    let mut guard = engine.lock().await;
                    guard.reload_nodes().await;
                    let count = report.entry.nodes.len();
                    let text = format!(
                        "{}成功：{} 个节点{}",
                        if report.replaced { "更新" } else { "导入" },
                        count,
                        if report.errors.is_empty() {
                            String::new()
                        } else {
                            format!("，{} 条解析失败", report.errors.len())
                        }
                    );
                    notify_call(text.clone(), false);
                    notify_status(text, false);
                    None
                }
                Err(error) => {
                    notify_status(format!("导入失败: {error}"), true);
                    Some(error)
                }
            };
            busy.store(false, Ordering::SeqCst);
            if let Some(error) = outcome {
                notify_call(format!("导入失败: {error}"), true);
            }
        });
        // 结果由后台任务写进 toast，这里立刻把输入框恢复成可用。
        self.sub_url.clear();
    }

    pub fn refresh_subscription(&mut self, id: u32) {
        if self.sub_busy.load(Ordering::SeqCst) {
            return;
        }
        self.sub_busy.store(true, Ordering::SeqCst);
        self.sub_message = Some(("正在刷新…".to_string(), false));
        let engine = self.engine.clone();
        let busy = self.sub_busy.clone();
        let store = self.store.clone();
        self.runtime.spawn(async move {
            let result = crate::subscriptions::refresh(&store, id).await;
            match result {
                Ok(report) => {
                    let mut guard = engine.lock().await;
                    guard.reload_nodes().await;
                    let text = format!("已刷新：{} 个节点", report.entry.nodes.len());
                    notify_call(text.clone(), false);
                    notify_status(text, false);
                }
                Err(error) => {
                    notify_status(format!("刷新失败: {error}"), true);
                    notify_call(format!("刷新失败: {error}"), true);
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    pub fn remove_subscription(&mut self, id: u32, name: String) {
        if self.sub_busy.load(Ordering::SeqCst) {
            return;
        }
        // 删除也要占住 sub_busy：否则删完列表不重读（看着像没删掉），
        // 再点一次就会报"这条订阅已经不在了"。
        self.sub_busy.store(true, Ordering::SeqCst);
        let engine = self.engine.clone();
        let busy = self.sub_busy.clone();
        let store = self.store.clone();
        self.runtime.spawn(async move {
            let result = crate::subscriptions::remove(&store, id);
            match result {
                Ok(()) => {
                    let mut guard = engine.lock().await;
                    guard.reload_nodes().await;
                    let text = format!("已删除订阅 {name}");
                    notify_call(text.clone(), false);
                    notify_status(text, false);
                }
                Err(error) => {
                    notify_status(format!("删除失败: {error}"), true);
                    notify_call(format!("删除失败: {error}"), true);
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    pub fn save_settings(&mut self) {
        if self.busy() {
            return;
        }
        let port: u32 = self.port_input.trim().parse().unwrap_or(0);
        if !(1024..=65535).contains(&port) {
            self.toast("端口需在 1024-65535 之间", true);
            return;
        }
        let interval: u64 = self.auto_interval_input.trim().parse().unwrap_or(0);
        if !(60..=3600).contains(&interval) {
            self.toast("全量测速间隔需在 60-3600 秒之间", true);
            return;
        }
        let test_url = xf_core::settings::normalize_test_url(&self.test_url_input);
        let tun = self.tun_mode;
        let split_china = self.split_china;
        self.op_busy.store(true, Ordering::SeqCst);
        let engine = self.engine.clone();
        let busy = self.op_busy.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let result = guard
                .update_settings(|settings| {
                    settings.mixed_port = port;
                    settings.mode = if tun { "tun" } else { "system" }.to_string();
                    settings.test_url = test_url;
                    settings.full_test_interval = interval;
                    settings.split_china = split_china;
                })
                .await;
            match result {
                Ok(()) => notify_call("设置已保存".to_string(), false),
                Err(error) => notify_call(format!("保存失败: {error}"), true),
            }
            busy.store(false, Ordering::SeqCst);
        });
        // 设置已经落盘，界面上的副本跟着更新（重连成功由 toast 告知）。
        self.settings.mixed_port = port;
        self.settings.mode = if tun { "tun" } else { "system" }.to_string();
        self.settings.full_test_interval = interval;
        self.settings.split_china = split_china;
    }

    pub fn check_update(&mut self) {
        if self.update_busy.load(Ordering::SeqCst) {
            return;
        }
        self.update_busy.store(true, Ordering::SeqCst);
        self.update_state = UpdateState::Checking;
        let engine = self.engine.clone();
        let busy = self.update_busy.clone();
        self.runtime.spawn(async move {
            let current = env!("CARGO_PKG_VERSION");
            match xf_net::updates::latest_release("xiaofengxfc/xf-jsQ", None).await {
                Ok(release) => {
                    let mut guard = engine.lock().await;
                    guard.push_log("info", &format!("检查更新: 最新 {}", release.version));
                    drop(guard);
                    let newest = xf_net::updates::newer_release(&release, current).cloned();
                    let state = match newest {
                        Some(found) => {
                            let asset = xf_net::updates::pick_installer(&found.assets, &[".exe"])
                                .or_else(|| found.assets.first());
                            UpdateState::Available {
                                version: found.version.clone(),
                                url: asset.map(|item| item.url.clone()).unwrap_or_default(),
                                size: asset.map(|item| item.size).unwrap_or(0),
                                notes: xf_net::updates::changelog_items(&found.notes),
                            }
                        }
                        None => UpdateState::Latest,
                    };
                    // 结果写回界面的唯一通道：把状态放进 toast 不够，页面要长期显示。
                    *UPDATE_SINK
                        .lock()
                        .unwrap_or_else(|broken| broken.into_inner()) = Some(state);
                }
                Err(error) => {
                    *UPDATE_SINK
                        .lock()
                        .unwrap_or_else(|broken| broken.into_inner()) =
                        Some(UpdateState::Failed(error));
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    fn drain_async_results(&mut self) {
        let pending: Vec<(String, bool)> = {
            let mut queue = TOASTS.lock().unwrap_or_else(|broken| broken.into_inner());
            std::mem::take(&mut *queue)
        };
        if let Some((text, error)) = pending.into_iter().last() {
            self.toast = Some(Toast {
                text,
                error,
                at: Instant::now(),
            });
        }
        let latest = UPDATE_SINK
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
            .take();
        if let Some(state) = latest {
            self.update_state = state;
        }
        let status = SUB_STATUS
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
            .take();
        if let Some(status) = status {
            self.sub_message = Some(status);
        }
        // 订阅后台任务刚结束：磁盘上的 nodes.json 变了，列表缓存要重读一次。
        let busy_now = self.sub_busy.load(Ordering::SeqCst);
        if self.sub_busy_prev && !busy_now {
            self.subs_loaded = false;
        }
        self.sub_busy_prev = busy_now;
    }

    // ------------------------------------------------------------ 快照

    fn take_snapshot(&mut self) {
        let shared = self.shared.clone();
        let Ok(guard) = self.engine.try_lock() else {
            // 引擎正在跑测速/自愈：保留上一帧，别把界面刷成空。
            self.apply_shared(&shared);
            return;
        };
        let latencies: HashMap<&str, Option<f64>> = guard
            .latencies
            .iter()
            .map(|item| (item.name.as_str(), item.avg))
            .collect();
        let nodes = guard
            .nodes
            .iter()
            .map(|node| NodeRow {
                name: node.name.clone(),
                kind: node.kind.clone(),
                server: node.server.clone(),
                region: xf_core::regions::node_region_label(&xf_core::regions::node_region(
                    &node.name,
                )),
                latency: latencies.get(node.name.as_str()).copied().flatten(),
                tested: latencies.contains_key(node.name.as_str()),
            })
            .collect();
        let connected_since = guard.connected_since();
        self.snapshot = Some(Snapshot {
            connected: guard.connected,
            target_label: guard.target.label(),
            target_game_id: guard.target.game_id().map(str::to_string),
            scope_global: !guard.target.is_game(),
            rule: guard.target.is_rule(),
            selected: guard.selected.clone(),
            nodes,
            usage_ms: guard.usage().total_ms,
            connected_since,
            core_version: guard.core_version.clone(),
            mode_tun: guard.settings.tun_enabled(),
            mixed_port: guard.active_port(),
            net: shared.net_label(),
            down_bps: shared.down_bps.load(Ordering::SeqCst),
            up_bps: shared.up_bps.load(Ordering::SeqCst),
            test_running: shared.test_running.load(Ordering::SeqCst),
            tested: shared.tested.load(Ordering::SeqCst),
            total: shared.total.load(Ordering::SeqCst),
            alive: shared.alive.load(Ordering::SeqCst),
            logs: guard
                .logs
                .iter()
                .rev()
                .take(300)
                .rev()
                .map(|line| (line.level.clone(), format!("{} {}", line.at, line.line)))
                .collect(),
            core_logs: guard
                .core_logs()
                .iter()
                .rev()
                .take(300)
                .rev()
                .map(|line| (line.level.clone(), format!("{} {}", line.at, line.line)))
                .collect(),
        });
    }

    fn apply_shared(&mut self, shared: &Arc<SharedStatus>) {
        if let Some(snapshot) = self.snapshot.as_mut() {
            snapshot.net = shared.net_label();
            snapshot.down_bps = shared.down_bps.load(Ordering::SeqCst);
            snapshot.up_bps = shared.up_bps.load(Ordering::SeqCst);
            snapshot.test_running = shared.test_running.load(Ordering::SeqCst);
            snapshot.tested = shared.tested.load(Ordering::SeqCst);
            snapshot.total = shared.total.load(Ordering::SeqCst);
            snapshot.alive = shared.alive.load(Ordering::SeqCst);
            // 连接状态也要跟着走：建连后引擎会立刻测一轮速（几十秒到几分钟），
            // 那段时间锁一直被占着，只更新速度条的话界面会一直显示「未代理」。
            snapshot.connected = shared.is_connected();
            let label = shared.target_label();
            if !label.is_empty() {
                snapshot.target_label = label;
            }
            // 没连接时不要拿共享里的线路名覆盖：断开/自动选择之后它是空的，
            // 反过来把空值当"当前线路"写进界面同样不对，交给完整快照去更新。
            if snapshot.connected {
                match shared.node_name() {
                    Some(node) => snapshot.selected = Some(node),
                    None => snapshot.selected = None,
                }
            } else {
                snapshot.selected = None;
            }
            let port = shared.mixed_port();
            if port > 0 {
                snapshot.mixed_port = port;
            }
        }
    }

    // ------------------------------------------------------------ 侧栏

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav")
            .exact_width(214.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(14.0, 18.0))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                // 导航项之间留 2px 就够：留默认的 10px 会让六项占掉大半屏，显得松散。
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, egui::Rounding::same(9.0), PRIMARY);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "XF",
                        egui::FontId::new(13.0, bold_family()),
                        egui::Color32::WHITE,
                    );
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.label(bold("XF Accelerator", 13.5, TEXT));
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .size(10.5)
                                .color(FAINT),
                        );
                    });
                });
                ui.add_space(18.0);
                let mut goto = None;
                for page in Page::ALL {
                    let badge = match page {
                        Page::Library => Some(format!("{}", self.installed)),
                        Page::Nodes => Some(format!(
                            "{}",
                            self.snapshot
                                .as_ref()
                                .map(|snapshot| snapshot.nodes.len())
                                .unwrap_or(0)
                        )),
                        Page::Subscriptions => Some(format!("{}", self.subs.len())),
                        _ => None,
                    };
                    let badge = badge.filter(|text| text != "0");
                    if theme::nav_item(ui, page.label(), self.page == page, badge.as_deref())
                        .clicked()
                    {
                        goto = Some(page);
                    }
                }
                if let Some(page) = goto {
                    self.page = page;
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(4.0);
                    let connected = self
                        .snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.connected)
                        .unwrap_or(false);
                    let busy = self.busy();
                    if connected {
                        let width = ui.available_width();
                        let button = egui::Button::new(
                            RichText::new("停止代理")
                                .size(13.5)
                                .color(egui::Color32::WHITE),
                        )
                        .fill(DANGER)
                        .stroke(egui::Stroke::NONE)
                        .rounding(egui::Rounding::same(10.0))
                        .min_size(Vec2::new(width, 36.0));
                        if ui.add_enabled(!busy, button).clicked() {
                            self.disconnect();
                        }
                    } else {
                        hint(ui, "在代理页选一种模式即可开始");
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::status_pill(ui, connected);
                        if let Some(snapshot) = &self.snapshot {
                            if connected {
                                ui.label(
                                    RichText::new(snapshot.target_label.clone())
                                        .size(11.5)
                                        .color(MUTED),
                                );
                            }
                        }
                    });
                    ui.add_space(4.0);
                    // 线路名只在连上时出现：没连接时这行只是噪音。
                    if connected {
                        if let Some(name) = self
                            .snapshot
                            .as_ref()
                            .and_then(|snapshot| snapshot.selected.clone())
                        {
                            ui.label(RichText::new(truncate(&name, 18)).size(11.5).color(FAINT));
                        }
                    }
                });
            });
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let (title, subtitle) = match self.page {
            Page::Home => (
                "代理",
                if self
                    .snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.connected)
                    .unwrap_or(false)
                {
                    "连接正常，实时状态每 5 秒刷新"
                } else {
                    "点下面的代理模式即可开始；游戏库可以按区服单独加速"
                },
            ),
            Page::Library => ("游戏库", "只显示本机已安装的游戏，选中后可单独加速"),
            Page::Nodes => ("节点", "延迟越低越好；手动选一条线路后会锁定它"),
            Page::Subscriptions => ("订阅", "粘贴机场订阅链接即可导入，可随时刷新或删除"),
            Page::Settings => ("设置", "改动会立即保存；已连接时会按新设置重建连接"),
            Page::Logs => ("日志", "排查问题时先看程序日志，再看内核日志"),
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(bold(title, 21.0, TEXT));
                ui.add_space(3.0);
                ui.label(RichText::new(subtitle).size(12.5).color(MUTED));
            });
            if self.page == Page::Home {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(snapshot) = &self.snapshot {
                        if snapshot.test_running {
                            hint(
                                ui,
                                &format!("测速中 {}/{}", snapshot.tested, snapshot.total),
                            );
                        }
                    }
                });
            }
        });
        ui.add_space(16.0);
    }
}

pub fn truncate(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let head: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{head}…")
}

/// 后台任务不能直接碰 `self`：写一条提示就投进这个全局队列，界面每帧取走。
///
/// 用全局静态而不是 thread_local——后台任务跑在 tokio 的工作线程上。
pub fn notify_call(text: impl Into<String>, error: bool) {
    let mut queue = TOASTS.lock().unwrap_or_else(|broken| broken.into_inner());
    queue.push((text.into(), error));
}

/// 订阅页状态行（导入/刷新/删除的结果）。早先只写"正在导入…"，成功失败都不改，
/// 那行字会一直停在那里，用户以为程序卡住了。
pub fn notify_status(text: impl Into<String>, error: bool) {
    let mut sink = SUB_STATUS
        .lock()
        .unwrap_or_else(|broken| broken.into_inner());
    *sink = Some((text.into(), error));
}

static TOASTS: std::sync::Mutex<Vec<(String, bool)>> = std::sync::Mutex::new(Vec::new());
static UPDATE_SINK: std::sync::Mutex<Option<UpdateState>> = std::sync::Mutex::new(None);
static SUB_STATUS: std::sync::Mutex<Option<(String, bool)>> = std::sync::Mutex::new(None);

impl eframe::App for XfApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(500));

        // 自检截图：上一帧请求的图在这里落盘，然后换下一页。
        if self.capture.is_some() {
            let shot = ctx.input(|input| {
                input.events.iter().find_map(|event| match event {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(image) = shot {
                let done = self
                    .capture
                    .as_mut()
                    .map(|capture| capture.take(&image))
                    .unwrap_or(false);
                if done {
                    if let Some(dir) = self
                        .capture
                        .as_ref()
                        .map(|capture| capture.dir().to_path_buf())
                    {
                        println!("界面截图已保存到 {}", dir.display());
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
            ctx.request_repaint();
        }

        // 点 × 是收进托盘继续加速；但自己发起的退出不能被这条拦下来，
        // 否则「退出」只是把窗口藏起来，进程还在后台占着端口和 exe。
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if cancels_close(self.tray.is_some(), self.closing()) && close_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if let Some(command) = self.tray.as_ref().and_then(|tray| tray.poll()) {
            match command {
                TrayCommand::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayCommand::Disconnect => self.disconnect(),
                TrayCommand::Elevate => self.begin_shutdown(ctx, ShutdownKind::Elevate),
                TrayCommand::Quit => self.begin_shutdown(ctx, ShutdownKind::Exit),
            }
        }

        // 退出的第二步：断开完成（或超时）后关窗口；提权那条先把管理员实例拉起来。
        if self.closing() {
            let (ready, kind) = self
                .shutdown
                .as_ref()
                .map(|shutdown| {
                    (
                        shutdown_ready(
                            shutdown.done.load(Ordering::SeqCst),
                            shutdown.started.elapsed(),
                        ),
                        shutdown.kind,
                    )
                })
                .unwrap_or((false, ShutdownKind::Exit));
            if ready {
                let failure = if kind == ShutdownKind::Elevate {
                    match std::env::current_exe() {
                        Ok(exe) => {
                            let path = exe.to_string_lossy().to_string();
                            // 带一个 --elevated：新进程要等旧进程放开单实例锁，不能立刻放弃。
                            if xf_win::admin::restart_elevated(&path, "--elevated") {
                                None
                            } else {
                                Some("提权被取消，继续使用当前实例")
                            }
                        }
                        Err(_) => Some("找不到程序路径，无法以管理员重启"),
                    }
                } else {
                    None
                };
                match failure {
                    // 提权失败（用户点了"否"）就退回正常状态，别把窗口关掉。
                    Some(text) => {
                        self.shutdown = None;
                        self.toast(text, true);
                    }
                    None => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                }
            }
            ctx.request_repaint();
        }

        self.poll_detect();
        self.drain_async_results();
        self.take_snapshot();

        // 本机游戏还在扫描时先别截：游戏库页会停在占位态。
        let mut shot_page = false;
        if self.snapshot.is_some() && !self.detect_pending {
            if let Some(page) = self.capture.as_mut().and_then(|capture| capture.page()) {
                self.page = page;
                shot_page = true;
            }
        } else if self.capture.is_some() {
            ctx.request_repaint();
        }

        if let (Some(tray), Some(snapshot)) = (self.tray.as_mut(), self.snapshot.as_ref()) {
            tray.sync(snapshot.connected, snapshot.selected.as_deref());
        }

        self.sidebar(ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(26.0, 20.0)),
            )
            .show(ctx, |ui| {
                // 窗口拉宽时正文按列居中，不让卡片跟着拉成一条长带。
                let available = ui.available_width();
                let column = available.min(CONTENT_MAX_WIDTH);
                let pad = ((available - column) / 2.0).max(0.0);
                ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(column);
                        self.header(ui);
                        let snapshot = self.snapshot.clone();
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| match self.page {
                                Page::Home => home::show(self, ui, snapshot.as_ref()),
                                Page::Library => library::show(self, ui, snapshot.as_ref()),
                                Page::Nodes => nodes::show(self, ui, snapshot.as_ref()),
                                Page::Subscriptions => subscriptions::show(self, ui),
                                Page::Settings => settings::show(self, ui, snapshot.as_ref()),
                                Page::Logs => logs::show(self, ui, snapshot.as_ref()),
                            });
                    });
                });
            });

        if shot_page {
            if let Some(capture) = self.capture.as_mut() {
                capture.request();
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            ctx.request_repaint();
        }

        if let Some(toast) = &self.toast {
            if toast.at.elapsed() < Duration::from_secs(4) {
                let (fill, fg) = if toast.error {
                    (DANGER_SOFT, DANGER)
                } else {
                    (Color32::from_rgb(0x0F, 0x17, 0x2A), Color32::WHITE)
                };
                egui::Area::new("toast".into())
                    .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -28.0))
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(fill)
                            .rounding(egui::Rounding::same(10.0))
                            .inner_margin(egui::Margin::symmetric(14.0, 9.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(&toast.text).size(13.0).color(fg));
                            });
                    });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cancels_close, shutdown_ready, truncate};
    use std::time::Duration;

    /// 断开完成就关窗：别为了"优雅"让用户等下一次超时。
    #[test]
    fn shutdown_closes_once_disconnect_finishes() {
        assert!(shutdown_ready(true, Duration::from_millis(1)));
    }

    /// 断开卡住也要能退出，否则用户会被困在一个退不掉的窗口里。
    #[test]
    fn shutdown_closes_after_the_timeout_even_if_disconnect_hangs() {
        assert!(!shutdown_ready(false, Duration::from_secs(7)));
        assert!(shutdown_ready(false, Duration::from_secs(8)));
    }

    /// 托盘拦关窗只拦用户的 ×；退出自己发起的关窗必须放行，否则进程永远退不掉。
    #[test]
    fn tray_only_swallows_the_users_own_close() {
        assert!(cancels_close(true, false), "用户点 × 收进托盘");
        assert!(!cancels_close(true, true), "退出中的关窗请求要放行");
        assert!(!cancels_close(false, false), "没有托盘就正常关窗");
    }

    /// 截断后总长度不超过上限（省略号算一个字符）。
    #[test]
    fn truncate_stops_at_the_requested_length() {
        assert_eq!(truncate("绝区零", 6), "绝区零");
        let cut = truncate("绝区零国际服节点", 4);
        assert_eq!(cut, "绝区零…");
        assert_eq!(cut.chars().count(), 4);
    }
}
