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
    /// 游戏正在跑：只测一小批，够自动选路判断"有没有更好的线路"，又不去抢游戏带宽。
    GameBatch,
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
    if game_running {
        // 游戏里不做全量测速（178 个节点的探测会把带宽和连接数占满），但也不能一直不测：
        // 那样自动选路手里全是几十分钟前的数据，"游戏期间也能自动选择"等于没做。
        // 折中是每到一个间隔只测一小批候选——探测本身是几十字节的 204，走的是别的节点，
        // 不碰游戏正在用的那条连接。
        if now < not_before {
            return AutoRound::ProbeCurrent;
        }
        let interval = full_interval_ms.max(FULL_TEST_FLOOR_MS);
        return if now - last_full_at >= interval {
            AutoRound::GameBatch
        } else {
            AutoRound::ProbeCurrent
        };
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

/// 后台测速（不是用户点的）跑到一半游戏启动了：剩下的批次该让路。
///
/// 全量测速一轮要开十几个并发连接、扫上百个节点，和游戏抢的正是带宽与连接数；
/// 已测到的结果保留即可，没测到的节点沿用上一轮的值，没必要非测完不可。
pub fn should_abort_test_round(background: bool, game_running: bool) -> bool {
    background && game_running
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

/// 一条线路的测速记录。
///
/// 除了平均延迟还要留着抖动与丢包：只按平均值排序会偏爱"偶尔很快、经常抽"的线路，
/// 游戏里就是延迟忽高忽低。`score` 是三者合成的结果，选路一律按它排。
#[derive(Debug, Clone, PartialEq)]
pub struct NodeLatency {
    pub name: String,
    pub avg: Option<f64>,
    pub jitter: f64,
    /// 最近若干次探测里失败的比例（0–1）。
    pub loss: f64,
    /// 综合分；没有可用结果时是无穷大，这样它永远排在可用线路后面。
    pub score: f64,
    /// 已经并进统计的样本数。
    pub samples: u32,
    /// 上一个原始样本：抖动按相邻样本差算，不拿它跟均值比。
    pub last: Option<f64>,
    /// 连续多少轮没测通：一次超时不足以判死，够数才把线路翻成不可用。
    pub fail_streak: u32,
}

impl NodeLatency {
    /// 还没有任何测量结果。
    pub fn unmeasured(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            avg: None,
            jitter: 0.0,
            loss: 1.0,
            score: f64::INFINITY,
            samples: 0,
            last: None,
            fail_streak: 0,
        }
    }

    /// 一次探测的原始结果：没有历史可比，抖动与丢包都按 0 算。
    pub fn sample(name: impl Into<String>, delay: f64) -> Self {
        let value = delay.max(1.0);
        Self {
            name: name.into(),
            avg: Some(value),
            jitter: 0.0,
            loss: 0.0,
            score: value,
            samples: 1,
            last: Some(value),
            fail_streak: 0,
        }
    }
}

/// 新样本在历史里的权重：既跟得上变化，又不会被单次抖动带跑。
pub const LATENCY_SAMPLE_ALPHA: f64 = 0.4;

/// 综合分：延迟 + 抖动 + 丢包。
pub fn score_of(avg: f64, jitter: f64, loss: f64) -> f64 {
    (avg + jitter * 1.5 + loss * 800.0).round()
}

/// 把一次成功探测并进已有统计（心跳、影子采样、测速结果都走这里）。
///
/// 以前是整条覆盖：一次探测就把上一轮的抖动、丢包惩罚抹成单点值，于是"刚被探过"的
/// 线路在排序时总显得比真实水平更好，换线判断跟着抖。偏离历史三倍以上时不加权：
/// 那不是抖动，是线路换了状态，旧均值已经不代表现在。
pub fn merge_latency(previous: Option<&NodeLatency>, name: &str, delay: f64) -> NodeLatency {
    let value = delay.max(1.0);
    let Some(prior) = previous.filter(|item| item.avg.is_some()) else {
        return NodeLatency::sample(name, value);
    };
    let prior_avg = prior.avg.unwrap_or(value).max(1.0);
    let ratio = value / prior_avg;
    if ratio >= 3.0 || ratio <= 1.0 / 3.0 {
        return NodeLatency::sample(name, value);
    }
    let alpha = LATENCY_SAMPLE_ALPHA;
    let avg = (prior_avg * (1.0 - alpha) + value * alpha).round();
    let last = prior.last.unwrap_or(prior_avg);
    let jitter = (prior.jitter * (1.0 - alpha) + (value - last).abs() * alpha).round();
    // 成功一次不代表一直稳：历史丢包按同一系数衰减，而不是直接清零。
    let loss = (prior.loss * (1.0 - alpha) * 100.0).round() / 100.0;
    NodeLatency {
        name: name.to_string(),
        avg: Some(avg),
        jitter,
        loss,
        score: score_of(avg, jitter, loss),
        samples: (prior.samples + 1).min(50),
        last: Some(value),
        fail_streak: 0,
    }
}

/// 连续这么多轮都没测通才判线路不可用。
///
/// 一次超时说明不了什么：机场出口抖一下、测速目标被干扰、内核正好在重建，
/// 都会让某一轮整条线路探不通。按"一次就判死"处理，用户看到的是
/// 「节点时不时全变灰」「线路自己跳来跳去」。
pub const LATENCY_FAIL_CONFIRM_ROUNDS: u32 = 2;

/// 把"这一轮所有测速目标都没通"并进既有的测速记录。
///
/// 还没到确认轮数时保留上一轮的延迟（界面靠 `avg` 是否为空区分不可用，所以必须留着），
/// 但分数作废成无穷大：这条线路这一轮确实没测通，不能带着旧分数继续参与排序，
/// 否则自动选路会把它当成"看起来最好"的那条切过去。
pub fn merge_probe_failure(previous: Option<&NodeLatency>, name: &str) -> NodeLatency {
    let streak = previous.map(|item| item.fail_streak).unwrap_or(0) + 1;
    let prior = previous.filter(|item| item.avg.is_some() && streak < LATENCY_FAIL_CONFIRM_ROUNDS);
    let Some(prior) = prior else {
        return NodeLatency {
            fail_streak: streak,
            ..NodeLatency::unmeasured(name)
        };
    };
    NodeLatency {
        name: name.to_string(),
        avg: prior.avg,
        jitter: prior.jitter,
        loss: prior.loss,
        score: f64::INFINITY,
        samples: prior.samples,
        last: prior.last,
        fail_streak: streak,
    }
}

/// 后台一轮测速测哪些节点，返回（这一批的名字, 下一次的游标）。
///
/// 以前每轮把全部节点扫一遍，绝大多数探测只是把"已经知道很慢"的线路再确认一次。
/// 这里按价值排序取一批：当前线路 → 没测过的 → 历史最优的一批 → 游标轮转的其余节点。
/// 没被选中的下一轮会轮到，全表仍然能被覆盖，但每轮开销只剩一小部分。
pub fn plan_test_batch(
    names: &[String],
    latencies: &[NodeLatency],
    current: Option<&str>,
    limit: usize,
    cursor: usize,
) -> (Vec<String>, usize) {
    let cap = limit.max(1);
    if cap >= names.len() {
        return (names.to_vec(), 0);
    }
    let measured = |name: &str| latencies.iter().find(|row| row.name == name);
    let score_of_name = |name: &str| measured(name).map(|row| row.score);
    let mut out: Vec<String> = Vec::with_capacity(cap);
    let mut seen: Vec<String> = Vec::with_capacity(cap);
    // 只收表里真实存在、且还没被选中的节点：满了就不再收。
    fn push(
        name: Option<&str>,
        names: &[String],
        cap: usize,
        out: &mut Vec<String>,
        seen: &mut Vec<String>,
    ) {
        let Some(name) = name else { return };
        if !names.iter().any(|item| item == name)
            || seen.iter().any(|item| item == name)
            || out.len() >= cap
        {
            return;
        }
        seen.push(name.to_string());
        out.push(name.to_string());
    }
    // 当前线路每轮都测：换不换线首先看它此刻怎么样。
    push(current, names, cap, &mut out, &mut seen);
    // 没测过的节点优先：不知道好不好，比刷新一条已知很慢的旧数据更值。
    for name in names {
        if measured(name).is_none() {
            push(Some(name.as_str()), names, cap, &mut out, &mut seen);
        }
    }
    // 历史最优的一批：自动选路真正会比较的候选。
    let mut ranked: Vec<&String> = names
        .iter()
        .filter(|name| measured(name).is_some())
        .collect();
    ranked.sort_by(|left, right| {
        score_of_name(left)
            .unwrap_or(f64::INFINITY)
            .partial_cmp(&score_of_name(right).unwrap_or(f64::INFINITY))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let best_quota = cap.div_ceil(2);
    let mut added_best = 0;
    for name in ranked {
        if added_best >= best_quota || out.len() >= cap {
            break;
        }
        if seen.iter().any(|item| item == name) {
            continue;
        }
        push(Some(name.as_str()), names, cap, &mut out, &mut seen);
        added_best += 1;
    }
    // 其余的按游标轮转：测不通的、很久没测的线路都靠这里被重新发现。
    let rest: Vec<&String> = names
        .iter()
        .filter(|name| !seen.iter().any(|item| item == *name))
        .collect();
    let mut next = cursor;
    if !rest.is_empty() {
        let take = cap.saturating_sub(out.len());
        let start = next % rest.len();
        for index in 0..take.min(rest.len()) {
            let name = rest[(start + index) % rest.len()];
            push(Some(name.as_str()), names, cap, &mut out, &mut seen);
        }
        next = (start + take) % rest.len();
    }
    (out, next)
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
        left.score
            .partial_cmp(&right.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates.first().map(|node| node.name.clone())
}

/// 自动选路的换线门槛：新线路要比当前快 20% 且至少快 20ms 才值得换。
/// 只快一点点就换线没有意义——换一次等于把当前连接全部重来。
pub const SWITCH_MIN_GAIN_MS: f64 = 20.0;
pub const SWITCH_MIN_GAIN_RATIO: f64 = 0.2;
/// 两次自动换线之间的最小间隔：刚换过又换（尤其是噪声驱动的来回跳）比不换更糟。
pub const SWITCH_COOLDOWN_MS: i64 = 90_000;
/// 同一个候选线路两次确认之间至少隔这么久。一轮测速里首批选路、补测重选、轮次结束
/// 都会调一次选路；不拉开间隔的话，同一次抖动会被当成"连续两轮确认"。
pub const SWITCH_CONFIRM_GAP_MS: i64 = 45_000;
/// "当前线路被明显更快的线路压过"要确认的轮数：单轮测速的偶发抢先不算数。
pub const SWITCH_CONFIRM_ROUNDS: u32 = 2;
/// 刚被换走的线路在这段时间内回头要更难：A→B→A 来回跳，游戏里就是连着掉两次。
pub const SWITCH_BACKOFF_MS: i64 = 600_000;
/// 回头门槛的放大倍数（领先幅度与领先比例一起放大）。
pub const SWITCH_BACKOFF_FACTOR: f64 = 1.5;
/// 游戏进行中，只有当前线路慢到这个绝对值以上……
pub const GAME_HOLD_SLOW_MS: f64 = 300.0;
/// ……并且比候选慢这么多倍，才算"确实不能玩了"，允许为速度换线。
pub const GAME_HOLD_SLOW_FACTOR: f64 = 3.0;
/// 游戏里一轮小批测速的规模：够刷新"当前线路 + 几条最优候选"，又不占游戏带宽。
pub const GAME_BATCH_SIZE: usize = 8;
/// 走 GAME 分组的流量达到这个速率，就按"对局中"处理。
///
/// 门槛刻意压得极低，只用来区分"在对局里交换数据"和"完全没有交换"：
/// - 在线对局是"小包高频"，位置同步加语音也就几 KB/s，按 8KB/s 判会把真正的对局
///   全判成"低流量"，于是对局中照样换线——而换线正是掉线的来源。
/// - 高延迟线路上单条 TCP 在 700ms 采样窗口里也就能挪几百字节（实测 3.6 秒 RTT 的
///   线路满速下载只到 1～3KB/s），按 KB/s 定门槛会把"正在下载的游戏"也判成低流量。
/// - 所以只要求窗口里"动过几个包"：大厅/加载页要么完全没包（Idle），
///   要么是 CDN 大包的突发（会判成 Active，宁可保守）。
pub const GAME_ACTIVE_BYTES_PER_SEC: u64 = 512;

/// 游戏进行中，当前线路是不是已经烂到"不换也是掉线"。
///
/// 只有这时候才值得在对局流量正在跑的时候换：反正玩家已经不能玩了，
/// 换一条新线路的代价（一次重连）比继续卡着小。
pub fn game_line_unusable(current_avg: f64, best_avg: f64) -> bool {
    current_avg > GAME_HOLD_SLOW_MS && current_avg >= best_avg * GAME_HOLD_SLOW_FACTOR
}

/// 游戏流量画像：来自内核 `/connections` 里 `chains` 含 GAME 分组的那批连接。
///
/// 只统计真正走加速节点组的连接：游戏范围下那是游戏的流量，其它应用走 DIRECT，
/// 不会被算进来。换线影响面就等于这批连接。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GameTraffic {
    pub connections: usize,
    pub bytes_per_sec: u64,
}

/// 现在能不能安全换线。
///
/// 实测（mihomo 1.19.34，一条长连接 + 中途 `PUT /proxies/GAME`）：换组不会拆掉
/// 已经建立的连接，旧连接继续走老线路，只有**新**连接走新线路。所以"换线掉线"
/// 真正伤到玩家的是：游戏新开/重连的会话换了出口 IP，服务端认不出这是同一个人。
/// 于是判定标准不是"有没有连接"，而是"此刻有没有对局流量"。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameWindow {
    /// 没有游戏流量：换线不影响任何在跑的会话。
    Idle,
    /// 有游戏连接，但只有心跳级流量（大厅/排队/加载）：换线风险低。
    Light,
    /// 对局流量正在跑：换线会让新会话换出口 IP，游戏可能判掉线。
    Active,
}

impl GameWindow {
    /// 读不到流量数据时按最保守的算：宁可这一轮不换，也不赌一次掉线。
    pub fn from_traffic(traffic: Option<&GameTraffic>) -> Self {
        match traffic {
            None => GameWindow::Active,
            Some(item) if item.connections == 0 => GameWindow::Idle,
            Some(item) if item.bytes_per_sec >= GAME_ACTIVE_BYTES_PER_SEC => GameWindow::Active,
            Some(_) => GameWindow::Light,
        }
    }

    pub fn is_active(self) -> bool {
        self == GameWindow::Active
    }

    pub fn label(self) -> &'static str {
        match self {
            GameWindow::Idle => "游戏空闲",
            GameWindow::Light => "游戏低流量",
            GameWindow::Active => "对局进行中",
        }
    }
}

/// 自动换线被暂缓的原因。写进日志让用户知道"不是没测，是故意没换"。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchHold {
    /// 领先幅度不够：换线只会把连接重置一遍。
    NotWorth,
    /// 刚换过线路，冷却中。
    CoolingDown,
    /// 同一个候选还没被连续确认。
    Unconfirmed,
    /// 游戏对局正在进行，当前线路还能用：等一个没有对局流量的窗口再换。
    GameRunning,
}

