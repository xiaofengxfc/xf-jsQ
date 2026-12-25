//! 连接自愈与测速调度的兼容性：对照 test/stability.test.js、test/schedule.test.js、
//! test/availability.test.js 里的判定部分。

use xf_core::latency::BACKUP_TEST_URLS;
use xf_core::session::{
    auto_round_plan, core_exit_action, decisive_lead, fastest_node, full_test_not_before,
    has_alternative_node, health_gap_is_wake, is_data_plane_error, merge_latency,
    merge_probe_failure, network_busy, pick_recovery_node, pick_switch_target, plan_line_recovery,
    probe_urls, should_run_full_test, switch_waits_for_idle, test_order, worth_switching,
    AutoRound, CoreExitAction, DataErrorWatch, DeadNodes, HealthCounter, LineRecovery, NodeLatency,
    RecoverAction, RecoverReason, RecoveryState, SwitchGuard, SwitchHold, DATA_ERROR_LIMIT,
    DATA_ERROR_WINDOW_MS, FULL_TEST_FLOOR_MS, NETWORK_BUSY_BYTES_PER_SEC, SWITCH_BACKOFF_MS,
    SWITCH_COOLDOWN_MS,
};

const MINUTE: i64 = 60_000;

fn latency(name: &str, avg: Option<f64>) -> NodeLatency {
    match avg {
        Some(value) => NodeLatency::sample(name, value),
        None => NodeLatency::unmeasured(name),
    }
}

#[test]
fn full_test_runs_on_its_interval_not_on_every_tick() {
    assert!(
        should_run_full_test(10 * MINUTE, 0, 5 * MINUTE, 0),
        "超过间隔要做一次全量"
    );
    assert!(
        !should_run_full_test(10 * MINUTE, 9 * MINUTE, 5 * MINUTE, 0),
        "刚测过就不该再全量"
    );
    assert!(should_run_full_test(15 * MINUTE, 0, 5 * MINUTE, 0));
}

#[test]
fn full_test_interval_has_a_floor() {
    assert!(!should_run_full_test(30_000, 0, 1_000, 0));
    assert!(should_run_full_test(61_000, 0, 1_000, 0));
    assert_eq!(FULL_TEST_FLOOR_MS, 60_000);
}

#[test]
fn a_fresh_connection_gets_a_quiet_window() {
    let connected_at = 100 * MINUTE;
    let not_before = full_test_not_before(connected_at);
    assert!(!should_run_full_test(
        connected_at + 20_000,
        0,
        5 * MINUTE,
        not_before
    ));
    // 静默期过了该扫还是要扫，不能因为加了静默期就再也不测。
    assert!(should_run_full_test(
        connected_at + 2 * MINUTE,
        0,
        5 * MINUTE,
        not_before
    ));
}

#[test]
fn auto_round_yields_to_traffic_on_the_proxy() {
    // 有流量在跑时连当前线路都不探：跳过这一轮，等下一轮。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, 0, true),
        AutoRound::Skip
    );
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, 0, false),
        AutoRound::FullTest
    );
    // 静默期内只探当前线路。
    let not_before = 60 * MINUTE + MINUTE;
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, not_before, false),
        AutoRound::ProbeCurrent
    );
}

#[test]
fn a_quiet_proxy_gets_a_full_test_instead_of_a_light_probe() {
    // 静默期过了、也没有大流量：该做全量测速，而不是一直停留在轻量探测。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, 0, false),
        AutoRound::FullTest
    );
    // 还没到一个完整间隔：只探当前线路。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 59 * MINUTE, 5 * MINUTE, 0, false),
        AutoRound::ProbeCurrent
    );
}

#[test]
fn traffic_rate_decides_whether_the_proxy_is_busy() {
    // 10 毫秒里 1MB：明显在下载。
    assert!(network_busy(1024 * 1024, 10, NETWORK_BUSY_BYTES_PER_SEC));
    // 默认 700ms 窗口里只有 4KB：约 5.8KB/s，空闲。
    assert!(!network_busy(4096, 700, NETWORK_BUSY_BYTES_PER_SEC));
    // 窗口为 0 时不判忙，避免除零。
    assert!(!network_busy(1024 * 1024, 0, NETWORK_BUSY_BYTES_PER_SEC));
}

