//! 界面外壳：左侧导航 + 右侧内容区。
//!
//! 页面本身在同目录的几个文件里，按「一页一件事」拆开：
//! 首页（连接与实时状态）、节点、订阅、设置、日志。
//!
//! 状态读取刻意用 `try_lock`：常驻循环会长时间持有引擎锁跑测速，
//! 界面抢不到锁时继续显示上一帧的快照，而不是把窗口卡住或显示成空状态。

mod capture;
mod home;
mod logs;
mod nodes;
mod settings;
mod subscriptions;

use crate::engine::{now_ms, AccelTarget, Engine, SharedStatus, TestIntent};
use crate::theme::{self, *};
use crate::tray::Tray;
use eframe::egui;
use egui::{Align2, Color32, RichText, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::Mutex;
use xf_core::settings::Settings;

/// 一页 = 侧栏一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Nodes,
    Subscriptions,
    Settings,
    Logs,
}

impl Page {
    pub const ALL: [Page; 5] = [
        Page::Home,
        Page::Nodes,
        Page::Subscriptions,
        Page::Settings,
        Page::Logs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::Home => "代理",
            Page::Nodes => "节点",
            Page::Subscriptions => "订阅",
            Page::Settings => "设置",
            Page::Logs => "日志",
        }
    }
}

/// 节点列表行：延迟、类型、地址都在这一格里备齐，页面只管排版。
#[derive(Clone)]
pub struct NodeRow {
    pub name: String,
    pub kind: String,
    pub server: String,
    pub latency: Option<f64>,
    /// 这一轮测过没有：测过但没通要显示「不可用」，没测过只显示「--」。
    pub tested: bool,
    /// 所属订阅 ID：节点页顶部只显示当前选中的订阅。
    pub subscription_id: u32,
}

/// 引擎状态的一次快照。
#[derive(Clone)]
pub struct Snapshot {
    pub connected: bool,
    pub target_label: String,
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
    pub connections: u64,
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

/// 一次检查出来的可用更新（版本号、下载信息与已清洗的更新日志）。
#[derive(Clone)]
pub struct UpdateRelease {
    pub version: String,
    pub url: String,
    pub file_name: String,
    pub size: u64,
    pub notes: Vec<String>,
}

#[derive(Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    Latest,
    Available(UpdateRelease),
    Downloading {
        release: UpdateRelease,
        downloaded: u64,
        total: u64,
    },
    Downloaded {
        release: UpdateRelease,
        path: PathBuf,
    },
    Installing {
        version: String,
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
    /// 和引擎同一个数据目录：`--data-dir` 指定目录时，订阅导入/删除必须跟着走，
    /// 不能各自去读默认的 %APPDATA%。
    pub store: crate::store::DataStore,
    pub page: Page,
    pub snapshot: Option<Snapshot>,

    pub node_query: String,
    /// 节点列表排序/筛选状态（只在本次运行内保留）。
    pub node_sort_latency: bool,
    pub node_only_available: bool,
    /// 节点页当前选中的订阅 ID。
    pub node_subscription: Option<u32>,
    /// 收藏的节点名，固定排在节点列表最前，落盘到 data/favorites.json。
    pub favorite_nodes: Vec<String>,

    pub sub_url: String,
    pub sub_message: Option<(String, bool)>,
    /// 订阅列表缓存：`nodes.json` 里带着全部节点，每帧重读太浪费。
    pub subs: Vec<crate::store::SubscriptionEntry>,
    pub subs_loaded: bool,
    /// 订阅页正在改名的订阅与输入框内容。
    pub sub_rename_id: Option<u32>,
    pub sub_rename_input: String,
    sub_busy_prev: bool,
    /// 订阅自动更新设置（界面即时反映，落盘由引擎负责）。
    pub auto_update_subscription: bool,
    pub subscription_update_interval: u64,

    pub port_input: String,
    pub tun_mode: bool,
    /// 设置页里尚未保存的接管方式选择；只有点“保存设置”才写进 tun_mode。
    pub tun_draft: Option<bool>,

    pub log_source: LogSource,
    pub log_only_errors: bool,

    pub update_state: UpdateState,
    /// 更新弹窗是否打开：有可用更新、下载完成或启动后展示更新日志时弹出。
    update_popup_open: bool,
    /// 本版刚更新完时待展示的更新日志（版本号、条目）。
    whats_new: Option<(String, Vec<String>)>,
    /// 安装更新时用来退出主线程消息循环。
    main_thread_id: u32,

    pub toast: Option<Toast>,

    /// 建连/断开/改设置这类会动到内核的操作。
    pub op_busy: Arc<AtomicBool>,
    /// 订阅网络请求。
    pub sub_busy: Arc<AtomicBool>,
    /// 更新检查。
    pub update_busy: Arc<AtomicBool>,
    /// 没有托盘时点窗口关闭：先断开代理再真正退出，别留下指向死端口的系统代理。
    quit_when_idle: bool,
    quit_disconnect_started: bool,
    closing_now: bool,

    /// 开发者自检：逐页截图（`--capture <目录>`）。
    capture: Option<capture::Capture>,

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
        let favorite_nodes = store.load_favorites();
        let whats_new = store
            .take_pending_update()
            .filter(|(version, _)| version == env!("CARGO_PKG_VERSION"));
        let mut app = Self {
            engine,
            runtime,
            shared,
            store,
            port_input: u32::from(settings.mixed_port()).to_string(),
            tun_mode: settings.tun_enabled(),
            tun_draft: None,
            page: Page::Home,
            snapshot: None,
            node_query: String::new(),
            node_sort_latency: false,
            node_only_available: false,
            node_subscription: None,
            favorite_nodes,
            sub_url: String::new(),
            sub_message: None,
            subs: Vec::new(),
            subs_loaded: false,
            sub_rename_id: None,
            sub_rename_input: String::new(),
            sub_busy_prev: false,
            auto_update_subscription: settings.auto_update_subscription,
            subscription_update_interval: settings.subscription_update_interval_minutes(),
            log_source: LogSource::App,
            log_only_errors: false,
            update_state: UpdateState::Idle,
            update_popup_open: false,
            whats_new,
            main_thread_id: xf_win::window::current_thread_id(),
            toast: None,
            op_busy: Arc::new(AtomicBool::new(false)),
            sub_busy: Arc::new(AtomicBool::new(false)),
            update_busy: Arc::new(AtomicBool::new(false)),
            quit_when_idle: false,
            quit_disconnect_started: false,
            closing_now: false,
            capture: None,

            tray,
        };

        app.spawn_tick_loop();
        app.spawn_startup_test();
        app.spawn_auto_subscription_update();
        app.reload_subs();
        app
    }