impl SwitchHold {
    pub fn reason(self) -> &'static str {
        match self {
            SwitchHold::NotWorth => "新线路领先幅度不够",
            SwitchHold::CoolingDown => "刚换过线路，冷却中",
            SwitchHold::Unconfirmed => "候选线路还需要再确认一轮",
            SwitchHold::GameRunning => "对局进行中，保持当前线路",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct SwitchCandidate {
    name: String,
    rounds: u32,
    last_at: i64,
}

/// 自动换线的稳定策略：领先门槛、连续确认、换线冷却、回头门槛、游戏中保持线路。
///
/// 这些都是"该不该切"的判定，和具体内核/IO 无关，放在这里两端（桌面、Android）
/// 能照着同一套规则实现。自动换线拆掉的是一条正在跑的对局，宁可晚一轮也不能抖。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SwitchGuard {
    last_switch_at: i64,
    /// 最近被换走的线路（名字, 时刻）。
    left: Vec<(String, i64)>,
    candidate: Option<SwitchCandidate>,
}

impl SwitchGuard {
    /// 新连接/断开：冷却与候选都清零。
    pub fn reset(&mut self) {
        *self = SwitchGuard::default();
    }

    /// 用户手动选了线路（或建连时确定了线路）：不算一次自动换线，不进入冷却。
    pub fn note_selected(&mut self, name: Option<&str>, now: i64) {
        self.candidate = None;
        if let Some(name) = name {
            // 用户自己回头选的那条线路不该被当成"刚换走、要加门槛"。
            self.left.retain(|(item, _)| item != name);
        }
        self.prune(now);
    }

