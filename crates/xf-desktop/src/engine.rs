//! 应用引擎：把 core / mihomo / win / net 四个 crate 串成一个可运行的整体。
//!
//! 这里刻意不含任何界面代码——界面出问题时能立刻判断"不是逻辑层的锅"。
//! 判定本身（该不该测速、该不该换线、恢复额度）都在 `xf_core::session` 里，
//! 这一层只负责按判定去执行 IO。

use crate::store::DataStore;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use xf_core::config::{build_config, render_yaml, ConfigSettings, GameProfile, TunnelMode};
use xf_core::protocols::ProxyNode;
use xf_core::session::{
    auto_round_plan, core_exit_action, network_busy, pick_switch_target, AutoRound, CoreExitAction,
    DeadNodes, HealthCounter, NodeLatency, RecoverAction, RecoverReason, RecoveryState,
    NODE_FAILURE_THRESHOLD,
};
use xf_core::settings::Settings;
use xf_core::usage::UsageStats;
use xf_mihomo::client::CoreClient;
use xf_mihomo::process::{reap_stale, CoreProcess};
use xf_win::ports::{pick_free_port, pick_free_udp_port};

const MEASURE_CONCURRENCY: usize = 8;
const READY_TIMEOUT: Duration = Duration::from_secs(20);
/// 失败的节点补测一次：机场侧偶发丢包很常见，一次失败不代表线路不可用。
const MEASURE_RETRY_TIMEOUT_MS: u64 = 8000;

/// 建连的目标：全局代理、规则代理，或者只放行一款游戏（含它该走的区服节点）。
#[derive(Debug, Clone, Default)]
pub enum AccelTarget {
    /// 所有流量都走节点。
    #[default]
    Global,
    /// 按规则分流：国内地址与 Steam 下载直连，其余走节点。
    Rule,
    /// 只加速指定游戏；`profile` 为空时退化成「什么都不分流」的老行为。
    Game {
        profile: Option<GameProfile>,
        /// 区服对应的节点名（按优先级排好），内核的 GAME 组按这个顺序选。
        region_nodes: Vec<String>,
    },
}

impl AccelTarget {
    pub fn is_game(&self) -> bool {
        matches!(self, AccelTarget::Game { .. })
    }

    pub fn is_rule(&self) -> bool {
        matches!(self, AccelTarget::Rule)
    }

    /// 界面标题上显示的那句话。
    pub fn label(&self) -> String {
        match self {
            AccelTarget::Global => "全局代理".to_string(),
            AccelTarget::Rule => "规则代理".to_string(),
            AccelTarget::Game { profile, .. } => match profile {
                Some(profile) => format!("只加速 {}", profile.name),
                None => "游戏加速".to_string(),
            },
        }
    }
}

/// 界面线程要读的实时量。
///
/// 放在 Arc 里而不是 Engine 内部：`Engine` 被一把异步锁保护，全量测速一轮十几秒
/// 都持有这把锁，界面若也去抢锁读进度只能干等——这里用原子量绕开锁。
#[derive(Default)]
pub struct SharedStatus {
    pub test_running: AtomicBool,
    pub tested: AtomicUsize,
    pub total: AtomicUsize,
    pub alive: AtomicUsize,
    pub down_bps: AtomicU64,
    pub up_bps: AtomicU64,
    net: StdMutex<String>,
}

