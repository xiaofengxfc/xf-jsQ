//! 累计加速时长的记账。
//!
//! 只记真实连通的时段：连接时写下 `since`，断开时把这一段累加进总量再清掉它。
//! `since` 落盘是故意的——进程被强杀时靠它在下一次启动补账，否则那一段会凭空消失。

use chrono::{DateTime, Local, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

/// 单段超过 24 小时按 24 小时封顶：睡眠唤醒、系统时钟跳变时别把一整年记进去。
pub const MAX_SEGMENT_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsageStats {
    pub total_ms: i64,
    pub sessions: i64,
    pub last_at: Option<String>,
    pub since: Option<String>,
}

impl UsageStats {
    fn sanitized(mut self) -> Self {
        self.total_ms = self.total_ms.max(0);
        self.sessions = self.sessions.max(0);
        self
    }
}

pub fn read(path: &Path) -> UsageStats {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<UsageStats>(&text).ok())
        .unwrap_or_default()
        .sanitized()
}

pub fn write(path: &Path, stats: &UsageStats) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        path,
        serde_json::to_string_pretty(stats).unwrap_or_else(|_| "{}".to_string()),
    )
}

/// 把「当前这一段」结算进总量。返回 `None` 表示没有任何改动，不必落盘。
pub fn settle(stats: &UsageStats, started_at_ms: i64, now_ms: i64) -> Option<UsageStats> {
    if started_at_ms <= 0 || now_ms <= started_at_ms {
        // 没有开始时刻或时钟回拨：只清掉残留的 since，不动总量。
        return stats.since.as_ref().map(|_| UsageStats {
            since: None,
            ..stats.clone()
        });
    }
    let elapsed = (now_ms - started_at_ms).min(MAX_SEGMENT_MS);
    Some(UsageStats {
        total_ms: stats.total_ms + elapsed,
        sessions: stats.sessions + 1,
        last_at: Some(iso_from_ms(now_ms)),
        since: None,
    })
}

/// 进程启动时补账：上次没正常断开就退出，把 `since` 到此刻的一段补上。
pub fn recover(stats: &UsageStats, now_ms: i64) -> Option<UsageStats> {
    let since = stats.since.as_ref()?;
    let cleared = UsageStats {
        since: None,
        ..stats.clone()
    };
    match ms_from_iso(since) {
        Some(started_at) if now_ms > started_at => Some(UsageStats {
            total_ms: stats.total_ms + (now_ms - started_at).min(MAX_SEGMENT_MS),
            sessions: stats.sessions + 1,
            last_at: Some(iso_from_ms(now_ms)),
            since: None,
        }),
        _ => Some(cleared),
    }
}

pub fn mark_session_start(stats: &UsageStats, started_at_ms: i64) -> UsageStats {
    UsageStats {
        since: Some(iso_from_ms(started_at_ms)),
        ..stats.clone()
    }
}

pub fn settle_segment(path: &Path, started_at_ms: i64, now_ms: i64) -> UsageStats {
    let stats = read(path);
    match settle(&stats, started_at_ms, now_ms) {
        Some(next) => {
            let _ = write(path, &next);
            next
        }
        None => stats,
    }
}

pub fn recover_dangling(path: &Path, now_ms: i64) -> UsageStats {
    let stats = read(path);
    match recover(&stats, now_ms) {
        Some(next) => {
            let _ = write(path, &next);
            next
        }
        None => stats,
    }
}

pub fn mark_session_start_at(path: &Path, started_at_ms: i64) -> io::Result<UsageStats> {
    let next = mark_session_start(&read(path), started_at_ms);
    write(path, &next)?;
    Ok(next)
}

/// 本地时区的 `YYYY-MM-DD HH:MM:SS`，日志与界面上的时间都用它。
///
/// 落盘与接口里一直用的是 UTC ISO（机器读），但人看日志时对的是自己墙上的钟：
/// 以前界面直接显示 UTC，比本地慢 8 小时，用户拿日志对时间永远对不上，
/// 排查问题时连"刚点的那一下在哪"都找不到。
pub fn local_datetime(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|moment| {
            moment
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

/// 本地时区的 `YYYY-MM-DD HH:MM:SS.mmm`：日志里要看清先后顺序，
/// 同一秒内的「点击 → 建连 → 选线」只有毫秒才能区分。
pub fn local_datetime_ms(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|moment| {
            moment
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S%.3f")
                .to_string()
        })
        .unwrap_or_default()
}

/// 与旧版 `new Date(ms).toISOString()` 对齐：毫秒精度、UTC、带 Z。
pub fn iso_from_ms(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|moment| moment.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default()
}

pub fn ms_from_iso(text: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|moment| moment.timestamp_millis())
}
