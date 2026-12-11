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
use xf_core::latency::BACKUP_TEST_URLS;
use xf_core::protocols::ProxyNode;
use xf_core::session::{
    auto_round_plan, core_exit_action, merge_latency, merge_probe_failure, network_busy,
    pick_switch_target, plan_test_batch, probe_urls, should_abort_test_round, test_order,
    worth_switching, AutoRound, CoreExitAction, DeadNodes, GameTraffic, GameWindow, HealthCounter,
    NodeLatency, RecoverAction, RecoverReason, RecoveryState, SwitchGuard, SwitchHold,
    GAME_ACTIVE_BYTES_PER_SEC, GAME_BATCH_SIZE, NODE_FAILURE_THRESHOLD,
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
/// 全表快约三成，可用节点数没有差别（128–130/132 都一样）。游戏内的批次只有 8 条，
/// 本来就小于这个数，不会因此给对局多开连接。
const MEASURE_CONCURRENCY: usize = 16;
const MEASURE_TIMEOUT_MS: u64 = 5000;
const READY_TIMEOUT: Duration = Duration::from_secs(20);
/// 首批先测这么多条「上次测出延迟最快的」线路：测完这批就选线连上，
/// 其余节点在后面的拍里补测。整轮等 178 个节点跑完是几十秒的空等。
const QUICK_PICK: usize = 12;
/// 后台一轮测速的规模：只测这么多条（当前线路 + 没测过的 + 历史最优 + 轮转补足），
/// 而不是把 178 个节点全扫一遍——绝大多数探测只是在重新确认"这条已知很慢"。
const TEST_BATCH_SIZE: usize = 40;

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

    /// 正在加速的那款游戏（全局/规则代理时为 None）。
    ///
    /// 界面判断"是不是这款游戏在加速"必须用它，不能拿标题文案去猜：
    /// 名字互相包含的两款游戏（Hades / Hades II）会串味。
    pub fn game_id(&self) -> Option<&str> {
        match self {
            AccelTarget::Game {
                profile: Some(profile),
                ..
            } => Some(profile.id.as_str()),
            _ => None,
        }
    }

    /// 区服对应的候选节点：自动选路/换线只在这一池里挑，跨区等于把游戏换到另一个服务器。
    fn region_pool(&self) -> Option<Vec<String>> {
        match self {
            AccelTarget::Game { region_nodes, .. } if !region_nodes.is_empty() => {
                Some(region_nodes.clone())
            }
            _ => None,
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
    /// 游戏正在跑：只测一小批候选，够自动选路判断有没有更好的线路。
    GameBatch,
}

impl TestIntent {
    fn selects(self) -> bool {
        !matches!(self, TestIntent::MeasureOnly)
    }

    /// 用户手动锁过线路时，后台测速不能把他挑的线路换掉。
    fn respect_pin(self) -> bool {
        matches!(self, TestIntent::Refresh | TestIntent::GameBatch)
    }

    /// 后台轮的规模：游戏里只测一小批，不抢游戏带宽。
    fn batch_size(self) -> usize {
        match self {
            TestIntent::GameBatch => GAME_BATCH_SIZE,
            _ => TEST_BATCH_SIZE,
        }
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
    /// 这一遍没测通的节点：只用于日志，备选目标已经在同一批里试过了。
    failed: Vec<String>,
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
    net: StdMutex<String>,
    /// 连接状态与当前线路。建连后往往立刻要测一轮速（几十秒），这段时间引擎锁
    /// 一直被占着，界面只能靠这里拿到"其实已经连上了"，否则会一直显示「未代理」。
    connected: AtomicBool,
    target: StdMutex<String>,
    node: StdMutex<String>,
    port: AtomicUsize,
    /// 正在进行的测速要放弃：点「停止加速」或退出时靠它立刻收手，
    /// 否则界面得等一整轮测速（178 个节点时一两分钟）跑完才能拿到引擎锁。
    cancel: AtomicBool,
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

    fn test_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn publish(&self, connected: bool, target: &str, node: Option<&str>, port: u16) {
        self.connected.store(connected, Ordering::SeqCst);
        if let Ok(mut guard) = self.target.lock() {
            *guard = target.to_string();
        }
        if let Ok(mut guard) = self.node.lock() {
            *guard = node.unwrap_or("").to_string();
        }
        self.port.store(port as usize, Ordering::SeqCst);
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
    /// 只有我们自己写过系统代理，断开时才还原——否则会把用户原本的关闭状态改成"关掉"。
    proxy_applied: bool,
    /// 正在推进的测速轮次（分批测，拍与拍之间放开引擎锁）。
    round: Option<TestRound>,
    /// 后台批量测速的轮转游标：每轮从上次停下的位置继续，保证全表会被慢慢覆盖。
    test_batch_cursor: usize,
    /// 未连接时测速用的临时内核：轮次跨好几拍，进程得存在引擎里，不能放在调用栈上。
    temp_core: Option<CoreProcess>,
    /// 自动换线的稳定策略：冷却、连续确认、回头门槛、游戏中保持线路。
    /// 自动换线会把正在跑的对局拆掉，判定统一走它，不在这里各写一套。
    switch_guard: SwitchGuard,
    /// 上一次「暂缓换线」的日志内容：同一原因只记一次，别每分钟刷一行。
    last_switch_hold: Option<String>,
    /// 游戏流量画像的缓存：一次决策里要读好几遍，别每次都等一个采样窗口。
    game_traffic_cache: Option<(i64, GameTraffic)>,
    /// 对局中被暂缓的换线：等流量落到大厅/空闲窗口就立刻落地。
    pending_switch: Option<PendingSwitch>,
    /// 上一次检查待换线窗口的时刻（按 5 秒节流，别每一拍都去采一次流量）。
    last_pending_at: i64,
}

/// 对局中被暂缓的换线：候选已经确认过，只差一个没有对局流量的窗口。
#[derive(Debug, Clone)]
struct PendingSwitch {
    name: String,
    /// 记下来的时刻：太久等不到窗口就作废，重新测一轮再决定。
    since: i64,
}

/// 游戏流量采样的观察窗口：两次 `/connections` 相减算速率。
const GAME_TRAFFIC_WINDOW_MS: u64 = 700;
/// 流量画像缓存时长：一次决策里"判定 + 写日志 + 待换线复查"会连着读几次。
const GAME_TRAFFIC_CACHE_MS: i64 = 3_000;
/// 待换线的复查间隔。
const PENDING_CHECK_MS: i64 = 5_000;
/// 待换线最多等这么久：再久数据也旧了，等下一轮测速重新判定。
const PENDING_TTL_MS: i64 = 600_000;
/// 判定"网络正忙"之后的撤退时长。
///
/// 采样一次要等 700ms 的窗口，而常驻循环是每秒一拍：不撤退的话，用户在看视频/
/// 下载的时候每一拍都要先等这 700ms 才轮到心跳和界面，且结果永远是同一个"忙"。
const AUTO_BUSY_RETREAT_MS: i64 = 30_000;

/// 按连接目标算出内核配置参数。
///
/// 抽成纯函数是为了能在单元测试里直接断言三种模式生成的规则，不必真的起内核。
fn settings_for_target(settings: &Settings, target: &AccelTarget, secret: &str) -> ConfigSettings {
    let mut config = ConfigSettings::from_settings(settings);
    config.secret = secret.to_string();
    match target {
        AccelTarget::Global => {
            // 全局代理：境外流量一条不漏走节点；国内大流量（视频/下载/商店 CDN）由
            // 规则层固定直连。设置里打开「全局代理也直连国内站点」时按完整清单分流——
            // 那个开关以前是死的（这里被写死成 false，设置页又没有入口）。
            config.global_proxy = true;
            config.split_china = settings.split_china;
            config.profile = None;
            config.region_nodes = Vec::new();
        }
        AccelTarget::Rule => {
            // 规则代理：国内域名直连，其余走节点。
            //
            // 域名清单不依赖 GeoIP 数据库，启动即生效；有数据库时
            // `connect_scoped` 会把 `GEOIP,CN,DIRECT` 追加到平台规则里做 IP 级兜底。
            config.global_proxy = true;
            config.split_china = true;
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

/// 这次建连要不要按国内直连分流：规则代理恒分流，全局代理看设置，游戏分流不需要。
fn target_splits_china(target: &AccelTarget, config: &ConfigSettings) -> bool {
    match target {
        AccelTarget::Rule => true,
        AccelTarget::Global => config.split_china,
        AccelTarget::Game { .. } => false,
    }
}

/// 数据目录里是否有一份可用的 GeoIP 数据库（内核会从这个目录读 `geoip.metadb`）。
fn geoip_available(store: &DataStore) -> bool {
    xf_net::geoip::file_looks_valid(&store.data_dir().join(xf_net::geoip::GEOIP_FILE))
}

/// 一发一个节点的探测：主目标不通就地换备选目标。
///
/// 抽成自由函数是因为它要被并发池反复调用，闭包捕获会让借用关系纠缠不清。
fn spawn_probe(
    tasks: &mut JoinSet<NodeLatency>,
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
        let mut value = client.proxy_delay(&name, &url, timeout_ms).await.ok();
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
            Some(delay) => NodeLatency::sample(name, delay as f64),
            None => NodeLatency::unmeasured(name),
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
) -> Vec<NodeLatency> {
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
    let mut tasks: JoinSet<NodeLatency> = JoinSet::new();
    for _ in 0..concurrency {
        let Some(name) = queue.next() else { break };
        spawn_probe(&mut tasks, client, url, fallback_urls, name, timeout_ms);
    }
    while let Some(joined) = tasks.join_next().await {
        if let Ok(item) = joined {
            if let Some(shared) = shared {
                if counting() {
                    shared.tested.fetch_add(1, Ordering::SeqCst);
                    if item.avg.is_some() {
                        shared.alive.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            results.push(item);
        }
        // 点「停止加速」时立刻收手：剩下的节点还在等超时，不 abort 的话
        // 界面要等最慢的那条（十几秒）跑完才拿得到引擎锁。
        if cancelled() {
            tasks.abort_all();
            break;
        }
        if let Some(name) = queue.next() {
            spawn_probe(&mut tasks, client, url, fallback_urls, name, timeout_ms);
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

/// 两次采样之间，同一批连接多走了多少字节（按连接 id 逐条算）。
///
/// 新建的连接（上一次采样里没有的 id）带来的字节全算增量；消失的连接不管——
/// 它的字节已经算在更早的窗口里了。
fn traffic_delta(previous: &[(String, u64)], current: &[(String, u64)]) -> u64 {
    let mut delta = 0_u64;
    for (id, bytes) in current {
        let before = previous
            .iter()
            .find(|(item, _)| item == id)
            .map(|(_, value)| *value)
            .unwrap_or(0);
        delta += bytes.saturating_sub(before);
    }
    delta
}

/// 这条线路是否可选：有区服约束时只在区内找，否则全表。
fn node_allowed(name: &str, pool: Option<&[String]>, nodes: &[ProxyNode]) -> bool {
    match pool {
        Some(names) => names.iter().any(|item| item == name),
        None => nodes.iter().any(|node| node.name == name),
    }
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
        // 上次是连接中被强杀/断电的：把那段没结算的时长补回来，否则累计时长少一截。
        let usage = xf_core::usage::recover_dangling(&store.usage_path(), now_ms());
        // 记住的线路可能已经被新订阅换掉：留着只会让心跳去探测一个不存在的节点。
        let selected = if settings.selected_node.is_empty()
            || !nodes.iter().any(|node| node.name == settings.selected_node)
        {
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
            probe_failures: 0,
            last_probe_at: 0,
            full_test_retry_at: 0,
            auto_busy_retreat_at: 0,
            retry_at: 0,
            active_mixed_port: 0,
            proxy_applied: false,
            round: None,
            test_batch_cursor: 0,
            temp_core: None,
            switch_guard: SwitchGuard::default(),
            last_switch_hold: None,
            game_traffic_cache: None,
            pending_switch: None,
            last_pending_at: 0,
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
        // 时间用本地钟点：界面上的日志要和用户自己的手表对得上，UTC 会差 8 小时。
        let at = xf_core::usage::local_datetime(now_ms());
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
        // 只加速一款游戏，却既没有进程名也没有域名：这样的规则集到最后只剩
        // `MATCH,DIRECT`，界面显示"已加速"而实际一点流量都没走代理。这条只提示、
        // 不拦建连——拦下来会让"没识别到 exe 的游戏"连启动都做不到。
        if let AccelTarget::Game {
            profile: Some(profile),
            ..
        } = &target
        {
            if profile.processes.is_empty()
                && profile.dirs.is_empty()
                && profile.domains.is_empty()
                && self.settings.game_processes.is_empty()
            {
                self.push_log(
                    "warn",
                    &format!(
                        "没有识别到「{}」的启动程序，这次加速不会带来实际效果：请在游戏库刷新列表或指定安装位置",
                        profile.name
                    ),
                );
            }
        }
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
        self.stop_temp_core().await;
        let mut config_settings = settings_for_target(&self.settings, &target, &self.secret);
        // 有 GeoIP 数据库时再补一条 IP 级国内直连：域名清单总有漏网的（IP 直连、
        // 换了域名的 CDN），按 IP 兜底能把它们也留在国内。没有数据库就只用域名清单——
        // 缺库时那条规则会让内核当场去下载 mmdb，启动直接卡到超时。
        if target_splits_china(&target, &config_settings) && geoip_available(&self.store) {
            config_settings
                .platform
                .extra_direct_rules
                .push("GEOIP,CN,DIRECT".to_string());
        }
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
        // GAME 组的第一个成员是 AUTO 分组，内核默认就落在它上面——也就是订阅里的第一条，
        // 不是用户选的那条。必须显式选一次具体线路，否则界面显示 A、实际走 B。
        let chosen = self.initial_node(&target);
        if let Some(name) = chosen.clone() {
            match client.select("GAME", &name).await {
                Ok(()) => self.push_log("info", &format!("当前线路: {name}")),
                Err(error) => self.push_log("warn", &format!("选择线路 {name} 失败: {error}")),
            }
        }
        self.selected = chosen;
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
        } else if self.proxy_applied {
            // 从系统代理切到 TUN：注册表里那一份要还原，否则流量还会被塞进旧端口。
            let _ = xf_win::proxy::restore(self.store.data_dir());
            self.proxy_applied = false;
        }
        self.core = Some(core);
        self.client = Some(client);
        self.connected = true;
        self.connected_at = Some(now_ms());
        self.target = target;
        self.active_mixed_port = config_settings.mixed_port;
        self.health.reset();
        self.node_failures = 0;
        self.probe_failures = 0;
        self.last_probe_at = 0;
        self.full_test_retry_at = 0;
        self.auto_busy_retreat_at = 0;
        self.retry_at = 0;
        // 新连接从头算起：上一条连接的换线冷却、候选确认都不该带过来。
        self.switch_guard.reset();
        self.pending_switch = None;
        self.game_traffic_cache = None;
        self.last_pending_at = 0;
        self.last_switch_hold = None;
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
        self.publish_state();
        // 连上就记账：进程被强杀时靠 since 在下一次启动补账。
        let _ = xf_core::usage::mark_session_start_at(&self.store.usage_path(), now_ms());
        Ok(())
    }

    /// 建连时该用哪条线路：区内最快的（用户没锁定时）→ 记住的那条 → 区服第一条。
    ///
    /// 先挑最快、而不是先挑"上次记住的那条"：记住的线路可能早就掉到 200ms 了，
    /// 用户开加速看到的就是"明明列表里有 30ms 的节点，却落在慢线路上"。
    /// 手动锁定过的线路（`pinned_node`）仍然优先：那是用户特意挑的。
    ///
    /// 「最近失效」必须跳过：自愈重连时如果继续选回刚判死的线路，只会把恢复次数耗光，
    /// 用户看到的是"一直在自动恢复，最后放弃"。
    fn initial_node(&self, target: &AccelTarget) -> Option<String> {
        let pool = target.region_pool();
        let now = now_ms();
        if !self.settings.pinned_node {
            let usable: Vec<NodeLatency> = self
                .latencies
                .iter()
                .filter(|row| !self.dead.is_dead(&row.name, now))
                .cloned()
                .collect();
            if let Some(best) = xf_core::session::fastest_node(&usable, pool.as_deref()) {
                return Some(best);
            }
        }
        if let Some(name) = self.selected.clone() {
            if node_allowed(&name, pool.as_deref(), &self.nodes) && !self.dead.is_dead(&name, now) {
                return Some(name);
            }
        }
        if let Some(names) = pool {
            return names
                .iter()
                .find(|name| !self.dead.is_dead(name, now))
                .cloned()
                .or_else(|| names.into_iter().next());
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
        );
    }

    /// 实际在用的本地代理端口（内核因端口被占换过端口时，和设置里的值不同）。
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
        self.nodes = self.store.load_nodes();
        // 节点集合变了，旧的测速结果全部作废——否则自动选路会对着已经不存在的节点选。
        self.latencies.clear();
        self.test_batch_cursor = 0;
        // 正在跑的这一轮测的也是旧节点，直接作废；未连接时的临时测速内核一并停掉。
        self.round = None;
        self.shared.end_test();
        self.stop_temp_core().await;
        if let Some(selected) = self.selected.clone() {
            if !self.nodes.iter().any(|node| node.name == selected) {
                self.selected = None;
            }
        }
        self.shared.publish_node(self.selected.as_deref());
        self.push_log("info", &format!("节点已刷新: {} 个", self.nodes.len()));
        if !was_connected {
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
        if self.round.is_some() {
            return Ok(());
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
        // 游戏里再缩到 `GAME_BATCH_SIZE`：刷新候选够用，又不占游戏带宽。
        let names = if matches!(intent, TestIntent::Refresh | TestIntent::GameBatch) {
            let (batch, cursor) = plan_test_batch(
                &names,
                &self.latencies,
                self.selected.as_deref(),
                intent.batch_size(),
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
        // 后台测速跑到一半用户开了游戏：剩下的批次不再继续，别和游戏抢带宽。
        // 用户自己点的测速（MeasureOnly/AutoPick）不在这里打断。
        if should_abort_test_round(
            round.intent == TestIntent::Refresh,
            self.accelerated_game_running(),
        ) {
            self.push_log("info", "游戏已启动，后台测速提前结束（已测结果保留）");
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
        // 可达性差别很大（机场有的出口只放行部分域名），只认一个目标会把能带走游戏
        // 流量的线路测成"不可用"。以前是整轮测完再重排一遍，坏节点多时总耗时要翻倍。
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
            if item.avg.is_none() {
                round.failed.push(item.name.clone());
            }
            self.record_latency(item);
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
                .map(|name| short_name(name))
                .collect();
            self.push_log(
                "warn",
                &format!(
                    "{} 个节点补测后仍不通：{}",
                    round.failed.len(),
                    shown.join("、")
                ),
            );
        }
        // 后面补测的节点里如果明显更快才换：只快几毫秒不值得把正在跑的连接重置一遍。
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
        // 按保存后的设置重建：用户刚在设置页把「TUN / 系统代理」改掉时，
        // 沿用旧的 self.mode 会以旧模式重连，界面显示与实际相反。
        let mode = TunnelMode::parse(&self.settings.mode);
        let target = self.target.clone();
        self.disconnect().await?;
        self.connect_scoped(mode, target).await?;
        self.push_log("info", "已按新设置重新建连");
        Ok(())
    }

    /// 只落盘，不重建连接。
    ///
    /// 「下次加速才生效」的偏好（区服）走这里：用 `update_settings` 会立刻断开重连，
    /// 用户正在玩的游戏会被打断。
    pub fn persist_settings(&mut self, patch: impl FnOnce(&mut Settings)) {
        patch(&mut self.settings);
        match self.store.save_settings(&self.settings) {
            Ok(()) => self.push_log("info", "设置已保存"),
            Err(error) => self.push_log("error", &format!("保存设置失败: {error}")),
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
    /// 区服加速时只在区内挑。`respect_pin` 为真时（后台自动测速）不碰用户锁定的线路；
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
        let pool = self.target.region_pool();
        let best = xf_core::session::fastest_node(&self.latencies, pool.as_deref());
        let Some(name) = best.clone() else {
            return Ok(None);
        };
        // 已经是这条线路就不用再发一次切换指令：每五分钟一轮的后台测速都切一次
        // 会让内核反复断开正在跑的连接。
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
    /// 连续两轮确认、过了换线冷却。游戏正在跑时看的是**游戏流量窗口**而不是
    /// "游戏进程在不在"：对局流量正在跑才保持当前线路，大厅/排队/对局结束这些
    /// 没有对局流量的窗口照常换——这正是"游戏期间也能自动选择"的落点。
    async fn auto_pick_if_worth(&mut self, respect_pin: bool) -> Result<Option<String>, String> {
        if respect_pin && self.settings.pinned_node && self.selected.is_some() {
            return Ok(self.selected.clone());
        }
        let pool = self.target.region_pool();
        let Some(best) = xf_core::session::fastest_node(&self.latencies, pool.as_deref()) else {
            return Ok(None);
        };
        let current = self.selected.clone();
        if current.as_deref() == Some(best.as_str()) {
            self.pending_switch = None;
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
        if !self.connected {
            // 没连着时换线只是改偏好：没有正在跑的对局可拆，但也别为几毫秒反复改。
            if !worth_switching(current_score, best_score) {
                return Ok(current);
            }
            return self.select_fastest(respect_pin, "自动选路", None).await;
        }
        let now = now_ms();
        let (game_running, window) = self.game_window().await;
        let verdict = self.switch_guard.decide(
            current.as_deref().map(|name| (name, current_score)),
            (&best, best_score),
            window,
            now,
        );
        if let Err(hold) = verdict {
            // 对局流量正热：把候选记下来，等流量落到大厅/空闲窗口立刻落地，
            // 不必等下一个测速间隔（对局可能刚好在这时候结束）。
            if hold == SwitchHold::GameRunning {
                self.pending_switch = Some(PendingSwitch {
                    name: best.clone(),
                    since: now,
                });
            }
            self.log_switch_hold(hold, &best, best_ms);
            return Ok(current);
        }
        self.pending_switch = None;
        self.apply_selection(&best).await?;
        self.switch_guard.record_switch(current.as_deref(), now);
        self.last_switch_hold = None;
        let from = current.unwrap_or_else(|| "初始".to_string());
        // 只有游戏在跑时窗口才有意义：没游戏时一律是 Idle，写出来只是噪音。
        let suffix = if game_running {
            format!("（{}窗口）", window.label())
        } else {
            String::new()
        };
        self.push_log(
            "switch",
            &format!("自动选路: {from} → {best}（{best_ms:.0}ms）{suffix}"),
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

    /// 对局中被暂缓的换线：隔几秒看一眼流量，落到大厅/空闲窗口就立刻落地。
    ///
    /// 没有这一段的话，候选要等到下一个测速间隔（默认 60 秒）才可能被换上——
    /// 而对局可能在这中间就结束了，白白多跑一段慢线路。
    async fn try_pending_switch(&mut self, now: i64) {
        let Some(pending) = self.pending_switch.clone() else {
            return;
        };
        if !self.connected {
            self.pending_switch = None;
            return;
        }
        // 等太久还没等到窗口：数据也旧了，交给下一轮测速重新判定。
        if now - pending.since > PENDING_TTL_MS {
            self.pending_switch = None;
            return;
        }
        if now - self.last_pending_at < PENDING_CHECK_MS {
            return;
        }
        // 候选节点已经从订阅里消失（刷新订阅）或没测出延迟：不用再等了。
        if !self
            .latencies
            .iter()
            .any(|row| row.name == pending.name && row.avg.is_some())
        {
            self.pending_switch = None;
            return;
        }
        self.last_pending_at = now;
        let (_, window) = self.game_window().await;
        if window.is_active() {
            return;
        }
        if let Err(error) = self.auto_pick_if_worth(true).await {
            self.push_log("warn", &format!("自动选路失败: {error}"));
        }
    }

    /// 把线路写进内核的 GAME 组，并落盘/发布。
    ///
    /// 未连接时只记偏好（下次建连直接用它）：这时候没有真正的内核分组可切，
    /// 临时测速内核上的 GAME 组也不代表用户的连接。
    async fn apply_selection(&mut self, name: &str) -> Result<(), String> {
        // 线路已经换成这条了：之前排队等窗口的候选自动作废。
        self.pending_switch = None;
        if self.connected {
            let client = self
                .client
                .as_ref()
                .ok_or_else(|| "内核未启动".to_string())?;
            client
                .select("GAME", name)
                .await
                .map_err(|error| format!("切换节点失败: {error}"))?;
        }
        self.selected = Some(name.to_string());
        self.settings.selected_node = name.to_string();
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
        self.pending_switch = None;
        self.last_switch_hold = None;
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
                self.node_failures += 1;
                self.push_log(
                    "warn",
                    &format!(
                        "当前线路探测失败 {}/{}: {error}",
                        self.node_failures, NODE_FAILURE_THRESHOLD
                    ),
                );
                // 一次探测失败多半是节点抖了一下、机场限流，或者游戏正把带宽占满。
                // 连续两次都失败才换线：以前一次超时就把玩家搬到另一条线路上，
                // 表现就是"测个速就掉线"。
                if self.node_failures < NODE_FAILURE_THRESHOLD {
                    return HealthOutcome::Failed;
                }
                self.node_failures = 0;
                self.dead.mark(&name, now_ms());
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
    /// 当成节点挂了：心跳随后换线或重建，游戏里就是白掉一次线。
    async fn probe_node(
        &self,
        client: &CoreClient,
        name: &str,
        timeout_ms: u64,
    ) -> Result<u64, String> {
        let urls = probe_urls(&self.settings.test_url, &BACKUP_TEST_URLS);
        let mut last_error = String::from("探测失败");
        for url in urls {
            // 退出/断开时探测要立刻收手：这里每换一个目标最多要等 9 秒，
            // 三个目标串起来会把断开任务堵在引擎锁外面（窗口 8 秒后强关，代理就留住了）。
            if self.shared.test_cancelled() {
                return Err("探测已取消".to_string());
            }
            match client.proxy_delay(name, &url, timeout_ms).await {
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
        if !self.connected {
            self.shared.clear_traffic();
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
        // 有测速在跑就不再叠加轻量探测与流量采样：一拍只做一件事，
        // 别让 178 个节点的补测和当前线路探测一起抢连接。
        if testing {
            return "test";
        }
        let interval_ms = (self.settings.full_test_interval as i64) * 1000;
        let not_before = self
            .connected_at
            .map(xf_core::session::full_test_not_before)
            .unwrap_or(0)
            // 上一次全量测速没起来（内核缺失/端口全占）：等重试时刻到了再试，
            // 别把下一次拖满一个完整间隔。
            .max(self.full_test_retry_at);
        let game_running = self.accelerated_game_running();
        // 上一拍判定过"代理上正跑着流量"：撤退期内直接按忙处理，不再花 700ms 重新采样。
        let retreating = now < self.auto_busy_retreat_at;
        // 采样流量速率要等 700ms，只有「确实到点该测速」时才值得付这个代价。
        let due = !retreating
            && matches!(
                auto_round_plan(
                    now,
                    self.last_full_test_at,
                    interval_ms,
                    game_running,
                    not_before,
                    false,
                ),
                AutoRound::FullTest | AutoRound::GameBatch
            );
        let busy = retreating || (due && self.network_is_busy().await);
        let action = match auto_round_plan(
            now,
            self.last_full_test_at,
            interval_ms,
            game_running,
            not_before,
            busy,
        ) {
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
            AutoRound::GameBatch => {
                // 游戏里不做全量，但也不能一直不测：一小批候选够自动选路判断，
                // 探测走的是别的节点，不碰游戏正在用的那条连接。
                if let Err(error) = self.start_test(TestIntent::GameBatch).await {
                    self.push_log("warn", &format!("游戏内测速未能启动: {error}"));
                    self.full_test_retry_at = now + 60_000;
                }
                "game-batch"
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
                    self.try_pending_switch(now).await;
                    return "probe";
                }
                "probe-wait"
            }
        };
        // 对局中被暂缓的换线：不占测速的那几拍里盯一眼流量窗口。
        self.try_pending_switch(now).await;
        action
    }

    /// 正在加速的那款游戏是否在运行：游戏里每 5 分钟扫一遍全部节点会直接造成卡顿。
    fn accelerated_game_running(&self) -> bool {
        let AccelTarget::Game {
            profile: Some(profile),
            ..
        } = &self.target
        else {
            return false;
        };
        if profile.processes.is_empty() && profile.dirs.is_empty() {
            return false;
        }
        let snapshot = xf_win::processes::snapshot_cached(Duration::from_secs(8));
        xf_win::processes::find_game_process(
            &snapshot,
            xf_win::processes::GameProcessMatcher {
                processes: &profile.processes,
                dirs: &profile.dirs,
            },
        )
        .is_some()
    }

    /// 此刻能不能安全换线：返回（游戏是否在跑, 换线窗口）。
    ///
    /// 实测（mihomo 1.19.34，长连接中途 `PUT /proxies/GAME`）：换组不会拆掉已经建立的
    /// 连接，旧连接继续走老线路，只有新连接走新线路。所以游戏里的风险不是"换线拆了
    /// 正在跑的对局"，而是"游戏新开的会话换了出口 IP，服务端认不出这是同一个人"。
    /// 判定因此看的是 GAME 分组上此刻有没有对局流量，而不是"游戏进程在不在"。
    async fn game_window(&mut self) -> (bool, GameWindow) {
        if !self.accelerated_game_running() {
            return (false, GameWindow::Idle);
        }
        let traffic = self.game_traffic().await;
        (true, GameWindow::from_traffic(traffic.as_ref()))
    }

    /// GAME 分组上的游戏流量画像（连接数 + 收发速率）。
    ///
    /// 读不到（内核没起、接口报错）返回 None，由 `GameWindow::from_traffic` 按最保守的
    /// "对局中"处理：宁可这一轮不换，也不赌一次掉线。
    ///
    /// 速率按**连接 id 逐条求增量**：游戏/下载会不断新建和关闭连接，拿两次采样的
    /// 总量相减会把"旧连接关掉、新连接刚开"算成 0 增量，正在跑的对局会被判成没流量。
    ///
    /// 两个采样窗口取较大值：高延迟线路上单条 TCP 是一阵一阵到的（2 秒 RTT 时每两秒
    /// 才来一批），一个 700ms 窗口可能正好落在空档里，那会把正在跑的对局判成空闲。
    async fn game_traffic(&mut self) -> Option<GameTraffic> {
        let client = self.client.as_ref().cloned()?;
        let now = now_ms();
        if let Some((at, value)) = self.game_traffic_cache {
            if now - at < GAME_TRAFFIC_CACHE_MS {
                return Some(value);
            }
        }
        let mut previous = client.game_connections("GAME").await.ok()?;
        // 一条都没有：换线碰不到任何在跑的会话，不用再等一个采样窗口。
        if previous.is_empty() {
            let value = GameTraffic {
                connections: 0,
                bytes_per_sec: 0,
            };
            self.game_traffic_cache = Some((now_ms(), value));
            return Some(value);
        }
        let mut connections = previous.len();
        let mut best = 0_u64;
        for _ in 0..2 {
            tokio::time::sleep(Duration::from_millis(GAME_TRAFFIC_WINDOW_MS)).await;
            let current = client.game_connections("GAME").await.ok()?;
            connections = connections.max(current.len());
            let delta = traffic_delta(&previous, &current);
            let rate = (delta as f64 / (GAME_TRAFFIC_WINDOW_MS as f64 / 1000.0)) as u64;
            best = best.max(rate);
            previous = current;
            // 已经判得出"在对局里交换数据"就不用再等第二个窗口了。
            if best >= GAME_ACTIVE_BYTES_PER_SEC {
                break;
            }
        }
        let value = GameTraffic {
            connections,
            bytes_per_sec: best,
        };
        self.game_traffic_cache = Some((now_ms(), value));
        Some(value)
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

    /// 轻量轮：当前线路 + 两条最优候选，同一批并发探测。
    ///
    /// 以前是先探当前线路、通了之后再串行探候选：一拍里引擎锁要占满两轮超时时间，
    /// 候选拿到的还是几秒后的延迟，"当前 vs 候选"根本不是同一时刻的对照。
    /// 三条一起发出去，耗时等于最慢的那一条，对照也落在同一个时间点上。
    ///
    /// 当前线路连续 `NODE_FAILURE_THRESHOLD` 次没测通才标死并换一条能用的。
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
        let mut names = vec![name.clone()];
        for candidate in self.best_candidates(2) {
            if !names.contains(&candidate) {
                names.push(candidate);
            }
        }
        let targets = probe_urls(&self.settings.test_url, &BACKUP_TEST_URLS);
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
        let mut current: Option<NodeLatency> = None;
        for item in results {
            if item.name == name {
                current = Some(item);
                continue;
            }
            // 候选探不通不改写旧数据：一次失败说明不了什么，换线仍然只看当前线路。
            if item.avg.is_some() {
                self.record_latency(item);
            }
        }
        let Some(current) = current else {
            return false;
        };
        if current.avg.is_some() {
            // 轻量探测能通就说明线路可用：把两路失败计数与「需要重建」计数一起清掉。
            // 否则心跳侧早先的失败会继续累计，线路明明能用也会被整体重建一次。
            self.node_failures = 0;
            self.probe_failures = 0;
            self.health.reset();
            self.recovery.settle_stable(now_ms());
            self.record_latency(current);
            return true;
        }
        // 轻量轮与心跳各算各的连续失败：同一拍里两路各超时一次不算"连续两次"。
        self.probe_failures += 1;
        self.push_log(
            "warn",
            &format!(
                "当前线路探测失败 {}/{}: 主目标与备选目标都没测通",
                self.probe_failures, NODE_FAILURE_THRESHOLD
            ),
        );
        if self.probe_failures >= NODE_FAILURE_THRESHOLD {
            self.probe_failures = 0;
            self.dead.mark(&name, now_ms());
            self.switch_node().await;
        }
        false
    }

    /// 区内（没有区服约束时是全表）分数最低的几条候选线路，供轻量轮做同一时刻的对照。
    fn best_candidates(&self, limit: usize) -> Vec<String> {
        let pool = self.target.region_pool();
        let mut rows: Vec<&NodeLatency> = self
            .latencies
            .iter()
            .filter(|row| row.avg.is_some())
            .filter(|row| Some(row.name.as_str()) != self.selected.as_deref())
            .filter(|row| match pool.as_ref() {
                Some(names) => names.contains(&row.name),
                None => true,
            })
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
        let Some(client) = self.client.as_ref().cloned() else {
            return false;
        };
        let pool = self.target.region_pool();
        let target = pick_switch_target(
            self.selected.as_deref(),
            &self.latencies,
            pool.as_deref(),
            &self.dead,
            now_ms(),
        );
        let Some(name) = target else {
            return false;
        };
        if client.select("GAME", &name).await.is_err() {
            return false;
        }
        let from = self.selected.clone();
        self.selected = Some(name.clone());
        self.settings.selected_node = name.clone();
        let _ = self.store.save_settings(&self.settings);
        self.shared.publish_node(self.selected.as_deref());
        // 救援换线同样是"换线"：冷却与回头门槛从这里重新算，别马上又跳回去。
        self.switch_guard.record_switch(from.as_deref(), now_ms());
        self.pending_switch = None;
        self.last_switch_hold = None;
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
                    // 区服加速时只在区内找：换到区外等于把游戏搬到另一个服务器。
                    let pool = self.target.region_pool();
                    let names: Vec<String> =
                        self.nodes.iter().map(|node| node.name.clone()).collect();
                    let fallback = xf_core::session::pick_recovery_node(
                        &names,
                        self.selected.as_deref(),
                        pool.as_deref(),
                        &self.dead,
                        now,
                    );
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
        // 未连接时拉起的临时测速内核同样要收掉，否则断开后它还占着端口。
        self.stop_temp_core().await;
        self.client = None;
        self.connected = false;
        self.target = AccelTarget::Global;
        self.active_mixed_port = 0;
        // 用户主动断开就不要再自动救回来，重试定时器一起清掉。
        self.retry_at = 0;
        self.health.reset();
        self.node_failures = 0;
        self.probe_failures = 0;
        self.full_test_retry_at = 0;
        self.auto_busy_retreat_at = 0;
        self.switch_guard.reset();
        self.pending_switch = None;
        self.game_traffic_cache = None;
        self.last_pending_at = 0;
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

    /// 全局代理：境外流量全走节点，国内只放行大流量（视频/下载）直连。
    #[test]
    fn global_target_directs_domestic_bulk_traffic() {
        let config = settings_for_target(&base_settings(), &AccelTarget::Global, "s3cret");
        let rules = build_rules(&config);
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,GAME"));
        assert!(
            rules
                .iter()
                .any(|rule| rule == "DOMAIN-SUFFIX,steamcontent.com,DIRECT"),
            "全局代理应直连下载 CDN: {rules:?}"
        );
        // 普通国内站点在全局模式下仍走节点——那是规则代理的活。
        assert!(
            !rules
                .iter()
                .any(|rule| rule == "DOMAIN-SUFFIX,taobao.com,DIRECT"),
            "全局代理不该把普通国内站点直连: {rules:?}"
        );
        assert!(
            !rules.iter().any(|rule| rule.starts_with("GEOIP,CN")),
            "没打开国内分流时不该带 IP 级直连: {rules:?}"
        );
    }

    /// 设置里打开「全局代理也直连国内站点」后，全局模式才按完整清单分流。
    #[test]
    fn global_target_splits_china_when_the_setting_is_on() {
        let mut settings = base_settings();
        settings.split_china = true;
        let config = settings_for_target(&settings, &AccelTarget::Global, "s3cret");
        let rules = build_rules(&config);
        assert!(
            rules.iter().any(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT"),
            "打开开关后应直连国内站点: {rules:?}"
        );
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,GAME"));
    }

    /// 有 GeoIP 数据库时，IP 级国内直连排在域名规则之后、兜底规则之前。
    #[test]
    fn geoip_rule_lands_before_the_catch_all_rule() {
        let mut config = settings_for_target(&base_settings(), &AccelTarget::Rule, "s3cret");
        config
            .platform
            .extra_direct_rules
            .push("GEOIP,CN,DIRECT".to_string());
        let rules = build_rules(&config);
        let geo = rules
            .iter()
            .position(|rule| rule == "GEOIP,CN,DIRECT")
            .expect("缺 IP 级国内直连");
        assert_eq!(rules.last().map(String::as_str), Some("MATCH,GAME"));
        assert!(geo < rules.len() - 1, "GEOIP 必须排在 MATCH,GAME 之前");
        // 域名规则先判定：能按域名直连的流量不该掉到 IP 级兜底。
        let domain = rules
            .iter()
            .position(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT")
            .expect("缺国内域名直连");
        assert!(domain < geo, "域名规则应早于 GEOIP");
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

    /// 日志时间必须是本地钟点：以前写的是 UTC ISO，比本地慢 8 小时，
    /// 用户拿日志对时间永远对不上现场。
    #[test]
    fn log_time_is_local_wall_clock() {
        let mut engine = engine_with_nodes(&["香港 01"]);
        engine.push_log("info", "测试");
        let at = engine
            .logs
            .last()
            .map(|item| item.at.clone())
            .unwrap_or_default();
        assert_eq!(at.len(), "2026-12-11 11:27:40".len(), "{at}");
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

    fn game_target(region_nodes: Vec<String>) -> AccelTarget {
        AccelTarget::Game {
            profile: Some(GameProfile {
                id: "genshin".to_string(),
                name: "原神".to_string(),
                processes: vec!["genshinimpact.exe".to_string()],
                dirs: Vec::new(),
                domains: Vec::new(),
            }),
            region_nodes,
        }
    }

    /// 区服加速时，建连只在区内选：区外再快也不能用，否则等于把游戏搬到别的服务器。
    #[test]
    fn connect_picks_a_node_from_the_region_pool() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02", "洛杉矶 03"]);
        engine.latencies = vec![
            latency("香港 01", 120.0),
            latency("日本 02", 60.0),
            latency("洛杉矶 03", 30.0),
        ];
        // 记住的线路在区外（洛杉矶），必须被区服池挡掉。
        engine.selected = Some("洛杉矶 03".to_string());
        let target = game_target(vec!["香港 01".to_string(), "日本 02".to_string()]);
        assert_eq!(engine.initial_node(&target).as_deref(), Some("日本 02"));
    }

    /// 没被手动锁定时建连要用已知最快的一条：记住的线路可能早就掉到 200ms 了，
    /// 先挑它再等两轮确认，用户看到的就是"开加速还落在一条慢线路上"。
    #[test]
    fn connect_picks_the_known_fastest_node_when_not_pinned() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 20.0)];
        engine.selected = Some("香港 01".to_string());
        engine.settings.pinned_node = false;
        let target = game_target(vec!["香港 01".to_string(), "日本 02".to_string()]);
        assert_eq!(engine.initial_node(&target).as_deref(), Some("日本 02"));
    }

    /// 用户手动锁定过的线路仍然优先：那是他自己挑的，不该被"最快"顶掉。
    #[test]
    fn connect_keeps_the_pinned_node_inside_the_pool() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 200.0), latency("日本 02", 20.0)];
        engine.selected = Some("香港 01".to_string());
        engine.settings.pinned_node = true;
        let target = game_target(vec!["香港 01".to_string(), "日本 02".to_string()]);
        assert_eq!(engine.initial_node(&target).as_deref(), Some("香港 01"));
    }

    /// 记住的线路刚被判失效时，重建不能又选回它：继续撞死线路只会把自愈次数耗光。
    #[test]
    fn connect_skips_a_line_that_was_just_marked_dead() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.latencies = vec![latency("香港 01", 40.0), latency("日本 02", 120.0)];
        engine.selected = Some("香港 01".to_string());
        engine.dead.mark("香港 01", now_ms());
        assert_eq!(
            engine.initial_node(&AccelTarget::Global).as_deref(),
            Some("日本 02"),
            "失效线路不能作为重建目标"
        );
    }

    /// 没有区服约束、也没有测速结果时，退到订阅第一条，别返回 None
    /// （None 会让内核留在 AUTO 分组上，界面上显示的线路就成了摆设）。
    #[test]
    fn connect_falls_back_to_the_first_node_without_measurements() {
        let mut engine = engine_with_nodes(&["香港 01", "日本 02"]);
        engine.selected = None;
        engine.latencies.clear();
        let target = AccelTarget::Global;
        assert_eq!(engine.initial_node(&target).as_deref(), Some("香港 01"));
        assert!(node_allowed("香港 01", None, &engine.nodes));
        assert!(!node_allowed(
            "香港 01",
            Some(&["日本 02".to_string()][..]),
            &engine.nodes
        ));
    }

    /// 界面判断"是不是这款在加速"用的是游戏 id，不是标题文案。
    #[test]
    fn game_id_identifies_the_accelerated_game() {
        let target = game_target(Vec::new());
        assert_eq!(target.game_id(), Some("genshin"));
        assert_eq!(AccelTarget::Global.game_id(), None);
        assert_eq!(AccelTarget::Rule.game_id(), None);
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
            xf_core::session::fastest_node(&engine.latencies, None).as_deref(),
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

    /// 轻量轮要拿同一时刻的数据比：候选按分数取最低的，区服加速时只看区内。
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

        // 区服池只放香港/日本：区外再快也不能当候选，否则等于把游戏搬到别的服务器。
        engine.target = game_target(vec!["香港 01".to_string(), "日本 02".to_string()]);
        assert_eq!(engine.best_candidates(2), vec!["日本 02".to_string()]);
    }

    /// 补测之后只快一点点不换线：换一次等于把正在跑的连接重来一遍。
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

    /// 已经连着时，自动测速发现更快的线路也不能立刻切：换线会把正在跑的对局拆掉。
    /// 这里 connected=true 且没有内核客户端——真的去发切换指令就会报「内核未启动」。
    #[tokio::test]
    async fn a_connected_line_keeps_the_game_until_the_candidate_is_confirmed() {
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
}