impl SharedStatus {
    pub fn net_label(&self) -> String {
        self.net
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    fn set_net(&self, value: String) {
        if let Ok(mut guard) = self.net.lock() {
            *guard = value;
        }
    }

    fn begin_test(&self, total: usize) {
        self.test_running.store(true, Ordering::SeqCst);
        self.total.store(total, Ordering::SeqCst);
        self.tested.store(0, Ordering::SeqCst);
        self.alive.store(0, Ordering::SeqCst);
    }

    fn end_test(&self) {
        self.test_running.store(false, Ordering::SeqCst);
    }

    fn clear_traffic(&self) {
        self.down_bps.store(0, Ordering::SeqCst);
        self.up_bps.store(0, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub at: String,
    pub level: String,
    pub line: String,
}

pub struct Engine {
    pub store: DataStore,
    pub settings: Settings,
    pub nodes: Vec<ProxyNode>,
    /// 内置游戏清单（几百款），游戏库页从这里取条目。
    pub games: Vec<xf_core::catalog::Game>,
    pub latencies: Vec<NodeLatency>,
    pub selected: Option<String>,
    pub connected: bool,
    pub health: HealthCounter,
    pub dead: DeadNodes,
    pub usage: UsageStats,
    pub logs: Vec<LogLine>,
    /// 界面要的实时量（测速进度、上下行速率、网络类型）。
    pub shared: Arc<SharedStatus>,
    /// 当前连接目标（全局 / 某款游戏），界面标题靠它区分。
    pub target: AccelTarget,
    /// 连接后从内核接口读到的版本号。
    pub core_version: Option<String>,
    secret: String,
    core: Option<CoreProcess>,
    client: Option<CoreClient>,
    connected_at: Option<i64>,
    mode: TunnelMode,
    recovery: RecoveryState,
    core_restarts: Vec<i64>,
    last_full_test_at: i64,
    last_health_at: i64,
    last_network_at: i64,
    last_traffic_at: i64,
    last_net_at: i64,
    traffic_totals: Option<(i64, u64, u64)>,
    network_fingerprint: String,
    node_failures: u32,
    /// 只有我们自己写过系统代理，断开时才还原——否则会把用户原本的关闭状态改成"关掉"。
    proxy_applied: bool,
}

/// 按连接目标算出内核配置参数。
///
/// 抽成纯函数是为了能在单元测试里直接断言三种模式生成的规则，不必真的起内核。
fn settings_for_target(settings: &Settings, target: &AccelTarget, secret: &str) -> ConfigSettings {
    let mut config = ConfigSettings::from_settings(settings);
    config.secret = secret.to_string();
    match target {
        AccelTarget::Global => {
            // 全局代理就是「一条不漏」：把设置里的国内直连也压掉。
            config.global_proxy = true;
            config.split_china = false;
            config.profile = None;
            config.region_nodes = Vec::new();
        }
        AccelTarget::Rule => {
            // 规则代理：国内域名与 Steam 下载直连，其余走节点。
            //
            // 这里不用 `split_china`（它带 `GEOIP,CN,DIRECT`）：那条规则要求内核
            // 先拿到 GeoIP 数据库，机器上没有 mmdb 时内核会现场下载并卡到启动超时
            // （`.probe/verify-desktop-modes.ps1` 实测复现过）。域名清单不依赖数据库。
            config.global_proxy = true;
            config.split_china = false;
            config.platform.extra_direct_rules = xf_core::config::cn_direct_rules();
            config.profile = None;
            config.region_nodes = Vec::new();
        }
        AccelTarget::Game {
            profile,
            region_nodes,
        } => {
            config.global_proxy = false;
            config.profile = profile.clone();
            config.region_nodes = region_nodes.clone();
        }
    }
    config
}

/// 一批节点并发测速：每批 `MEASURE_CONCURRENCY` 个，一批测完再下一批。
async fn measure_batch(
    client: &CoreClient,
    url: &str,
    names: &[String],
    timeout_ms: u64,
) -> Vec<NodeLatency> {
    let mut results = Vec::with_capacity(names.len());
    for chunk in names.chunks(MEASURE_CONCURRENCY) {
        let mut tasks = tokio::task::JoinSet::new();
        for name in chunk {
            let client = client.clone();
            let url = url.to_string();
            let name = name.clone();
            tasks.spawn(async move {
                let value = client.proxy_delay(&name, &url, timeout_ms).await.ok();
                NodeLatency {
                    name,
                    avg: value.map(|delay| delay as f64),
                }
            });
        }
        while let Some(joined) = tasks.join_next().await {
            if let Ok(item) = joined {
                results.push(item);
            }
        }
    }
    results
}

/// 日志里只留一小截节点名：一行里塞几十个全名没有可读性。
fn short_name(name: &str) -> String {
    const MAX: usize = 16;
    if name.chars().count() <= MAX {
        return name.to_string();
    }
    let head: String = name.chars().take(MAX - 1).collect();
    format!("{head}…")
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// 本地控制接口的 Bearer secret。不需要密码学强度——它只保护 127.0.0.1 上的接口。
fn random_secret() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let mut state = nanos ^ ((std::process::id() as u128) << 40);
    let mut out = String::with_capacity(24);
    for _ in 0..24 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let digit = ((state >> 60) & 0xF) as u32;
        out.push(char::from_digit(digit, 16).unwrap_or('0'));
    }
    out
}

impl Engine {
    pub fn new(store: DataStore) -> Self {
        let settings = store.load_settings();
        let nodes = store.load_nodes();
        let games = store.load_catalog();
        let usage = store.load_usage();
        let selected = if settings.selected_node.is_empty() {
            None
        } else {
            Some(settings.selected_node.clone())
        };
        let mut engine = Self {
            store,
            settings,
            nodes,
            games,
            latencies: Vec::new(),
            selected,
            connected: false,
            health: HealthCounter::default(),
            dead: DeadNodes::default(),
            usage,
            logs: Vec::new(),
            shared: Arc::new(SharedStatus::default()),
            target: AccelTarget::Global,
            core_version: None,
            secret: random_secret(),
            core: None,
            client: None,
            connected_at: None,
            mode: TunnelMode::System,
            recovery: RecoveryState::default(),
            core_restarts: Vec::new(),
            last_full_test_at: 0,
            last_health_at: 0,
            last_network_at: 0,
            last_traffic_at: 0,
            last_net_at: 0,
            traffic_totals: None,
            network_fingerprint: String::new(),
            node_failures: 0,
            proxy_applied: false,
        };
        engine.push_log(
            "info",
            &format!(
                "加载完成: {} 个节点、{} 款游戏，设置来自 {}",
                engine.nodes.len(),
                engine.games.len(),
                engine.store.settings_path().display()
            ),
        );
        engine.refresh_network_label();
        engine
    }

    pub fn push_log(&mut self, level: &str, line: &str) {
        let at = xf_core::usage::iso_from_ms(now_ms());
        self.store
            .append_app_log(&format!("[{at}] [{level}] {line}"));
        self.logs.push(LogLine {
            at,
            level: level.to_string(),
            line: line.to_string(),
        });
        if self.logs.len() > 400 {
            self.logs.remove(0);
        }
    }

    /// 找内核：`XF_CORE_DIR` → exe 旁边的 `core` / `resources/core` → 用户目录下的 `core`。
    ///
    /// 发布包的内核跟着可执行文件走（旧版是 Electron 的 `resourcesPath/core`），
    /// 用户目录那份只是开发时的便利位置。
    pub fn core_exe(&self) -> Result<PathBuf, String> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(value) = std::env::var(xf_mihomo::core_path::CORE_DIR_ENV) {
            if !value.trim().is_empty() {
                candidates.push(PathBuf::from(value.trim()));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("core"));
                candidates.push(dir.join("resources").join("core"));
                // 开发时 exe 在 target/debug 或 target/release，内核库在仓库根的 core/：
                // 往上找三层就能碰到，否则本地跑永远「找不到内核」，一点加速就失败。
                let mut current = dir;
                for _ in 0..3 {
                    let Some(parent) = current.parent() else {
                        break;
                    };
                    candidates.push(parent.join("core"));
                    current = parent;
                }
            }
        }
        candidates.push(self.store.user_dir().join("core"));
        for candidate in &candidates {
            if let Some(found) = xf_mihomo::core_path(candidate) {
                return Ok(found);
            }
        }
        Err(format!(
            "找不到内核 mihomo.exe（已查找: {}）",
            candidates
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join("、")
        ))
    }