#[test]
fn auto_switch_waits_while_the_user_is_downloading() {
    // 正在下载/看视频：自动换线先等着，等流量停了再换。
    assert!(switch_waits_for_idle(1024 * 1024, 10));
    // 空闲：可以正常评估换线。
    assert!(!switch_waits_for_idle(4096, 700));
    // 采样窗口为 0（刚连上还没采样）：按空闲处理。
    assert!(!switch_waits_for_idle(1024 * 1024, 0));
}

#[test]
fn a_long_heartbeat_gap_means_the_system_slept() {
    assert!(health_gap_is_wake(65_000));
    assert!(!health_gap_is_wake(10_000));
}

#[test]
fn three_health_failures_trigger_a_recovery() {
    let mut counter = HealthCounter::default();
    assert!(!counter.record());
    assert!(!counter.record());
    assert!(counter.record(), "第三次才重建连接");
    assert_eq!(counter.failures, 0, "计数清零，恢复后从 0 重新累计");
}

#[test]
fn recovery_gives_up_after_five_attempts_in_the_window() {
    let mut state = RecoveryState {
        count: 5,
        last_at: 1_000,
        in_progress: false,
    };
    assert_eq!(
        state.enter(RecoverReason::Heartbeat, 2_000),
        RecoverAction::GiveUp
    );
}

#[test]
fn recovery_budget_refills_after_ten_quiet_minutes() {
    let mut state = RecoveryState {
        count: 5,
        last_at: 0,
        in_progress: false,
    };
    // 十分钟没再恢复过：额度重新计算，不该直接放弃。
    match state.enter(RecoverReason::Heartbeat, 11 * MINUTE) {
        RecoverAction::Reconnect { .. } => {}
        other => panic!("应重建连接，实际 {other:?}"),
    }
    assert_eq!(state.count, 1);
}

#[test]
fn a_stable_connection_returns_the_budget() {
    let now = 100 * MINUTE;
    let mut state = RecoveryState {
        count: 4,
        last_at: now - 3 * MINUTE,
        in_progress: false,
    };
    state.settle_stable(now);
    assert_eq!(state.count, 0, "稳定跑过两分钟把额度还回去");

    // 刚恢复没多久就不要再还，否则频繁重建会变成无限重连。
    let mut fresh = RecoveryState {
        count: 4,
        last_at: now - 5_000,
        in_progress: false,
    };
    fresh.settle_stable(now);
    assert_eq!(fresh.count, 4);
}

#[test]
fn a_recovery_in_progress_is_not_started_twice() {
    let mut state = RecoveryState::default();
    assert!(matches!(
        state.enter(RecoverReason::CoreExit, 1_000),
        RecoverAction::Reconnect { .. }
    ));
    assert_eq!(
        state.enter(RecoverReason::CoreExit, 1_500),
        RecoverAction::Busy
    );
    state.finish();
    assert!(matches!(
        state.enter(RecoverReason::CoreExit, 2_000),
        RecoverAction::Reconnect { .. }
    ));
}

#[test]
fn a_line_failure_picks_a_different_node() {
    let mut state = RecoveryState::default();
    match state.enter(RecoverReason::Line, 1_000) {
        RecoverAction::Reconnect { pick_new_node, .. } => assert!(pick_new_node),
        other => panic!("应重建连接，实际 {other:?}"),
    }
    let mut state = RecoveryState::default();
    match state.enter(RecoverReason::CoreExit, 1_000) {
        RecoverAction::Reconnect { pick_new_node, .. } => assert!(!pick_new_node),
        other => panic!("应重建连接，实际 {other:?}"),
    }
}

#[test]
fn switching_picks_the_fastest_healthy_alternative() {
    let nodes = vec![latency("A", Some(120.0)), latency("B", Some(80.0))];
    let dead = DeadNodes::default();
    assert_eq!(
        pick_switch_target(Some("A"), &nodes, &dead, 0),
        Some("B".to_string())
    );
}

