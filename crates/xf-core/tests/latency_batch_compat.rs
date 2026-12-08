//! 测速统计与后台批次：对照 test/latency.test.js、test/schedule.test.js 里的判定部分。
//!
//! 两条都是"少测、测得更准"：单次探测并入统计（不整条覆盖），后台一轮只测一批候选。

use xf_core::session::{
    merge_latency, pick_switch_target, plan_test_batch, score_of, DeadNodes, NodeLatency,
};

fn names(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("n{index}")).collect()
}

#[test]
fn a_single_probe_is_merged_into_the_history() {
    let first = merge_latency(None, "a", 100.0);
    assert_eq!(first.avg, Some(100.0));
    assert_eq!(first.score, 100.0);
    assert_eq!(first.samples, 1);

    let second = merge_latency(Some(&first), "a", 200.0);
    // 新样本权重 0.4：100*0.6 + 200*0.4。
    assert_eq!(second.avg, Some(140.0));
    assert!(second.jitter > 0.0, "两次差 100ms，抖动要留下来");
    assert!(second.score > second.avg.unwrap_or(0.0), "抖动要计入综合分");
    assert_eq!(second.samples, 2);
}

#[test]
fn a_three_fold_jump_restarts_the_stats() {
    // 300 → 50 是线路换了状态，不是抖动：还按 0.4 加权要好几轮才追得上，
    // 换线判断就会迟到好几分钟。
    let stale = NodeLatency::sample("a", 300.0);
    let fresh = merge_latency(Some(&stale), "a", 50.0);
    assert_eq!(fresh.avg, Some(50.0));
    assert_eq!(fresh.score, 50.0);
    assert_eq!(fresh.jitter, 0.0);
}

#[test]
fn one_good_sample_does_not_wipe_the_loss_penalty() {
    let mut flaky = NodeLatency::sample("a", 100.0);
    flaky.loss = 0.5;
    flaky.score = score_of(100.0, 0.0, 0.5);
    let after = merge_latency(Some(&flaky), "a", 100.0);
    assert_eq!(after.loss, 0.3, "成功一次只按同一系数衰减");
    assert!(after.loss > 0.0, "一次成功不代表一直稳");
}

#[test]
fn jitter_uses_consecutive_samples_and_converges() {
    let mut record = merge_latency(None, "a", 200.0);
    record = merge_latency(Some(&record), "a", 100.0);
    let jumped = record.jitter;
    assert!(jumped > 0.0, "200 → 100 这一次要记成抖动");
    record = merge_latency(Some(&record), "a", 100.0);
    let settled = record.jitter;
    record = merge_latency(Some(&record), "a", 100.0);
    assert!(
        settled < jumped && record.jitter < settled,
        "样本稳定后抖动要收敛"
    );
    assert!(
        record.avg.unwrap_or_default() > 100.0 && record.avg.unwrap_or_default() < 160.0,
        "均值朝新水平逼近，不是一步到位"
    );
}

#[test]
fn the_batch_keeps_its_size_and_leads_with_the_current_line() {
    let all = names(100);
    let latencies: Vec<NodeLatency> = (0..90)
        .map(|index| NodeLatency::sample(format!("n{index}"), 60.0 + index as f64))
        .collect();
    let (batch, _cursor) = plan_test_batch(&all, &latencies, Some("n50"), 20, 0);
    assert_eq!(batch.len(), 20);
    assert_eq!(batch[0], "n50", "当前线路最先测");
    for name in &all[90..] {
        assert!(batch.contains(name), "没测过的节点优先: {name}");
    }
}

#[test]
fn a_small_table_is_tested_whole() {
    let all = names(3);
    let (batch, cursor) = plan_test_batch(&all, &[], Some("n0"), 40, 0);
    assert_eq!(batch, all);
    assert_eq!(cursor, 0);
}

#[test]
fn the_batch_cursor_eventually_covers_every_node() {
    let all = names(100);
    let latencies: Vec<NodeLatency> = all
        .iter()
        .map(|name| NodeLatency::sample(name.clone(), 60.0))
        .collect();
    let mut cursor = 0;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..40 {
        let (batch, next) = plan_test_batch(&all, &latencies, Some("n0"), 10, cursor);
        cursor = next;
        seen.extend(batch);
    }
    assert_eq!(seen.len(), 100, "轮转要把整张表都覆盖到");
}

#[test]
fn a_jittery_line_does_not_beat_a_steadier_but_slower_one() {
    // 100ms 但抖动 40ms（综合分 160）对上 120ms 但很稳（120）：游戏里后者更好用。
    let mut jittery = NodeLatency::sample("A", 100.0);
    jittery.jitter = 40.0;
    jittery.score = score_of(100.0, 40.0, 0.0);
    let steady = NodeLatency::sample("B", 120.0);
    let dead = DeadNodes::default();
    assert_eq!(
        pick_switch_target(None, &[jittery, steady], None, &dead, 0).as_deref(),
        Some("B")
    );
}