    /// 建连或切换模式：已连接时先断开再按新目标重连。
    ///
    /// 直接再 `connect_scoped` 会漏掉这一步：旧内核还在跑、系统代理还指着旧端口，
    /// 本段累计时长也不会结算。界面在全局/规则/单游戏之间切换时都走这里。
    pub async fn connect_or_switch(
        &mut self,
        tunnel: TunnelMode,
        target: AccelTarget,
    ) -> Result<(), String> {
        if self.connected {
            self.disconnect().await?;
        }
        self.connect_scoped(tunnel, target).await
    }

    /// 连上：挑空闲端口 → 写配置 → 清残留 → 拉起内核 → 等接口就绪 → 测速选路。
    pub async fn connect_scoped(
        &mut self,
        tunnel: TunnelMode,
        target: AccelTarget,
    ) -> Result<(), String> {
        if self.nodes.is_empty() {
            return Err("没有可用节点，请先导入订阅".to_string());
        }
        // TUN 要建虚拟网卡，没有管理员权限内核起不来。在这里拦下，比让内核
        // 启动失败再回一句"等待 API 超时"清楚得多。
        if tunnel.tun_enabled() && !xf_win::admin::is_elevated() {
            return Err("TUN 模式需要管理员权限，请以管理员身份重新启动".to_string());
        }
        let exe = self.core_exe()?;
        self.mode = tunnel;
        let mut config_settings = settings_for_target(&self.settings, &target, &self.secret);
        // 端口被占（常见于上次异常退出留下的内核）时自动换端口，
        // 拦住用户只会让"系统代理/加速"看起来彻底不可用。
        config_settings.mixed_port =
            pick_free_port(&[config_settings.mixed_port, 27890, 27891, 7891, 7892]);
        config_settings.control_port =
            pick_free_port(&[config_settings.control_port, 29090, 29091, 9091, 9092]);
        // DNS 监听端口被别的 Clash / 上次残留的内核占住时，内核照样起得来，
        // 但域名类节点全部解析失败——表现就是"部分节点测速不通"。
        config_settings.dns_port = pick_free_udp_port(&[
            config_settings.dns_port,
            xf_core::config::DEFAULT_DNS_PORT,
            1054,
            11053,
            21053,
        ]);
        if config_settings.mixed_port == 0
            || config_settings.control_port == 0
            || config_settings.dns_port == 0
        {
            return Err("没有可用的本地端口".to_string());
        }

        let built = build_config(&self.nodes, tunnel, &config_settings)?;
        for item in &built.rejected {
            self.push_log(
                "error",
                &format!("丢弃节点 {}: {}", item.name, item.message),
            );
        }
        self.store
            .ensure_dirs()
            .map_err(|error| format!("创建数据目录失败: {error}"))?;
        let yaml = render_yaml(&built.config)?;
        std::fs::write(self.store.config_path(), yaml).map_err(|error| {
            format!(
                "写入配置失败 {}: {error}",
                self.store.config_path().display()
            )
        })?;
        self.push_log(
            "info",
            &format!(
                "配置就绪: 代理端口 {}，控制端口 {}，规则 {} 条",
                config_settings.mixed_port,
                config_settings.control_port,
                built.config.rules.len()
            ),
        );

        // 上一次异常退出可能留下没被回收的内核：它占着端口，新内核会绑定失败。
        if let Some(mut old) = self.core.take() {
            let _ = old.stop().await;
        }
        let killed = reap_stale(&exe, None);
        if !killed.is_empty() {
            self.push_log("info", &format!("清理残留内核进程: {killed:?}"));
        }

        let mut core = CoreProcess::spawn(&exe, self.store.data_dir(), &self.store.config_path())
            .map_err(|error| format!("拉起内核失败: {error}"))?;
        self.push_log("info", &format!("内核已启动 pid={}", core.pid()));
        let client = CoreClient::new(config_settings.control_port, &self.secret);
        let ready = client.wait_ready(READY_TIMEOUT, || core.alive()).await;
        match ready {
            Ok(()) => {}
            Err(error) => {
                let tail = core
                    .logs()
                    .iter()
                    .rev()
                    .take(5)
                    .map(|item| item.line.clone())
                    .collect::<Vec<_>>()
                    .join(" | ");
                let _ = core.stop().await;
                return Err(format!("内核启动失败: {error}（{tail}）"));
            }
        }
        self.push_log("info", "内核接口就绪");
        // 系统代理模式才改注册表；TUN 模式由内核自己接管流量。
        if matches!(tunnel, TunnelMode::System) {
            let address = format!("127.0.0.1:{}", config_settings.mixed_port);
            let _ = xf_win::proxy::backup(self.store.data_dir());
            match xf_win::proxy::apply(&address, xf_win::proxy::DEFAULT_BYPASS) {
                Ok(_) => {
                    self.proxy_applied = true;
                    self.push_log("info", &format!("系统代理已指向 {address}"));
                }
                Err(error) => self.push_log("error", &format!("设置系统代理失败: {error}")),
            }
        }
        self.core = Some(core);
        self.client = Some(client);
        self.connected = true;
        self.connected_at = Some(now_ms());
        self.target = target;
        self.shared.end_test();
        self.shared.clear_traffic();
        self.traffic_totals = None;
        self.last_traffic_at = 0;
        match self.client.as_ref() {
            Some(client) => {
                self.core_version = client.version().await.ok().and_then(|value| {
                    value
                        .get("version")
                        .and_then(|item| item.as_str())
                        .map(|item| item.to_string())
                });
            }
            None => self.core_version = None,
        }
        self.refresh_network_label();
        // 连上就记账：进程被强杀时靠 since 在下一次启动补账。
        let _ = xf_core::usage::mark_session_start_at(&self.store.usage_path(), now_ms());
        Ok(())
    }