#[test]
fn no_healthy_alternative_means_no_switch() {
    let nodes = vec![latency("A", Some(120.0))];
    let dead = DeadNodes::default();
    assert_eq!(pick_switch_target(Some("A"), &nodes, &dead, 0), None);

    // 失效节点不参与换线。
    let nodes = vec![latency("A", Some(120.0)), latency("B", Some(80.0))];
    let mut dead = DeadNodes::default();
    dead.mark("B", 0);
    assert_eq!(pick_switch_target(Some("A"), &nodes, &dead, 0), None);
}

/// 一轮没测通不能当线路死了：先把上一轮的数据留着（界面照它显示延迟），
/// 但分数作废，让它不参与排序；连续两轮都没通才真的标成不可用。
#[test]
fn a_single_failed_round_keeps_the_line_but_disqualifies_it() {
    let good = NodeLatency::sample("A", 80.0);
    let once = merge_probe_failure(Some(&good), "A");
    assert_eq!(once.avg, Some(80.0), "一次没测通先留着上一轮延迟给界面");
    assert!(
        !once.score.is_finite(),
        "分数要作废，不能带着旧分数被选路挑中"
    );
    assert_eq!(once.fail_streak, 1);

    let twice = merge_probe_failure(Some(&once), "A");
    assert_eq!(twice.avg, None, "连续两轮都没通才判不可用");
    assert_eq!(twice.fail_streak, 2);

    // 从没测通过、又没测通的节点：没有旧数据可留，照实标成不可用。
    let never = merge_probe_failure(None, "B");
    assert_eq!(never.avg, None);
}

/// 刚没测通的线路不能当选"最快"，恢复一次就重新回到候选里。
#[test]
fn a_line_that_just_failed_is_not_a_candidate() {
    let failed = merge_probe_failure(Some(&NodeLatency::sample("A", 40.0)), "A");
    let healthy = NodeLatency::sample("B", 120.0);
    let nodes = vec![failed, healthy.clone()];
    assert_eq!(fastest_node(&nodes), Some("B".to_string()));

    let recovered = merge_latency(Some(&nodes[0]), "A", 45.0);
    assert_eq!(recovered.fail_streak, 0, "测通一次就把连续失败清零");
    let nodes = vec![recovered, healthy];
    assert_eq!(
        fastest_node(&nodes),
        Some("A".to_string()),
        "恢复之后 A 比 B 快，应该重新排到最前"
    );
}

#[test]
fn core_exits_are_rate_limited() {
    let mut restarts: Vec<i64> = Vec::new();
    for _ in 0..5 {
        assert_eq!(
            core_exit_action(&mut restarts, 1_000),
            CoreExitAction::Restart
        );
    }
    assert_eq!(core_exit_action(&mut restarts, 1_000), CoreExitAction::Stop);
    assert_eq!(restarts.len(), 5, "停止重启时不再记一次");

    // 十分钟前的记录不算数，又能重新开始。
    let mut old: Vec<i64> = (0..5).map(|index| -20 * MINUTE + index).collect();
    assert_eq!(core_exit_action(&mut old, MINUTE), CoreExitAction::Restart);
    assert_eq!(old.len(), 1, "窗口外的旧记录会被清掉");
}

#[test]
fn dead_nodes_fade_out_after_ten_minutes() {
    let mut dead = DeadNodes::default();
    dead.mark("A", 0);
    assert!(dead.is_dead("A", 5 * MINUTE));
    dead.mark("B", 11 * MINUTE);
    assert!(!dead.is_dead("A", 11 * MINUTE), "十分钟前的失效记录该淡出");
    assert!(dead.is_dead("B", 11 * MINUTE));
    assert_eq!(dead.len(), 1);
}

#[test]
fn recovery_prefers_nodes_that_have_not_failed() {
    let nodes = vec!["A".to_string(), "B".to_string()];
    let mut dead = DeadNodes::default();
    dead.mark("A", 0);
    assert_eq!(
        pick_recovery_node(&nodes, Some("A"), &dead, 0),
        Some("B".to_string())
    );
    // 全表都失效时不能返回空，否则恢复会退化成"随便连一个"。
    dead.mark("B", 0);
    assert!(pick_recovery_node(&nodes, Some("A"), &dead, 0).is_some());
}

