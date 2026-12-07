//! 测速打分与自动选路。
//!
//! 综合分完全由真实代理往返推导：入口握手时间（`entry_ms`）只用于界面展示，
//! 绝不参与打分——同一机场的多个节点常共用同一个 CDN 入口 IP，
//! 握手对所有节点几乎一样，算进去反而会把真正走不通的线路排到前面。

/// 主目标之外的备选测速目标。同一个节点对不同域名的可达性差别很大，
/// 只认一个目标时测不通就直接判"不可用"，换个目标其实就能通。
pub const BACKUP_TEST_URLS: [&str; 2] = [
    "https://cp.cloudflare.com/generate_204",
    "http://www.gstatic.com/generate_204",
];

#[derive(Debug, Clone, PartialEq)]
pub struct LatencyStats {
    pub min: Option<u32>,
    pub avg: Option<u32>,
    pub max: Option<u32>,
    pub jitter: Option<u32>,
    pub loss: f64,
    /// 越小越好；一个样本都没有时是无穷大，这样它永远排在可用节点后面。
    pub score: f64,
}

impl LatencyStats {
    pub fn unusable() -> Self {
        Self {
            min: None,
            avg: None,
            max: None,
            jitter: None,
            loss: 1.0,
            score: f64::INFINITY,
        }
    }
}

/// 一轮探测的统计量。`failures` 是这一轮里失败的样本数，`samples` 是总样本数。
pub fn stats(values: &[u32], failures: usize, samples: usize) -> LatencyStats {
    if values.is_empty() {
        return LatencyStats::unusable();
    }
    let min = *values.iter().min().unwrap_or(&0);
    let max = *values.iter().max().unwrap_or(&0);
    let total: u64 = values.iter().map(|value| u64::from(*value)).sum();
    let avg = round_div(total, values.len() as u64);
    let jitter = if values.len() > 1 {
        let mut drift = 0_u64;
        for pair in values.windows(2) {
            drift += u64::from(pair[0].abs_diff(pair[1]));
        }
        round_div(drift, (values.len() - 1) as u64)
    } else {
        0
    };
    let samples = samples.max(1);
    let loss = round2(failures as f64 / samples as f64);
    let score = (f64::from(avg) + f64::from(jitter) * 1.5 + loss * 800.0).round();
    LatencyStats {
        min: Some(min),
        avg: Some(avg),
        max: Some(max),
        jitter: Some(jitter),
        loss,
        score,
    }
}

fn round_div(total: u64, count: u64) -> u32 {
    if count == 0 {
        return 0;
    }
    ((total as f64) / (count as f64)).round() as u32
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeResult {
    pub name: String,
    pub kind: String,
    pub server: String,
    pub port: u16,
    pub samples: usize,
    pub min: Option<u32>,
    pub avg: Option<u32>,
    pub max: Option<u32>,
    pub jitter: Option<u32>,
    pub loss: f64,
    pub score: f64,
    pub errors: Vec<String>,
    /// 连续失败轮次：一次没测通不足以判死，够两轮才把节点翻成不可用。
    pub fail_streak: u32,
    pub last_error: Option<String>,
}

impl ProbeResult {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: String::new(),
            server: String::new(),
            port: 0,
            samples: 1,
            min: None,
            avg: None,
            max: None,
            jitter: None,
            loss: 1.0,
            score: f64::INFINITY,
            errors: Vec::new(),
            fail_streak: 0,
            last_error: None,
        }
    }

    pub fn usable(&self) -> bool {
        self.avg.is_some() && self.score.is_finite()
    }
}

/// 一轮测速里一个节点都没通：多半是测速目标/内核/网络的问题，不是这些节点全坏了。
pub fn all_probes_failed(results: &[ProbeResult]) -> bool {
    results.len() > 1 && results.iter().all(|item| item.avg.is_none())
}