    /// 重新读一次订阅列表（导入/刷新/删除之后调用）。
    pub fn reload_subs(&mut self) {
        self.subs = self.store.load_subscriptions();
        self.subs_loaded = true;
    }

    /// 收藏/取消收藏节点：直接写 favorites.json，不触碰内核与连接。
    pub fn toggle_favorite(&mut self, name: &str) {
        if let Some(position) = self.favorite_nodes.iter().position(|item| item == name) {
            self.favorite_nodes.remove(position);
        } else {
            self.favorite_nodes.push(name.to_string());
        }
        if let Err(error) = self.store.save_favorites(&self.favorite_nodes) {
            self.toast(format!("收藏保存失败: {error}"), true);
        }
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
                if !error.contains("取消") {
                    guard.push_log("warn", &format!("启动测速未能开始: {error}"));
                }
            }
        });
    }

    /// 定时检查订阅是否到期并自动刷新：节点没变就只更新流量/到期信息，
    /// 不打断当前连接；节点变了才按刷新流程重载并重测。
    fn spawn_auto_subscription_update(&self) {
        let engine = self.engine.clone();
        let shared = self.shared.clone();
        let store = self.store.clone();
        let sub_busy = self.sub_busy.clone();
        self.runtime.spawn(async move {
            let mut retry_at: i64 = 0;
            // 启动后稍等一会儿再检查：先让启动预热测速把窗口画出来。
            tokio::time::sleep(Duration::from_secs(15)).await;
            loop {
                let settings = store.load_settings();
                if !settings.auto_update_subscription {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                }
                let now = now_ms();
                if now < retry_at {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                }
                let interval = settings.subscription_update_interval_minutes();
                let due = store.load_subscriptions().into_iter().any(|entry| {
                    !entry.url.trim().is_empty()
                        && xf_core::subscription::update_due(&entry.imported_at, now, interval)
                });
                if !due {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                }
                if sub_busy
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                }
                // 自动更新也走同一套互斥：先让正在跑的测速收手，期间不放新的测速进来。
                shared.begin_reload();
                let outcomes = crate::subscriptions::refresh_due(&store, now, interval).await;
                let mut updated = 0usize;
                let mut unchanged = 0usize;
                let mut changed = false;
                let mut failed: Vec<String> = Vec::new();
                for outcome in outcomes {
                    match outcome.result {
                        Ok(report) => {
                            updated += 1;
                            if report.nodes_changed {
                                changed = true;
                            } else {
                                unchanged += 1;
                            }
                        }
                        Err(error) => failed.push(format!("{}（{}）", outcome.name, error)),
                    }
                }
                {
                    let mut guard = engine.lock().await;
                    if changed {
                        guard.reload_nodes().await;
                        let summary = format!(
                            "自动更新订阅: {} 条已更新{}",
                            updated,
                            if failed.is_empty() {
                                String::new()
                            } else {
                                format!("，{} 条失败: {}", failed.len(), failed.join("、"))
                            }
                        );
                        guard.push_log(if failed.is_empty() { "info" } else { "warn" }, &summary);
                        notify_status(summary, !failed.is_empty());
                    } else {
                        guard.cancel_reload().await;
                        if updated > 0 {
                            let summary = format!(
                                "自动更新订阅: {} 条已检查，节点未变化（其中 {} 条仅更新流量信息）",
                                updated, unchanged
                            );
                            guard.push_log("info", &summary);
                            notify_status(summary, false);
                        }
                        if !failed.is_empty() {
                            let summary = format!("自动更新订阅失败: {}", failed.join("、"));
                            guard.push_log("warn", &summary);
                            notify_status(summary, true);
                        }
                    }
                }
                if !failed.is_empty() {
                    // 失败的订阅 5 分钟后再试，别每半分钟就打一次接口。
                    retry_at = now + 5 * 60_000;
                } else {
                    retry_at = 0;
                }
                sub_busy.store(false, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
    }

    /// 修改自动更新订阅设置：立即落盘，自动更新任务下一拍按新设置执行。
    pub fn set_auto_subscription_update(&mut self, enabled: bool, interval_minutes: u64) {
        let interval = interval_minutes.clamp(
            xf_core::settings::MIN_SUBSCRIPTION_UPDATE_INTERVAL,
            xf_core::settings::MAX_SUBSCRIPTION_UPDATE_INTERVAL,
        );
        self.auto_update_subscription = enabled;
        self.subscription_update_interval = interval;
        let engine = self.engine.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            guard.settings.auto_update_subscription = enabled;
            guard.settings.subscription_update_interval = interval;
            match guard.store.save_settings(&guard.settings) {
                Ok(()) => guard.push_log(
                    "info",
                    &format!(
                        "自动更新订阅: {}，间隔 {}",
                        if enabled { "已开启" } else { "已关闭" },
                        interval_label(interval)
                    ),
                ),
                Err(error) => notify_call(format!("保存订阅自动更新设置失败: {error}"), true),
            }
        });
    }

    // ------------------------------------------------------------ 动作

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    /// 下载诊断日志：把程序日志、内核日志（含历史文件）与环境信息写成一个文本文件，
    /// 写好后打开所在文件夹，用户可以直接把文件发给排障的人。
    pub fn download_logs(&mut self) {
        let snapshot = self.snapshot.clone();
        let header = format!(
            "程序版本: {}\n连接状态: {}\n代理目标: {}\n当前线路: {}\n接管方式: {}\n本地代理端口: {}\n内核版本: {}\n节点数量: {}\n网络: {}\n数据目录: {}",
            env!("CARGO_PKG_VERSION"),
            snapshot
                .as_ref()
                .map(|item| if item.connected { "已连接" } else { "未连接" })
                .unwrap_or("未知"),
            snapshot
                .as_ref()
                .map(|item| item.target_label.clone())
                .unwrap_or_default(),
            snapshot
                .as_ref()
                .and_then(|item| item.selected.clone())
                .unwrap_or_else(|| "自动选择".to_string()),
            snapshot
                .as_ref()
                .map(|item| if item.mode_tun { "TUN" } else { "系统代理" })
                .unwrap_or("未知"),
            snapshot.as_ref().map(|item| item.mixed_port).unwrap_or(0),
            snapshot
                .as_ref()
                .and_then(|item| item.core_version.clone())
                .unwrap_or_else(|| "未连接".to_string()),
            snapshot.as_ref().map(|item| item.nodes.len()).unwrap_or(0),
            snapshot
                .as_ref()
                .map(|item| item.net.clone())
                .unwrap_or_default(),
            self.store.data_dir().display()
        );
        match self.store.export_logs(&header) {
            Ok(path) => {
                let text = path.to_string_lossy().to_string();
                let _ = xf_win::admin::reveal_in_folder(&text);
                self.toast(format!("日志已下载: {text}"), false);
            }
            Err(error) => self.toast(format!("下载日志失败: {error}"), true),
        }
    }

    fn busy(&self) -> bool {
        self.op_busy.load(Ordering::SeqCst)
    }

    pub fn connect(&mut self, target: AccelTarget) {
        if self.busy() {
            return;
        }
        self.op_busy.store(true, Ordering::SeqCst);
        // 后台正在跑的测速（启动预热/定时测速）会一直占着引擎锁：
        // 不先让它收手，点下去要等当前这一批探测超时完才开始建连，感觉像「点了没反应」。
        self.shared.request_connect();
        let engine = self.engine.clone();
        let busy = self.op_busy.clone();
        let shared = self.shared.clone();
        let tunnel = if self.tun_mode {
            xf_core::config::TunnelMode::Tun
        } else {
            xf_core::config::TunnelMode::System
        };
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let result = guard.connect_or_switch(tunnel, target).await;
            // 建连流程结束后把取消标记复位，别让下一轮后台测速一启动就被判「已取消」。
            shared.clear_cancel();
            shared.clear_connect_pending();
            match result {
                Ok(()) => {
                    // 刚连上就起一轮测速：首批（上次最快的几条）测完立刻选线，
                    // 不必等全部节点测完——整轮在常驻循环里逐拍补测，界面不会被占住。
                    // 建连时已经按"最快 → 记住的线路"选过一条，这里只在自动选择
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

    pub fn measure(&mut self) {
        if self.busy() {
            return;
        }
        if self.shared.reload_pending() {
            self.toast("订阅正在更新，请稍后再测速", true);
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
                if self.busy() {
                    return;
                }
                let busy = self.op_busy.clone();
                busy.store(true, Ordering::SeqCst);
                let engine = self.engine.clone();
                self.runtime.spawn(async move {
                    let mut guard = engine.lock().await;
                    // 用户点「自动选择」：先解锁再挑最快。顺序反了的话
                    // select_fastest 会因为"还锁着"直接返回旧线路，按钮等于没反应。
                    if let Err(error) = guard.auto_select().await {
                        guard.push_log("error", &format!("自动选择失败: {error}"));
                        notify_call(format!("自动选择失败: {error}"), true);
                    }
                    busy.store(false, Ordering::SeqCst);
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
        if self
            .sub_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let url = self.sub_url.trim().to_string();
        if url.is_empty() {
            self.sub_busy.store(false, Ordering::SeqCst);
            self.sub_message = Some(("请先填写订阅链接".to_string(), true));
            return;
        }
        self.sub_message = Some(("正在导入…".to_string(), false));
        // 先打断正在跑的测速：否则它会继续探测旧节点、占着引擎锁，刷新得排队等一整批。
        self.shared.begin_reload();
        let engine = self.engine.clone();
        let shared = self.shared.clone();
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
                    SUB_IMPORTED.store(true, Ordering::SeqCst);
                    None
                }
                Err(error) => {
                    let mut guard = engine.lock().await;
                    guard.push_log("error", &format!("导入失败: {error}"));
                    guard.cancel_reload().await;
                    notify_status(format!("导入失败: {error}"), true);
                    Some(error)
                }
            };
            shared.end_reload();
            busy.store(false, Ordering::SeqCst);
            if let Some(error) = outcome {
                notify_call(format!("导入失败: {error}"), true);
            }
        });
    }

    pub fn refresh_subscription(&mut self, id: u32) {
        if self
            .sub_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        self.sub_message = Some(("正在刷新…".to_string(), false));
        // 刷新与测速不能抢同一套内核配置：先取消当前测速轮次，下完新订阅再按新节点重测。
        self.shared.begin_reload();
        let engine = self.engine.clone();
        let shared = self.shared.clone();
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
                    let mut guard = engine.lock().await;
                    guard.push_log("error", &format!("刷新失败: {error}"));
                    guard.cancel_reload().await;
                    notify_status(format!("刷新失败: {error}"), true);
                    notify_call(format!("刷新失败: {error}"), true);
                }
            }
            shared.end_reload();
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// 订阅改名：同步写入 nodes.json，节点名称与连接都不受影响。
    pub fn rename_subscription(&mut self, id: u32) {
        let name = self.sub_rename_input.trim().to_string();
        if name.is_empty() {
            self.sub_message = Some(("订阅名称不能为空".to_string(), true));
            return;
        }
        match crate::subscriptions::rename(&self.store, id, &name) {
            Ok(()) => {
                self.reload_subs();
                self.sub_rename_id = None;
                self.sub_rename_input.clear();
                self.sub_message = Some(("订阅名称已保存".to_string(), false));
            }
            Err(error) => {
                self.sub_message = Some((format!("改名失败: {error}"), true));
            }
        }
    }

    pub fn remove_subscription(&mut self, id: u32, name: String) {
        // 删除也要占住 sub_busy：否则删完列表不重读（看着像没删掉），
        // 再点一次就会报"这条订阅已经不在了"。
        if self
            .sub_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        self.shared.begin_reload();
        let engine = self.engine.clone();
        let shared = self.shared.clone();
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
                    let mut guard = engine.lock().await;
                    guard.push_log("error", &format!("删除失败: {error}"));
                    guard.cancel_reload().await;
                    notify_status(format!("删除失败: {error}"), true);
                    notify_call(format!("删除失败: {error}"), true);
                }
            }
            shared.end_reload();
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
        let tun = self.tun_draft.unwrap_or(self.tun_mode);
        if tun && !xf_win::admin::is_elevated() {
            self.tun_draft = None;
            self.toast("TUN 模式需要管理员权限，请以管理员身份重新启动", true);
            return;
        }
        self.tun_mode = tun;
        self.tun_draft = None;
        self.op_busy.store(true, Ordering::SeqCst);
        let engine = self.engine.clone();
        let busy = self.op_busy.clone();
        self.runtime.spawn(async move {
            let mut guard = engine.lock().await;
            let result = guard
                .update_settings(|settings| {
                    settings.mixed_port = port;
                    settings.mode = if tun { "tun" } else { "system" }.to_string();
                })
                .await;
            match result {
                Ok(()) => notify_call("设置已保存".to_string(), false),
                Err(error) => notify_call(format!("保存失败: {error}"), true),
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    pub fn check_update(&mut self) {
        if self.update_busy.load(Ordering::SeqCst) {
            return;
        }
        self.update_busy.store(true, Ordering::SeqCst);
        self.update_state = UpdateState::Checking;
        self.update_popup_open = false;
        let engine = self.engine.clone();
        let busy = self.update_busy.clone();
        let store = self.store.clone();
        self.runtime.spawn(async move {
            let current = env!("CARGO_PKG_VERSION");
            match xf_net::updates::latest_release("xiaofengxfc/xf-jsQ", None).await {
                Ok(release) => {
                    let note = format!("检查更新: 最新 {}", release.version);
                    // 后台测速会长时间占着引擎锁：拿不到锁就直接写磁盘日志，别把检查结果卡住。
                    match engine.try_lock() {
                        Ok(mut guard) => guard.push_log("info", &note),
                        Err(_) => store.append_app_log(&format!(
                            "[{}] [info] {}",
                            xf_core::usage::local_datetime(now_ms()),
                            note
                        )),
                    }
                    let newest = xf_net::updates::newer_release(&release, current).cloned();
                    let state = match newest {
                        Some(found) => {
                            let asset = xf_net::updates::pick_installer(&found.assets, &[".exe"])
                                .or_else(|| found.assets.first());
                            UpdateState::Available(UpdateRelease {
                                version: found.version.clone(),
                                url: asset.map(|item| item.url.clone()).unwrap_or_default(),
                                file_name: asset.map(|item| item.name.clone()).unwrap_or_default(),
                                size: asset.map(|item| item.size).unwrap_or(0),
                                notes: xf_net::updates::changelog_items(&found.notes),
                            })
                        }
                        None => UpdateState::Latest,
                    };
                    publish_update_state(state);
                }
                Err(error) => {
                    publish_update_state(UpdateState::Failed(error));
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// 在软件内下载更新安装包；进度写进更新状态，弹窗与设置页同步显示。
    pub fn download_update(&mut self, release: UpdateRelease) {
        if self.update_busy.load(Ordering::SeqCst) {
            return;
        }
        if release.url.trim().is_empty() {
            self.toast("这个版本没有可下载的安装包", true);
            return;
        }
        self.update_busy.store(true, Ordering::SeqCst);
        self.update_popup_open = true;
        self.update_state = UpdateState::Downloading {
            release: release.clone(),
            downloaded: 0,
            total: release.size,
        };
        let busy = self.update_busy.clone();
        let store = self.store.clone();
        self.runtime.spawn(async move {
            let target = store
                .updates_dir()
                .join(safe_file_name(&release.file_name, &release.version));
            let mut last_report = Instant::now();
            let progress_release = release.clone();
            let expected = Some(release.size).filter(|value| *value > 0);
            let result = xf_net::updates::download_to_with_progress(
                &release.url,
                &target,
                expected,
                move |downloaded, total| {
                    let total = total.unwrap_or(progress_release.size);
                    if downloaded == 0
                        || last_report.elapsed() >= Duration::from_millis(120)
                        || total == downloaded
                    {
                        last_report = Instant::now();
                        publish_update_state(UpdateState::Downloading {
                            release: progress_release.clone(),
                            downloaded,
                            total,
                        });
                    }
                },
            )
            .await;
            match result {
                Ok(_) => {
                    publish_update_state(UpdateState::Downloaded {
                        release: release.clone(),
                        path: target,
                    });
                }
                Err(error) => {
                    let detail = error
                        .strip_prefix("下载更新包失败: ")
                        .unwrap_or(&error)
                        .to_string();
                    notify_call(format!("下载更新失败: {detail}"), true);
                    // 回到可用状态：弹窗还在，用户可以重试，不会丢掉更新日志。
                    publish_update_state(UpdateState::Available(release));
                }
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// 退出前断开代理、启动安装程序；安装完成后重启会展示这一版的更新日志。
    pub fn install_update(&mut self) {
        let UpdateState::Downloaded { release, path } = self.update_state.clone() else {
            return;
        };
        if !path.is_file() {
            self.toast("安装包不存在，请重新下载", true);
            return;
        }
        let _ = self
            .store
            .save_pending_update(&release.version, &release.notes);
        self.update_state = UpdateState::Installing {
            version: release.version.clone(),
        };
        self.update_busy.store(true, Ordering::SeqCst);
        let engine = self.engine.clone();
        let shared = self.shared.clone();
        let store = self.store.clone();
        let busy = self.update_busy.clone();
        let main_thread_id = self.main_thread_id;
        self.runtime.spawn(async move {
            shared.cancel_test();
            let disconnected = tokio::time::timeout(Duration::from_secs(8), async {
                let mut guard = engine.lock().await;
                guard.disconnect().await
            })
            .await;
            if disconnected.is_err() {
                let _ = xf_win::proxy::restore(store.data_dir());
            }
            let path_text = path.to_string_lossy().to_string();
            if xf_win::admin::open_file(&path_text, "") {
                xf_win::window::exit_message_loop(main_thread_id);
                // 消息循环没能在时限内退出时强制结束，避免安装包一直等旧进程放手。
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(3));
                    std::process::exit(0);
                });
            } else {
                busy.store(false, Ordering::SeqCst);
                notify_call("启动安装程序失败（可能取消了权限确认）".to_string(), true);
                publish_update_state(UpdateState::Downloaded { release, path });
            }
        });
    }

    pub fn reopen_update_popup(&mut self) {
        self.update_popup_open = true;
    }

    fn show_update_popup(&mut self, ctx: &egui::Context) {
        if let Some((version, notes)) = self.whats_new.clone() {
            let mut close = false;
            show_modal(ctx, "whats-new-modal", 500.0, |ui| {
                ui.label(bold("更新完成", 18.0, TEXT));
                ui.add_space(6.0);
                hint(ui, &format!("已更新到 v{version}"));
                ui.add_space(12.0);
                section_title(ui, "更新日志");
                ui.add_space(8.0);
                render_changelog(ui, &notes);
                ui.add_space(14.0);
                if primary_button(ui, "知道了", true).clicked() {
                    close = true;
                }
            });
            if close {
                self.whats_new = None;
            }
            return;
        }
        if !self.update_popup_open {
            return;
        }
        match self.update_state.clone() {
            UpdateState::Available(release) => {
                let mut download = false;
                let mut close = false;
                show_modal(ctx, "update-modal", 520.0, |ui| {
                    ui.label(bold(format!("发现新版本 v{}", release.version), 18.0, TEXT));
                    ui.add_space(5.0);
                    hint(
                        ui,
                        &format!(
                            "v{} → v{} · 安装包约 {}",
                            env!("CARGO_PKG_VERSION"),
                            release.version,
                            format_size(release.size)
                        ),
                    );
                    ui.add_space(12.0);
                    section_title(ui, "更新日志");
                    ui.add_space(8.0);
                    render_changelog(ui, &release.notes);
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, "立即更新", !release.url.is_empty()).clicked() {
                            download = true;
                        }
                        ui.add_space(6.0);
                        if ghost_button(ui, "稍后", true).clicked() {
                            close = true;
                        }
                    });
                });
                if download {
                    self.download_update(release);
                }
                if close {
                    self.update_popup_open = false;
                }
            }
            UpdateState::Downloading {
                release,
                downloaded,
                total,
            } => {
                let mut hide = false;
                show_modal(ctx, "update-modal", 520.0, |ui| {
                    ui.label(bold(
                        format!("正在下载更新 v{}", release.version),
                        17.0,
                        TEXT,
                    ));
                    ui.add_space(6.0);
                    hint(ui, "安装包在软件内下载，完成后即可直接安装。");
                    ui.add_space(12.0);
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
                    ui.add_space(14.0);
                    if ghost_button(ui, "后台下载", true).clicked() {
                        hide = true;
                    }
                });
                if hide {
                    self.update_popup_open = false;
                }
            }
            UpdateState::Downloaded { release, path } => {
                let mut install = false;
                let mut close = false;
                show_modal(ctx, "update-modal", 480.0, |ui| {
                    ui.label(bold(format!("更新已下载 v{}", release.version), 18.0, TEXT));
                    ui.add_space(6.0);
                    hint(
                        ui,
                        &format!(
                            "安装包已保存到 {}，安装时程序会自动退出并还原系统代理。",
                            path.display()
                        ),
                    );
                    ui.add_space(12.0);
                    section_title(ui, "更新日志");
                    ui.add_space(8.0);
                    render_changelog(ui, &release.notes);
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, "立即安装并重启", true).clicked() {
                            install = true;
                        }
                        ui.add_space(6.0);
                        if ghost_button(ui, "稍后", true).clicked() {
                            close = true;
                        }
                    });
                });
                if install {
                    self.install_update();
                }
                if close {
                    self.update_popup_open = false;
                }
            }
            UpdateState::Installing { version } => {
                show_modal(ctx, "update-modal", 440.0, |ui| {
                    ui.label(bold(format!("正在安装 v{version}"), 17.0, TEXT));
                    ui.add_space(8.0);
                    hint(ui, "正在退出程序并启动安装程序，请稍候…");
                });
            }
            _ => {}
        }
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
            let previous = std::mem::replace(&mut self.update_state, state);
            match &self.update_state {
                UpdateState::Available(_) => {
                    if matches!(previous, UpdateState::Checking) {
                        self.update_popup_open = true;
                    }
                }
                UpdateState::Downloaded { .. } => {
                    self.update_popup_open = true;
                }
                UpdateState::Latest => {
                    if matches!(previous, UpdateState::Checking) {
                        self.toast("已经是最新版本", false);
                    }
                }
                UpdateState::Failed(error) => {
                    if matches!(previous, UpdateState::Checking) {
                        self.toast(format!("检查更新失败: {error}"), true);
                    }
                }
                _ => {}
            }
        }
        let status = SUB_STATUS
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
            .take();
        if let Some(status) = status {
            self.sub_message = Some(status);
        }
        if SUB_IMPORTED.swap(false, Ordering::SeqCst) {
            self.sub_url.clear();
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
                latency: latencies.get(node.name.as_str()).copied().flatten(),
                tested: latencies.contains_key(node.name.as_str()),
                subscription_id: guard.node_owners.get(&node.name).copied().unwrap_or(0),
            })
            .collect();
        let connected_since = guard.connected_since();
        let mode_tun = guard.settings.tun_enabled();
        self.snapshot = Some(Snapshot {
            connected: guard.connected,
            target_label: guard.target.label(),
            rule: guard.target.is_rule(),
            selected: guard.selected.clone(),
            nodes,
            usage_ms: guard.usage().total_ms,
            connected_since,
            core_version: guard.core_version.clone(),
            mode_tun,
            mixed_port: guard.active_port(),
            net: shared.net_label(),
            down_bps: shared.down_bps.load(Ordering::SeqCst),
            up_bps: shared.up_bps.load(Ordering::SeqCst),
            connections: shared.connections.load(Ordering::SeqCst),
            test_running: shared.test_running.load(Ordering::SeqCst),
            tested: shared.tested.load(Ordering::SeqCst),
            total: shared.total.load(Ordering::SeqCst),
            alive: shared.alive.load(Ordering::SeqCst),
            logs: guard
                .logs
                .iter()
                .rev()
                .take(500)
                .rev()
                .map(|line| {
                    (
                        line.level.clone(),
                        format!("{} [{}] {}", line.at, line.level, line.line),
                    )
                })
                .collect(),
            core_logs: guard
                .core_logs()
                .iter()
                .rev()
                .take(500)
                .rev()
                .map(|line| {
                    (
                        line.level.clone(),
                        format!("{} [{}] {}", line.at, line.level, line.line),
                    )
                })
                .collect(),
        });
        // 连接时可能把不支持的 TUN 偏好回退为系统代理（或按设置重建后换了模式），
        // 连接按钮必须跟着引擎实际保存的模式走，不能停在旧值。
        self.tun_mode = mode_tun;
    }

    fn apply_shared(&mut self, shared: &Arc<SharedStatus>) {
        if let Some(snapshot) = self.snapshot.as_mut() {
            snapshot.net = shared.net_label();
            snapshot.down_bps = shared.down_bps.load(Ordering::SeqCst);
            snapshot.up_bps = shared.up_bps.load(Ordering::SeqCst);
            snapshot.connections = shared.connections.load(Ordering::SeqCst);
            snapshot.test_running = shared.test_running.load(Ordering::SeqCst);
            snapshot.tested = shared.tested.load(Ordering::SeqCst);
            snapshot.total = shared.total.load(Ordering::SeqCst);
            snapshot.alive = shared.alive.load(Ordering::SeqCst);
            // 连接状态也要跟着走：建连后引擎会立刻测一轮速（几十秒到几分钟），
            // 那段时间锁一直被占着，只更新速度条的话界面会一直显示「未代理」。
            snapshot.connected = shared.is_connected();
            // 本次连接开始时刻同样走共享量：否则测速占着引擎锁时秒表停在 00:00:00，
            // 等锁放开再一下跳到测速结束的秒数。
            snapshot.connected_since = if snapshot.connected {
                shared.connected_since()
            } else {
                None
            };
            // 线路偏好走共享量，未连接时扫指也保留选中高亮；断开后共享里会发布为空。
            snapshot.selected = shared.node_name();
            let label = shared.target_label();
            if !label.is_empty() {
                snapshot.rule = label == "规则代理";
                snapshot.target_label = label;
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
                        let button =
                            egui::Button::new(RichText::new("停止代理").size(13.5).color(DANGER))
                                .fill(SURFACE)
                                .stroke(egui::Stroke::new(1.0_f32, BORDER))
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
                            ui.label(RichText::new(truncate(&name, 14)).size(11.5).color(FAINT));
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
                    "点下面的代理模式即可开始"
                },
            ),
            Page::Nodes => ("节点", "延迟越低越好；手动选一条线路后会锁定它"),
            Page::Subscriptions => ("订阅", "粘贴机场订阅链接即可导入，可随时刷新或删除"),
            Page::Settings => ("设置", "改完点保存设置生效；已连接时会按新设置重建连接"),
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

/// 自动更新间隔的短标签：界面上统一显示成小时/分钟。
pub fn interval_label(minutes: u64) -> String {
    if minutes >= 60 && minutes % 60 == 0 {
        format!("{} 小时", minutes / 60)
    } else {
        format!("{minutes} 分钟")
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

/// 安装包文件名只保留安全字符；不是 `.exe` 或为空时按版本号兜底。
pub fn safe_file_name(name: &str, version: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('.').trim_matches('_');
    if cleaned.is_empty() || !cleaned.to_lowercase().ends_with(".exe") {
        format!("XF-Accelerator-Setup-{version}.exe")
    } else {
        cleaned.to_string()
    }
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let value = bytes as f64;
    if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

fn publish_update_state(state: UpdateState) {
    *UPDATE_SINK
        .lock()
        .unwrap_or_else(|broken| broken.into_inner()) = Some(state);
}

/// 更新弹窗的遮罩 + 居中卡片：窗口标题栏隐藏，正文里自己排标题与按钮。
fn show_modal<R>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(format!("{id}-backdrop")))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, egui::Rounding::ZERO, Color32::from_black_alpha(96));
        });
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(SURFACE)
                .stroke(egui::Stroke::new(1.0_f32, BORDER))
                .rounding(egui::Rounding::same(16.0))
                .shadow(egui::epaint::Shadow {
                    offset: Vec2::new(0.0, 8.0),
                    blur: 24.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(28),
                })
                .inner_margin(egui::Margin::same(22.0))
                .show(ui, |ui| {
                    ui.set_width(width);
                    add(ui)
                })
                .inner
        })
        .inner
}

