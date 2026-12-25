//! 应用引擎：把 core / mihomo / win / net 四个 crate 串成一个可运行的整体。
//!
//! 这里刻意不含任何界面代码——界面出问题时能立刻判断"不是逻辑层的锅"。
//! 判定本身（该不该测速、该不该换线、恢复额度）都在 `xf_core::session` 里，
//! 这一层只负责按判定去执行 IO。

use crate::store::DataStore;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use xf_core::config::{build_config, render_yaml, ConfigSettings, TunnelMode};
use xf_core::latency::BACKUP_TEST_URLS;
use xf_core::protocols::ProxyNode;
use xf_core::session::{
    auto_round_plan, core_exit_action, decisive_lead, merge_latency, merge_probe_failure,
    network_busy, pick_switch_target, plan_test_batch, probe_urls, test_order, worth_switching,
    AutoRound, CoreExitAction, DataErrorBurst, DataErrorWatch, DeadNodes, HealthCounter,
    NodeLatency, RecoverAction, RecoverReason, RecoveryState, SwitchGuard, SwitchHold,
    DATA_ERROR_WINDOW_MS, NODE_FAILURE_THRESHOLD,
};
use xf_core::settings::Settings;
use xf_core::usage::UsageStats;
use xf_mihomo::client::CoreClient;
use xf_mihomo::process::{reap_stale, CoreProcess};
use xf_win::ports::{pick_free_port, pick_free_udp_port};

use tokio::task::JoinSet;

/// 并发探测数：全表测速的耗时几乎就是 节点数 ÷ 并发数 × 单节点往返。
///
/// 手机端同一个内核一直是 16 个（AppController 的线程池），电脑端原来只有 8 个。
/// 同一份 132 节点订阅交替各跑三轮：8 个并发 73–83 秒，16 个并发 48–58 秒，
/// 全表快约三成，可用节点数没有差别（128–130/132 都一样）。
const MEASURE_CONCURRENCY: usize = 16;
const MEASURE_TIMEOUT_MS: u64 = 5000;
const READY_TIMEOUT: Duration = Duration::from_secs(20);
/// 首批先测这么多条「上次测出延迟最快的」线路：测完这批就选线连上，
/// 其余节点在后面的拍里补测。整轮等 178 个节点跑完是几十秒的空等。
const QUICK_PICK: usize = 12;
/// 后台一轮测速的规模：只测这么多条（当前线路 + 没测过的 + 历史最优 + 轮转补足），
/// 而不是把 178 个节点全扫一遍——绝大多数探测只是在重新确认"这条已知很慢"。
const TEST_BATCH_SIZE: usize = 40;

/// 建连的目标：全局代理，或按国内清单分流的规则代理。
#[derive(Debug, Clone, Default)]
pub enum AccelTarget {
    /// 所有流量都走节点。
    #[default]
    Global,
    /// 按规则分流：国内地址直连，其余走节点。
    Rule,
}

impl AccelTarget {
    pub fn is_rule(&self) -> bool {
        matches!(self, AccelTarget::Rule)
    }

    /// 界面标题上显示的那句话。
    pub fn label(&self) -> String {
        match self {
            AccelTarget::Global => "全局代理".to_string(),
            AccelTarget::Rule => "规则代理".to_string(),
        }
    }
}

/// 这一轮测速是为了什么：决定测完要不要选路、选路时要不要尊重用户锁定的线路。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestIntent {
    /// 只测不选（用户点「全部测速」，只是想看看各线路的延迟）。
    MeasureOnly,
    /// 用户主动要自动选择：首批测完就换到最快的那条。
    AutoPick,
    /// 建连后补测、后台定期测速：只在用户没锁定时挑最快。
    Refresh,
}

impl TestIntent {
    fn selects(self) -> bool {
        !matches!(self, TestIntent::MeasureOnly)
    }

    /// 用户手动锁过线路时，后台测速不能把他挑的线路换掉。
    fn respect_pin(self) -> bool {
        matches!(self, TestIntent::Refresh)
    }
}

/// 一轮测速的推进状态。
///
/// 以前整轮测速（178 个节点加失败补测）在同一个被锁住的任务里跑完：界面几十秒
/// 拿不到引擎锁，自动选择也只能等全部节点测完才发生。现在按批推进，每批之间让出锁，
/// 首批（上次最快的几条）测完就先选线，其余节点在后面几拍里补测。
struct TestRound {
    queue: Vec<String>,
    total: usize,
    /// 首批条数：测到这个数就先选一次线路。
    quick: usize,
    measured: usize,
    /// 这一遍没测通的节点与原因：只用于日志，备选目标已经在同一批里试过了。
    failed: Vec<(String, String)>,
    /// 首批已经选过线，后面只做「明显更快才换」的补选。
    picked: bool,
    intent: TestIntent,
}

impl TestRound {
    fn new(queue: Vec<String>, quick: usize, intent: TestIntent) -> Self {
        Self {
            total: queue.len(),
            queue,
            quick,
            measured: 0,
            failed: Vec::new(),
            picked: false,
            intent,
        }
    }