/// 把一次探测结果并进这个节点的历史记录。
///
/// 一次失败不足以判死：已经有可用结果时先保留（记一次连续失败），
/// 连续确认失败才翻成不可用。界面靠 `avg` 是否为空区分"不可用"，
/// 所以未确认的失败必须留住上一次的 avg。
pub fn merge_probe_result(
    previous: Option<&ProbeResult>,
    result: &ProbeResult,
    confirm_failures: usize,
) -> ProbeResult {
    let confirm = u32::try_from(confirm_failures.max(1)).unwrap_or(u32::MAX);
    if result.avg.is_some() {
        return ProbeResult {
            fail_streak: 0,
            last_error: None,
            ..result.clone()
        };
    }
    let prior_streak = previous.map(|item| item.fail_streak).unwrap_or(0);
    let fail_streak = prior_streak + 1;
    let keep_previous =
        fail_streak < confirm && previous.map(|item| item.avg.is_some()).unwrap_or(false);
    let base = match previous {
        Some(item) if keep_previous => item.clone(),
        _ => result.clone(),
    };
    let last_error = result
        .errors
        .first()
        .cloned()
        .unwrap_or_else(|| "探测失败".to_string());
    ProbeResult {
        fail_streak,
        last_error: Some(last_error),
        ..base
    }
}

/// 选路只需要这三样，单独拆出来便于离线测试。
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreBoard {
    pub name: String,
    pub score: f64,
    pub avg: Option<u32>,
}

impl From<&ProbeResult> for ScoreBoard {
    fn from(result: &ProbeResult) -> Self {
        Self {
            name: result.name.clone(),
            score: result.score,
            avg: result.avg,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub changed: bool,
    pub name: Option<String>,
    pub from: Option<String>,
    pub reason: &'static str,
    pub gain: Option<f64>,
    /// 已经连续领先但还差一轮确认的候选。
    pub pending: Option<String>,
    pub best: Option<String>,
}

impl Decision {
    fn idle(reason: &'static str) -> Self {
        Self {
            changed: false,
            name: None,
            from: None,
            reason,
            gain: None,
            pending: None,
            best: None,
        }
    }
}

/// 自动选路：领先 `margin` 且连续 `confirm` 轮才切换，避免在两条相近的线路之间来回跳。
pub struct AutoSelector {
    margin: f64,
    confirm: usize,
    current: Option<String>,
    candidate: Option<(String, usize)>,
}

impl AutoSelector {
    pub fn new(margin: f64, confirm: usize) -> Self {
        Self {
            margin: if margin > 0.0 { margin } else { 20.0 },
            confirm: confirm.max(1),
            current: None,
            candidate: None,
        }
    }

    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn reset(&mut self) {
        self.current = None;
        self.candidate = None;
    }

    pub fn update(&mut self, rows: &[ScoreBoard]) -> Decision {
        let mut usable: Vec<&ScoreBoard> = rows
            .iter()
            .filter(|row| row.score.is_finite() && row.avg.is_some())
            .collect();
        // 稳定排序：分数相同时保持订阅顺序，不能每轮抖动。
        usable.sort_by(|left, right| {
            left.score
                .partial_cmp(&right.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let Some(best) = usable.first().copied() else {
            return Decision::idle("no-data");
        };

        let Some(current) = self.current.clone() else {
            self.current = Some(best.name.clone());
            self.candidate = None;
            return Decision {
                changed: true,
                name: Some(best.name.clone()),
                from: None,
                reason: "initial",
                gain: None,
                pending: None,
                best: Some(best.name.clone()),
            };
        };

        if best.name == current {
            self.candidate = None;
            return Decision {
                changed: false,
                name: None,
                from: None,
                reason: "current-best",
                gain: None,
                pending: None,
                best: Some(best.name.clone()),
            };
        }

        let gain = usable
            .iter()
            .find(|row| row.name == current)
            .map(|row| row.score - best.score)
            .unwrap_or(f64::INFINITY);

        if gain >= self.margin {
            let count = match &self.candidate {
                Some((name, count)) if *name == best.name => count + 1,
                _ => 1,
            };
            if count >= self.confirm {
                let from = Some(current);
                self.current = Some(best.name.clone());
                self.candidate = None;
                return Decision {
                    changed: true,
                    name: Some(best.name.clone()),
                    from,
                    reason: "better",
                    gain: Some(gain),
                    pending: None,
                    best: Some(best.name.clone()),
                };
            }
            self.candidate = Some((best.name.clone(), count));
            return Decision {
                changed: false,
                name: None,
                from: None,
                reason: "pending",
                gain: Some(gain),
                pending: Some(best.name.clone()),
                best: Some(best.name.clone()),
            };
        }

        self.candidate = None;
        Decision {
            changed: false,
            name: None,
            from: None,
            reason: "within-margin",
            gain: Some(gain),
            pending: None,
            best: Some(best.name.clone()),
        }
    }
}