#[test]
fn a_single_node_subscription_has_no_alternative_to_switch_to() {
    let single = vec!["only".to_string()];
    assert!(!has_alternative_node(&single, Some("only")));
    assert_eq!(
        plan_line_recovery(&single, Some("only")),
        LineRecovery::RebuildSameNode,
        "单节点没有备选：换线不可能成功，只能按原节点重建"
    );

    let multiple = vec!["A".to_string(), "B".to_string()];
    assert!(has_alternative_node(&multiple, Some("A")));
    assert_eq!(
        plan_line_recovery(&multiple, Some("A")),
        LineRecovery::SwitchNode
    );
    // 当前线路已经不在表里（订阅换过）时，表里任意一条都算备选。
    assert!(has_alternative_node(&multiple, Some("gone")));
    assert!(!has_alternative_node(&[], None));
}

#[test]
fn probe_tries_the_primary_target_first() {
    let urls = probe_urls("https://primary.example/generate_204", &BACKUP_TEST_URLS);
    assert_eq!(urls[0], "https://primary.example/generate_204");
    assert_eq!(urls.len(), 3, "主目标 + 两个备选");
    assert!(urls[1].ends_with("/generate_204"));
    // 主目标本来就等于某个备选时不重复。
    let deduped = probe_urls(BACKUP_TEST_URLS[0], &BACKUP_TEST_URLS);
    assert_eq!(deduped.len(), BACKUP_TEST_URLS.len());
}

#[test]
fn test_order_puts_known_fast_lines_in_the_first_batch() {
    // 订阅原序是随机的，上次测出来的快线路排在后面。
    let names: Vec<String> = ["香港 01", "日本 02", "美国 03", "新加坡 04"]
        .iter()
        .map(|name| name.to_string())
        .collect();
    let latencies = vec![
        latency("美国 03", Some(280.0)),
        latency("新加坡 04", Some(60.0)),
        latency("香港 01", Some(140.0)),
    ];
    let (ordered, first) = test_order(&names, &latencies, 2);
    assert_eq!(
        ordered,
        vec![
            "新加坡 04".to_string(),
            "香港 01".to_string(),
            "美国 03".to_string(),
            "日本 02".to_string()
        ],
        "已知延迟的升序在前，没测过的按原序排最后"
    );
    assert_eq!(first, 2, "首批就是已知最快的两条");
    // 队列本身不能漏节点：整轮仍然要把全部节点测完。
    assert_eq!(ordered.len(), names.len());
}

#[test]
fn test_order_keeps_subscription_order_when_nothing_is_measured() {
    let names: Vec<String> = ["A", "B", "C"]
        .iter()
        .map(|name| name.to_string())
        .collect();
    let (ordered, first) = test_order(&names, &[], 10);
    assert_eq!(ordered, names, "一条都没测过时不该打乱订阅顺序");
    assert_eq!(first, 3, "首批条数不超过节点总数");
}

#[test]
fn a_marginally_faster_line_is_not_worth_switching() {
    // 首批最快 90ms，全表最快 88ms：不值得为 2ms 把连接重置一遍。
    assert!(!worth_switching(Some(90.0), 88.0));
    // 快 20% 但只快 15ms（80 → 65）同样不换：延迟低的线路上 15ms 的抖动很常见。
    assert!(!worth_switching(Some(80.0), 65.0));
    // 明显更快（200 → 90）才换。
    assert!(worth_switching(Some(200.0), 90.0));
    // 还没选中过线路时直接选最快。
    assert!(worth_switching(None, 500.0));
}

// ---------------------------------------------------------------- 自动换线稳定策略

#[test]
fn a_clearly_faster_line_needs_a_second_round_before_it_steals_the_line() {
    let mut guard = SwitchGuard::default();
    // 第一轮测速发现快得多：先记下来，不换（一轮的输赢常常只是抖动）。
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 60.0), MINUTE, 1),
        Err(SwitchHold::Unconfirmed)
    );
    // 同一轮测速里的多批选路（首批/补测/收尾）仍是同一个轮次，不算第二轮。
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 60.0), MINUTE + 1, 1),
        Err(SwitchHold::Unconfirmed)
    );
    // 换一个探测轮次确认：这才允许换线，不用等固定的时间间隔。
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 60.0), MINUTE + 8_000, 2),
        Ok(())
    );
}

