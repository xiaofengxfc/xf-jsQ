//! 测速打分与选路兼容性：对照 test/latency.test.js 与 test/selector.test.js。
//!
//! `measureNode` / `measureAll` 依赖内核 API，属于 xf-mihomo 那一层，
//! 这里锁的是它们的判定内核：打分公式、连续失败确认、滞后防抖。

use xf_core::latency::{
    all_probes_failed, merge_probe_result, stats, AutoSelector, ProbeResult, ScoreBoard,
    BACKUP_TEST_URLS,
};

fn row(name: &str, score: f64, avg: Option<u32>) -> ScoreBoard {
    ScoreBoard {
        name: name.to_string(),
        score,
        avg,
    }
}

fn measured(name: &str, avg: u32) -> ProbeResult {
    ProbeResult {
        name: name.to_string(),
        avg: Some(avg),
        min: Some(avg),
        max: Some(avg),
        jitter: Some(0),
        loss: 0.0,
        score: f64::from(avg),
        errors: Vec::new(),
        ..ProbeResult::new(name)
    }
}

fn failed(name: &str, error: &str) -> ProbeResult {
    let mut result = ProbeResult::new(name);
    result.errors.push(error.to_string());
    result
}

#[test]
fn stats_only_trust_real_round_trips() {
    let result = stats(&[60, 60], 0, 2);
    assert_eq!(result.avg, Some(60));
    assert_eq!(result.min, Some(60));
    assert_eq!(result.loss, 0.0);
    assert_eq!(result.score, 60.0);
}

#[test]
fn all_samples_failing_is_unusable_not_a_guessed_value() {
    let result = stats(&[], 2, 2);
    assert_eq!(result.avg, None);
    assert_eq!(result.loss, 1.0);
    assert_eq!(result.score, f64::INFINITY);
}

#[test]
fn jitter_and_loss_feed_the_score() {
    // 60 → 100 → 80：抖动 = (40 + 20) / 2 = 30，总分 = 80 + 45 + 0 = 125。
    let result = stats(&[60, 100, 80], 0, 3);
    assert_eq!(result.avg, Some(80));
    assert_eq!(result.jitter, Some(30));
    assert_eq!(result.score, 125.0);

    // 4 个样本失败 1 个：loss = 0.25，总分 = 100 + 0 + 200 = 300。
    let lossy = stats(&[100, 100, 100, 100], 1, 4);
    assert_eq!(lossy.loss, 0.25);
    assert_eq!(lossy.score, 300.0);
}

#[test]
fn one_failed_round_keeps_the_last_usable_average() {
    let good = measured("a", 60);
    let once = merge_probe_result(Some(&good), &failed("a", "超时"), 2);
    assert_eq!(once.avg, Some(60), "上一轮还能用，这一轮没测通要先留着");
    assert_eq!(once.fail_streak, 1);
    assert_eq!(once.last_error.as_deref(), Some("超时"));

    let twice = merge_probe_result(Some(&once), &failed("a", "超时"), 2);
    assert_eq!(twice.avg, None, "连续两轮失败才翻成不可用");
    assert_eq!(twice.fail_streak, 2);

    // 测通了就清零连续失败次数，下次再失败还得重新数两轮。
    let recovered = merge_probe_result(Some(&twice), &measured("a", 70), 2);
    assert_eq!(recovered.avg, Some(70));
    assert_eq!(recovered.fail_streak, 0);
    assert_eq!(recovered.last_error, None);
}

#[test]
fn a_node_that_never_worked_is_marked_unusable_at_once() {
    let result = merge_probe_result(None, &failed("dead", "超时"), 2);
    assert_eq!(result.avg, None);
    assert_eq!(result.fail_streak, 1);
}

#[test]
fn a_fully_failed_round_means_the_probe_is_broken() {
    assert!(all_probes_failed(&[
        failed("a", "超时"),
        failed("b", "超时")
    ]));
    assert!(!all_probes_failed(&[
        failed("a", "超时"),
        measured("b", 80)
    ]));
    // 只测一个节点时无法区分"目标不可达"和"这个节点坏了"。
    assert!(!all_probes_failed(&[failed("a", "超时")]));
    assert!(!all_probes_failed(&[]));
}

#[test]
fn selector_starts_on_the_fastest_node() {
    let mut selector = AutoSelector::new(20.0, 2);
    let decision = selector.update(&[row("A", 80.0, Some(80)), row("B", 40.0, Some(40))]);
    assert!(decision.changed);
    assert_eq!(decision.name.as_deref(), Some("B"));
    assert_eq!(decision.reason, "initial");
}

#[test]
fn a_small_lead_does_not_trigger_a_switch() {
    let mut selector = AutoSelector::new(20.0, 2);
    selector.update(&[row("A", 80.0, Some(80)), row("B", 40.0, Some(40))]);
    let decision = selector.update(&[row("A", 80.0, Some(80)), row("B", 70.0, Some(70))]);
    assert!(!decision.changed);
}

#[test]
fn a_big_lead_needs_two_rounds_of_confirmation() {
    let mut selector = AutoSelector::new(20.0, 2);
    selector.update(&[row("A", 100.0, Some(100)), row("B", 200.0, Some(200))]);
    let first = selector.update(&[row("A", 200.0, Some(200)), row("B", 120.0, Some(120))]);
    assert!(!first.changed);
    assert_eq!(first.reason, "pending");
    let second = selector.update(&[row("A", 200.0, Some(200)), row("B", 120.0, Some(120))]);
    assert!(second.changed);
    assert_eq!(second.name.as_deref(), Some("B"));
    assert_eq!(second.from.as_deref(), Some("A"));
}

#[test]
fn a_dead_current_node_switches_immediately() {
    let mut selector = AutoSelector::new(20.0, 1);
    selector.update(&[row("A", 40.0, Some(40)), row("B", 80.0, Some(80))]);
    let decision = selector.update(&[row("A", f64::INFINITY, None), row("B", 60.0, Some(60))]);
    assert!(decision.changed);
    assert_eq!(decision.name.as_deref(), Some("B"));
}

#[test]
fn no_usable_node_keeps_the_decision_idle() {
    let mut selector = AutoSelector::new(20.0, 2);
    let decision = selector.update(&[row("A", f64::INFINITY, None)]);
    assert!(!decision.changed);
    assert_eq!(decision.reason, "no-data");
    assert_eq!(selector.current(), None);
}

#[test]
fn selection_ignores_entry_handshake_time() {
    // 两个节点真实往返分高低时只看 score；入口远近不参与（结构里根本没有这个字段）。
    let mut selector = AutoSelector::new(10.0, 1);
    let decision = selector.update(&[
        row("近入口但走不通", 300.0, Some(300)),
        row("远入口但线路好", 80.0, Some(80)),
    ]);
    assert!(decision.changed);
    assert_eq!(decision.name.as_deref(), Some("远入口但线路好"));
}

#[test]
fn backup_targets_are_generate_204_and_differ_from_the_primary() {
    assert!(!BACKUP_TEST_URLS.is_empty());
    for url in BACKUP_TEST_URLS {
        assert!(url.ends_with("/generate_204"), "不是 generate_204: {url}");
    }
    assert!(!BACKUP_TEST_URLS.contains(&"https://www.gstatic.com/generate_204"));
}