    /// 重新读一次订阅落盘结果（导入/刷新/删除订阅后调用）。
    pub fn reload_nodes(&mut self) {
        self.nodes = self.store.load_nodes();
        // 节点集合变了，旧的测速结果全部作废——否则自动选路会对着已经不存在的节点选。
        self.latencies.clear();
        if let Some(selected) = self.selected.clone() {
            if !self.nodes.iter().any(|node| node.name == selected) {
                self.selected = None;
            }
        }
        self.push_log("info", &format!("节点已刷新: {} 个", self.nodes.len()));
    }

    /// 并发测速。返回测通了多少个节点。
    ///
    /// 进度写进 `SharedStatus`：一轮几十秒，界面要能边测边刷「12/178」。
    /// 第一次失败的节点会补测一次：机场侧偶发丢包很常见，一次 504 不代表线路不可用。
    pub async fn measure_all(&mut self, timeout_ms: u64) -> Result<usize, String> {
        let client = self
            .client
            .as_ref()
            .cloned()
            .ok_or_else(|| "内核未启动".to_string())?;
        let url = self.settings.test_url.clone();
        let names: Vec<String> = self.nodes.iter().map(|node| node.name.clone()).collect();
        self.shared.begin_test(names.len());

        let mut results = measure_batch(&client, &url, &names, timeout_ms).await;
        self.shared.tested.store(results.len(), Ordering::SeqCst);
        self.shared.alive.store(
            results.iter().filter(|item| item.avg.is_some()).count(),
            Ordering::SeqCst,
        );

        let failed: Vec<String> = results
            .iter()
            .filter(|item| item.avg.is_none())
            .map(|item| item.name.clone())
            .collect();
        if !failed.is_empty() {
            let retried = measure_batch(
                &client,
                &url,
                &failed,
                timeout_ms.max(MEASURE_RETRY_TIMEOUT_MS),
            )
            .await;
            for item in retried {
                if let Some(existing) = results.iter_mut().find(|row| row.name == item.name) {
                    existing.avg = item.avg;
                }
            }
            self.shared.alive.store(
                results.iter().filter(|item| item.avg.is_some()).count(),
                Ordering::SeqCst,
            );
        }

        let alive = results.iter().filter(|item| item.avg.is_some()).count();
        let dead: Vec<String> = results
            .iter()
            .filter(|item| item.avg.is_none())
            .map(|item| short_name(&item.name))
            .collect();
        self.latencies = results;
        self.shared.end_test();
        self.push_log("info", &format!("测速完成: {alive}/{} 可用", names.len()));
        if !dead.is_empty() {
            let shown: Vec<String> = dead.iter().take(3).cloned().collect();
            self.push_log(
                "warn",
                &format!("{} 个节点补测后仍不通：{}", dead.len(), shown.join("、")),
            );
        }
        Ok(alive)
    }