#[test]
fn the_confirmation_survives_the_fastest_line_changing_its_name() {
    // 两条候选只差几毫秒、每隔一轮轮流当第一（订阅里同机场的节点非常常见）：
    // 确认的是"当前线路被明显更快的线路压过"，不能因为候选改名就从头再数，
    // 否则永远凑不满两轮，自动选路一次也不会换到更快的线路上。
    let mut guard = SwitchGuard::default();
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 62.0), MINUTE, 1),
        Err(SwitchHold::Unconfirmed)
    );
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("C", 60.0), MINUTE + 8_000, 2),
        Ok(()),
        "最快的那条换了个名字，但当前线路确实一直输，该换就换"
    );
}

#[test]
fn a_switch_resets_the_confirmation_and_starts_a_cooldown() {
    let mut guard = SwitchGuard::default();
    let start = MINUTE;
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 60.0), start, 1),
        Err(SwitchHold::Unconfirmed)
    );
    let confirm_at = start + 8_000;
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 60.0), confirm_at, 2),
        Ok(())
    );
    guard.record_switch(Some("A"), confirm_at);
    // 刚换到 B，又出现一条明显更快的 C：冷却期内不换，先把连接跑稳。
    assert_eq!(
        guard.decide(Some(("B", Some(200.0))), ("C", 60.0), confirm_at + 1_000, 3),
        Err(SwitchHold::Unconfirmed),
        "换线后候选要重新确认"
    );
    assert_eq!(
        guard.decide(Some(("B", Some(200.0))), ("C", 60.0), confirm_at + 2_000, 4),
        Err(SwitchHold::CoolingDown),
        "冷却期内即便确认了也不换"
    );
    assert_eq!(
        guard.decide(
            Some(("B", Some(200.0))),
            ("C", 60.0),
            confirm_at + SWITCH_COOLDOWN_MS,
            5
        ),
        Ok(()),
        "冷却结束后才允许再换"
    );
}

#[test]
fn bouncing_back_to_a_line_we_just_left_needs_a_bigger_gain() {
    let mut guard = SwitchGuard::default();
    guard.record_switch(Some("B"), MINUTE);
    // 当前 100ms、候选 B 75ms：平时（快 25ms、快 25%）够门槛。
    assert_eq!(
        guard.decide(Some(("A", Some(100.0))), ("B", 75.0), MINUTE + 1000, 1),
        Err(SwitchHold::NotWorth),
        "刚被换走的线路十分钟内回头要 1.5 倍门槛"
    );
    // 十分钟后这条记录淡出，普通门槛重新生效。
    assert_eq!(
        guard.decide(
            Some(("A", Some(100.0))),
            ("B", 75.0),
            MINUTE + SWITCH_BACKOFF_MS + 1,
            1
        ),
        Err(SwitchHold::Unconfirmed)
    );
}

#[test]
fn a_dead_current_line_may_be_rescued_without_waiting_for_the_cooldown() {
    let mut guard = SwitchGuard::default();
    guard.record_switch(Some("A"), MINUTE);
    // 刚换到的线路没有测出延迟：这是"救"，不是"优化"，冷却不该把人困在死线路上。
    assert_eq!(
        guard.decide(Some(("B", None)), ("C", 80.0), MINUTE + 1000, 1),
        Ok(())
    );
    // 连当前线路是谁都不知道时同样直接采用实测最快的。
    assert_eq!(guard.decide(None, ("C", 80.0), MINUTE + 1000, 1), Ok(()));
}

#[test]
fn a_new_connection_forgets_the_previous_cooldown() {
    let mut guard = SwitchGuard::default();
    guard.record_switch(Some("A"), MINUTE);
    guard.reset();
    // 新连接：候选照样要重新确认，但不会再被上一条连接的冷却挡住。
    let first = 30_000;
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 60.0), first, 1),
        Err(SwitchHold::Unconfirmed),
        "新连接拿到的是确认计数，没有冷却"
    );
    assert_eq!(
        guard.decide(Some(("A", Some(200.0))), ("B", 60.0), first + 8_000, 2),
        Ok(()),
        "确认够了就该切，不能被一次并不存在的冷却拦下"
    );
}

