//! 连接生命周期与自愈的判定逻辑。
//!
//! 旧版把这些散在 `AcceleratorApp` 的一堆布尔字段里（`connected` / `recovering` /
//! `healthFailures` / `recoverCount` / `nodeFailures` / `deadNodes` / `coreRestarts` …），
//! 判定分散在十几个 async 方法里，改一处很容易漏掉另一处。这里把"该不该做、做什么"
//! 收敛成纯函数和几个小状态对象；真正的 IO（建连、测速、还原代理）由上层执行。
//!
//! 所有时间参数都是毫秒时间戳，便于离线测试。

use std::collections::BTreeMap;

/// 心跳间隔内连续失败到这个次数才重建连接：单次抖动不该触发整体重连。
pub const HEALTH_FAILURE_THRESHOLD: u32 = 3;
/// 十分钟内最多自动恢复这么多次，超了就交回用户。
pub const RECOVER_MAX: u32 = 5;
pub const RECOVER_WINDOW_MS: i64 = 600_000;
/// 恢复后稳定跑过两分钟才把额度还回去：否则几次偶发重建就把额度用光。
pub const RECOVER_STABLE_RESET_MS: i64 = 120_000;
/// 内核十分钟内反复退出到这个次数就停止自动重启。
pub const CORE_RESTART_MAX: usize = 5;
pub const CORE_RESTART_WINDOW_MS: i64 = 600_000;
/// 失效节点十分钟后淡出，给节点留恢复的机会。
pub const DEAD_NODE_TTL_MS: i64 = 600_000;
/// 全量测速间隔下限：设置再小也不许低于这个值，否则等于一直全量测。
pub const FULL_TEST_FLOOR_MS: i64 = 60_000;
pub const FULL_TEST_DEFAULT_MS: i64 = 300_000;
/// 刚连上（或刚恢复）时的静默期：先把连接让给用户，别一建连就扫全部节点。
pub const FULL_TEST_GRACE_MS: i64 = 90_000;
/// 心跳间隔一次性跳这么多，基本就是系统睡眠/唤醒。
pub const SLEEP_GAP_MS: i64 = 60_000;
/// 重建失败后的重试延迟：不留重试就会永远停在"已断开"。
pub const RECOVER_RETRY_MS: i64 = 8_000;
/// 当前线路连续探测失败到这个次数才换线。
pub const NODE_FAILURE_THRESHOLD: u32 = 2;
/// 代理上正跑着流量时跳过后台全量测速。
pub const NETWORK_BUSY_BYTES_PER_SEC: u64 = 300 * 1024;

// ---------------------------------------------------------------- 测速调度

/// 要不要做一次全量测速。
///
/// 游戏正在跑时只探当前线路；刚连上的静默期内也不扫；
/// 间隔有 60 秒下限，防止设置过小把 178 个节点测爆。
pub fn should_run_full_test(
    now: i64,
    last_full_at: i64,
    full_interval_ms: i64,
    game_running: bool,
    not_before: i64,
) -> bool {
    if game_running {
        return false;
    }
    if now < not_before {
        return false;
    }
    let interval = full_interval_ms.max(FULL_TEST_FLOOR_MS);
    now - last_full_at >= interval
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoRound {
    /// 代理上正跑着流量：这一轮整个跳过，不测速也不探测。
    Skip,
    FullTest,
    ProbeCurrent,
}

pub fn auto_round_plan(
    now: i64,
    last_full_at: i64,
    full_interval_ms: i64,
    game_running: bool,
    not_before: i64,
    network_busy: bool,
) -> AutoRound {
    if network_busy {
        return AutoRound::Skip;
    }
    if should_run_full_test(
        now,
        last_full_at,
        full_interval_ms,
        game_running,
        not_before,
    ) {
        AutoRound::FullTest
    } else {
        AutoRound::ProbeCurrent
    }
}

/// 刚连上那一刻算出的全量测速静默期截止时间。
pub fn full_test_not_before(connected_at: i64) -> i64 {
    connected_at + FULL_TEST_GRACE_MS
}

/// 两次采样之间的速率是否算"用户在下载/看视频"。
/// 读不到速率、内核没在跑时，调用方按空闲处理——一次接口抖动不该让后台测速彻底停掉。
pub fn network_busy(delta_bytes: u64, elapsed_ms: u64, threshold_bytes_per_sec: u64) -> bool {
    if elapsed_ms == 0 {
        return false;
    }
    let rate = delta_bytes as f64 / (elapsed_ms as f64 / 1000.0);
    rate >= threshold_bytes_per_sec as f64
}

/// 心跳间隔突然变得很长：系统睡眠/唤醒后旧连接多半已经失效，要立刻校验。
pub fn health_gap_is_wake(gap_ms: i64) -> bool {
    gap_ms > SLEEP_GAP_MS
}

// ---------------------------------------------------------------- 健康失败计数

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HealthCounter {
    pub failures: u32,
}

impl HealthCounter {
    /// 记一次失败；达到阈值返回 true 并要求调用方清零。
    pub fn record(&mut self) -> bool {
        self.failures += 1;
        if self.failures >= HEALTH_FAILURE_THRESHOLD {
            self.failures = 0;
            return true;
        }
        false
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }
}

// ---------------------------------------------------------------- 自动恢复

/// 触发恢复的原因。恢复动作取决于原因：线路本身坏了必须换一条，
/// 按原节点重连只会继续失败。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoverReason {
    Line,
    Heartbeat,
    CoreExit,
    NetworkChange,
    Retry,
}