    /// 取下一批。返回空表示队列已空。
    fn take_batch(&mut self) -> Vec<String> {
        let count = MEASURE_CONCURRENCY.min(self.queue.len());
        let batch: Vec<String> = self.queue.drain(..count).collect();
        self.measured += batch.len();
        batch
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
    /// 内核当前活跃连接数（首页状态卡展示）。
    pub connections: AtomicU64,
    net: StdMutex<String>,
    /// 连接状态与当前线路。建连后往往立刻要测一轮速（几十秒），这段时间引擎锁
    /// 一直被占着，界面只能靠这里拿到"其实已经连上了"，否则会一直显示「未代理」。
    connected: AtomicBool,
    target: StdMutex<String>,
    node: StdMutex<String>,
    port: AtomicUsize,
    /// 本次连接开始时刻：引擎锁被测速占住时，界面靠它继续跑秒表。
    connected_since: AtomicI64,
    /// 正在进行的测速要放弃：点「停止加速」或退出时靠它立刻收手，
    /// 否则界面得等一整轮测速（178 个节点时一两分钟）跑完才能拿到引擎锁。
    cancel: AtomicBool,
    /// 用户刚点了建连、连接任务还没拿到引擎锁：预热/后台测速据此让路，
    /// 别在用户点击后又起一轮临时内核把人堵在等待接口就绪上。
    connect_pending: AtomicBool,
    /// 订阅正在下载/落盘：期间不让新的测速轮次起来，免得旧节点刚被换掉又开测。
    reload_pending: AtomicBool,
}

impl SharedStatus {
    pub fn net_label(&self) -> String {
        self.net
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn target_label(&self) -> String {
        self.target
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn node_name(&self) -> Option<String> {
        self.node
            .lock()
            .map(|guard| guard.clone())
            .ok()
            .filter(|value| !value.is_empty())
    }

    pub fn connected_since(&self) -> Option<i64> {
        let value = self.connected_since.load(Ordering::SeqCst);
        (value > 0).then_some(value)
    }

    pub fn mixed_port(&self) -> u16 {
        self.port.load(Ordering::SeqCst) as u16
    }

    /// 请求放弃正在跑的测速（界面线程可直接调用，不需要引擎锁）。
    pub fn cancel_test(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// 新一轮连接/测速开始前清掉取消标记。
    pub fn clear_cancel(&self) {
        self.cancel.store(false, Ordering::SeqCst);
    }

    /// 订阅变更开始：先打断当前测速，并拦住期间新起的测速轮次。
    pub fn begin_reload(&self) {
        self.reload_pending.store(true, Ordering::SeqCst);
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn end_reload(&self) {
        self.reload_pending.store(false, Ordering::SeqCst);
    }

    pub fn reload_pending(&self) -> bool {
        self.reload_pending.load(Ordering::SeqCst)
    }

    /// 用户点了建连：让正在跑的预热测速立刻让路，直到连接任务收尾。
    pub fn request_connect(&self) {
        self.connect_pending.store(true, Ordering::SeqCst);
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn clear_connect_pending(&self) {
        self.connect_pending.store(false, Ordering::SeqCst);
    }

    fn connect_pending(&self) -> bool {
        self.connect_pending.load(Ordering::SeqCst)
    }

    fn test_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn publish(
        &self,
        connected: bool,
        target: &str,
        node: Option<&str>,
        port: u16,
        connected_since: Option<i64>,
    ) {
        self.connected.store(connected, Ordering::SeqCst);
        if let Ok(mut guard) = self.target.lock() {
            *guard = target.to_string();
        }
        if let Ok(mut guard) = self.node.lock() {
            *guard = node.unwrap_or("").to_string();
        }
        self.port.store(port as usize, Ordering::SeqCst);
        self.connected_since.store(
            if connected {
                connected_since.unwrap_or(0)
            } else {
                0
            },
            Ordering::SeqCst,
        );
    }

    fn publish_node(&self, node: Option<&str>) {
        if let Ok(mut guard) = self.node.lock() {
            *guard = node.unwrap_or("").to_string();
        }
    }

    fn set_net(&self, value: String) {
        if let Ok(mut guard) = self.net.lock() {
            *guard = value;
        }
    }

    fn begin_test(&self, total: usize) {
        // 注意：这里**不**清除取消标记。点「停止加速」与后台测速抢同一把引擎锁，
        // 若在这里复位，恰好赶在测速开始前发出的取消会丢失，断开又得等整轮测完。
        self.test_running.store(true, Ordering::SeqCst);
        self.total.store(total, Ordering::SeqCst);
        self.tested.store(0, Ordering::SeqCst);
        self.alive.store(0, Ordering::SeqCst);
    }

    fn end_test(&self) {
        self.test_running.store(false, Ordering::SeqCst);
    }

    /// 一轮结束时把两个计数摆正：补测不推进度，中途的数字可能停在半路。
    fn report(&self, tested: usize, alive: usize) {
        self.tested.store(tested, Ordering::SeqCst);
        self.alive.store(alive, Ordering::SeqCst);
    }

    fn clear_traffic(&self) {
        self.down_bps.store(0, Ordering::SeqCst);
        self.up_bps.store(0, Ordering::SeqCst);
        self.connections.store(0, Ordering::SeqCst);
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
    /// 节点名 → 所属订阅 ID：节点页顶部切换订阅时按它过滤。
    pub node_owners: HashMap<String, u32>,
    pub latencies: Vec<NodeLatency>,
    pub selected: Option<String>,
    pub connected: bool,
    pub health: HealthCounter,
    pub dead: DeadNodes,
    pub usage: UsageStats,
    pub logs: Vec<LogLine>,
    /// 界面要的实时量（测速进度、上下行速率、网络类型）。
    pub shared: Arc<SharedStatus>,
    /// 当前连接目标（全局 / 规则），界面标题靠它区分。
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
    /// 轻量探测的连续失败数（心跳与轻量轮各算各的：同一拍里两路各失败一次不能凑成 2）。
    probe_failures: u32,
    /// 上一次轻量探测的时刻：探测要按 `auto_interval` 节流，不能每一拍都发。
    last_probe_at: i64,
    /// 全量测速起不来（内核缺失/端口全占）后的重试时刻：别把下一次拖满一个完整间隔。
    full_test_retry_at: i64,
    /// 上一拍判定"代理上正跑着流量"后的撤退时刻：到点之前不再重新采样。
    auto_busy_retreat_at: i64,
    /// 恢复失败后要在这个时刻再试一次，否则会永远停在「已断开」。
    retry_at: i64,
    /// 实际在用的本地代理端口（配置端口被占时内核会换一个）。
    active_mixed_port: u16,
    /// 热重载沿用同一组端口：端口变了系统代理/隧道都得跟着重建，就不能热切了。
    active_control_port: u16,
    active_dns_port: u16,
    /// 只有我们自己写过系统代理，断开时才还原——否则会把用户原本的关闭状态改成"关掉"。
    proxy_applied: bool,
    /// 系统代理还原失败后的重试时刻与上次告警时刻。
    proxy_restore_retry_at: i64,
    proxy_restore_warn_at: i64,
    /// 正在推进的测速轮次（分批测，拍与拍之间放开引擎锁）。
    round: Option<TestRound>,
    /// 后台批量测速的轮转游标：每轮从上次停下的位置继续，保证全表会被慢慢覆盖。
    test_batch_cursor: usize,
    /// 未连接时测速用的临时内核：轮次跨好几拍，进程得存在引擎里，不能放在调用栈上。
    temp_core: Option<CoreProcess>,
    /// 自动换线的稳定策略：冷却、连续确认、回头门槛。
    /// 换线只把新连接交给新线路，判定统一走它，不在这里各写一套。
    switch_guard: SwitchGuard,
    /// 当前探测轮次：同一轮测速里的多次选路共用一个编号，不能互相当成确认。
    selection_round: u64,
    /// 明显更快的候选出现后，提前补一次确认探测的时刻。
    quick_confirm_at: Option<i64>,
    /// 上一次「暂缓换线」的日志内容：同一原因只记一次，别每分钟刷一行。
    last_switch_hold: Option<String>,
    /// 已经处理到的内核日志序号：只分析新产生的行，不会把旧错误反复算一遍。
    last_core_log_seq: u64,
    /// 内核报告的数据面故障（如 hy2 的 too many open streams）：测速正常不等于真能上网。
    data_errors: DataErrorWatch,
}

/// 判定"网络正忙"之后的撤退时长。
///
/// 采样一次要等 700ms 的窗口，而常驻循环是每秒一拍：不撤退的话，用户在看视频/
/// 下载的时候每一拍都要先等这 700ms 才轮到心跳和界面，且结果永远是同一个"忙"。
const AUTO_BUSY_RETREAT_MS: i64 = 30_000;

/// 系统代理还原失败后的重试间隔与告警间隔：注册表暂时被锁/被策略挡住时，
/// 不能假装已经还原，也不能每秒刷一条错误日志。
const PROXY_RESTORE_RETRY_MS: i64 = 5_000;
const PROXY_RESTORE_WARN_MS: i64 = 60_000;

/// 明显更快的候选第一次出现后，隔这么久补一次确认探测。
/// 只测当前线路与最优候选，不提高后台全表测速频率。
const QUICK_CONFIRM_DELAY_MS: i64 = 8_000;

/// 按连接目标算出内核配置参数。
///
/// 抽成纯函数是为了能在单元测试里直接断言两种模式生成的规则，不必真的起内核。
fn settings_for_target(settings: &Settings, target: &AccelTarget, secret: &str) -> ConfigSettings {
    let mut config = ConfigSettings::from_settings(settings);
    config.secret = secret.to_string();
    match target {
        AccelTarget::Global => {
            // 全局代理：不做规则分流，所有流量交给节点。
            config.split_china = false;
        }
        AccelTarget::Rule => {
            // 规则代理：国内域名直连，其余走节点。
            config.split_china = true;
        }
    }
    config.custom_rules = settings.custom_rules.clone();
    config
}

/// 内核查找目录：抽成自由函数，设置页不必持引擎锁也能定位内核。
fn core_dirs_for(store: &DataStore) -> Vec<PathBuf> {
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
    candidates.push(store.user_dir().join("core"));
    candidates
}

/// 数据目录里是否有一份可用的 GeoIP 数据库（内核会从这个目录读 `geoip.metadb`）。
fn geoip_available(store: &DataStore) -> bool {
    xf_net::geoip::file_looks_valid(&store.data_dir().join(xf_net::geoip::GEOIP_FILE))
}

/// 数据目录里是否有一份可用的 GeoSite 数据库（内核会从这个目录读 `geosite.dat`）。
fn geosite_available(store: &DataStore) -> bool {
    xf_net::geosite::file_looks_valid(&store.data_dir().join(xf_net::geosite::GEOSITE_FILE))
}

/// 一条节点的探测结果：除了延迟还带着失败原因。
///
/// 自动选路只看延迟；日志和界面要把"为什么不通"写清楚（超时、被拒绝、节点配置错误…），
/// 否则用户只看到一句「当前线路探测失败」，完全没法判断是节点问题还是本机网络问题。
struct NodeProbe {
    latency: NodeLatency,
    error: Option<String>,
}

/// 一发一个节点的探测：主目标不通就地换备选目标。
///
/// 抽成自由函数是因为它要被并发池反复调用，闭包捕获会让借用关系纠缠不清。
fn spawn_probe(
    tasks: &mut JoinSet<NodeProbe>,
    client: &CoreClient,
    url: &str,
    fallbacks: &[String],
    name: &str,
    timeout_ms: u64,
) {
    let client = client.clone();
    let url = url.to_string();
    let fallbacks = fallbacks.to_vec();
    let name = name.to_string();
    tasks.spawn(async move {
        let mut value = None;
        let mut last_error = String::new();
        match client.proxy_delay(&name, &url, timeout_ms).await {
            Ok(delay) => value = Some(delay),
            Err(error) => last_error = error.to_string(),
        }
        // 主目标不通就地换备选目标：排队等整轮测完再补一遍，总耗时会翻倍。
        if value.is_none() {
            for fallback in &fallbacks {
                if let Ok(delay) = client
                    .proxy_delay(&name, fallback, timeout_ms.max(7000))
                    .await
                {
                    value = Some(delay);
                    break;
                }
            }
        }
        match value {
            Some(delay) => NodeProbe {
                latency: NodeLatency::sample(name, delay as f64),
                error: None,
            },
            None => NodeProbe {
                latency: NodeLatency::unmeasured(name),
                error: Some(if last_error.is_empty() {
                    "主目标与备选目标都没测通".to_string()
                } else {
                    last_error
                }),
            },
        }
    });
}

/// 一批节点并发测速：固定 `MEASURE_CONCURRENCY` 个并发位，谁先测完谁补下一个。
///
/// 以前是按 `MEASURE_CONCURRENCY` 切块、一块测完才开下一块。只要块里有一条线路
/// 三个目标全超时（5 秒 + 备选各 7 秒，最坏 19 秒），块里另外 7 个并发位就干等着：
/// 178 个节点的订阅里有十几条死线路时，整轮的时间基本由这些等待堆出来。
/// 现在改成滚动推进，慢的那条只占自己那一个并发位，其余位置照常往前测。
///
/// 传了 `shared` 就每测完一个节点就把进度往前推一格：界面上的「测速中 12/178」
/// 和进度条靠它，全测完才更新等于整轮都停在 0/178。轻量轮的探测也传它（只为了
/// 响应「停止加速」的取消），但那时候没有轮次在跑，计数不会被推。
async fn measure_batch(
    client: &CoreClient,
    url: &str,
    names: &[String],
    timeout_ms: u64,
    shared: Option<&SharedStatus>,
    fallback_urls: &[String],
) -> Vec<NodeProbe> {
    let mut results = Vec::with_capacity(names.len());
    let cancelled = || {
        shared
            .map(|status| status.test_cancelled())
            .unwrap_or(false)
    };
    // 有轮次在跑才推计数：轻量轮借用同一个入口，不该把「测速中 3/3」写到界面上。
    let counting = || {
        shared
            .map(|status| status.test_running.load(Ordering::SeqCst))
            .unwrap_or(false)
    };
    if names.is_empty() || cancelled() {
        return results;
    }
    let concurrency = MEASURE_CONCURRENCY.min(names.len()).max(1);
    let mut queue = names.iter();
    let mut tasks: JoinSet<NodeProbe> = JoinSet::new();
    for _ in 0..concurrency {
        let Some(name) = queue.next() else { break };
        spawn_probe(&mut tasks, client, url, fallback_urls, name, timeout_ms);
    }
    // 用户点了加速/停止：不能等最慢的那条探测超时（最多十几秒）才把引擎锁让出来。
    // 每 50ms 看一次取消标记，一有就立刻 abort 所有在飞的探测。
    let cancel_wait = wait_cancelled(shared);
    tokio::pin!(cancel_wait);
    loop {
        if cancelled() {
            tasks.abort_all();
            break;
        }
        tokio::select! {
            joined = tasks.join_next() => {
                match joined {
                    Some(Ok(item)) => {
                        if let Some(shared) = shared {
                            if counting() {
                                shared.tested.fetch_add(1, Ordering::SeqCst);
                                if item.latency.avg.is_some() {
                                    shared.alive.fetch_add(1, Ordering::SeqCst);
                                }
                            }
                        }
                        results.push(item);
                    }
                    // 任务被取消/panic：当作这条节点没有结果，别中断整批。
                    Some(Err(_)) => {}
                    None => break,
                }
                if let Some(name) = queue.next() {
                    spawn_probe(&mut tasks, client, url, fallback_urls, name, timeout_ms);
                }
            }
            _ = &mut cancel_wait => {
                tasks.abort_all();
                break;
            }
        }
    }
    results
}

/// 等到取消标记被置上；没有共享状态时永远等待。
async fn wait_cancelled(shared: Option<&SharedStatus>) {
    match shared {
        Some(status) => {
            while !status.test_cancelled() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        None => std::future::pending::<()>().await,
    }
}

/// 日志里的错误原因只留一行：内核/HTTP 报错常带换行和重复 URL。
fn short_error(error: &str) -> String {
    let single: String = error
        .chars()
        .map(|item| {
            if item == '\n' || item == '\r' {
                ' '
            } else {
                item
            }
        })
        .collect();
    let trimmed = single.trim();
    const MAX: usize = 90;
    if trimmed.chars().count() <= MAX {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(MAX - 1).collect();
        format!("{head}…")
    }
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

/// 这条线路是否可选：名字在订阅里存在。
fn node_allowed(name: &str, nodes: &[ProxyNode]) -> bool {
    nodes.iter().any(|node| node.name == name)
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
        let mut settings = store.load_settings();
        let owned_nodes = store.load_nodes_owned();
        let node_owners: HashMap<String, u32> = owned_nodes
            .iter()
            .map(|(node, owner)| (node.name.clone(), *owner))
            .collect();
        let nodes: Vec<ProxyNode> = owned_nodes.into_iter().map(|(node, _)| node).collect();
        // 上次是连接中被强杀/断电的：把那段没结算的时长补回来，否则累计时长少一截。
        let usage = xf_core::usage::recover_dangling(&store.usage_path(), now_ms());
        // 记住的线路可能已经被新订阅换掉：留着只会让心跳去探测一个不存在的节点，
        // 而且 pinned_node 会一直拦着自动选路，界面却没有任何可切回的入口。
        let selected = if settings.selected_node.is_empty()
            || !nodes.iter().any(|node| node.name == settings.selected_node)
        {
            None
        } else {
            Some(settings.selected_node.clone())
        };
        if selected.is_none() && (!settings.selected_node.is_empty() || settings.pinned_node) {
            settings.selected_node.clear();
            settings.pinned_node = false;
            let _ = store.save_settings(&settings);
        }
        let mut engine = Self {
            store,
            settings,
            nodes,
            node_owners,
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
            probe_failures: 0,
            last_probe_at: 0,
            full_test_retry_at: 0,
            auto_busy_retreat_at: 0,
            retry_at: 0,
            active_mixed_port: 0,
            active_control_port: 0,
            active_dns_port: 0,
            proxy_applied: false,
            proxy_restore_retry_at: 0,
            proxy_restore_warn_at: 0,
            round: None,
            test_batch_cursor: 0,
            temp_core: None,
            switch_guard: SwitchGuard::default(),
            selection_round: 0,
            quick_confirm_at: None,
            last_switch_hold: None,
            last_core_log_seq: 0,
            data_errors: DataErrorWatch::default(),
        };
        engine.push_log(
            "info",
            &format!(
                "加载完成: {} 个节点，设置来自 {}",
                engine.nodes.len(),
                engine.store.settings_path().display()
            ),
        );
        engine.refresh_network_label();
        engine.install_bundled_geoip();
        engine.install_bundled_geosite();
        // 记住的线路偏好先发布到共享量：启动测速占住引擎锁时界面仍能高亮这条偏好。
        engine.shared.publish_node(engine.selected.as_deref());
        engine
    }

    pub fn push_log(&mut self, level: &str, line: &str) {
        // 时间用本地钟点并带毫秒：界面上的日志要和用户自己的手表对得上，
        // 同一秒里的「点击 → 建连 → 选线」也要排得出先后。
        let at = xf_core::usage::local_datetime_ms(now_ms());
        self.store
            .append_app_log(&format!("[{at}] [{level}] {line}"));
        self.logs.push(LogLine {
            at,
            level: level.to_string(),
            line: line.to_string(),
        });
        if self.logs.len() > 1000 {
            self.logs.remove(0);
        }
    }

    /// 找内核的候选目录：`XF_CORE_DIR` → exe 旁边的 `core` / `resources/core` → 用户目录下的 `core`。
    ///
    /// 发布包的内核跟着可执行文件走（旧版是 Electron 的 `resourcesPath/core`），
    /// 用户目录那份只是开发时的便利位置。GeoIP 库也放在这些目录里，所以单独抽出来复用。
    fn core_dirs(&self) -> Vec<PathBuf> {
        core_dirs_for(&self.store)
    }

    pub fn core_exe(&self) -> Result<PathBuf, String> {
        Self::core_exe_for(&self.store)
    }

    /// 只依赖数据目录的定位：设置页在引擎锁被测速占住时也要能显示内核路径，
    /// 不能因为拿不到锁就停在一行「正在读取…」。
    pub fn core_exe_for(store: &DataStore) -> Result<PathBuf, String> {
        let candidates = core_dirs_for(store);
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

    /// 内置 GeoIP 库随安装包放在内核目录里，但内核只从 `-d`（数据目录）读 `geoip.metadb`，
    /// 所以启动时复制过去：首次安装、库残缺、或者新版安装包带了更新的库都会补上。
    ///
    /// 拿不到库不阻塞启动：规则生成会退回只按域名清单分流（见 `geoip_available`）。
    fn install_bundled_geoip(&mut self) {
        let bundled = self
            .core_dirs()
            .into_iter()
            .map(|dir| dir.join(xf_net::geoip::GEOIP_FILE))
            .find(|path| xf_net::geoip::file_looks_valid(path));
        let Some(bundled) = bundled else {
            return;
        };
        match xf_net::geoip::install_bundled(&bundled, self.store.data_dir()) {
            Ok(true) => self.push_log("info", "内置 GeoIP 库已就位：规则代理按 IP 兜底国内直连"),
            Ok(false) => {}
            Err(error) => self.push_log("error", &format!("内置 GeoIP 库不可用: {error}")),
        }
    }

    /// 内置 GeoSite 库：国内域名清单之外的漏网域名交给内核按 `GEOSITE,cn` 兜底，
    /// 同名域名也用于 DNS 分流策略。缺库时退回只用本地域名清单。
    fn install_bundled_geosite(&mut self) {
        let bundled = self
            .core_dirs()
            .into_iter()
            .map(|dir| dir.join(xf_net::geosite::GEOSITE_FILE))
            .find(|path| xf_net::geosite::file_looks_valid(path));
        let Some(bundled) = bundled else {
            return;
        };
        match xf_net::geosite::install_bundled(&bundled, self.store.data_dir()) {
            Ok(true) => self.push_log("info", "内置 GeoSite 库已就位：规则代理按 GEOSITE,cn 兜底"),
            Ok(false) => {}
            Err(error) => self.push_log("error", &format!("内置 GeoSite 库不可用: {error}")),
        }
    }

    /// 建连或切换模式：同一种接管方式下优先热重载规则（不断开隧道、不重新测速），
    /// 换接管方式（TUN ↔ 系统代理）或热重载失败时再断开重建。
    pub async fn connect_or_switch(
        &mut self,
        tunnel: TunnelMode,
        target: AccelTarget,
    ) -> Result<(), String> {
        // 用户点了建连：后台正在跑的那轮测速立刻作废，别让建连排在几十秒的测速后面。
        // 这里在拿到引擎锁后立即复位，后续建连流程不受影响。
        self.shared.clear_cancel();
        if self.connected
            && self.mode == tunnel
            && self.reload_for_target(tunnel, target.clone()).await?
        {
            return Ok(());
        }
        if self.connected {
            self.disconnect().await?;
        }
        self.connect_scoped(tunnel, target).await
    }

    /// 用内核的 `PUT /configs?force=true` 原地换一份规则：端口、隧道、会话时长都不动。
    ///
    /// 返回 `Ok(false)` 表示这次没法热重载（没有客户端 / 内核拒绝），调用方回退到重建连接。
    async fn reload_for_target(
        &mut self,
        tunnel: TunnelMode,
        target: AccelTarget,
    ) -> Result<bool, String> {
        let Some(client) = self.client.clone() else {
            return Ok(false);
        };
        let mut config_settings = settings_for_target(&self.settings, &target, &self.secret);
        // 沿用正在监听的端口：配置里换了端口，系统代理和已建立的转发就都指向旧端口了。
        config_settings.mixed_port = self.active_mixed_port;
        config_settings.control_port = self.active_control_port;
        config_settings.dns_port = self.active_dns_port;
        self.apply_geo_flags(&mut config_settings);
        let built = build_config(&self.nodes, tunnel, &config_settings)?;
        let yaml = render_yaml(&built.config)?;
        std::fs::write(self.store.config_path(), yaml).map_err(|error| {
            format!(
                "写入配置失败 {}: {error}",
                self.store.config_path().display()
            )
        })?;
        let path = self.store.config_path();
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .map(|dir| dir.join(&path))
                .unwrap_or(path)
        };
        match client.reload_config(&path).await {
            Ok(()) => {
                let label = target.label();
                self.target = target;
                // 重载后显式选回当前线路：store-selected 可能把它恢复成别的节点。
                if let Some(name) = self.selected.clone() {
                    match client.select("GAME", &name).await {
                        Ok(()) => {
                            // 换模式重载会重建出站，旧连接还挂在原来的出口上：
                            // 不清掉的话切完模式浏览器继续用旧连接，看着就是「切了模式就打不开」。
                            if let Err(error) = client.close_connections().await {
                                self.push_log("warn", &format!("热切换后关闭旧连接失败: {error}"));
                            }
                        }
                        Err(error) => {
                            self.push_log("warn", &format!("热切换后选回线路 {name} 失败: {error}"))
                        }
                    }
                }
                self.push_log(
                    "info",
                    &format!(
                        "已热切换为{}（连接保持，规则 {} 条）",
                        label,
                        built.config.rules.len()
                    ),
                );
                self.publish_state();
                Ok(true)
            }
            Err(error) => {
                self.push_log("warn", &format!("热重载配置失败，改为重建连接: {error}"));
                Ok(false)
            }
        }
    }

    /// 把数据目录里两个数据库的可用状态带进配置：规则与 DNS 策略都按它开关。
    fn apply_geo_flags(&self, config_settings: &mut ConfigSettings) {
        config_settings.platform.geoip_available = geoip_available(&self.store);
        config_settings.platform.geosite_available = geosite_available(&self.store);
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
        // 建连耗时与每一步的用时都写进日志：用户报「点了要等很久」时能直接看出
        // 是等旧内核退出、等接口就绪，还是卡在系统代理。
        let started = std::time::Instant::now();
        self.push_log(
            "info",
            &format!(
                "开始建连: {} / {}，节点 {} 个",
                target.label(),
                if tunnel.tun_enabled() {
                    "TUN"
                } else {
                    "系统代理"
                },
                self.nodes.len()
            ),
        );
        // 记住这次请求的模式：连接可能在任意一步失败（端口、内核、系统代理），
        // 自动恢复/重试必须沿用用户选的目标，不能因为 disconnect 清回全局就悄悄降级。
        self.target = target.clone();
        // TUN 要建虚拟网卡，没有管理员权限内核起不来。在这里拦下，比让内核
        // 启动失败再回一句"等待 API 超时"清楚得多。
        if tunnel.tun_enabled() && !xf_win::admin::is_elevated() {
            return Err("TUN 模式需要管理员权限，请以管理员身份重新启动".to_string());
        }
        let exe = self.core_exe()?;
        self.mode = tunnel;
        // 接管方式以这次真正建连的模式为准落到设置里：界面上的「TUN / 系统代理」
        // 和之后改其它设置时的重建都读这一项，不落盘就会显示成上一次的模式。
        let mode_text = if matches!(tunnel, TunnelMode::Tun) {
            "tun"
        } else {
            "system"
        };
        if self.settings.mode != mode_text {
            self.settings.mode = mode_text.to_string();
            let _ = self.store.save_settings(&self.settings);
        }
        // 新连接：清掉上一条连接留下的"取消测速"标记，否则第一轮后台测速会立刻放弃。
        self.shared.clear_cancel();
        // 上一轮测速（可能是未连接时拉起的临时内核）一律作废：内核与节点都要换新。
        self.round = None;
        self.shared.end_test();
        self.data_errors.reset();
        self.stop_temp_core().await;
        // 先把上一次的内核停掉、把残留内核清掉，再去挑端口。
        // 反过来的话旧内核还占着默认端口，挑端口只会挑到备选（甚至全被判忙直接报
        // 「没有可用的本地端口」）——重启一次端口就悄悄变了，系统代理和已建立的
        // 转发还指着旧的。这里先清理干净，端口也就能回到用户设置的那一组。
        if let Some(mut old) = self.core.take() {
            let _ = old.stop().await;
        }
        let killed = reap_stale(&exe, None);
        if !killed.is_empty() {
            self.push_log("info", &format!("清理残留内核进程: {killed:?}"));
        }
        let mut config_settings = settings_for_target(&self.settings, &target, &self.secret);
        // 有 GeoIP / GeoSite 库时再补 IP 级与更全的域名兜底；缺库时只用本地域名清单——
        // 缺库时那条规则会让内核当场去下载数据，启动直接卡到超时。
        self.apply_geo_flags(&mut config_settings);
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
                "配置就绪: {}，代理端口 {}，控制端口 {}，DNS 端口 {}，规则 {} 条（用时 {}ms）",
                target.label(),
                config_settings.mixed_port,
                config_settings.control_port,
                config_settings.dns_port,
                built.config.rules.len(),
                started.elapsed().as_millis()
            ),
        );

        // 上一次异常退出可能留下没被回收的内核：上面已经先清掉了（占着端口会让新内核绑不上）。
        let mut core = CoreProcess::spawn(&exe, self.store.data_dir(), &self.store.config_path())
            .map_err(|error| format!("拉起内核失败: {error}"))?;
        self.push_log(
            "info",
            &format!(
                "内核已启动 pid={}，可执行文件 {}（用时 {}ms）",
                core.pid(),
                exe.display(),
                started.elapsed().as_millis()
            ),
        );
        let client = CoreClient::new(config_settings.control_port, &self.secret);
        let ready = client.wait_ready(READY_TIMEOUT, || core.alive()).await;
        match ready {
            Ok(()) => {}
            Err(error) => {
                let tail = core
                    .logs()
                    .iter()
                    .rev()
                    .take(10)
                    .map(|item| item.line.clone())
                    .collect::<Vec<_>>()
                    .join(" | ");
                let _ = core.stop().await;
                return Err(format!("内核启动失败: {error}（内核输出: {tail}）"));
            }
        }
        self.push_log(
            "info",
            &format!("内核接口就绪（用时 {}ms）", started.elapsed().as_millis()),
        );
        // GAME 组的第一个成员是 AUTO 分组，内核默认就落在它上面——也就是订阅里的第一条，
        // 不是用户选的那条。必须显式选一次具体线路，否则界面显示 A、实际走 B。
        let chosen = self.initial_node();
        if let Some(name) = chosen.clone() {
            match client.select("GAME", &name).await {
                Ok(()) => self.push_log("info", &format!("当前线路: {name}")),
                Err(error) => self.push_log("warn", &format!("选择线路 {name} 失败: {error}")),
            }
            // 选线和「换线」是同一件事：内核在这之前可能已经用默认分组（AUTO → 第一条线路）
            // 建过连接。不清掉的话浏览器/播放器手里的长连接仍挂在旧出口上，
            // 界面写着当前线路 A，实际流量走的是 B——表现为「选好了节点却打不开网页」。
            if let Err(error) = client.close_connections().await {
                self.push_log(
                    "warn",
                    &format!("清理建连前的旧连接失败（请稍候重试）: {error}"),
                );
            }
        }
        self.selected = chosen;
        // 系统代理模式才改注册表；TUN 模式由内核自己接管流量。
        if matches!(tunnel, TunnelMode::System) {
            let address = format!("127.0.0.1:{}", config_settings.mixed_port);
            if let Err(error) = xf_win::proxy::backup(self.store.data_dir()) {
                // 没备份就改注册表，失败时无法还回用户原来的代理设置。
                let _ = core.stop().await;
                let message = format!("备份系统代理设置失败: {error}");
                self.push_log("error", &message);
                return Err(message);
            }
            match xf_win::proxy::apply_recorded(
                self.store.data_dir(),
                &address,
                xf_win::proxy::DEFAULT_BYPASS,
            ) {
                Ok(_) => {
                    self.proxy_applied = true;
                    self.proxy_restore_retry_at = 0;
                    self.push_log("info", &format!("系统代理已指向 {address}"));
                }
                Err(error) => {
                    // 注册表可能已经写了一半：按刚做的备份还原，再把内核停掉，
                    // 不能显示“已连接”却让浏览器继续走旧设置。
                    let restored = xf_win::proxy::restore(self.store.data_dir());
                    let _ = core.stop().await;
                    let message = format!("设置系统代理失败: {error}");
                    self.push_log("error", &message);
                    if let Err(restore_error) = restored {
                        // 连回滚都失败：保留“需要还原”的标记交给 tick 定时重试。
                        let now = now_ms();
                        self.proxy_applied = true;
                        self.proxy_restore_retry_at = now + PROXY_RESTORE_RETRY_MS;
                        self.proxy_restore_warn_at = now;
                        self.push_log(
                            "error",
                            &format!("还原系统代理失败，稍后重试: {restore_error}"),
                        );
                    }
                    return Err(message);
                }
            }
        } else if self.proxy_applied {
            // 从系统代理切到 TUN：注册表里那一份要还原，否则流量还会被塞进旧端口。
            // 失败时保留标记，由 tick 在 TUN 模式下继续重试。
            self.try_restore_system_proxy(now_ms());
        }
        self.core = Some(core);
        self.client = Some(client);
        self.connected = true;
        self.connected_at = Some(now_ms());
        self.active_mixed_port = config_settings.mixed_port;
        self.active_control_port = config_settings.control_port;
        self.active_dns_port = config_settings.dns_port;
        self.health.reset();
        self.node_failures = 0;
        self.probe_failures = 0;
        self.last_probe_at = 0;
        // 新连接从此刻的网卡状态重新取基线：断线期间换过网络（Wi-Fi 切有线等）
        // 不该在连上后的第一拍被当成“运行中换网”再白重建一次。
        self.network_fingerprint.clear();
        self.full_test_retry_at = 0;
        self.auto_busy_retreat_at = 0;
        self.retry_at = 0;
        // 新连接从头算起：上一条连接的换线冷却、候选确认都不该带过来。
        self.switch_guard.reset();
        self.selection_round = 0;
        self.quick_confirm_at = None;
        self.last_switch_hold = None;
        self.data_errors.reset();
        self.shared.end_test();
        self.shared.clear_traffic();
        self.traffic_totals = None;
        self.last_traffic_at = 0;
        match self.client.as_ref() {
            Some(client) => match client.version().await {
                Ok(value) => {
                    self.core_version = value
                        .get("version")
                        .and_then(|item| item.as_str())
                        .map(|item| item.to_string());
                    if let Some(version) = self.core_version.clone() {
                        self.push_log("info", &format!("内核版本: {version}"));
                    }
                }
                Err(error) => {
                    self.core_version = None;
                    self.push_log("warn", &format!("读取内核版本失败: {error}"));
                }
            },
            None => self.core_version = None,
        }
        self.refresh_network_label();
        self.publish_state();
        // 连上就记账：进程被强杀时靠 since 在下一次启动补账。
        let _ = xf_core::usage::mark_session_start_at(&self.store.usage_path(), now_ms());
        self.push_log(
            "info",
            &format!(
                "建连完成: {} / 当前线路 {}，总用时 {}ms",
                self.target.label(),
                self.selected.as_deref().unwrap_or("自动选择"),
                started.elapsed().as_millis()
            ),
        );
        Ok(())
    }

    /// 建连时该用哪条线路：实测最快的（用户没锁定时）→ 记住的那条 → 订阅第一条。
    ///
    /// 先挑最快、而不是先挑"上次记住的那条"：记住的线路可能早就掉到 200ms 了，
    /// 用户开加速看到的就是"明明列表里有 30ms 的节点，却落在慢线路上"。
    /// 手动锁定过的线路（`pinned_node`）仍然优先：那是用户特意挑的。
    ///
    /// 「最近失效」必须跳过：自愈重连时如果继续选回刚判死的线路，只会把恢复次数耗光，
    /// 用户看到的是"一直在自动恢复，最后放弃"。
    fn initial_node(&self) -> Option<String> {
        let now = now_ms();
        if self.settings.pinned_node {
            // 用户手动锁定的线路优先级最高：哪怕它刚被数据面故障标过失效，
            // 也是他自己明确选的，不能悄悄换成别的节点。
            if let Some(name) = self.selected.clone() {
                if node_allowed(&name, &self.nodes) {
                    return Some(name);
                }
            }
        } else {
            let usable: Vec<NodeLatency> = self
                .latencies
                .iter()
                .filter(|row| !self.dead.is_dead(&row.name, now))
                .cloned()
                .collect();
            if let Some(best) = xf_core::session::fastest_node(&usable) {
                return Some(best);
            }
        }
        if let Some(name) = self.selected.clone() {
            if node_allowed(&name, &self.nodes) && !self.dead.is_dead(&name, now) {
                return Some(name);
            }
        }
        self.nodes
            .iter()
            .map(|node| node.name.clone())
            .find(|name| !self.dead.is_dead(name, now))
            .or_else(|| self.nodes.first().map(|node| node.name.clone()))
    }

    fn publish_state(&self) {
        self.shared.publish(
            self.connected,
            &self.target.label(),
            self.selected.as_deref(),
            self.active_mixed_port,
            self.connected_at,
        );
    }

    /// 实际在用的本地代理端口（内核因端口被占换过端口时，和设置里的值不同）。
    /// 是否有一轮测速正在推进（诊断/自检用）。
    pub fn test_in_progress(&self) -> bool {
        self.round.is_some()
    }

    pub fn active_port(&self) -> u16 {
        if self.active_mixed_port > 0 {
            self.active_mixed_port
        } else {
            self.settings.mixed_port()
        }
    }

    /// 重新读一次订阅落盘结果（导入/刷新/删除订阅后调用）。
    pub async fn reload_nodes(&mut self) {
        let was_connected = self.connected;
        let owned_nodes = self.store.load_nodes_owned();
        self.node_owners = owned_nodes
            .iter()
            .map(|(node, owner)| (node.name.clone(), *owner))
            .collect();
        self.nodes = owned_nodes.into_iter().map(|(node, _)| node).collect();
        // 节点集合变了，旧的测速结果全部作废——否则自动选路会对着已经不存在的节点选。
        self.latencies.clear();
        self.test_batch_cursor = 0;
        // 正在跑的这一轮测的也是旧节点，直接作废；未连接时的临时测速内核一并停掉。
        self.round = None;
        self.shared.end_test();
        self.stop_temp_core().await;
        // 节点已经换成新的一份：放开测速拦截，下面按新节点重新测。
        self.shared.end_reload();
        self.shared.clear_cancel();
        if let Some(selected) = self.selected.clone() {
            if !self.nodes.iter().any(|node| node.name == selected) {
                self.selected = None;
                // 这条锁定的线路已经不在新订阅里了：一并解除锁定，否则自动选路永远被拦住。
                self.settings.selected_node.clear();
                self.settings.pinned_node = false;
                let _ = self.store.save_settings(&self.settings);
            }
        }
        self.shared.publish_node(self.selected.as_deref());
        self.push_log("info", &format!("节点已刷新: {} 个", self.nodes.len()));
        if !was_connected {
            self.start_test_after_reload().await;
            return;
        }
        // 内核里跑的还是旧那份配置：不重建的话界面显示新节点、实际流量仍走旧线路，
        // 之后按新节点名发切换指令会一个个失败，直到某次自愈重建才恢复。
        self.push_log("info", "订阅已更新，正在按新节点重建连接");
        let mode = TunnelMode::parse(&self.settings.mode);
        let target = self.target.clone();
        let _ = self.disconnect().await;
        if self.nodes.is_empty() {
            self.push_log("warn", "新订阅没有可用节点，已停止加速");
            return;
        }
        match self.connect_scoped(mode, target).await {
            Ok(()) => self.push_log("info", "已按新订阅重新连上"),
            Err(error) => self.push_log("error", &format!("按新订阅重建连接失败: {error}")),
        }
        self.start_test_after_reload().await;
    }

    /// 订阅导入/刷新/删除后立刻测一轮：节点延迟全部作废了，不测就只剩一列 `--`，
    /// 自动选路也没有数据可用。已连接时按后台轮次测（尊重手动锁定），未连接时全表测。
    async fn start_test_after_reload(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        let intent = if self.connected && self.settings.auto_select {
            TestIntent::Refresh
        } else {
            TestIntent::MeasureOnly
        };
        if let Err(error) = self.start_test(intent).await {
            self.push_log("warn", &format!("订阅更新后测速未能开始: {error}"));
        }
    }

    /// 订阅变更失败/无需重载时的收尾：放开测速拦截，并把被打断的测速补回来。
    pub async fn cancel_reload(&mut self) {
        self.shared.end_reload();
        self.shared.clear_cancel();
        if self.round.is_none() && !self.nodes.is_empty() && !self.shared.connect_pending() {
            let intent = if self.connected && self.settings.auto_select {
                TestIntent::Refresh
            } else {
                TestIntent::MeasureOnly
            };
            if let Err(error) = self.start_test(intent).await {
                if !error.contains("取消") && !error.contains("正在更新") {
                    self.push_log("warn", &format!("恢复测速未能开始: {error}"));
                }
            }
        }
    }

    /// 并发测一整轮速（命令行/诊断用）：起轮后一直推进到结束，返回测通了多少个节点。
    ///
    /// 界面不走这条：`start_test` 起一轮就返回，由常驻循环一拍测一批推进——
    /// 178 个节点加补测在一个调用里跑完，界面几十秒拿不到引擎锁。
    pub async fn measure_all(&mut self) -> Result<usize, String> {
        self.start_test(TestIntent::MeasureOnly).await?;
        while self.step_test_round().await {}
        Ok(self
            .latencies
            .iter()
            .filter(|row| row.avg.is_some())
            .count())
    }

    /// 起一轮测速就返回：进度写进 `shared`，真正测速由常驻循环逐拍推进。
    pub async fn start_test(&mut self, intent: TestIntent) -> Result<(), String> {
        if self.nodes.is_empty() {
            return Err("还没有节点，先导入订阅".to_string());
        }
        if self.shared.reload_pending() {
            return Err("订阅正在更新，请稍后".to_string());
        }
        if let Some(round) = self.round.as_mut() {
            // 后台/预热测速还在跑时用户点了「自动选择」：把这一轮改成 AutoPick，
            // 下一批测完就按最快线路立即选，而不是等到整轮结束（MeasureOnly 从不选线）。
            if matches!(intent, TestIntent::AutoPick) {
                round.intent = TestIntent::AutoPick;
                round.picked = false;
            }
            return Ok(());
        }
        // 用户刚点了建连（连接任务还在等引擎锁）：这轮预热测速直接作废，
        // 别把取消标记清掉又拉起临时内核，让用户白等一轮等待接口就绪。
        // 仅凭取消标记不行：上一次断开留下的取消不该拦住订阅更新后的测速。
        if self.shared.connect_pending() && !matches!(intent, TestIntent::AutoPick) {
            return Err("测速已取消".to_string());
        }
        // 新一轮测速开始：上一次断开留下的取消标记不能把这一轮立刻掐掉。
        self.shared.clear_cancel();
        self.ensure_test_client().await?;
        let names: Vec<String> = self.nodes.iter().map(|node| node.name.clone()).collect();
        self.begin_test_round(names, intent);
        Ok(())
    }

    /// 起一轮：队列按「上次测出延迟的升序」排，首批（`QUICK_PICK` 条）测完就先选线。
    fn begin_test_round(&mut self, names: Vec<String>, intent: TestIntent) {
        // 后台轮次只测一批：当前线路 + 没测过的 + 历史最优 + 轮转补足。
        // 用户自己点的「全部测速」仍然测全表——那是他明确要看所有节点。
        let names = if matches!(intent, TestIntent::Refresh) {
            let (batch, cursor) = plan_test_batch(
                &names,
                &self.latencies,
                self.selected.as_deref(),
                TEST_BATCH_SIZE,
                self.test_batch_cursor,
            );
            self.test_batch_cursor = cursor;
            batch
        } else {
            names
        };
        let (ordered, quick) = test_order(&names, &self.latencies, QUICK_PICK);
        if ordered.is_empty() {
            return;
        }
        let total = ordered.len();
        self.shared.begin_test(total);
        self.round = Some(TestRound::new(ordered, quick, intent));
        // 新的一轮探测：同一个 `selection_round` 里的多次选路只算一次确认，
        // 上一轮挂起的快速确认探测也被这一轮取代。
        self.selection_round = self.selection_round.wrapping_add(1);
        self.quick_confirm_at = None;
        self.last_full_test_at = now_ms();
        // 新一轮真的起来了：上一次「测速起不来」的重试时刻不再需要。
        self.full_test_retry_at = 0;
        if intent.selects() && quick < total {
            self.push_log(
                "info",
                &format!(
                    "开始测速: {total} 个节点，先测 {quick} 条（上次最快的在前），测完立即选线"
                ),
            );
        } else {
            self.push_log("info", &format!("开始测速: {total} 个节点"));
        }
    }

    /// 推进这一轮的一批。返回 true 表示这一轮还没测完。
    pub async fn step_test_round(&mut self) -> bool {
        let Some(mut round) = self.round.take() else {
            return false;
        };
        if self.shared.test_cancelled() {
            // 被迫中止（用户点了停止/退出）：已测到的结果已经并进 latencies，
            // 没测到的节点保留旧值，不能拿"只测了一半"当整轮结果。
            self.push_log("info", "测速已取消");
            self.shared.end_test();
            self.stop_temp_core().await;
            return false;
        }
        let Some(client) = self.client.clone() else {
            self.push_log("error", "测速失败: 内核未启动");
            self.shared.end_test();
            return false;
        };
        let batch = round.take_batch();
        // 主目标测不通的节点在自己的并发位里换备选目标补测：同一个节点对不同域名的
        // 可达性差别很大（机场有的出口只放行部分域名），只认一个目标会把能用的线路
        // 测成"不可用"。以前是整轮测完再重排一遍，坏节点多时总耗时要翻倍。
        let targets = probe_urls(&self.settings.test_url, &BACKUP_TEST_URLS);
        let mut results = measure_batch(
            &client,
            &targets[0],
            &batch,
            MEASURE_TIMEOUT_MS,
            Some(self.shared.as_ref()),
            &targets[1..],
        )
        .await;
        for item in results.drain(..) {
            if item.latency.avg.is_none() {
                let detail = item.error.clone().unwrap_or_else(|| "未知原因".to_string());
                round.failed.push((item.latency.name.clone(), detail));
            }
            self.record_latency(item.latency);
        }
        // 首批测完就先选线：等全部节点测完再选，多出来的时间纯粹是在空等。
        if round.intent.selects() && !round.picked && round.measured >= round.quick {
            round.picked = true;
            if let Err(error) = self.pick_after_test(round.intent).await {
                self.push_log("warn", &format!("自动选路失败: {error}"));
            }
        }
        if !round.queue.is_empty() {
            self.round = Some(round);
            return true;
        }
        self.finish_test_round(round).await;
        false
    }

    async fn finish_test_round(&mut self, round: TestRound) {
        let alive = self
            .latencies
            .iter()
            .filter(|row| row.avg.is_some())
            .count();
        self.shared.report(round.total, alive);
        self.shared.end_test();
        // 后台轮只测一批：把"全表可用数"写成本轮分母会得到「116/40 可用」这种读不通的日志。
        // 本轮就 `round.total` 条，全表可用数单独报。
        self.push_log(
            "info",
            &format!("测速完成: 本轮 {} 条，全表 {alive} 条可用", round.total),
        );
        if !round.failed.is_empty() {
            let shown: Vec<String> = round
                .failed
                .iter()
                .take(3)
                .map(|(name, error)| format!("{}（{}）", short_name(name), short_error(error)))
                .collect();
            self.push_log(
                "warn",
                &format!(
                    "{} 个节点补测后仍不通：{}",
                    round.failed.len(),
                    shown.join("、")
                ),
            );
            // 失败原因单独再记一条：节点名太长时前一条会被截断，排查要看到完整报错。
            if let Some((name, error)) = round.failed.first() {
                self.push_log(
                    "warn",
                    &format!("节点不通示例 {}: {error}", short_name(name)),
                );
            }
        }
        // 后面补测的节点里如果明显更快才换：只快几毫秒不值得让新连接换出口。
        if round.intent.selects() {
            if let Err(error) = self.pick_after_test(round.intent).await {
                self.push_log("warn", &format!("自动选路失败: {error}"));
            }
        }
        self.stop_temp_core().await;
        self.last_full_test_at = now_ms();
    }

    fn record_latency(&mut self, item: NodeLatency) {
        match self.latencies.iter_mut().find(|row| row.name == item.name) {
            Some(existing) => {
                match item.avg {
                    // 成功：并进统计，而不是整条覆盖——整条覆盖会把上一轮的抖动与丢包
                    // 惩罚抹成单点值，排序于是跟着单次抖动走。
                    Some(delay) => *existing = merge_latency(Some(existing), &item.name, delay),
                    // 没测通：先记一次失败，连续两轮都没通才照实标成不可用。
                    // 以前这里直接整条替换，一次超时就把线路的延迟、抖动、样本全抹掉，
                    // 当前线路当场变"不可用"，自动选路立刻按"救"把它换走——
                    // 用户看到的是「线路时不时自己跳一下」。
                    None => *existing = merge_probe_failure(Some(existing), &item.name),
                }
            }
            None => self.latencies.push(item),
        }
    }

    /// 把一次成功探测并进这条线路的统计（没有记录时新建一条）。
    fn merge_latency(&mut self, name: &str, delay: f64) {
        match self.latencies.iter().position(|row| row.name == name) {
            Some(index) => {
                let merged = merge_latency(self.latencies.get(index), name, delay);
                self.latencies[index] = merged;
            }
            None => self.latencies.push(NodeLatency::sample(name, delay)),
        }
    }

    /// 测速轮次里该不该选线。
    ///
    /// 用户点「自动选择」是他自己的决定，立刻生效；后台轮次走 `auto_pick_if_worth`
    /// 的稳定策略，免得每轮测速都把正在跑的对局拆一遍。
    async fn pick_after_test(&mut self, intent: TestIntent) -> Result<Option<String>, String> {
        if intent == TestIntent::AutoPick {
            return self
                .select_fastest(intent.respect_pin(), "已切换为自动选择", None)
                .await;
        }
        self.auto_pick_if_worth(intent.respect_pin()).await
    }

    /// 未连接时也能测速：临时拉起一个只做延迟探测的内核，这一轮测完就停掉。
    ///
    /// 延迟必须由内核真实发起（机场常多个节点共用接入 IP，TCP 握手测不出差别），
    /// 所以不能退化成"没连上就不给测"。已经连着时直接用现有内核。
    async fn ensure_test_client(&mut self) -> Result<(), String> {
        if self.client.is_some() {
            return Ok(());
        }
        let exe = self.core_exe()?;
        let mut config_settings = ConfigSettings::from_settings(&self.settings);
        config_settings.secret = self.secret.clone();
        // 测速内核只负责本地代理端口，不接管系统流量：不写系统代理、也不开 TUN。
        config_settings.split_china = false;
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
        let shared = self.shared.clone();
        if let Err(error) = client
            .wait_ready_cancelled(READY_TIMEOUT, || core.alive(), || shared.test_cancelled())
            .await
        {
            let _ = core.stop().await;
            return Err(format!("测速内核启动失败: {error}"));
        }
        self.push_log("info", "已启动临时测速内核");
        self.client = Some(client);
        self.temp_core = Some(core);
        Ok(())
    }

    /// 停掉临时测速内核（连接时用的内核不归它管）。
    async fn stop_temp_core(&mut self) {
        let Some(mut core) = self.temp_core.take() else {
            return;
        };
        let _ = core.stop().await;
        // 结果已经落进 latencies：client 不能继续指向一个已经停掉的内核。
        self.client = None;
        self.push_log("info", "临时测速内核已停止");
    }

    /// 刷新「当前网络类型」：换 Wi-Fi / 拔网线后界面上的那行字要跟着变。
    pub fn refresh_network_label(&self) {
        let adapters = xf_win::network_ffi::enumerate_adapters();
        let detected = xf_win::network::detect_network(&adapters);
        let label =
            xf_core::format::network_text(detected.as_ref().map(|info| info.kind.as_str()), None);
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
        let Ok((down, up, connections)) = client.traffic_snapshot().await else {
            return;
        };
        self.shared.connections.store(connections, Ordering::SeqCst);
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

    /// 当前可选的最快线路：跳过最近被判失效的节点（例如数据面一直报错的 hy2）。
    ///
    /// 自动选路不能只看分数：刚被换走的死节点延迟还是最低的，不排除的话
    /// 下一轮又把它选回来，用户看到的就是「自动切换来切换去都上不了网」。
    fn fastest_usable_node(&self) -> Option<String> {
        let now = now_ms();
        let usable: Vec<NodeLatency> = self
            .latencies
            .iter()
            .filter(|row| !self.dead.is_dead(&row.name, now))
            .cloned()
            .collect();
        xf_core::session::fastest_node(&usable)
    }

    /// 改设置：落盘，然后按新设置重建内核。
    ///
    /// 重建前必须先断开——旧内核占着端口、系统代理还指着旧端口，
    /// 直接再连一次只会撞上"端口被占用"。
    pub async fn update_settings(
        &mut self,
        patch: impl FnOnce(&mut Settings),
    ) -> Result<(), String> {
        let before = self.settings.clone();
        patch(&mut self.settings);
        let mode = TunnelMode::parse(&self.settings.mode);
        // 已连接时把模式改成 TUN 但进程没有管理员权限：先拦住，别先把现有连接断掉再报错。
        if self.connected && mode.tun_enabled() && !xf_win::admin::is_elevated() {
            self.settings = before;
            return Err("TUN 模式需要管理员权限，请以管理员身份重新启动".to_string());
        }
        self.store
            .save_settings(&self.settings)
            .map_err(|error| format!("保存设置失败: {error}"))?;
        self.push_log("info", "设置已保存");
        if !self.connected {
            return Ok(());
        }
        let changed = before.mixed_port != self.settings.mixed_port
            || before.mode != self.settings.mode
            || before.tun_stack != self.settings.tun_stack
            || before.tun_mtu != self.settings.tun_mtu
            || before.custom_rules != self.settings.custom_rules;
        if !changed {
            return Ok(());
        }
        // 按保存后的设置重建：用户刚在设置页把「TUN / 系统代理」改掉时，
        // 沿用旧的 self.mode 会以旧模式重连，界面显示与实际相反。
        let target = self.target.clone();
        self.disconnect().await?;
        match self.connect_scoped(mode, target).await {
            Ok(()) => {
                self.push_log("info", "已按新设置重新建连");
                Ok(())
            }
            Err(error) => {
                // 改设置前那条连接是好的：重建失败不能把用户丢在「已断开」。
                // 按原设置再连一次（新端口/新模式起不来时，旧参数通常仍然可用），
                // 只有连原设置也起不来才如实报错，并保留重试入口。
                self.push_log(
                    "error",
                    &format!("按新设置重建失败: {error}；正在用原设置恢复连接"),
                );
                // 回滚后必须按回滚后的模式重建：刚才那次用的可能是新设置里的 TUN。
                let previous_mode = TunnelMode::parse(&before.mode);
                self.settings = before;
                let _ = self.store.save_settings(&self.settings);
                match self
                    .connect_scoped(previous_mode, self.target.clone())
                    .await
                {
                    Ok(()) => {
                        self.push_log("warn", "新设置未能生效，已按原设置恢复连接");
                        Err(format!("新设置未生效（{error}），已恢复到原设置"))
                    }
                    Err(restore_error) => {
                        // 两条路都失败：让常驻循环按重试间隔继续尝试，别停在死状态。
                        self.retry_at = now_ms() + xf_core::session::RECOVER_RETRY_MS;
                        Err(format!(
                            "新设置重建失败（{error}），按原设置恢复也失败（{restore_error}），稍后自动重试"
                        ))
                    }
                }
            }
        }
    }

    /// 手动选一个节点：写进内核的 GAME 组，并记进设置（下次启动沿用）。
    ///
    /// 手动选过就算锁定（`pinned_node`）：自动选路不该把用户特意挑的线路换掉。
    pub async fn select_node(&mut self, name: &str) -> Result<(), String> {
        if !self.nodes.iter().any(|node| node.name == name) {
            return Err(format!("没有这个节点: {name}"));
        }
        self.apply_selection(name).await?;
        self.settings.pinned_node = true;
        let _ = self.store.save_settings(&self.settings);
        // 用户自己挑的线路：自动选路的冷却与候选都从这里重新算。
        self.switch_guard.note_selected(Some(name), now_ms());
        self.last_switch_hold = None;
        self.push_log("switch", &format!("已选择线路: {name}"));
        Ok(())
    }

    /// 把最快的节点选进 GAME 组。
    ///
    /// `respect_pin` 为真时（后台自动测速）不碰用户锁定的线路；
    /// 用户自己点「自动选择」要传 false，否则这个按钮等于没反应。
    ///
    /// `note` 是这次切换写进日志的前缀：手动点「自动选择」与后台自动换线是两回事，
    /// 日志必须能区分，否则用户点完看着日志会以为程序自己动了手。传空串则不写日志
    /// （调用方自己会打印结果）。
    ///
    /// `from` 是切换前的线路。用户点「自动选择」时状态已经被清空，
    /// 调用方得把原来那条线传进来，日志里才写得出「从哪条切到哪条」。
    pub async fn select_fastest(
        &mut self,
        respect_pin: bool,
        note: &str,
        from: Option<&str>,
    ) -> Result<Option<String>, String> {
        if respect_pin && self.settings.pinned_node && self.selected.is_some() {
            return Ok(self.selected.clone());
        }
        let best = self.fastest_usable_node();
        let Some(name) = best.clone() else {
            return Ok(None);
        };
        // 已经是这条线路就不用再发一次切换指令：每五分钟一轮的后台测速都切一次
        // 会让新连接反复换出口。
        if Some(name.as_str()) == self.selected.as_deref() {
            if !note.is_empty() {
                let ms = self.latency_of(&name).unwrap_or(0.0);
                self.push_log("switch", &format!("{note}: 继续用 {name}（{ms:.0}ms）"));
            }
            return Ok(best);
        }
        // 切换前的线路要在写状态之前记下，日志里的「从哪条切到哪条」才对得上。
        // 优先用调用方给的那条（用户点「自动选择」时状态已经清空，这里读不到）。
        let previous = from.map(str::to_string).or_else(|| self.selected.clone());
        self.apply_selection(&name).await?;
        self.switch_guard.note_selected(Some(&name), now_ms());
        self.last_switch_hold = None;
        if !note.is_empty() {
            let ms = self.latency_of(&name).unwrap_or(0.0);
            let detail = match previous {
                Some(previous) if previous == name => format!("继续用 {name}"),
                Some(previous) => format!("{previous} → {name}"),
                None => format!("切到 {name}"),
            };
            self.push_log("switch", &format!("{note}: {detail}（{ms:.0}ms）"));
        }
        Ok(best)
    }

    /// 自动换线（测速批次/轮次结束后调用，不是用户点的「自动选择」）。
    ///
    /// 和 `select_fastest` 的区别全在 `SwitchGuard` 上：必须有确实的领先幅度、
    /// 连续两轮确认、过了换线冷却。
    async fn auto_pick_if_worth(&mut self, respect_pin: bool) -> Result<Option<String>, String> {
        if respect_pin && self.settings.pinned_node && self.selected.is_some() {
            return Ok(self.selected.clone());
        }
        let Some(best) = self.fastest_usable_node() else {
            return Ok(None);
        };
        let current = self.selected.clone();
        if current.as_deref() == Some(best.as_str()) {
            return Ok(Some(best));
        }
        let Some(best_score) = self.score_of(&best) else {
            return Ok(current);
        };
        // 比较用综合分：`fastest_node` 就是按分数排的，拿延迟去比会在"候选分数更低、
        // 延迟略高"（抖动/丢包更好）时永远判成不值得换——界面把候选排在前面，
        // 自动选路却一次也不动。手机端一直用分数，两端要同一口径。
        let current_score = current.as_deref().and_then(|name| self.score_of(name));
        // 日志和界面仍然显示真实延迟，不显示分数。
        let best_ms = self.latency_of(&best).unwrap_or(best_score);
        if self.connected && self.traffic_busy() {
            // 正在下载/看视频：换线会让新建的连接（播放器、浏览器的后续请求）落到
            // 另一条出口上，当前的内容就断在这里。等流量停下来再换。
            self.log_busy_hold(&best, best_ms);
            if self.quick_confirm_at.is_none() {
                self.quick_confirm_at = Some(now_ms() + QUICK_CONFIRM_DELAY_MS);
            }
            return Ok(current);
        }
        if !self.connected {
            // 没连着时换线只是改偏好：没有正在跑的对局可拆，但也别为几毫秒反复改。
            if !worth_switching(current_score, best_score) {
                return Ok(current);
            }
            return self.select_fastest(respect_pin, "自动选路", None).await;
        }
        let now = now_ms();
        let round = self.selection_round;
        let verdict = self.switch_guard.decide(
            current.as_deref().map(|name| (name, current_score)),
            (&best, best_score),
            now,
            round,
        );
        if let Err(hold) = verdict {
            // 明显更快却还在第一轮确认：不等下一轮后台测速，几秒后补一次确认探测。
            // 同一次信号只挂一次，避免同一轮里的多次选路不停把确认时间往后推。
            if hold == SwitchHold::Unconfirmed
                && decisive_lead(current_score, best_score)
                && self.quick_confirm_at.is_none()
            {
                self.quick_confirm_at = Some(now + QUICK_CONFIRM_DELAY_MS);
            }
            self.log_switch_hold(hold, &best, best_ms);
            return Ok(current);
        }
        self.apply_selection(&best).await?;
        self.switch_guard.record_switch(current.as_deref(), now);
        self.quick_confirm_at = None;
        self.last_switch_hold = None;
        let from = current.unwrap_or_else(|| "初始".to_string());
        self.push_log(
            "switch",
            &format!("自动选路: {from} → {best}（{best_ms:.0}ms）"),
        );
        Ok(Some(best))
    }

    /// 选路用的综合分（延迟 + 抖动 + 丢包），与 `fastest_node` 的排序口径一致。
    ///
    /// 分数被作废（这一轮没测通、先留着上一轮延迟给界面看）时用延迟还原一个：
    /// 无穷大参与比较会把"没测通一轮"算成"这条线路烂透了"，等于一次抖动就换线。
    fn score_of(&self, name: &str) -> Option<f64> {
        let row = self.latencies.iter().find(|item| item.name == name)?;
        let avg = row.avg?;
        Some(if row.score.is_finite() {
            row.score
        } else {
            xf_core::session::score_of(avg, row.jitter, row.loss)
        })
    }

    /// 某个节点实测到的平均延迟（没测过/不可用时为 None）。
    fn latency_of(&self, name: &str) -> Option<f64> {
        self.latencies
            .iter()
            .find(|row| row.name == name)
            .and_then(|row| row.avg)
    }

    /// 「暂缓换线」只记一次同类日志：每分钟刷一行会把真正有用的日志挤掉。
    fn log_switch_hold(&mut self, hold: SwitchHold, best: &str, best_avg: f64) {
        let key = format!("{}:{best}", hold.reason());
        if self.last_switch_hold.as_deref() == Some(key.as_str()) {
            return;
        }
        self.last_switch_hold = Some(key);
        self.push_log(
            "info",
            &format!(
                "暂不自动换线（{}）：候选 {} 为 {best_avg:.0}ms",
                hold.reason(),
                short_name(best)
            ),
        );
    }

    /// 正在传输数据而暂缓自动换线：同一候选只记一次，别每 8 秒刷一行。
    fn log_busy_hold(&mut self, candidate: &str, best_avg: f64) {
        let key = format!("busy:{candidate}");
        if self.last_switch_hold.as_deref() == Some(key.as_str()) {
            return;
        }
        self.last_switch_hold = Some(key);
        self.push_log(
            "info",
            &format!(
                "暂不自动换线（正在传输数据，等流量停了再换）：候选 {} 为 {best_avg:.0}ms",
                short_name(candidate)
            ),
        );
    }

    /// 把线路写进内核的 GAME 组，并落盘/发布。
    ///
    /// 未连接时只记偏好（下次建连直接用它）：这时候没有真正的内核分组可切，
    /// 临时测速内核上的 GAME 组也不代表用户的连接。
    async fn apply_selection(&mut self, name: &str) -> Result<(), String> {
        if self.connected {
            let client = self
                .client
                .clone()
                .ok_or_else(|| "内核未启动".to_string())?;
            client
                .select("GAME", name)
                .await
                .map_err(|error| format!("切换节点 {name} 失败: {error}"))?;
            // 确认内核真的切过去了：返回成功但分组仍指向旧线路（或 AUTO）时，
            // 界面显示新节点、实际流量还走旧节点，用户看到的就是「切了节点不能上网」。
            match client.selection("GAME").await {
                Ok(Some(current)) if current != name => {
                    return Err(format!("内核选线未生效: 期望 {name}，实际为 {current}"));
                }
                Err(error) => {
                    self.push_log(
                        "warn",
                        &format!("读取内核当前线路失败（切换结果未核对）: {error}"),
                    );
                }
                _ => {}
            }
            // 已建立的连接还挂在旧节点上：不关掉的话浏览器继续用旧长连接，
            // 切了节点也打不开网页。关闭后应用重新建连就会直接走新节点。
            if let Err(error) = client.close_connections().await {
                self.push_log(
                    "warn",
                    &format!("关闭旧连接失败（切换线路后请稍候重试）: {error}"),
                );
            }
        }
        self.selected = Some(name.to_string());
        self.settings.selected_node = name.to_string();
        self.quick_confirm_at = None;
        let _ = self.store.save_settings(&self.settings);
        self.shared.publish_node(self.selected.as_deref());
        Ok(())
    }

    /// 用户显式点了「自动选择」：解锁并把最快的一条选进去。
    ///
    /// 一条实测数据都没有时（刚导入订阅、程序刚启动）不能就什么都不做：
    /// 立刻起一轮测速，首批测完就会选线，不必等全部节点测完。
    pub async fn auto_select(&mut self) -> Result<Option<String>, String> {
        // 点「自动选择」时状态会被清空，先把当前线路记下来，日志才能写清从哪条切到哪条。
        let from = self.selected.clone();
        self.prefer_node(None);
        let picked = self
            .select_fastest(false, "已切换为自动选择", from.as_deref())
            .await?;
        if picked.is_some() {
            return Ok(picked);
        }
        // 一条延迟都没有（刚导入订阅/程序刚启动）：日志要说明为什么还没动线路。
        self.push_log("info", "已切换为自动选择: 还没有测速数据，正在测一轮");
        self.start_test(TestIntent::AutoPick).await?;
        Ok(None)
    }

    /// 未连接时先记住想用的线路：下次建连直接用它，不必等测速。
    /// `None` 表示回到自动选择。
    ///
    /// 这里不写日志：调用方知道用户到底点了什么（手动选线 / 点自动选择 / 后台换线），
    /// 结果由它们记——否则同一句"线路偏好"会顶掉真正说明动作的那一行。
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
        self.shared.publish_node(self.selected.as_deref());
        // 换线偏好变了：自动选路的候选从头算，别接着上一个候选的确认次数。
        self.switch_guard.note_selected(name, now_ms());
        self.last_switch_hold = None;
    }

    /// 一次健康检查：内核接口 + 当前线路。
    pub async fn health_check(&mut self) -> HealthOutcome {
        // 代理上正跑着下载/视频：这一轮不探当前线路。5 秒的探测排在流量后面超时，
        // 会被算成「当前线路探测失败」，接着标死、换线甚至重建连接——用户正在看的
        // 内容/下载就断在这一下。等流量安静下来下一拍再探。
        if self.traffic_busy() {
            return HealthOutcome::Healthy;
        }
        let Some(client) = self.client.as_ref().cloned() else {
            return HealthOutcome::Failed;
        };
        if let Err(error) = client.version().await {
            self.push_log("error", &format!("内核接口无响应: {error}"));
            return self.register_failure();
        }
        // 没有选中记录（例如刚刷新过订阅）时退到第一条：宁可探测一条近似线路，
        // 也不能直接判"健康"——那样掉线既发现不了也自愈不了。
        let Some(name) = self
            .selected
            .clone()
            .or_else(|| self.nodes.first().map(|node| node.name.clone()))
        else {
            return HealthOutcome::Healthy;
        };
        match self.probe_node(&client, &name, 5000).await {
            Ok(delay) => {
                self.health.reset();
                self.node_failures = 0;
                self.probe_failures = 0;
                self.recovery.settle_stable(now_ms());
                self.merge_latency(&name, delay as f64);
                HealthOutcome::Healthy
            }
            Err(error) => {
                // 用户点了停止/退出把探测打断了：这不是线路故障，不能算失败次数、
                // 更不能把节点标死或换线——否则「停止代理」的那几秒里日志会多一条
                // 「当前线路探测失败」，还可能把记录下来的线路判死。
                if self.shared.test_cancelled() {
                    return HealthOutcome::Failed;
                }
                self.node_failures += 1;
                self.push_log(
                    "warn",
                    &format!(
                        "当前线路探测失败 {}/{}: {error}",
                        self.node_failures, NODE_FAILURE_THRESHOLD
                    ),
                );
                // 一次探测失败多半是节点抖了一下、机场限流，或者正赶上带宽被占满。
                // 连续两次都失败才换线：以前一次超时就把连接搬到另一条线路上，
                // 表现就是"测个速就掉线"。
                if self.node_failures < NODE_FAILURE_THRESHOLD {
                    return HealthOutcome::Failed;
                }
                self.node_failures = 0;
                self.mark_node_dead_with_peers(&name, now_ms());
                // 先换一条能用的线路，比整体重建便宜得多（重建要断网十秒）。
                if self.switch_node().await {
                    self.health.reset();
                    return HealthOutcome::Healthy;
                }
                self.register_failure()
            }
        }
    }

    /// 探测一条线路：主目标不通就换备选目标再试。
    ///
    /// 只认一个测速目标时，"这个域名从这条线路走不通"（机场限流、地区干扰）会被
    /// 当成节点挂了：心跳随后换线或重建，用户手里正在跑的连接就白断一次。
    async fn probe_node(
        &self,
        client: &CoreClient,
        name: &str,
        timeout_ms: u64,
    ) -> Result<u64, String> {
        let urls = probe_urls(&self.settings.test_url, &BACKUP_TEST_URLS);
        let shared = self.shared.clone();
        let mut last_error = String::from("探测失败");
        for url in urls {
            // 退出/断开/点建连时探测要立刻收手：这里每换一个目标最多要等 9 秒，
            // 三个目标串起来会把断开任务堵在引擎锁外面（窗口 8 秒后强关，代理就留住了）。
            if self.shared.test_cancelled() {
                return Err("探测已取消".to_string());
            }
            let outcome = tokio::select! {
                result = client.proxy_delay(name, &url, timeout_ms) => result,
                _ = wait_cancelled(Some(shared.as_ref())) => return Err("探测已取消".to_string()),
            };
            match outcome {
                Ok(delay) => return Ok(delay),
                Err(error) => last_error = error.to_string(),
            }
        }
        Err(last_error)
    }

    fn register_failure(&mut self) -> HealthOutcome {
        if self.health.record() {
            HealthOutcome::NeedsRecovery
        } else {
            HealthOutcome::Failed
        }
    }

    /// 还原系统代理；失败时保留 `proxy_applied` 与备份，等下一拍再试。
    fn try_restore_system_proxy(&mut self, now: i64) -> bool {
        if !self.proxy_applied {
            return true;
        }
        match xf_win::proxy::restore(self.store.data_dir()) {
            Ok(_) => {
                self.proxy_applied = false;
                self.proxy_restore_retry_at = 0;
                self.proxy_restore_warn_at = 0;
                self.push_log("info", "系统代理已还原");
                true
            }
            Err(error) => {
                self.proxy_restore_retry_at = now + PROXY_RESTORE_RETRY_MS;
                if self.proxy_restore_warn_at == 0
                    || now - self.proxy_restore_warn_at >= PROXY_RESTORE_WARN_MS
                {
                    self.proxy_restore_warn_at = now;
                    self.push_log(
                        "error",
                        &format!(
                            "还原系统代理失败，{} 秒后重试: {error}",
                            PROXY_RESTORE_RETRY_MS / 1000
                        ),
                    );
                }
                false
            }
        }
    }

    /// 标记当前节点失效，并把同服务器同端口的别名一起标上。
    ///
    /// 订阅里同一台机器常有多个名字（「新加坡1/2/3/4 | 高速专线-hy2」），
    /// 只标一个的话自动选路马上跳到它的别名，再次撞上同一台机器的流上限。
    fn mark_node_dead_with_peers(&mut self, name: &str, now: i64) {
        self.dead.mark(name, now);
        let Some(node) = self.nodes.iter().find(|item| item.name == name) else {
            return;
        };
        let server = node.server.clone();
        let port = node.port;
        let peers: Vec<String> = self
            .nodes
            .iter()
            .filter(|item| item.server == server && item.port == port)
            .map(|item| item.name.clone())
            .collect();
        for peer in peers {
            self.dead.mark(&peer, now);
        }
    }

    /// 看一眼内核新产生的日志：连续出现 GAME 出站失败就判当前节点数据面不可用。
    ///
    /// 延迟探测只开一条流，测不出「服务端流上限 / 并发连接全失败」这类问题；
    /// 真实流量失败只写在内核日志里，不盯住它就会一直挂在一条打不开网页的线路上。
    fn check_core_data_errors(&mut self, now: i64) -> Option<DataErrorBurst> {
        let lines = self
            .core
            .as_ref()
            .map(|core| core.logs_since(self.last_core_log_seq))
            .unwrap_or_default();
        let mut burst = None;
        for item in lines {
            self.last_core_log_seq = self.last_core_log_seq.max(item.seq);
            // 找到一次故障后仍然把这一批读完：游标要推进到最后一行，
            // 否则下一拍会把同一批旧节点的报错算到刚切过去的新节点头上。
            if burst.is_none() {
                burst = self.data_errors.record(now, &item.line);
            }
        }
        burst
    }

    fn core_alive(&mut self) -> bool {
        match self.core.as_mut() {
            Some(core) => core.alive(),
            None => false,
        }
    }

    /// 常驻循环的一拍：测速轮次 → 内核存活 → 心跳 → 自动测速轮次。
    pub async fn tick(&mut self, now: i64) -> &'static str {
        // 测速轮次优先推进：一拍测一批，拍与拍之间放开引擎锁。
        // 整轮在一个调用里跑完的话，178 个节点的订阅会把界面和心跳一起卡住几十秒。
        if self.round.is_some() {
            self.step_test_round().await;
        }
        let testing = self.round.is_some();
        // 订阅正在更新：旧轮次已被取消，这期间不要叠加轻量探测或新的全量测速。
        if self.shared.reload_pending() {
            return "reload";
        }
        if !self.connected {
            self.shared.clear_traffic();
            // 断开后系统代理还原失败：按节奏重试，别让用户一直被指向死端口。
            if self.proxy_applied && now >= self.proxy_restore_retry_at {
                self.try_restore_system_proxy(now);
            }
            // 没连接时界面也要显示当前网络类型，所以这里同样按 5 秒刷一次。
            if now - self.last_net_at >= NETWORK_LABEL_INTERVAL_MS {
                self.last_net_at = now;
                self.refresh_network_label();
            }
            // 上次恢复失败：隔一会儿再试一次，否则就永远停在「已断开」了。
            if self.retry_at > 0 && now >= self.retry_at {
                self.retry_at = 0;
                self.recover(RecoverReason::Retry, now).await;
                return "retry";
            }
            return if testing { "test" } else { "idle" };
        }
        self.sample_traffic(now).await;
        // 系统代理切到 TUN 时若还原失败，连接期间也要继续重试：否则浏览器仍被
        // 指向已经停掉的旧端口，表现为“TUN 连着但浏览器打不开网页”。
        if self.proxy_applied && self.mode.tun_enabled() && now >= self.proxy_restore_retry_at {
            self.try_restore_system_proxy(now);
        }
        if now - self.last_net_at >= NETWORK_LABEL_INTERVAL_MS {
            self.last_net_at = now;
            self.refresh_network_label();
        }
        if !self.core_alive() {
            self.handle_core_exit(now).await;
            return "core-exit";
        }
        // 内核日志里连续出现走 GAME 的出站失败（too many open streams / 超时等）：
        // 延迟探测可能还是通的，但真实浏览已经打不开，必须当作当前线路失效处理。
        if let Some(burst) = self.check_core_data_errors(now) {
            let name = self
                .selected
                .clone()
                .or_else(|| self.nodes.first().map(|node| node.name.clone()))
                .unwrap_or_else(|| "当前线路".to_string());
            self.push_log(
                "error",
                &format!(
                    "节点 {} 数据面异常: {} 条连接失败（{} 秒内），最近错误: {}；正在自动换线",
                    short_name(&name),
                    burst.count,
                    DATA_ERROR_WINDOW_MS / 1000,
                    short_error(&burst.sample)
                ),
            );
            self.mark_node_dead_with_peers(&name, now);
            if self.switch_node().await {
                self.data_errors.reset();
                self.health.reset();
                return "data-error-switch";
            }
            self.push_log("warn", "没有可替换的备选线路，正在重建连接");
            self.recover(RecoverReason::Line, now).await;
            return "data-error-recover";
        }
        if !testing && now - self.last_health_at >= HEALTH_INTERVAL_MS {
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
        // 有测速在跑就不再叠加轻量探测与流量采样：一拍只做一件事，
        // 别让 178 个节点的补测和当前线路探测一起抢连接。
        if testing {
            return "test";
        }
        // 明显更快的候选已经等了几秒：马上补一次「当前线路 + 候选」的对照探测。
        // 只走节点选择接口换线，不重载配置、不碰隧道，已建立的连接继续跑。
        if self.quick_confirm_at.is_some_and(|at| now >= at) {
            self.quick_confirm_at = None;
            self.probe_current().await;
            if let Err(error) = self.auto_pick_if_worth(true).await {
                self.push_log("warn", &format!("自动选路失败: {error}"));
            }
            return "confirm";
        }
        let interval_ms = xf_core::session::FULL_TEST_DEFAULT_MS;
        let not_before = self
            .connected_at
            .map(xf_core::session::full_test_not_before)
            .unwrap_or(0)
            // 上一次全量测速没起来（内核缺失/端口全占）：等重试时刻到了再试，
            // 别把下一次拖满一个完整间隔。
            .max(self.full_test_retry_at);
        // 上一拍判定过"代理上正跑着流量"：撤退期内直接按忙处理，不再花 700ms 重新采样。
        let retreating = now < self.auto_busy_retreat_at;
        // 采样流量速率要等 700ms，只有「确实到点该测速」时才值得付这个代价。
        let due = !retreating
            && matches!(
                auto_round_plan(now, self.last_full_test_at, interval_ms, not_before, false,),
                AutoRound::FullTest
            );
        let busy = retreating || (due && self.network_is_busy().await);
        let action =
            match auto_round_plan(now, self.last_full_test_at, interval_ms, not_before, busy) {
                AutoRound::Skip => {
                    if !retreating {
                        self.auto_busy_retreat_at = now + AUTO_BUSY_RETREAT_MS;
                    }
                    "skip"
                }
                AutoRound::FullTest => {
                    // 不再在这里同步跑完整轮：起一轮分批测速，首批测完就先选线，
                    // 其余节点由后面几拍补测。用户手动锁定过线路时不动他的选择。
                    if let Err(error) = self.start_test(TestIntent::Refresh).await {
                        self.push_log("error", &format!("测速失败: {error}"));
                        // 一分钟后重试：起不来的原因（内核还没释放端口等）常常自己会好。
                        self.full_test_retry_at = now + 60_000;
                    }
                    "full-test"
                }
                AutoRound::ProbeCurrent => {
                    // 轻量探测按「自动测速间隔」节流。每一拍（1 秒）都发一次真实探测的话，
                    // 既一直占着代理带宽，又会让两次抖动就触发换线。
                    let probe_interval = (self.settings.auto_interval.max(15) as i64) * 1000;
                    if now - self.last_probe_at >= probe_interval {
                        self.last_probe_at = now;
                        self.probe_current().await;
                        // 轻量轮也要重新评估换线：这一轮已经拿到"当前线路 vs 两条候选"
                        // 同一时刻的对照，却要等到 5 分钟一批的后台测速才判一次的话，
                        // 用户看到的就是"开着加速一直不换到延迟更低的节点"。
                        if let Err(error) = self.auto_pick_if_worth(true).await {
                            self.push_log("warn", &format!("自动选路失败: {error}"));
                        }
                        return "probe";
                    }
                    "probe-wait"
                }
            };
        action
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

    /// 代理上此刻是否有明显流量（下载 / 视频）。
    ///
    /// `sample_traffic` 每秒把上下行速率写进共享状态，这里直接读它，不再多打一次接口。
    /// 有流量的时候**不探测当前线路、也不自动换线**：5 秒的探测排在下载后面很容易超时，
    /// 误判成"当前线路挂了"就会换线或重建，正在进行的浏览与下载直接断掉。
    fn traffic_busy(&self) -> bool {
        let rate =
            self.shared.down_bps.load(Ordering::SeqCst) + self.shared.up_bps.load(Ordering::SeqCst);
        rate >= xf_core::session::NETWORK_BUSY_BYTES_PER_SEC
    }

    /// 轻量轮：当前线路 + 两条最优候选，同一批并发探测。
    ///
    /// 以前是先探当前线路、通了之后再串行探候选：一拍里引擎锁要占满两轮超时时间，
    /// 候选拿到的还是几秒后的延迟，"当前 vs 候选"根本不是同一时刻的对照。
    /// 三条一起发出去，耗时等于最慢的那一条，对照也落在同一个时间点上。
    ///
    /// 当前线路连续 `NODE_FAILURE_THRESHOLD` 次没测通才标死并换一条能用的。
    async fn probe_current(&mut self) -> bool {
        // 链路上正跑着流量（下载/视频）：这一轮先不探。探测排在下载后面超时会被当成
        // "当前线路探测失败"，接着就标死、换线，把用户手里的下载掐断。
        if self.traffic_busy() {
            return true;
        }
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
        let mut names = vec![name.clone()];
        for candidate in self.best_candidates(2) {
            if !names.contains(&candidate) {
                names.push(candidate);
            }
        }
        let targets = probe_urls(&self.settings.test_url, &BACKUP_TEST_URLS);
        // 这一拍就是新一轮探测：确认按轮次计数，提前确认探测也算新的一轮。
        self.selection_round = self.selection_round.wrapping_add(1);
        self.quick_confirm_at = None;
        // 探测要能被「停止加速」打断：三条候选最长各要串三个目标，不响应取消的话
        // 断开任务得等信息探完才拿得到引擎锁，用户看到的是"点了停止没反应"。
        let results = measure_batch(
            &client,
            &targets[0],
            &names,
            5000,
            Some(self.shared.as_ref()),
            &targets[1..],
        )
        .await;
        let mut current: Option<NodeProbe> = None;
        for item in results {
            if item.latency.name == name {
                current = Some(item);
                continue;
            }
            // 候选探不通不改写旧数据：一次失败说明不了什么，换线仍然只看当前线路。
            if item.latency.avg.is_some() {
                self.record_latency(item.latency);
            }
        }
        let Some(current) = current else {
            return false;
        };
        if current.latency.avg.is_some() {
            // 轻量探测能通就说明线路可用：把两路失败计数与「需要重建」计数一起清掉。
            // 否则心跳侧早先的失败会继续累计，线路明明能用也会被整体重建一次。
            self.node_failures = 0;
            self.probe_failures = 0;
            self.health.reset();
            self.recovery.settle_stable(now_ms());
            self.record_latency(current.latency);
            return true;
        }
        // 轻量轮与心跳各算各的连续失败：同一拍里两路各超时一次不算"连续两次"。
        self.probe_failures += 1;
        let detail = current
            .error
            .unwrap_or_else(|| "主目标与备选目标都没测通".to_string());
        self.push_log(
            "warn",
            &format!(
                "当前线路探测失败 {}/{}: {}",
                self.probe_failures,
                NODE_FAILURE_THRESHOLD,
                short_error(&detail)
            ),
        );
        if self.probe_failures >= NODE_FAILURE_THRESHOLD {
            self.probe_failures = 0;
            self.mark_node_dead_with_peers(&name, now_ms());
            self.switch_node().await;
        }
        false
    }

    /// 分数最低的几条候选线路，供轻量轮做同一时刻的对照。
    fn best_candidates(&self, limit: usize) -> Vec<String> {
        let now = now_ms();
        let mut rows: Vec<&NodeLatency> = self
            .latencies
            .iter()
            .filter(|row| row.avg.is_some())
            .filter(|row| Some(row.name.as_str()) != self.selected.as_deref())
            .filter(|row| !self.dead.is_dead(&row.name, now))
            .collect();
        rows.sort_by(|left, right| {
            left.score
                .partial_cmp(&right.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rows.into_iter()
            .take(limit)
            .map(|row| row.name.clone())
            .collect()
    }

    /// 换到实测可用、延迟最低的另一条线路；没有就不动（交回上层整体重建）。
    async fn switch_node(&mut self) -> bool {
        let Some(client) = self.client.clone() else {
            return false;
        };
        let target = pick_switch_target(
            self.selected.as_deref(),
            &self.latencies,
            &self.dead,
            now_ms(),
        );
        let Some(name) = target else {
            return false;
        };
        if let Err(error) = client.select("GAME", &name).await {
            self.push_log("error", &format!("切换线路 {name} 失败: {error}"));
            return false;
        }
        // 同样把旧连接关掉：旧节点已经判定不可用，继续挂着只会让页面一直转圈。
        if let Err(error) = client.close_connections().await {
            self.push_log("warn", &format!("关闭旧连接失败: {error}"));
        }
        let from = self.selected.clone();
        self.selected = Some(name.clone());
        self.settings.selected_node = name.clone();
        let _ = self.store.save_settings(&self.settings);
        self.shared.publish_node(self.selected.as_deref());
        // 救援换线同样是"换线"：冷却与回头门槛从这里重新算，别马上又跳回去。
        self.switch_guard.record_switch(from.as_deref(), now_ms());
        self.quick_confirm_at = None;
        self.last_switch_hold = None;
        let ms = self.latency_of(&name).unwrap_or(0.0);
        self.push_log(
            "switch",
            &format!(
                "当前线路不可用，已切换到 {name}（{ms:.0}ms）{}",
                match from.as_deref() {
                    Some(old) => format!("，原线路 {old}"),
                    None => String::new(),
                }
            ),
        );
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
                // 线路本身坏了却没有备选（单节点订阅）：换线不可能成功，只能按原节点重建。
                // 重建成功后出口仍是那条坏线路，不能报「自动恢复成功」了事。
                let names: Vec<String> = self.nodes.iter().map(|node| node.name.clone()).collect();
                let line_without_alternative = pick_new_node
                    && matches!(
                        xf_core::session::plan_line_recovery(&names, self.selected.as_deref()),
                        xf_core::session::LineRecovery::RebuildSameNode
                    );
                if pick_new_node {
                    // 线路本身坏了就换一条重建，按原节点重连只会继续失败。
                    let fallback = xf_core::session::pick_recovery_node(
                        &names,
                        self.selected.as_deref(),
                        &self.dead,
                        now,
                    );
                    if let Some(name) = fallback {
                        self.selected = Some(name);
                    }
                }
                if line_without_alternative {
                    self.push_log(
                        "warn",
                        "没有可替换的备选线路（只有一条），正在按原节点重建连接",
                    );
                }
                let mode = self.mode;
                let target = self.target.clone();
                let _ = self.disconnect().await;
                match self.connect_scoped(mode, target).await {
                    Ok(()) => {
                        if line_without_alternative {
                            // 单节点重建：出口没换过，探测若继续失败就该让用户看见线路有问题，
                            // 而不是停在「已连接」却打不开网页。
                            self.push_log(
                                "warn",
                                "已按原节点重建连接，但线路本身未更换；若仍打不开请换用其它订阅",
                            );
                        } else {
                            self.push_log("info", "自动恢复成功");
                        }
                        self.health.reset();
                        self.recovery.finish();
                        self.recovery.settle_stable(now_ms());
                    }
                    Err(error) => {
                        // 别就这么停在「已断开」：上一个内核的端口/网卡可能还没放开，
                        // 隔几秒按同一份参数再试一次（仍受恢复次数上限约束）。
                        self.push_log("error", &format!("自动恢复失败，8 秒后重试: {error}"));
                        self.recovery.finish();
                        self.retry_at = now + xf_core::session::RECOVER_RETRY_MS;
                    }
                }
            }
        }
    }

    /// 内核自己退出了：按十分钟内的退出次数决定重启还是放弃。
    async fn handle_core_exit(&mut self, now: i64) {
        let tail = self
            .core_logs()
            .iter()
            .rev()
            .take(3)
            .map(|item| item.line.clone())
            .collect::<Vec<_>>()
            .join(" | ");
        match core_exit_action(&mut self.core_restarts, now) {
            CoreExitAction::Stop => {
                self.push_log(
                    "error",
                    &format!(
                        "内核反复退出（10 分钟内 {} 次），已停止自动重启，请检查日志。最近内核输出: {}",
                        self.core_restarts.len(),
                        if tail.is_empty() { "（无）" } else { &tail }
                    ),
                );
                self.health.reset();
                let _ = self.disconnect().await;
            }
            CoreExitAction::Restart => {
                self.push_log(
                    "error",
                    &format!(
                        "内核意外退出，正在自动重启。最近内核输出: {}",
                        if tail.is_empty() { "（无）" } else { &tail }
                    ),
                );
                let mode = self.mode;
                let target = self.target.clone();
                let _ = self.disconnect().await;
                if let Err(error) = self.connect_scoped(mode, target).await {
                    self.push_log("error", &format!("重启失败，8 秒后重试: {error}"));
                    self.retry_at = now + xf_core::session::RECOVER_RETRY_MS;
                }
            }
        }
    }

    /// 断开：结算本段时长，再停内核。
    pub async fn disconnect(&mut self) -> Result<(), String> {
        // 正在推进的测速轮次一并收掉：否则下一拍还会去测一个已经停掉的内核。
        self.round = None;
        // 先还原系统代理：留着它会让"所有网站都打不开"。
        if self.proxy_applied {
            self.try_restore_system_proxy(now_ms());
        }
        if let Some(started) = self.connected_at.take() {
            self.usage =
                xf_core::usage::settle_segment(&self.store.usage_path(), started, now_ms());
        }
        if let Some(mut core) = self.core.take() {
            let _ = core.stop().await;
        }
        // 未连接时拉起的临时测速内核同样要收掉，否则断开后它还占着端口。
        self.stop_temp_core().await;
        self.client = None;
        self.connected = false;
        self.target = AccelTarget::Global;
        self.active_mixed_port = 0;
        self.active_control_port = 0;
        self.active_dns_port = 0;
        // 用户主动断开就不要再自动救回来，重试定时器一起清掉。
        self.retry_at = 0;
        self.health.reset();
        self.node_failures = 0;
        self.probe_failures = 0;
        self.full_test_retry_at = 0;
        self.auto_busy_retreat_at = 0;
        self.switch_guard.reset();
        self.selection_round = 0;
        self.quick_confirm_at = None;
        self.last_switch_hold = None;
        self.shared.end_test();
        self.shared.clear_traffic();
        self.traffic_totals = None;
        self.publish_state();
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
    use xf_core::protocols::proxy_from_clash;

    fn base_settings() -> Settings {
        Settings::parse("{}")
    }

    /// 全局代理不做普通规则分流，但保留私网/系统探测等基础设施直连。
    #[test]
    fn global_target_keeps_only_infrastructure_rules() {
        let mut settings = base_settings();
        settings.custom_rules = vec!["DOMAIN-SUFFIX,example.com,DIRECT".to_string()];
        let config = settings_for_target(&settings, &AccelTarget::Global, "s3cret");
        let rules = build_rules(&config);
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,GAME"));
        assert!(rules
            .iter()
            .any(|rule| rule == "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve"));
        assert!(rules
            .iter()
            .any(|rule| rule == "DOMAIN-SUFFIX,msftconnecttest.com,DIRECT"));
        assert!(!rules
            .iter()
            .any(|rule| rule == "DOMAIN-SUFFIX,example.com,DIRECT"));
        assert!(!rules
            .iter()
            .any(|rule| rule == "DOMAIN-SUFFIX,taobao.com,DIRECT"));
    }

    /// 自定义规则只随规则代理进入规则表，全局代理不做普通规则。
    #[test]
    fn custom_rules_only_apply_to_the_rule_target() {
        let mut settings = base_settings();
        settings.custom_rules = vec![
            "DOMAIN-SUFFIX,example.com,DIRECT".to_string(),
            "DOMAIN,blocked.test,GAME".to_string(),
        ];
        let global = settings_for_target(&settings, &AccelTarget::Global, "s3cret");
        let global_rules = build_rules(&global);
        assert!(!global_rules
            .iter()
            .any(|rule| rule == "DOMAIN-SUFFIX,example.com,DIRECT"));
        assert!(!global_rules
            .iter()
            .any(|rule| rule == "DOMAIN,blocked.test,GAME"));
        let rule = settings_for_target(&settings, &AccelTarget::Rule, "s3cret");
        let rules = build_rules(&rule);
        assert!(rules
            .iter()
            .any(|rule| rule == "DOMAIN-SUFFIX,example.com,DIRECT"));
        assert!(rules.iter().any(|rule| rule == "DOMAIN,blocked.test,GAME"));
    }

    /// 有 GeoIP / GeoSite 数据库时，IP 级与域名库兜底排在域名规则之后、兜底规则之前。
    #[test]
    fn geoip_rule_lands_before_the_catch_all_rule() {
        let mut config = settings_for_target(&base_settings(), &AccelTarget::Rule, "s3cret");
        config.platform.geoip_available = true;
        config.platform.geosite_available = true;
        let rules = build_rules(&config);
        let geo = rules
            .iter()
            .position(|rule| rule == "GEOIP,CN,DIRECT")
            .expect("缺 IP 级国内直连");
        let geosite = rules
            .iter()
            .position(|rule| rule == "GEOSITE,cn,DIRECT")
            .expect("缺 GeoSite 国内直连");
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,GAME"));
        assert!(geosite < geo, "GEOSITE 应在 GEOIP 之前");
        assert!(geo < rules.len() - 1, "GEOIP 必须排在 MATCH,GAME 之前");
        // 域名规则先判定：能按域名直连的流量不该掉到 IP 级兜底。
        let domain = rules
            .iter()
            .position(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT")
            .expect("缺国内域名直连");
        assert!(domain < geosite, "域名规则应早于 GEOSITE/GEOIP");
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

    /// 连接目标只有全局与规则两种，界面上显示的就是这两个词。
    #[test]
    fn targets_are_only_global_or_rule() {
        assert_eq!(AccelTarget::Global.label(), "全局代理");
        assert_eq!(AccelTarget::Rule.label(), "规则代理");
        assert!(!AccelTarget::Global.is_rule());
        assert!(AccelTarget::Rule.is_rule());
    }

    #[test]
    fn shared_status_carries_connected_since() {
        let shared = SharedStatus::default();
        shared.publish(true, "全局代理", Some("香港 01"), 7890, Some(1234));
        assert_eq!(shared.connected_since(), Some(1234));
        assert_eq!(shared.node_name().as_deref(), Some("香港 01"));
        shared.publish(false, "全局代理", None, 7890, None);
        assert_eq!(shared.connected_since(), None);
    }

    /// 日志时间必须是本地钟点（带毫秒）：以前写的是 UTC ISO，比本地慢 8 小时，
    /// 用户拿日志对时间永远对不上现场；毫秒用于看清同一秒里的先后顺序。
    #[test]
    fn log_time_is_local_wall_clock() {
        let mut engine = engine_with_nodes(&["香港 01"]);
        engine.push_log("info", "测试");
        let at = engine
            .logs
            .last()
            .map(|item| item.at.clone())
            .unwrap_or_default();
        assert_eq!(at.len(), "2026-12-11 11:27:40.123".len(), "{at}");
        assert!(
            at.contains(' ') && !at.contains('T') && !at.contains('Z'),
            "{at}"
        );
    }

    /// 点「自动选择」写的是手动动作，不能和后台自动换线混成同一句。
    #[tokio::test]
    async fn auto_select_logs_what_the_user_asked_for() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 60.0), latency("日本 02", 40.0)];
        engine.selected = Some("香港 01".to_string());

        let picked = engine.auto_select().await.expect("自动选择应成功");
        assert_eq!(picked.as_deref(), Some("日本 02"));
        let line = engine
            .logs
            .iter()
            .rev()
            .find(|item| item.level == "switch")
            .map(|item| item.line.clone())
            .unwrap_or_default();
        assert!(line.starts_with("已切换为自动选择:"), "{line}");
        assert!(line.contains("香港 01 → 日本 02"), "{line}");
        assert!(
            !line.contains("自动选路"),
            "手动动作不该写成后台自动换线: {line}"
        );
    }

    /// 建连前请求的模式失败后也必须留着：自动恢复的 8 秒重试读的是 `self.target`。
    #[tokio::test]
    async fn failed_connect_keeps_requested_target_for_retry() {
        let mut engine = engine_with_nodes(&["香港 01"]);
        engine.target = AccelTarget::Global;
        // 让配置生成阶段失败（坏节点全部被拒），验证失败后目标没有退回全局。
        engine.nodes[0]
            .proxy
            .insert("type".to_string(), serde_json::json!("quic"));
        let result = engine
            .connect_scoped(TunnelMode::System, AccelTarget::Rule)
            .await;
        assert!(result.is_err());
        assert!(engine.target.is_rule(), "失败后仍应保留规则代理目标");
        assert!(!engine.connected);
    }

    /// 订阅更新期间不许新开测速；节点重载后要放开拦截。
    #[tokio::test]
    async fn reload_pending_blocks_new_tests_until_nodes_are_reloaded() {
        let mut engine = engine_with_nodes(&["香港 01"]);
        engine.shared.begin_reload();
        let blocked = engine
            .start_test(TestIntent::MeasureOnly)
            .await
            .expect_err("订阅更新期间不应起测速");
        assert!(blocked.contains("订阅正在更新"), "{blocked}");
        assert_eq!(engine.tick(now_ms()).await, "reload");
        engine.reload_nodes().await;
        assert!(!engine.shared.reload_pending(), "节点重载后应放开拦截");
        // 这个测试数据目录没有内核，所以这里只会报内核缺失；重点是不能还报「订阅正在更新」。
        let after = engine.start_test(TestIntent::MeasureOnly).await;
        assert!(
            after
                .as_ref()
                .err()
                .map(|error| !error.contains("订阅正在更新"))
                .unwrap_or(true),
            "{after:?}"
        );
    }

    /// 建临时数据目录，塞进几个节点，得到一个可以直接断言选路结果的引擎。
    fn engine_with_nodes(names: &[&str]) -> Engine {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|item| item.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let store = DataStore::at(std::env::temp_dir().join(format!("xf-engine-{stamp}-{seq}")));
        let nodes: Vec<ProxyNode> = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let mut proxy = serde_json::Map::new();
                proxy.insert("name".to_string(), serde_json::json!(name));
                proxy.insert("type".to_string(), serde_json::json!("ss"));
                proxy.insert("server".to_string(), serde_json::json!("1.2.3.4"));
                proxy.insert("port".to_string(), serde_json::json!(8388 + index));
                proxy.insert("cipher".to_string(), serde_json::json!("aes-128-gcm"));
                proxy.insert("password".to_string(), serde_json::json!("p"));
                proxy.insert("id".to_string(), serde_json::json!(format!("n{index}")));
                proxy.insert(
                    "proxy".to_string(),
                    serde_json::json!({
                        "name": name,
                        "type": "ss",
                        "server": "1.2.3.4",
                        "port": 8388 + index,
                        "cipher": "aes-128-gcm",
                        "password": "p",
                    }),
                );
                proxy_from_clash(&proxy, index)
            })
            .collect();
        store
            .save_subscriptions(&[crate::store::SubscriptionEntry {
                id: 1,
                url: "https://example.com/sub".to_string(),
                name: "example.com".to_string(),
                format: "clash".to_string(),
                imported_at: "2026-12-08T00:00:00.000Z".to_string(),
                nodes,
                quota: Default::default(),
            }])
            .expect("应能写入订阅");
        Engine::new(store)
    }

    fn latency(name: &str, avg: f64) -> NodeLatency {
        NodeLatency::sample(name, avg)
    }

    fn latency_with_jitter(name: &str, avg: f64, jitter: f64) -> NodeLatency {
        let mut row = NodeLatency::sample(name, avg);
        row.jitter = jitter;
        row.score = xf_core::session::score_of(avg, jitter, 0.0);
        row
    }

    /// 没被手动锁定时建连要用已知最快的一条：记住的线路可能早就掉到 200ms 了，
    /// 先挑它再等两轮确认，用户看到的就是"开加速还落在一条慢线路上"。
    #[test]
    fn connect_picks_the_known_fastest_node_when_not_pinned() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 20.0)];
        engine.selected = Some("香港 01".to_string());
        engine.settings.pinned_node = false;
        assert_eq!(engine.initial_node().as_deref(), Some("日本 02"));
    }

    /// 用户手动锁定过的线路仍然优先：那是他自己挑的，不该被"最快"顶掉。
    #[test]
    fn connect_keeps_the_pinned_node() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 20.0)];
        engine.selected = Some("香港 01".to_string());
        engine.settings.pinned_node = true;
        assert_eq!(engine.initial_node().as_deref(), Some("香港 01"));
    }