    /// 自动换线成功：开始冷却，并记住换走的线路。
    pub fn record_switch(&mut self, from: Option<&str>, now: i64) {
        self.last_switch_at = now;
        self.candidate = None;
        if let Some(name) = from {
            self.left.retain(|(item, _)| item != name);
            self.left.push((name.to_string(), now));
        }
        self.prune(now);
    }

    /// 值不值得从 `current` 换到 `best`。
    ///
    /// `current` 是当前线路与它实测到的平均延迟。当前线路没有可用数据时，
    /// 换线属于"救"而不是"优化"，不受冷却与确认限制（不然死线路上会一直等着）。
    ///
    /// `window` 是此刻的游戏流量窗口：对局流量正在跑时不为速度换线——换线本身不拆
    /// 已建立的连接，但游戏新开的会话会换出口 IP，玩家那边就是一次掉线。等流量落到
    /// 大厅/加载那种心跳级，或者对局结束（`Idle`）再换。
    pub fn decide(
        &mut self,
        current: Option<(&str, Option<f64>)>,
        best: (&str, f64),
        window: GameWindow,
        now: i64,
    ) -> Result<(), SwitchHold> {
        let Some((current_name, current_avg)) = current else {
            // 还没有当前线路：直接采用实测最快的一条。
            self.candidate = None;
            return Ok(());
        };
        if current_name == best.0 {
            self.candidate = None;
            return Err(SwitchHold::NotWorth);
        }
        let Some(current_avg) = current_avg else {
            // 当前线路没有可用延迟（探测失败/没测过）：先救回来。
            self.candidate = None;
            return Ok(());
        };
        let (min_gain, min_ratio) = if self.recently_left(best.0, now) {
            (
                SWITCH_MIN_GAIN_MS * SWITCH_BACKOFF_FACTOR,
                SWITCH_MIN_GAIN_RATIO * SWITCH_BACKOFF_FACTOR,
            )
        } else {
            (SWITCH_MIN_GAIN_MS, SWITCH_MIN_GAIN_RATIO)
        };
        let gain = current_avg - best.1;
        if gain < min_gain || gain < current_avg * min_ratio {
            self.candidate = None;
            return Err(SwitchHold::NotWorth);
        }
        if self.candidate_rounds(best.0, now) < SWITCH_CONFIRM_ROUNDS {
            return Err(SwitchHold::Unconfirmed);
        }
        // 对局流量正在跑：当前线路还能玩就先不换，把换线留到下一个没有对局流量的窗口。
        if window.is_active() && !game_line_unusable(current_avg, best.1) {
            return Err(SwitchHold::GameRunning);
        }
        if self.last_switch_at > 0 && now - self.last_switch_at < SWITCH_COOLDOWN_MS {
            return Err(SwitchHold::CoolingDown);
        }
        Ok(())
    }