impl RecoverReason {
    pub fn label(self) -> &'static str {
        match self {
            RecoverReason::Line => "当前线路探测失败",
            RecoverReason::Heartbeat => "心跳失败",
            RecoverReason::CoreExit => "内核退出",
            RecoverReason::NetworkChange => "网络变化",
            RecoverReason::Retry => "重试恢复",
        }
    }

    /// 线路问题要换节点重建，其它原因沿用上次的连接参数。
    pub fn needs_new_node(self) -> bool {
        matches!(self, RecoverReason::Line)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoverAction {
    /// 次数超限：还原系统代理、断开、清掉所有定时器。
    GiveUp,
    /// 此刻正在恢复中，重复调用直接忽略。
    Busy,
    Reconnect {
        reason: RecoverReason,
        pick_new_node: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryState {
    pub count: u32,
    pub last_at: i64,
    pub in_progress: bool,
}

impl RecoveryState {
    /// 决定这次要不要恢复、以及恢复时该不该换节点。
    pub fn enter(&mut self, reason: RecoverReason, now: i64) -> RecoverAction {
        if self.in_progress {
            return RecoverAction::Busy;
        }
        // 超过十分钟没再恢复过：额度重新计算。
        if now - self.last_at > RECOVER_WINDOW_MS {
            self.count = 0;
        }
        if self.count >= RECOVER_MAX {
            return RecoverAction::GiveUp;
        }
        self.count += 1;
        self.last_at = now;
        self.in_progress = true;
        RecoverAction::Reconnect {
            reason,
            pick_new_node: reason.needs_new_node(),
        }
    }

    /// 恢复结束（成功或失败）都要调用，否则后续恢复会被当成"进行中"忽略。
    pub fn finish(&mut self) {
        self.in_progress = false;
    }

    /// 一次成功的健康检查之后调用：稳定跑过两分钟才把额度还回去。
    ///
    /// 否则一天里几次偶发重建就把「十分钟内最多 5 次」用光，之后一有小问题就直接断开。
    pub fn settle_stable(&mut self, now: i64) {
        if self.count > 0 && now - self.last_at > RECOVER_STABLE_RESET_MS {
            self.count = 0;
        }
    }
}

// ---------------------------------------------------------------- 失效节点

/// 最近判定失效的节点（名字 → 时间）。恢复时先避开它们，别一头撞回同一个死节点。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeadNodes {
    entries: BTreeMap<String, i64>,
}

impl DeadNodes {
    pub fn mark(&mut self, name: &str, now: i64) {
        if name.is_empty() {
            return;
        }
        self.entries.insert(name.to_string(), now);
        self.prune(now);
    }

    /// 十分钟后自动淡出：节点可能只是当时抽了一下。
    pub fn prune(&mut self, now: i64) {
        self.entries.retain(|_, at| now - *at <= DEAD_NODE_TTL_MS);
    }

    pub fn is_dead(&self, name: &str, now: i64) -> bool {
        match self.entries.get(name) {
            Some(at) => now - *at <= DEAD_NODE_TTL_MS,
            None => false,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// 恢复时优先选没被判定失效过的节点；全都失效就退回原本的顺序。
pub fn pick_recovery_node(
    nodes: &[String],
    exclude: Option<&str>,
    allowed: Option<&[String]>,
    dead: &DeadNodes,
    now: i64,
) -> Option<String> {
    let scoped: Vec<&String> = nodes
        .iter()
        .filter(|name| match allowed {
            Some(pool) => pool.contains(*name),
            None => true,
        })
        .filter(|name| Some(name.as_str()) != exclude)
        .collect();
    if let Some(fresh) = scoped.iter().find(|name| !dead.is_dead(name, now)) {
        return Some((*fresh).clone());
    }
    scoped.first().map(|name| (*name).clone())
}

// ---------------------------------------------------------------- 换线

#[derive(Debug, Clone, PartialEq)]
pub struct NodeLatency {
    pub name: String,
    pub avg: Option<f64>,
}

/// 换到一条实测可用、延迟最低的线路。
///
/// 区服加速时只在区内换线：跨区"备用线路"等于把游戏换到另一个服务器区域。
pub fn pick_switch_target(
    current: Option<&str>,
    nodes: &[NodeLatency],
    allowed: Option<&[String]>,
    dead: &DeadNodes,
    now: i64,
) -> Option<String> {
    let mut candidates: Vec<&NodeLatency> = nodes
        .iter()
        .filter(|node| Some(node.name.as_str()) != current)
        .filter(|node| node.avg.is_some())
        .filter(|node| !dead.is_dead(&node.name, now))
        .filter(|node| match allowed {
            Some(pool) => pool.contains(&node.name),
            None => true,
        })
        .collect();
    candidates.sort_by(|left, right| {
        left.avg
            .unwrap_or(f64::INFINITY)
            .partial_cmp(&right.avg.unwrap_or(f64::INFINITY))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates.first().map(|node| node.name.clone())
}

/// 自动选路的换线门槛：新线路要比当前快 20% 且至少快 20ms 才值得换。
/// 只快一点点就换线没有意义——换一次等于把当前连接全部重来。
pub const SWITCH_MIN_GAIN_MS: f64 = 20.0;
pub const SWITCH_MIN_GAIN_RATIO: f64 = 0.2;

/// 测速补测完了以后，值不值得换到这条更快的线路上。
///
/// 一批一批测速时，"首批最快"和"全表最快"常常只差几毫秒：那种情况下换线
/// 只会把正在跑的连接重置一遍，用户看到的是"刚连上又断"。
pub fn worth_switching(current: Option<f64>, best: f64) -> bool {
    let Some(current) = current else {
        return true;
    };
    let gain = current - best;
    gain >= SWITCH_MIN_GAIN_MS && gain >= current * SWITCH_MIN_GAIN_RATIO
}

/// 一轮测速的队列顺序：上一轮测出过延迟的节点按延迟升序排在前面。
///
/// 测速是分批推进的，自动选择只需要"前一小批里最快的那条"就能先连上，
/// 剩下几十上百个节点在后面几拍里慢慢补测。把上次测出来的快线路排在最前面，
/// 首批就大概率命中全表最快的那条，用户不必等整轮跑完。
/// 没测过的节点保持订阅原顺序排在后面。
pub fn test_order(
    names: &[String],
    latencies: &[NodeLatency],
    first_batch: usize,
) -> (Vec<String>, usize) {
    let known = |name: &str| {
        latencies
            .iter()
            .find(|row| row.name == name)
            .and_then(|row| row.avg)
    };
    let mut ordered = names.to_vec();
    // sort_by 是稳定排序：延迟相同或都没测过的节点保持订阅原顺序。
    ordered.sort_by(|left, right| match (known(left), known(right)) {
        (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    let first = first_batch.min(ordered.len());
    (ordered, first)
}

/// 延迟最低的节点（用于"自动选择"显示真实线路）。
pub fn fastest_node(nodes: &[NodeLatency], allowed: Option<&[String]>) -> Option<String> {
    nodes
        .iter()
        .filter(|node| node.avg.is_some())
        .filter(|node| match allowed {
            Some(pool) => pool.contains(&node.name),
            None => true,
        })
        .min_by(|left, right| {
            left.avg
                .unwrap_or(f64::INFINITY)
                .partial_cmp(&right.avg.unwrap_or(f64::INFINITY))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|node| node.name.clone())
}

// ---------------------------------------------------------------- 内核退出

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreExitAction {
    /// 停止自动重启：还原系统代理并断开。
    Stop,
    /// 延后一拍再重建，避免和正在进行的 stop 抢端口。
    Restart,
}

/// 内核自己退出了（崩溃/被结束）。
///
/// 短时间反复退出就停下来：无限重启只会让用户看到"一直在连、一直连不上"。
pub fn core_exit_action(restarts: &mut Vec<i64>, now: i64) -> CoreExitAction {
    restarts.retain(|at| now - *at < CORE_RESTART_WINDOW_MS);
    if restarts.len() >= CORE_RESTART_MAX {
        return CoreExitAction::Stop;
    }
    restarts.push(now);
    CoreExitAction::Restart
}

/// 一轮探测要按主/备目标逐个试：只认一个目标时"这个域名走不通"会被当成所有节点都挂了。
pub fn probe_urls(primary: &str, backups: &[&str]) -> Vec<String> {
    let mut out = vec![primary.to_string()];
    for url in backups {
        let text = *url;
        if text != primary && !out.iter().any(|item| item.as_str() == text) {
            out.push(text.to_string());
        }
    }
    out
}