    /// 记住的线路刚被判失效时，重建不能又选回它：继续撞死线路只会把自愈次数耗光。
    #[test]
    fn connect_skips_a_line_that_was_just_marked_dead() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 40.0), latency("日本 02", 120.0)];
        engine.selected = Some("香港 01".to_string());
        engine.dead.mark("香港 01", now_ms());
        assert_eq!(
            engine.initial_node().as_deref(),
            Some("日本 02"),
            "失效线路不能作为重建目标"
        );
    }

    /// 没有偏好、也没有测速结果时，退到订阅第一条，别返回 None
    /// （None 会让内核留在 AUTO 分组上，界面上显示的线路就成了摆设）。
    #[test]
    fn connect_falls_back_to_the_first_node_without_measurements() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.selected = None;
        engine.latencies.clear();
        assert_eq!(engine.initial_node().as_deref(), Some("香港 01"));
        assert!(node_allowed("香港 01", &engine.nodes));
        assert!(!node_allowed("已经不存在的节点", &engine.nodes));
    }

    /// 「自动选择」必须真的解锁：锁定状态下的自动选路会直接返回旧线路，按钮等于没反应，
    /// 更糟的是 selected 被清空后健康检查再也不探当前线路。
    #[tokio::test]
    async fn auto_select_unlocks_the_pinned_node() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.selected = Some("香港 01".to_string());
        engine.settings.selected_node = "香港 01".to_string();
        engine.settings.pinned_node = true;

        // 后台自动测速要尊重锁定：不能把用户特意挑的线路换掉。
        let kept = engine.select_fastest(true, "", None).await;
        assert!(
            matches!(kept, Ok(Some(ref name)) if name == "香港 01"),
            "锁定时不该改线路"
        );

        // 用户自己点「自动选择」：先解锁再挑。
        let _ = engine.auto_select().await;
        assert!(!engine.settings.pinned_node, "自动选择应解除锁定");
        assert!(engine.settings.selected_node.is_empty());
    }

    /// 预热/后台测速跑到一半时点「自动选择」：不能因为“已有一轮在跑”就直接返回，
    /// 那一轮如果是 MeasureOnly 永远不选线，按钮看起来就是没反应。
    #[tokio::test]
    async fn auto_select_upgrades_an_in_progress_round() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        let names = vec!["香港 01".to_string(), "日本 02".to_string()];
        engine.round = Some(TestRound::new(names, 2, TestIntent::MeasureOnly));
        engine.shared.begin_test(2);
        engine
            .start_test(TestIntent::AutoPick)
            .await
            .expect("应能接管这一轮");
        let round = engine.round.as_ref().expect("原来的轮次还在");
        assert_eq!(round.intent, TestIntent::AutoPick);
        assert!(!round.picked, "下一批测完应马上选线");
    }

    /// 测速按批推进：上次测出延迟最低的排在最前面，首批测完就先选线。
    /// 以前是整轮（178 个节点）测完才选，多节点订阅等于白等几十秒。
    #[test]
    fn a_round_tests_the_known_fast_lines_first() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02", "洛杉矶 03"]);
        engine.latencies = vec![latency("洛杉矶 03", 40.0), latency("香港 01", 90.0)];
        let names: Vec<String> = engine.nodes.iter().map(|node| node.name.clone()).collect();
        engine.begin_test_round(names, TestIntent::AutoPick);

        let round = engine.round.as_ref().expect("应该起了一轮");
        assert_eq!(round.total, 3);
        assert_eq!(
            round.queue.first().map(String::as_str),
            Some("洛杉矶 03"),
            "上次最快的线路排最前，首批就命中"
        );
        assert_eq!(round.quick, 3, "节点少于首批条数时首批就是全部");
        // 首批必须真的首批：整轮仍然把全部节点测完，不能漏。
        assert_eq!(round.queue.len(), 3);
    }

    /// 一轮没测通不能把线路判死：留着上一轮的延迟（界面照常显示），但把分数作废，
    /// 不让自动选路把连接切到一条刚才根本走不通的线路上；连续两轮没通才标成不可用。
    ///
    /// 以前这里整条覆盖，一次超时就把延迟、抖动、样本全抹掉，当前线路当场变"不可用"，
    /// 自动选路按"救"立刻换走——用户看到的是「线路时不时自己跳一下」。
    #[test]
    fn one_failed_round_does_not_kill_a_measured_line() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 40.0), latency("日本 02", 120.0)];

        engine.record_latency(NodeLatency::unmeasured("香港 01"));
        let row = engine
            .latencies
            .iter()
            .find(|item| item.name == "香港 01")
            .expect("记录还在");
        assert_eq!(row.avg, Some(40.0), "一次没测通先保留上一轮延迟");
        assert!(!row.score.is_finite(), "分数要作废");
        assert_eq!(
            xf_core::session::fastest_node(&engine.latencies).as_deref(),
            Some("日本 02"),
            "刚没测通的线路不能当选最快"
        );

        engine.record_latency(NodeLatency::unmeasured("香港 01"));
        let row = engine
            .latencies
            .iter()
            .find(|item| item.name == "香港 01")
            .expect("记录还在");
        assert_eq!(row.avg, None, "连续两轮都没通才判不可用");
    }

    /// 轻量轮要拿同一时刻的数据比：候选按综合分取最低的两条。
    #[test]
    fn the_light_round_compares_the_current_line_with_two_candidates() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02", "洛杉矶 03"]);
        engine.latencies = vec![
            latency("香港 01", 200.0),
            latency("日本 02", 60.0),
            latency("洛杉矶 03", 30.0),
        ];
        engine.selected = Some("香港 01".to_string());
        assert_eq!(
            engine.best_candidates(2),
            vec!["洛杉矶 03".to_string(), "日本 02".to_string()]
        );
    }

    /// 补测之后只快一点点不换线：不值得让新连接为几毫秒换一次出口。
    #[tokio::test]
    async fn a_marginally_faster_node_does_not_steal_the_line() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 80.0), latency("日本 02", 75.0)];
        engine.selected = Some("香港 01".to_string());

        let kept = engine
            .pick_after_test(TestIntent::Refresh)
            .await
            .expect("不该出错");
        assert_eq!(kept.as_deref(), Some("香港 01"), "只快 5ms 不值得换线");

        // 明显更快（200ms → 60ms）才换过去。
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 60.0)];
        let switched = engine
            .pick_after_test(TestIntent::Refresh)
            .await
            .expect("不该出错");
        assert_eq!(switched.as_deref(), Some("日本 02"));
    }

    /// 当前线路延迟更低但抖得厉害（综合分更差）时，选路要按分数判，和节点列表的排序一致：
    /// 拿延迟去比会把这种候选永远判成"不值得换"——界面把候选排在上面、自动选路却一次也不动。
    #[tokio::test]
    async fn the_switch_compares_the_same_score_as_the_node_list() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        // 香港 100ms 但抖动 60（分数 190）；日本 120ms 很稳（分数 120）。
        engine.latencies = vec![
            latency_with_jitter("香港 01", 100.0, 60.0),
            latency("日本 02", 120.0),
        ];
        engine.selected = Some("香港 01".to_string());
        engine.connected = true;

        let kept = engine.auto_pick_if_worth(false).await.expect("不该出错");
        assert_eq!(kept.as_deref(), Some("香港 01"), "第一轮只记候选，不换线");
        assert!(
            engine
                .logs
                .iter()
                .any(|line| line.line.contains("还需要再确认一轮")),
            "分数更低就该进入确认流程，实际日志: {:?}",
            engine
                .logs
                .iter()
                .map(|line| line.line.clone())
                .collect::<Vec<_>>()
        );
        assert!(
            !engine
                .logs
                .iter()
                .any(|line| line.line.contains("领先幅度不够")),
            "不能按延迟判成不值得换"
        );
    }

    /// 明显更快的候选出现后要挂一次提前确认；普通领先仍按正常探测节奏走。
    #[tokio::test]
    async fn a_decisive_lead_schedules_an_early_confirmation_probe() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 60.0)];
        engine.selected = Some("香港 01".to_string());
        engine.connected = true;
        engine.selection_round = 1;

        let kept = engine
            .auto_pick_if_worth(false)
            .await
            .expect("第一轮不该真的去切");
        assert_eq!(kept.as_deref(), Some("香港 01"));
        let first = engine
            .quick_confirm_at
            .expect("明显更快的候选要安排提前确认");
        // 同一轮里的再次判定不能把确认时刻一直往后推。
        let kept = engine.auto_pick_if_worth(false).await.expect("同轮判定");
        assert_eq!(kept.as_deref(), Some("香港 01"));
        assert_eq!(
            engine.quick_confirm_at,
            Some(first),
            "同一轮多次选路不该重排确认探测"
        );

        let mut ordinary = engine_with_nodes(&["香港 01", "日本 02"]);
        ordinary.latencies = vec![latency("香港 01", 100.0), latency("日本 02", 75.0)];
        ordinary.selected = Some("香港 01".to_string());
        ordinary.connected = true;
        ordinary.selection_round = 1;
        let kept = ordinary
            .auto_pick_if_worth(false)
            .await
            .expect("普通领先只记候选");
        assert_eq!(kept.as_deref(), Some("香港 01"));
        assert_eq!(
            ordinary.quick_confirm_at, None,
            "普通领先等下一轮自然探测确认，不额外插探测"
        );
    }

    /// 已经连着时，自动测速发现更快的线路也不能立刻切：需要两轮确认。
    /// 这里 connected=true 且没有内核客户端——真的去发切换指令就会报「内核未启动」。
    #[tokio::test]
    async fn a_connected_line_waits_for_the_candidate_to_be_confirmed() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 60.0)];
        engine.selected = Some("香港 01".to_string());
        engine.connected = true;

        let kept = engine
            .auto_pick_if_worth(false)
            .await
            .expect("第一轮不该真的去切");
        assert_eq!(kept.as_deref(), Some("香港 01"), "第一轮只记录候选，不换线");
        assert_eq!(engine.selected.as_deref(), Some("香港 01"));
        assert!(
            engine
                .logs
                .iter()
                .any(|line| line.line.contains("暂不自动换线")),
            "暂缓换线要写进日志，用户才知道不是没测"
        );
    }

    /// 代理上正跑着下载/视频时不能自动换线：换线会让后续新建的连接换出口，
    /// 正在看的浏览内容/下载就断在这里。等流量停下来（下一拍）再评估。
    #[tokio::test]
    async fn auto_switch_waits_while_traffic_is_flowing() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 60.0)];
        engine.selected = Some("香港 01".to_string());
        engine.connected = true;
        engine.selection_round = 2;
        // 正在下载：共享状态里每秒采样出来的速率已经过阈值。
        engine.shared.down_bps.store(
            xf_core::session::NETWORK_BUSY_BYTES_PER_SEC,
            Ordering::SeqCst,
        );

        let kept = engine
            .auto_pick_if_worth(false)
            .await
            .expect("流量忙时不该真的去切");
        assert_eq!(kept.as_deref(), Some("香港 01"), "有流量就不能换线");
        assert_eq!(engine.selected.as_deref(), Some("香港 01"));
        assert!(
            engine
                .logs
                .iter()
                .any(|line| line.line.contains("正在传输数据")),
            "要写清是等流量停了再换"
        );
        assert!(
            engine.quick_confirm_at.is_some(),
            "挂一次复查：流量停下来后能尽快换过去"
        );
        // 同一候选只记一条「暂缓换线」，不能每拍刷屏。
        let before = engine.logs.len();
        let _ = engine.auto_pick_if_worth(false).await.expect("重复判定");
        assert_eq!(engine.logs.len(), before, "同一原因不重复写日志");

        // 流量停了：同一候选回到正常判定流程（这一轮还差一次确认，所以不会真的去切）。
        engine.shared.down_bps.store(0, Ordering::SeqCst);
        let attempted = engine.auto_pick_if_worth(false).await;
        assert!(
            attempted.is_ok(),
            "流量停止后应回到正常判定，不该再被拦住: {attempted:?}"
        );
        assert_eq!(attempted.unwrap().as_deref(), Some("香港 01"));
    }

    /// 版本同样要保护：当前线路在传输数据时不探测。
    /// 5 秒的探测排在下载后面很容易超时，被算成「当前线路探测失败」就会标死换线。
    #[tokio::test]
    async fn current_line_probe_is_skipped_while_traffic_is_flowing() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.connected = true;
        engine.selected = Some("香港 01".to_string());
        engine.shared.down_bps.store(
            xf_core::session::NETWORK_BUSY_BYTES_PER_SEC,
            Ordering::SeqCst,
        );
        // 连内核客户端都没有：真的去探测会立刻返回 false。
        assert!(engine.probe_current().await, "流量忙时按健康处理、不计数");
        assert_eq!(engine.probe_failures, 0);
        assert!(engine.health_check().await == HealthOutcome::Healthy);
        assert_eq!(engine.node_failures, 0);

        // 空闲（速率为 0）时照常探测：没有客户端才是失败。
        engine.shared.down_bps.store(0, Ordering::SeqCst);
        assert!(!engine.probe_current().await);
        assert!(engine.health_check().await == HealthOutcome::Failed);
    }

    /// 数据面故障要连带同服务器同端口的别名一起标失效，自动选路也要跳过它们：
    /// 否则自动选路马上又跳回同一台机器的另一个名字，页面继续打不开。
    #[test]
    fn marking_a_data_plane_failure_covers_server_peers_and_auto_pick() {
        let mut engine = engine_with_nodes(&["香港 01", "香港 02", "日本 03"]);
        engine.nodes[1].port = engine.nodes[0].port;
        engine.latencies = vec![
            latency("香港 01", 30.0),
            latency("香港 02", 40.0),
            latency("日本 03", 150.0),
        ];
        engine.selected = Some("香港 01".to_string());
        engine.mark_node_dead_with_peers("香港 01", now_ms());
        assert!(
            engine.dead.is_dead("香港 02", now_ms()),
            "同机别名应一起失效"
        );
        assert!(!engine.dead.is_dead("日本 03", now_ms()));
        assert_eq!(
            engine.fastest_usable_node().as_deref(),
            Some("日本 03"),
            "自动选路不能再把同机别名选回来"
        );
    }

    /// 取消标记要被 measure_batch 的等待逻辑立刻看到：点加速/停止不用等探测超时。
    #[tokio::test]
    async fn waiting_for_cancel_returns_as_soon_as_the_flag_is_set() {
        let shared = Arc::new(SharedStatus::default());
        shared.cancel_test();
        let started = std::time::Instant::now();
        tokio::time::timeout(
            std::time::Duration::from_millis(500),
            wait_cancelled(Some(shared.as_ref())),
        )
        .await
        .expect("取消后应立即返回");
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
    }

    /// 单节点订阅：线路坏了没有备选可换，自愈只能按原节点重建。
    ///
    /// 以前这里一律打「自动恢复成功」，而出口还是那条坏线路，用户看到的就是
    /// 「界面已连接，网页打不开」——正是这个开发目录里只有一个节点时最容易撞上的状态。
    #[test]
    fn a_single_node_cannot_switch_and_must_rebuild_the_same_line() {
        let engine = engine_with_nodes(&["唯一线路"]);
        let names: Vec<String> = engine.nodes.iter().map(|node| node.name.clone()).collect();
        assert!(!xf_core::session::has_alternative_node(
            &names,
            Some("唯一线路")
        ));
        assert_eq!(
            xf_core::session::plan_line_recovery(&names, Some("唯一线路")),
            xf_core::session::LineRecovery::RebuildSameNode
        );
        // 没有备选时恢复节点选择返回 None：不能把 selected 清空当成"已换线"。
        assert_eq!(
            xf_core::session::pick_recovery_node(
                &names,
                Some("唯一线路"),
                &xf_core::session::DeadNodes::default(),
                now_ms()
            ),
            None
        );
    }

    /// 有备选时仍然按换线恢复：多节点订阅不要让上面那条单节点判定波及。
    #[test]
    fn a_multi_node_subscription_switches_on_a_line_failure() {
        let engine = engine_with_nodes(&["香港 01", "日本 02"]);
        let names: Vec<String> = engine.nodes.iter().map(|node| node.name.clone()).collect();
        assert!(xf_core::session::has_alternative_node(
            &names,
            Some("香港 01")
        ));
        assert_eq!(
            xf_core::session::plan_line_recovery(&names, Some("香港 01")),
            xf_core::session::LineRecovery::SwitchNode
        );
    }
}