    /// 记一轮"当前线路被明显更快的线路压过"，返回已经连续确认了多少轮。
    ///
    /// 确认的是"当前线路确实该换"，不是"某一个节点名连续赢两轮"。两条只差几毫秒的
    /// 候选每隔一轮轮流当第一时，按名字清零等于永远凑不满两轮——用户看到的是
    /// 「明明有快一倍的节点，自动选路一次也没换过去」。换线目标始终是当轮最快的那条，
    /// 所以候选改名不影响这条证据；防止来回横跳仍然靠冷却与回头门槛。
    fn candidate_rounds(&mut self, name: &str, now: i64) -> u32 {
        match &mut self.candidate {
            Some(candidate) => {
                // 同一次测速里的多次选路（首批、补测、轮次结束）不算两轮。
                if now - candidate.last_at >= SWITCH_CONFIRM_GAP_MS {
                    candidate.rounds += 1;
                    candidate.last_at = now;
                }
                candidate.name = name.to_string();
                candidate.rounds
            }
            None => {
                self.candidate = Some(SwitchCandidate {
                    name: name.to_string(),
                    rounds: 1,
                    last_at: now,
                });
                1
            }
        }
    }

    fn recently_left(&self, name: &str, now: i64) -> bool {
        self.left
            .iter()
            .any(|(item, at)| item == name && now - *at <= SWITCH_BACKOFF_MS)
    }

    fn prune(&mut self, now: i64) {
        self.left.retain(|(_, at)| now - *at <= SWITCH_BACKOFF_MS);
    }
}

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
            .filter(|row| row.avg.is_some())
            .map(|row| row.score)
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
///
/// 分数被作废（无穷大）的线路不算可用：那是这一轮没测通、只是先留着上一轮延迟给界面看的，
/// 挑它等于把连接切到一条刚才根本走不通的线路上。
pub fn fastest_node(nodes: &[NodeLatency], allowed: Option<&[String]>) -> Option<String> {
    nodes
        .iter()
        .filter(|node| node.avg.is_some() && node.score.is_finite())
        .filter(|node| match allowed {
            Some(pool) => pool.contains(&node.name),
            None => true,
        })
        .min_by(|left, right| {
            left.score
                .partial_cmp(&right.score)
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