    /// 未连接时也能测速：临时拉起一个只做延迟探测的内核，测完立刻停掉。
    ///
    /// 延迟必须由内核真实发起（机场常多个节点共用接入 IP，TCP 握手测不出差别），
    /// 所以不能退化成"没连上就不给测"。已经连着时直接走原来的路径。
    pub async fn measure_offline(&mut self, timeout_ms: u64) -> Result<usize, String> {
        if self.client.is_some() {
            return self.measure_all(timeout_ms).await;
        }
        if self.nodes.is_empty() {
            return Err("还没有节点，先导入订阅".to_string());
        }
        let exe = self.core_exe()?;
        let mut config_settings = ConfigSettings::from_settings(&self.settings);
        config_settings.secret = self.secret.clone();
        // 测速内核只负责本地代理端口，不接管系统流量：不写系统代理、也不开 TUN。
        config_settings.global_proxy = true;
        config_settings.split_china = false;
        config_settings.profile = None;
        config_settings.region_nodes = Vec::new();
        config_settings.mixed_port =
            pick_free_port(&[config_settings.mixed_port, 27890, 27891, 7891, 7892]);
        config_settings.control_port =
            pick_free_port(&[config_settings.control_port, 29090, 29091, 9091, 9092]);
        config_settings.dns_port = pick_free_udp_port(&[
            config_settings.dns_port,
            xf_core::config::DEFAULT_DNS_PORT,
            1054,
            11053,
            21053,
        ]);
        if config_settings.mixed_port == 0
            || config_settings.control_port == 0
            || config_settings.dns_port == 0
        {
            return Err("没有可用的本地端口".to_string());
        }
        let built = build_config(&self.nodes, TunnelMode::System, &config_settings)?;
        self.store
            .ensure_dirs()
            .map_err(|error| format!("创建数据目录失败: {error}"))?;
        // 单独一份配置：不能覆盖正在用的 config.yaml。
        let path = self.store.data_dir().join("test-config.yaml");
        std::fs::write(&path, render_yaml(&built.config)?)
            .map_err(|error| format!("写入测速配置失败: {error}"))?;
        let mut core = CoreProcess::spawn(&exe, self.store.data_dir(), &path)
            .map_err(|error| format!("拉起测速内核失败: {error}"))?;
        let client = CoreClient::new(config_settings.control_port, &self.secret);
        if let Err(error) = client.wait_ready(READY_TIMEOUT, || core.alive()).await {
            let _ = core.stop().await;
            return Err(format!("测速内核启动失败: {error}"));
        }
        self.push_log("info", "已启动临时测速内核");
        self.client = Some(client);
        let result = self.measure_all(timeout_ms).await;
        self.client = None;
        let _ = core.stop().await;
        self.push_log("info", "临时测速内核已停止");
        result
    }

    /// 刷新「当前网络类型」：换 Wi-Fi / 拔网线后界面上的那行字要跟着变。
    pub fn refresh_network_label(&self) {
        let adapters = xf_win::network_ffi::enumerate_adapters();
        let detected = xf_win::network::detect_network(&adapters);
        let label =
            xf_core::catalog::network_text(detected.as_ref().map(|info| info.kind.as_str()), None);
        self.shared.set_net(label);
    }

    /// 每秒采样一次上下行速率：界面首页的两根速度条靠它。
    async fn sample_traffic(&mut self, now: i64) {
        if now - self.last_traffic_at < TRAFFIC_INTERVAL_MS {
            return;
        }
        self.last_traffic_at = now;
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let Ok((down, up)) = client.traffic_totals().await else {
            return;
        };
        if let Some((at, prev_down, prev_up)) = self.traffic_totals {
            let seconds = ((now - at).max(1) as f64) / 1000.0;
            let down_rate = (down.saturating_sub(prev_down) as f64 / seconds) as u64;
            let up_rate = (up.saturating_sub(prev_up) as f64 / seconds) as u64;
            self.shared.down_bps.store(down_rate, Ordering::SeqCst);
            self.shared.up_bps.store(up_rate, Ordering::SeqCst);
        }
        self.traffic_totals = Some((now, down, up));
    }