#[test]
fn a_decisive_lead_asks_for_an_early_confirmation_probe() {
    // 200 → 60ms：快 140ms、快 70%，值得马上补一次确认探测。
    assert!(decisive_lead(Some(200.0), 60.0));
    // 100 → 75ms：快 25ms、快 25%，够换线门槛但还不够"明显"，按正常轮次确认。
    assert!(!decisive_lead(Some(100.0), 75.0));
    // 没有当前线路/没有可用对照时不抢跑。
    assert!(!decisive_lead(None, 60.0));
}

// ---------------------------------------------------------------- 数据面故障

#[test]
fn data_plane_errors_only_count_game_outbound_failures() {
    assert!(is_data_plane_error(
        "[warning] [TCP] dial GAME (match Match/) 127.0.0.1:1 --> x:443 error: too many open streams"
    ));
    assert!(is_data_plane_error(
        "[warning] [TCP] dial GAME mihomo --> 1.1.1.1:443 error: context deadline exceeded"
    ));
    // 直连失败是本地网络/目标站点自己的问题，不能拿来判节点不可用。
    assert!(!is_data_plane_error(
        "[warning] [TCP] dial DIRECT (match DomainSuffix/cn) 127.0.0.1:1 --> x:80 error: i/o timeout"
    ));
    // 普通信息行不算。
    assert!(!is_data_plane_error("[info] [TCP] x using GAME[香港 01]"));
}

#[test]
fn a_burst_of_data_plane_errors_warns_once_with_the_real_reason() {
    let mut watch = DataErrorWatch::default();
    let line = "[warning] [TCP] dial GAME (match Match/) 127.0.0.1:1 --> x:443 error: too many open streams";
    for index in 0..DATA_ERROR_LIMIT - 1 {
        assert!(
            watch.record(1_000 + index as i64, line).is_none(),
            "还没到阈值不该报故障"
        );
    }
    assert_eq!(watch.count(), DATA_ERROR_LIMIT - 1);
    let burst = watch
        .record(1_000 + DATA_ERROR_LIMIT as i64, line)
        .expect("达到阈值应报故障");
    assert_eq!(burst.count, DATA_ERROR_LIMIT);
    assert!(
        burst.sample.contains("too many open streams"),
        "{}",
        burst.sample
    );
    // 报过一次后窗口清空：同一批错误不会连续触发换线。
    assert_eq!(watch.count(), 0);
}

#[test]
fn stale_data_plane_errors_age_out_of_the_window() {
    let mut watch = DataErrorWatch::default();
    let line = "[warning] [TCP] dial GAME (match Match/) 127.0.0.1:1 --> x:443 error: i/o timeout";
    for index in 0..DATA_ERROR_LIMIT - 1 {
        assert!(watch.record(1_000, line).is_none());
        let _ = index;
    }
    // 隔了超过窗口时间再来一条：旧记录已经淡出，不该凑成一次故障。
    assert!(watch
        .record(1_000 + DATA_ERROR_WINDOW_MS + 1, line)
        .is_none());
    assert_eq!(watch.count(), 1);
}

#[test]
fn rescue_switch_skips_lines_whose_score_was_invalidated() {
    let mut dead = DeadNodes::default();
    let mut broken = latency("香港 01", Some(50.0));
    broken.score = f64::INFINITY;
    let nodes = vec![broken, latency("日本 02", Some(80.0))];
    assert_eq!(
        pick_switch_target(Some("美国 03"), &nodes, &dead, 0),
        Some("日本 02".to_string()),
        "分数作废说明这一轮没测通，不能当作救援目标"
    );
    dead.mark("日本 02", 0);
    assert_eq!(
        pick_switch_target(Some("美国 03"), &nodes, &dead, 0),
        None,
        "剩下的候选分数无效时宁可不动，交给上层整体重建"
    );
}
