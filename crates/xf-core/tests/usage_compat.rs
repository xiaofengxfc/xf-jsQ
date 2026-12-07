//! 累计时长的兼容性：文件格式、24 小时封顶、以及"进程被强杀后补账"这条路径。

use std::path::PathBuf;
use xf_core::usage::{
    iso_from_ms, mark_session_start, ms_from_iso, read, recover, recover_dangling, settle,
    settle_segment, UsageStats, MAX_SEGMENT_MS,
};

fn temp_path(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("xf-core-test-{name}-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn settle_adds_the_segment() {
    let stats = UsageStats {
        total_ms: 1000,
        sessions: 3,
        last_at: None,
        since: Some("2026-12-07T07:00:00.000Z".to_string()),
    };
    let next = settle(&stats, 1_000_000, 1_000_000 + 5_000).expect("应结算");
    assert_eq!(next.total_ms, 6_000);
    assert_eq!(next.sessions, 4);
    assert_eq!(next.since, None);
    assert_eq!(next.last_at.as_deref(), Some("1970-01-01T00:16:45.000Z"));
}

#[test]
fn settle_caps_a_single_segment_at_24h() {
    let stats = UsageStats::default();
    let now = MAX_SEGMENT_MS * 10;
    let next = settle(&stats, 1, now).expect("应结算");
    assert_eq!(next.total_ms, MAX_SEGMENT_MS);
}

#[test]
fn clock_rollback_only_clears_since() {
    let stats = UsageStats {
        total_ms: 5000,
        sessions: 2,
        last_at: None,
        since: Some("2026-12-07T07:00:00.000Z".to_string()),
    };
    let next = settle(&stats, 2_000, 1_000).expect("有 since 时应清掉");
    assert_eq!(next.total_ms, 5000);
    assert_eq!(next.sessions, 2);
    assert_eq!(next.since, None);
    // 没有残留 since 就什么都不用写。
    assert!(settle(&UsageStats::default(), 0, 1_000).is_none());
}

#[test]
fn recovers_a_dangling_session() {
    let since = iso_from_ms(10_000);
    let stats = UsageStats {
        total_ms: 7,
        sessions: 1,
        last_at: None,
        since: Some(since),
    };
    let next = recover(&stats, 40_000).expect("应补账");
    assert_eq!(next.total_ms, 7 + 30_000);
    assert_eq!(next.sessions, 2);
    assert_eq!(next.since, None);
    assert!(
        recover(&UsageStats::default(), 40_000).is_none(),
        "没有 since 不该动总量"
    );
}

#[test]
fn garbage_since_is_dropped_without_credit() {
    let stats = UsageStats {
        total_ms: 10,
        sessions: 1,
        last_at: None,
        since: Some("not a timestamp".to_string()),
    };
    let next = recover(&stats, 40_000).expect("应清掉垃圾 since");
    assert_eq!(next.total_ms, 10);
    assert_eq!(next.sessions, 1);
    assert_eq!(next.since, None);
}

#[test]
fn mark_session_start_writes_the_legacy_timestamp_shape() {
    let stats = mark_session_start(&UsageStats::default(), 1_766_000_000_123);
    let since = stats.since.expect("应写入 since");
    assert!(since.ends_with('Z'), "应是 UTC: {since}");
    assert!(since.contains('.'), "应带毫秒: {since}");
    assert_eq!(ms_from_iso(&since), Some(1_766_000_000_123));
}

#[test]
fn reads_the_legacy_file_and_ignores_damage() {
    let path = temp_path("legacy");
    std::fs::write(
        &path,
        r#"{"totalMs": 9160437, "sessions": 43, "lastAt": "2026-12-07T07:00:33.588Z", "since": null}"#,
    )
    .unwrap();
    let stats = read(&path);
    assert_eq!(stats.total_ms, 9_160_437);
    assert_eq!(stats.sessions, 43);
    assert_eq!(stats.since, None);

    std::fs::write(&path, "{ broken").unwrap();
    assert_eq!(read(&path), UsageStats::default());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn settle_segment_persists_and_recovers_end_to_end() {
    let path = temp_path("segment");
    let start = 1_000_000;
    let first = settle_segment(&path, start, start + 2_000);
    assert_eq!(first.total_ms, 2_000);
    assert_eq!(first.sessions, 1);

    // 第二段接着累加，不会覆盖。
    let second = settle_segment(&path, start + 2_000, start + 5_000);
    assert_eq!(second.total_ms, 5_000);
    assert_eq!(second.sessions, 2);

    // 模拟被强杀：文件里留着 since，下次启动补账。
    let dangling = mark_session_start(&second, start + 5_000);
    xf_core::usage::write(&path, &dangling).unwrap();
    let recovered = recover_dangling(&path, start + 9_000);
    assert_eq!(recovered.total_ms, 9_000);
    assert_eq!(recovered.sessions, 3);
    assert_eq!(recovered.since, None);
    let _ = std::fs::remove_file(&path);
}