    pub fn fastest(&self) -> Option<&NodeLatency> {
        self.latencies
            .iter()
            .filter(|item| item.avg.is_some())
            .min_by(|left, right| {
                left.avg
                    .unwrap_or(f64::INFINITY)
                    .partial_cmp(&right.avg.unwrap_or(f64::INFINITY))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    /// 改设置：落盘，然后按新设置重建内核。
    ///
    /// 重建前必须先断开——旧内核占着端口、系统代理还指着旧端口，
    /// 直接再连一次只会撞上"端口被占用"。
    pub async fn update_settings(
        &mut self,
        patch: impl FnOnce(&mut Settings),
    ) -> Result<(), String> {
        patch(&mut self.settings);
        self.store
            .save_settings(&self.settings)
            .map_err(|error| format!("保存设置失败: {error}"))?;
        self.push_log("info", "设置已保存");
        if !self.connected {
            return Ok(());
        }
        let mode = self.mode;
        let target = self.target.clone();
        self.disconnect().await?;
        self.connect_scoped(mode, target).await?;
        self.push_log("info", "已按新设置重新建连");
        Ok(())
    }

    /// 手动选一个节点：写进内核的 GAME 组，并记进设置（下次启动沿用）。
    pub async fn select_node(&mut self, name: &str) -> Result<(), String> {
        if !self.nodes.iter().any(|node| node.name == name) {
            return Err(format!("没有这个节点: {name}"));
        }
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| "内核未启动".to_string())?;
        client
            .select("GAME", name)
            .await
            .map_err(|error| format!("切换节点失败: {error}"))?;
        self.selected = Some(name.to_string());
        self.settings.selected_node = name.to_string();
        let _ = self.store.save_settings(&self.settings);
        self.push_log("switch", &format!("已选择线路 {name}"));
        Ok(())
    }

    /// 把最快的节点选进 GAME 组。
    pub async fn select_fastest(&mut self) -> Result<Option<String>, String> {
        let best = self.fastest().map(|item| item.name.clone());
        let Some(name) = best.clone() else {
            return Ok(None);
        };
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| "内核未启动".to_string())?;
        client
            .select("GAME", &name)
            .await
            .map_err(|error| format!("切换节点失败: {error}"))?;
        self.selected = Some(name.clone());
        self.settings.selected_node = name.clone();
        let _ = self.store.save_settings(&self.settings);
        self.push_log("switch", &format!("已选择线路 {name}"));
        Ok(best)
    }

    /// 未连接时先记住想用的线路：下次建连直接用它，不必等测速。
    /// `None` 表示回到自动选择。
    pub fn prefer_node(&mut self, name: Option<&str>) {
        match name {
            Some(name) => {
                self.selected = Some(name.to_string());
                self.settings.selected_node = name.to_string();
                self.settings.pinned_node = true;
            }
            None => {
                self.selected = None;
                self.settings.selected_node.clear();
                self.settings.pinned_node = false;
            }
        }
        let _ = self.store.save_settings(&self.settings);
        self.push_log(
            "switch",
            &format!("线路偏好: {}", name.unwrap_or("自动选择")),
        );
    }

    /// 一次健康检查：内核接口 + 当前线路。
    pub async fn health_check(&mut self) -> HealthOutcome {
        let Some(client) = self.client.as_ref().cloned() else {
            return HealthOutcome::Failed;
        };
        if client.version().await.is_err() {
            self.push_log("error", "内核接口无响应");
            return self.register_failure();
        }
        let Some(name) = self.selected.clone() else {
            return HealthOutcome::Healthy;
        };
        let url = self.settings.test_url.clone();
        match client.proxy_delay(&name, &url, 5000).await {
            Ok(delay) => {
                self.health.reset();
                self.node_failures = 0;
                if let Some(slot) = self.latencies.iter_mut().find(|item| item.name == name) {
                    slot.avg = Some(delay as f64);
                }
                HealthOutcome::Healthy
            }
            Err(error) => {
                // 一次探测失败多半是测速目标在节点侧抖了一下（被限速、握手超时）。
                // 先用更长的超时重试一次，仍然失败才记一次异常——界面不该为一次
                // 抖动跳出「当前线路探测失败」。
                if let Ok(delay) = client.proxy_delay(&name, &url, 8000).await {
                    self.health.reset();
                    self.node_failures = 0;
                    if let Some(slot) = self.latencies.iter_mut().find(|item| item.name == name) {
                        slot.avg = Some(delay as f64);
                    }
                    return HealthOutcome::Healthy;
                }
                self.push_log("warn", &format!("当前线路探测超时: {error}"));
                self.dead.mark(&name, now_ms());
                self.register_failure()
            }
        }
    }

    fn register_failure(&mut self) -> HealthOutcome {
        if self.health.record() {
            HealthOutcome::NeedsRecovery
        } else {
            HealthOutcome::Failed
        }
    }

    fn core_alive(&mut self) -> bool {
        match self.core.as_mut() {
            Some(core) => core.alive(),
            None => false,
        }
    }

    /// 常驻循环的一拍：内核存活 → 心跳 → 自动测速轮次。
    pub async fn tick(&mut self, now: i64) -> &'static str {
        if !self.connected {
            self.shared.clear_traffic();
            // 没连接时界面也要显示当前网络类型，所以这里同样按 5 秒刷一次。
            if now - self.last_net_at >= NETWORK_LABEL_INTERVAL_MS {
                self.last_net_at = now;
                self.refresh_network_label();
            }
            return "idle";
        }
        self.sample_traffic(now).await;
        if now - self.last_net_at >= NETWORK_LABEL_INTERVAL_MS {
            self.last_net_at = now;
            self.refresh_network_label();
        }
        if !self.core_alive() {
            self.handle_core_exit(now).await;
            return "core-exit";
        }
        if now - self.last_health_at >= HEALTH_INTERVAL_MS {
            self.last_health_at = now;
            match self.health_check().await {
                HealthOutcome::Healthy => {}
                HealthOutcome::Failed => {}
                HealthOutcome::NeedsRecovery => {
                    self.recover(RecoverReason::Heartbeat, now).await;
                    return "recover";
                }
            }
        }

        if self.network_changed(now) {
            self.recover(RecoverReason::NetworkChange, now).await;
            return "network-change";
        }
        let interval_ms = (self.settings.full_test_interval as i64) * 1000;
        let not_before = self
            .connected_at
            .map(xf_core::session::full_test_not_before)
            .unwrap_or(0);
        // 采样流量速率要等 700ms，只有「确实到点该测速」时才值得付这个代价。
        let due = !matches!(
            auto_round_plan(
                now,
                self.last_full_test_at,
                interval_ms,
                false,
                not_before,
                false,
            ),
            AutoRound::Skip
        );
        let busy = if due {
            self.network_is_busy().await
        } else {
            false
        };
        match auto_round_plan(
            now,
            self.last_full_test_at,
            interval_ms,
            false,
            not_before,
            busy,
        ) {
            AutoRound::Skip => "skip",
            AutoRound::FullTest => {
                self.last_full_test_at = now;
                let _ = self.measure_all(5000).await;
                let _ = self.select_fastest().await;
                "full-test"
            }
            AutoRound::ProbeCurrent => {
                self.probe_current().await;
                "probe"
            }
        }
    }