fn render_changelog(ui: &mut egui::Ui, notes: &[String]) {
    if notes.is_empty() {
        hint(ui, "本次更新包含稳定性改进。");
        return;
    }
    egui::ScrollArea::vertical()
        .id_source("update-changelog")
        .max_height(240.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            for item in notes {
                ui.label(RichText::new(format!("· {item}")).size(12.5).color(MUTED));
            }
        });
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
/// 导入成功后由下一帧清空订阅输入框：失败了不能把用户刚贴的链接清掉。
static SUB_IMPORTED: AtomicBool = AtomicBool::new(false);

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

        // 点 × 是收进托盘继续加速；托盘菜单的退出/提权/停止代理/显示窗口
        // 由独立线程处理（见 tray::TrayHost），不依赖窗口隐藏后的界面帧。
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if crate::tray::take_show_sync() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if close_requested && !self.closing_now {
            if self.tray.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                // 先最小化再隐藏：单纯隐藏时 eframe 会给隐藏窗口反复排重绘，事件循环空转烧满
                // 一个核，托盘「退出」投递的 WM_QUIT 也会被这轮 PeekMessage 吃掉。
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else if !self.quit_when_idle {
                // 没有托盘：点 × 直接退出前必须先断开代理，否则系统代理会指向死端口。
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quit_when_idle = true;
                ctx.request_repaint();
            } else {
                // 正在断开期间又点了一次关闭：等断开流程收尾。
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        if self.quit_when_idle && !self.busy() {
            if !self.quit_disconnect_started {
                self.quit_disconnect_started = true;
                self.disconnect();
                ctx.request_repaint();
            } else {
                self.quit_when_idle = false;
                self.closing_now = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }

        self.drain_async_results();
        self.take_snapshot();

        // 自检截图：引擎状态还没拿到时先别截，页面会停在占位态。
        let mut shot_page = false;
        if self.snapshot.is_some() {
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

        self.show_update_popup(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // 兜底：无论从哪条路径关掉窗口，都不把指向空端口的系统代理留给用户。
        if xf_win::proxy::has_backup(self.store.data_dir()) {
            if let Err(error) = xf_win::proxy::restore(self.store.data_dir()) {
                self.store.append_app_log(&format!(
                    "[{}] [error] 退出时还原系统代理失败: {error}",
                    xf_core::usage::local_datetime(now_ms())
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{safe_file_name, truncate};

    /// 截断后总长度不超过上限（省略号算一个字符）。
    #[test]
    fn truncate_stops_at_the_requested_length() {
        assert_eq!(truncate("绝区零", 6), "绝区零");
        let cut = truncate("绝区零国际服节点", 4);
        assert_eq!(cut, "绝区零…");
        assert_eq!(cut.chars().count(), 4);
    }

    /// 安装包文件名要安全落盘：路径分隔符等字符会被替换，非 exe 时按版本兜底。
    #[test]
    fn installer_file_names_are_safe() {
        assert_eq!(
            safe_file_name("XF-Accelerator-Setup-0.9.0.exe", "0.9.0"),
            "XF-Accelerator-Setup-0.9.0.exe"
        );
        assert_eq!(
            safe_file_name("../evil/latest.yml", "0.9.0"),
            "XF-Accelerator-Setup-0.9.0.exe"
        );
        assert_eq!(
            safe_file_name("", "0.9.0"),
            "XF-Accelerator-Setup-0.9.0.exe"
        );
    }
}