    /// 换 Wi-Fi / 拔网线 / 切热点：指纹变了就得重建连接。
    ///
    /// 指纹只认真实网卡的 IPv4：TUN 上线会多一张网卡和一个 fake-ip 地址，
    /// 不排除的话每连一次都会判定成"换网"，自愈反复重建最后放弃——
    /// 用户看到的就是"打开全局代理后自己关掉了"。
    fn network_changed(&mut self, now: i64) -> bool {
        if now - self.last_network_at < NETWORK_INTERVAL_MS {
            return false;
        }
        self.last_network_at = now;
        let adapters = xf_win::network_ffi::enumerate_adapters();
        let network = xf_win::network::detect_network(&adapters);
        let fingerprint = xf_win::network::network_fingerprint(network.as_ref(), &adapters);
        if fingerprint.is_empty() {
            // 识别不出来时保留上一次指纹，不要因此触发重建。
            return false;
        }
        if self.network_fingerprint.is_empty() {
            // 第一识别只记指纹，不算"网络变化"，否则一连上就白重建一次。
            self.network_fingerprint = fingerprint;
            return false;
        }
        if self.network_fingerprint == fingerprint {
            return false;
        }
        self.push_log(
            "switch",
            &format!("网络变化: {} → {fingerprint}", self.network_fingerprint),
        );
        self.network_fingerprint = fingerprint;
        true
    }

    /// 代理上正跑着流量时不该再开十几个并发去测所有节点。
    async fn network_is_busy(&self) -> bool {
        let Some(client) = self.client.as_ref() else {
            return false;
        };
        let window_ms = 700;
        let Ok((download_0, upload_0)) = client.traffic_totals().await else {
            return false;
        };
        tokio::time::sleep(Duration::from_millis(window_ms)).await;
        let Ok((download_1, upload_1)) = client.traffic_totals().await else {
            // 读不到速率时按空闲处理，否则一次接口抖动会让后台测速彻底停掉。
            return false;
        };
        let delta = download_1.saturating_sub(download_0) + upload_1.saturating_sub(upload_0);
        network_busy(
            delta,
            window_ms,
            xf_core::session::NETWORK_BUSY_BYTES_PER_SEC,
        )
    }

    /// 轻量轮：只重测当前线路；连续两次失败就换一条能用的。
    async fn probe_current(&mut self) -> bool {
        let Some(client) = self.client.as_ref().cloned() else {
            return false;
        };
        let Some(name) = self
            .selected
            .clone()
            .or_else(|| self.nodes.first().map(|node| node.name.clone()))
        else {
            return false;
        };
        let url = self.settings.test_url.clone();
        match client.proxy_delay(&name, &url, 5000).await {
            Ok(delay) => {
                self.node_failures = 0;
                if let Some(slot) = self.latencies.iter_mut().find(|item| item.name == name) {
                    slot.avg = Some(delay as f64);
                }
                true
            }
            Err(error) => {
                self.node_failures += 1;
                self.dead.mark(&name, now_ms());
                self.push_log("error", &format!("当前线路不可用: {error}"));
                if self.node_failures >= NODE_FAILURE_THRESHOLD {
                    self.node_failures = 0;
                    self.switch_node().await;
                }
                false
            }
        }
    }

    /// 换到实测可用、延迟最低的另一条线路；没有就不动（交回上层整体重建）。
    async fn switch_node(&mut self) -> bool {
        let Some(client) = self.client.as_ref().cloned() else {
            return false;
        };
        let target = pick_switch_target(
            self.selected.as_deref(),
            &self.latencies,
            None,
            &self.dead,
            now_ms(),
        );
        let Some(name) = target else {
            return false;
        };
        if client.select("GAME", &name).await.is_err() {
            return false;
        }
        self.selected = Some(name.clone());
        self.settings.selected_node = name.clone();
        let _ = self.store.save_settings(&self.settings);
        self.push_log("switch", &format!("当前线路不可用，已切换到 {name}"));
        true
    }

    /// 自动恢复：按判定重建连接，次数超限就停下来交给用户。
    async fn recover(&mut self, reason: RecoverReason, now: i64) {
        match self.recovery.enter(reason, now) {
            RecoverAction::Busy => {}
            RecoverAction::GiveUp => {
                self.push_log("error", "自动恢复次数过多，停止重试，请手动重连");
                self.recovery.finish();
                let _ = self.disconnect().await;
            }
            RecoverAction::Reconnect { pick_new_node, .. } => {
                self.push_log(
                    "switch",
                    &format!("连接异常，开始自动恢复（{}）", reason.label()),
                );
                if pick_new_node {
                    // 线路本身坏了就换一条重建，按原节点重连只会继续失败。
                    let fallback = self
                        .nodes
                        .iter()
                        .find(|node| !self.dead.is_dead(&node.name, now))
                        .map(|node| node.name.clone());
                    if let Some(name) = fallback {
                        self.selected = Some(name);
                    }
                }
                let mode = self.mode;
                let target = self.target.clone();
                let _ = self.disconnect().await;
                match self.connect_scoped(mode, target).await {
                    Ok(()) => {
                        self.push_log("info", "自动恢复成功");
                        self.health.reset();
                    }
                    Err(error) => {
                        self.push_log("error", &format!("自动恢复失败: {error}"));
                    }
                }
                self.recovery.finish();
            }
        }
    }

    /// 内核自己退出了：按十分钟内的退出次数决定重启还是放弃。
    async fn handle_core_exit(&mut self, now: i64) {
        match core_exit_action(&mut self.core_restarts, now) {
            CoreExitAction::Stop => {
                self.push_log("error", "内核反复退出，已停止自动重启，请检查日志");
                self.health.reset();
                let _ = self.disconnect().await;
            }
            CoreExitAction::Restart => {
                self.push_log("error", "内核意外退出，正在自动重启");
                let mode = self.mode;
                let target = self.target.clone();
                let _ = self.disconnect().await;
                if let Err(error) = self.connect_scoped(mode, target).await {
                    self.push_log("error", &format!("重启失败: {error}"));
                }
            }
        }
    }

    /// 断开：结算本段时长，再停内核。
    pub async fn disconnect(&mut self) -> Result<(), String> {
        // 先还原系统代理：留着它会让"所有网站都打不开"。
        if self.proxy_applied {
            let _ = xf_win::proxy::restore(self.store.data_dir());
            self.proxy_applied = false;
            self.push_log("info", "系统代理已还原");
        }
        if let Some(started) = self.connected_at.take() {
            self.usage =
                xf_core::usage::settle_segment(&self.store.usage_path(), started, now_ms());
        }
        if let Some(mut core) = self.core.take() {
            let _ = core.stop().await;
        }
        self.client = None;
        self.connected = false;
        self.target = AccelTarget::Global;
        self.shared.end_test();
        self.shared.clear_traffic();
        self.traffic_totals = None;
        self.push_log("info", "已停止代理");
        Ok(())
    }

    pub fn usage(&self) -> UsageStats {
        self.usage.clone()
    }

    /// 本次连接开始的时刻（毫秒）。界面按它算"已加速时长"。
    pub fn connected_since(&self) -> Option<i64> {
        self.connected_at
    }

    /// 内核自己的最近日志（环形缓冲 600 行）。
    ///
    /// 界面上要和 `logs` 分开显示：内核的输出是排查"起不来/连不上"的第一手材料，
    /// 和本程序的编排日志混在一起会看不清因果。
    pub fn core_logs(&self) -> Vec<xf_mihomo::CoreLogLine> {
        self.core
            .as_ref()
            .map(|core| core.logs())
            .unwrap_or_default()
    }
}

/// 心跳间隔 10 秒：够快能发现掉线，又不会把内核拖忙。
const HEALTH_INTERVAL_MS: i64 = 10_000;
/// 网络指纹 5 秒看一次：枚举网卡是本地调用，比心跳可以更勤一些。
const NETWORK_INTERVAL_MS: i64 = 5_000;
/// 上下行速率 1 秒采样一次，界面上的速度条才跟手。
const TRAFFIC_INTERVAL_MS: i64 = 1_000;
/// 网络类型那行字不必每分钟重算，5 秒足够。
const NETWORK_LABEL_INTERVAL_MS: i64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthOutcome {
    Healthy,
    Failed,
    /// 连续失败到阈值，该重建连接了。
    NeedsRecovery,
}

#[cfg(test)]
mod tests {
    use super::*;
    use xf_core::config::build_rules;

    fn base_settings() -> Settings {
        Settings::parse("{}")
    }

    /// 全局代理：除私网与直连例外外全部走节点，不做国内分流。
    #[test]
    fn global_target_routes_everything_through_the_node() {
        let config = settings_for_target(&base_settings(), &AccelTarget::Global, "s3cret");
        let rules = build_rules(&config);
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,GAME"));
        assert!(
            !rules.iter().any(|rule| rule.starts_with("GEOIP,CN")),
            "全局代理不该带国内直连规则: {rules:?}"
        );
    }

    /// 规则代理：国内地址直连，其余走节点。
    #[test]
    fn rule_target_directs_domestic_traffic() {
        let config = settings_for_target(&base_settings(), &AccelTarget::Rule, "s3cret");
        let rules = build_rules(&config);
        assert!(
            rules.iter().any(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT"),
            "规则代理缺少国内直连: {rules:?}"
        );
        assert!(
            !rules.iter().any(|rule| rule.starts_with("GEOIP,CN")),
            "规则代理不该依赖 GeoIP 数据库: {rules:?}"
        );
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,GAME"));
    }

    /// 单游戏：只放行这款游戏的进程与域名，其余直连。
    #[test]
    fn game_target_only_routes_the_selected_game() {
        let target = AccelTarget::Game {
            profile: Some(GameProfile {
                id: "cs2".to_string(),
                name: "CS2".to_string(),
                processes: vec!["cs2.exe".to_string()],
                dirs: Vec::new(),
                domains: vec!["steampowered.com".to_string()],
            }),
            region_nodes: vec!["香港 01".to_string()],
        };
        let config = settings_for_target(&base_settings(), &target, "s3cret");
        let rules = build_rules(&config);
        assert!(
            rules.iter().any(|rule| rule == "PROCESS-NAME,cs2.exe,GAME"),
            "游戏模式缺少进程规则: {rules:?}"
        );
        assert!(rules
            .iter()
            .any(|rule| rule == "DOMAIN-SUFFIX,steampowered.com,GAME"));
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,DIRECT"));
    }
}
