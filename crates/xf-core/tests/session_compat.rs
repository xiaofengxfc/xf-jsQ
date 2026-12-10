//! 连接自愈与测速调度的兼容性：对照 test/stability.test.js、test/schedule.test.js、
//! test/availability.test.js 里的判定部分。

use xf_core::latency::BACKUP_TEST_URLS;
use xf_core::session::{
    auto_round_plan, core_exit_action, fastest_node, full_test_not_before, game_line_unusable,
    health_gap_is_wake, merge_latency, merge_probe_failure, network_busy, pick_recovery_node,
    pick_switch_target, probe_urls, should_abort_test_round, should_run_full_test, test_order,
    worth_switching, AutoRound, CoreExitAction, DeadNodes, GameTraffic, GameWindow, HealthCounter,
    NodeLatency, RecoverAction, RecoverReason, RecoveryState, SwitchGuard, SwitchHold,
    FULL_TEST_FLOOR_MS, GAME_ACTIVE_BYTES_PER_SEC, NETWORK_BUSY_BYTES_PER_SEC, SWITCH_BACKOFF_MS,
    SWITCH_CONFIRM_GAP_MS, SWITCH_COOLDOWN_MS,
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
    let base = (10 * MINUTE, 0_i64, 5 * MINUTE, false);
    assert!(
        should_run_full_test(base.0, base.1, base.2, base.3, 0),
        "超过间隔要做一次全量"
    );
    assert!(
        !should_run_full_test(10 * MINUTE, 9 * MINUTE, 5 * MINUTE, false, 0),
        "刚测过就不该再全量"
    );
    assert!(should_run_full_test(15 * MINUTE, 0, 5 * MINUTE, false, 0));
}

#[test]
fn full_test_is_suspended_while_a_game_runs() {
    assert!(!should_run_full_test(60 * MINUTE, 0, 5 * MINUTE, true, 0));
}

#[test]
fn a_running_game_gets_a_small_batch_instead_of_nothing() {
    // 游戏里不做全量，但也不能一直不测：否则自动选路拿着几十分钟前的数据，
    // "游戏期间也能自动选择"等于没做。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, true, 0, false),
        AutoRound::GameBatch
    );
    // 刚测过（还没到一个间隔）：只探当前线路。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 59 * MINUTE, 5 * MINUTE, true, 0, false),
        AutoRound::ProbeCurrent
    );
    // 静默期内同样只探当前线路，别一开游戏就扫节点。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, true, 61 * MINUTE, false),
        AutoRound::ProbeCurrent
    );
    // 代理上有大流量（游戏更新/下载）时整轮跳过。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, true, 0, true),
        AutoRound::Skip
    );
}

#[test]
fn a_running_background_test_yields_when_the_game_starts() {
    // 后台轮次跑到一半用户开了游戏：剩下的批次让路，别和游戏抢带宽。
    assert!(should_abort_test_round(true, true));
    assert!(!should_abort_test_round(true, false), "没游戏时照常测完");
    // 用户自己点的测速是他明确要的，不打断。
    assert!(!should_abort_test_round(false, true));
}

#[test]
fn full_test_interval_has_a_floor() {
    assert!(!should_run_full_test(30_000, 0, 1_000, false, 0));
    assert!(should_run_full_test(61_000, 0, 1_000, false, 0));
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
        false,
        not_before
    ));
    // 静默期过了该扫还是要扫，不能因为加了静默期就再也不测。
    assert!(should_run_full_test(
        connected_at + 2 * MINUTE,
        0,
        5 * MINUTE,
        false,
        not_before
    ));
}

#[test]
fn auto_round_yields_to_traffic_on_the_proxy() {
    // 有流量在跑时连当前线路都不探：跳过这一轮，等下一轮。
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, false, 0, true),
        AutoRound::Skip
    );
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, false, 0, false),
        AutoRound::FullTest
    );
    // 静默期内只探当前线路。
    let not_before = 60 * MINUTE + MINUTE;
    assert_eq!(
        auto_round_plan(60 * MINUTE, 0, 5 * MINUTE, false, not_before, false),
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
        pick_switch_target(Some("A"), &nodes, None, &dead, 0),
        Some("B".to_string())
    );
}

#[test]
fn no_healthy_alternative_means_no_switch() {
    let nodes = vec![latency("A", Some(120.0))];
    let dead = DeadNodes::default();
    assert_eq!(pick_switch_target(Some("A"), &nodes, None, &dead, 0), None);

    // 失效节点不参与换线。
    let nodes = vec![latency("A", Some(120.0)), latency("B", Some(80.0))];
    let mut dead = DeadNodes::default();
    dead.mark("B", 0);
    assert_eq!(pick_switch_target(Some("A"), &nodes, None, &dead, 0), None);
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
    assert_eq!(fastest_node(&nodes, None), Some("B".to_string()));

    let recovered = merge_latency(Some(&nodes[0]), "A", 45.0);
    assert_eq!(recovered.fail_streak, 0, "测通一次就把连续失败清零");
    let nodes = vec![recovered, healthy];
    assert_eq!(
        fastest_node(&nodes, None),
        Some("A".to_string()),
        "恢复之后 A 比 B 快，应该重新排到最前"
    );
}

#[test]
fn switching_stays_inside_the_region_pool() {
    let nodes = vec![
        latency("香港 01", Some(90.0)),
        latency("美国 01", Some(30.0)),
    ];
    let pool = vec!["香港 01".to_string()];
    let dead = DeadNodes::default();
    assert_eq!(
        pick_switch_target(Some("东京 01"), &nodes, Some(&pool), &dead, 0),
        Some("香港 01".to_string())
    );
    assert_eq!(
        fastest_node(&nodes, Some(&pool)),
        Some("香港 01".to_string())
    );
    assert_eq!(fastest_node(&nodes, None), Some("美国 01".to_string()));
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
        pick_recovery_node(&nodes, Some("A"), None, &dead, 0),
        Some("B".to_string())
    );
    // 全表都失效时不能返回空，否则恢复会退化成"随便连一个"。
    dead.mark("B", 0);
    assert!(pick_recovery_node(&nodes, Some("A"), None, &dead, 0).is_some());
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
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 60.0),
            GameWindow::Idle,
            MINUTE
        ),
        Err(SwitchHold::Unconfirmed)
    );
    // 还没隔开确认间隔（同一轮测速里的首批/补测/收尾）：仍然不算第二轮。
    assert_eq!(
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 60.0),
            GameWindow::Idle,
            MINUTE + SWITCH_CONFIRM_GAP_MS - 1
        ),
        Err(SwitchHold::Unconfirmed)
    );
    // 隔开一轮再确认：这才允许换线。
    assert_eq!(
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 60.0),
            GameWindow::Idle,
            MINUTE + SWITCH_CONFIRM_GAP_MS
        ),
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
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 62.0),
            GameWindow::Idle,
            MINUTE
        ),
        Err(SwitchHold::Unconfirmed)
    );
    assert_eq!(
        guard.decide(
            Some(("A", Some(200.0))),
            ("C", 60.0),
            GameWindow::Idle,
            MINUTE + SWITCH_CONFIRM_GAP_MS
        ),
        Ok(()),
        "最快的那条换了个名字，但当前线路确实一直输，该换就换"
    );
}

#[test]
fn a_switch_resets_the_confirmation_and_starts_a_cooldown() {
    let mut guard = SwitchGuard::default();
    let start = MINUTE;
    let confirm_at = start + SWITCH_CONFIRM_GAP_MS;
    assert_eq!(
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 60.0),
            GameWindow::Idle,
            start
        ),
        Err(SwitchHold::Unconfirmed)
    );
    assert_eq!(
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 60.0),
            GameWindow::Idle,
            confirm_at
        ),
        Ok(())
    );
    guard.record_switch(Some("A"), confirm_at);
    // 刚换到 B，又出现一条明显更快的 C：冷却期内不换，先把连接跑稳。
    let again = confirm_at + 10_000;
    assert_eq!(
        guard.decide(
            Some(("B", Some(200.0))),
            ("C", 60.0),
            GameWindow::Idle,
            again
        ),
        Err(SwitchHold::Unconfirmed),
        "换线后候选要重新确认"
    );
    let later = again + SWITCH_CONFIRM_GAP_MS;
    assert_eq!(
        guard.decide(
            Some(("B", Some(200.0))),
            ("C", 60.0),
            GameWindow::Idle,
            later
        ),
        Err(SwitchHold::CoolingDown),
        "冷却期内即便确认了也不换"
    );
    assert_eq!(
        guard.decide(
            Some(("B", Some(200.0))),
            ("C", 60.0),
            GameWindow::Idle,
            confirm_at + SWITCH_COOLDOWN_MS
        ),
        Ok(()),
        "冷却结束后才允许再换"
    );
}

#[test]
fn a_game_in_progress_keeps_the_current_line_unless_it_is_unplayable() {
    let mut guard = SwitchGuard::default();
    // 当前线路 120ms，候选 60ms：平时值得换，但对局流量正在跑时不为一倍的差距打断对局。
    assert_eq!(
        guard.decide(
            Some(("A", Some(120.0))),
            ("B", 60.0),
            GameWindow::Active,
            MINUTE
        ),
        Err(SwitchHold::Unconfirmed)
    );
    assert_eq!(
        guard.decide(
            Some(("A", Some(120.0))),
            ("B", 60.0),
            GameWindow::Active,
            MINUTE + SWITCH_CONFIRM_GAP_MS
        ),
        Err(SwitchHold::GameRunning)
    );
    // 当前线路已经烂到不能玩（>300ms 且比候选慢 3 倍以上）：允许换走。
    let mut guard = SwitchGuard::default();
    assert_eq!(
        guard.decide(
            Some(("A", Some(600.0))),
            ("B", 60.0),
            GameWindow::Active,
            MINUTE
        ),
        Err(SwitchHold::Unconfirmed)
    );
    assert_eq!(
        guard.decide(
            Some(("A", Some(600.0))),
            ("B", 60.0),
            GameWindow::Active,
            MINUTE + SWITCH_CONFIRM_GAP_MS
        ),
        Ok(())
    );
}

#[test]
fn a_game_without_match_traffic_still_switches_lines() {
    // 大厅/排队（Light）和对局结束（Idle）都算"游戏期间"，这时换线不影响在跑的会话：
    // 自动选路照常生效，不再像以前那样"只要游戏开着就一律不动"。
    for window in [GameWindow::Light, GameWindow::Idle] {
        let mut guard = SwitchGuard::default();
        assert_eq!(
            guard.decide(Some(("A", Some(200.0))), ("B", 60.0), window, MINUTE),
            Err(SwitchHold::Unconfirmed)
        );
        assert_eq!(
            guard.decide(
                Some(("A", Some(200.0))),
                ("B", 60.0),
                window,
                MINUTE + SWITCH_CONFIRM_GAP_MS
            ),
            Ok(()),
            "{window:?} 窗口下确认够了就该换"
        );
    }
}

#[test]
fn the_game_window_follows_the_traffic_on_the_game_group() {
    // 读不到流量（内核接口失败）按最保守的算：宁可这轮不换，也不赌一次掉线。
    assert_eq!(GameWindow::from_traffic(None), GameWindow::Active);
    // 没有连接：换线碰不到任何在跑的会话。
    assert_eq!(
        GameWindow::from_traffic(Some(&GameTraffic {
            connections: 0,
            bytes_per_sec: 0,
        })),
        GameWindow::Idle
    );
    // 大厅/排队：只有心跳级的零星流量（700ms 窗口里不到 512B/s）。
    assert_eq!(
        GameWindow::from_traffic(Some(&GameTraffic {
            connections: 2,
            bytes_per_sec: 256,
        })),
        GameWindow::Light
    );
    // 对局中：位置包与语音持续在动，哪怕只有几百 B/s 也算。
    assert_eq!(
        GameWindow::from_traffic(Some(&GameTraffic {
            connections: 3,
            bytes_per_sec: GAME_ACTIVE_BYTES_PER_SEC,
        })),
        GameWindow::Active
    );
}

#[test]
fn an_unplayable_game_line_is_the_only_reason_to_switch_mid_match() {
    // 300ms 且比候选慢 3 倍才算"不换也是掉线"。
    assert!(game_line_unusable(600.0, 60.0));
    assert!(!game_line_unusable(280.0, 60.0), "没到 300ms 不算");
    assert!(!game_line_unusable(600.0, 250.0), "只慢 2.4 倍，换了也没救");
}

#[test]
fn bouncing_back_to_a_line_we_just_left_needs_a_bigger_gain() {
    let mut guard = SwitchGuard::default();
    guard.record_switch(Some("B"), MINUTE);
    // 当前 100ms、候选 B 75ms：平时（快 25ms、快 25%）够门槛。
    assert_eq!(
        guard.decide(
            Some(("A", Some(100.0))),
            ("B", 75.0),
            GameWindow::Idle,
            MINUTE + 1000
        ),
        Err(SwitchHold::NotWorth),
        "刚被换走的线路十分钟内回头要 1.5 倍门槛"
    );
    // 十分钟后这条记录淡出，普通门槛重新生效。
    assert_eq!(
        guard.decide(
            Some(("A", Some(100.0))),
            ("B", 75.0),
            GameWindow::Idle,
            MINUTE + SWITCH_BACKOFF_MS + 1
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
        guard.decide(
            Some(("B", None)),
            ("C", 80.0),
            GameWindow::Active,
            MINUTE + 1000
        ),
        Ok(())
    );
    // 连当前线路是谁都不知道时同样直接采用实测最快的。
    assert_eq!(
        guard.decide(None, ("C", 80.0), GameWindow::Active, MINUTE + 1000),
        Ok(())
    );
}

#[test]
fn a_new_connection_forgets_the_previous_cooldown() {
    let mut guard = SwitchGuard::default();
    guard.record_switch(Some("A"), MINUTE);
    guard.reset();
    // 新连接：候选照样要重新确认，但不会再被上一条连接的冷却挡住。
    // 这里故意用 30 秒/75 秒这种"从零起算还没满 90 秒"的时刻验证没有幽灵冷却。
    let first = 30_000;
    assert_eq!(
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 60.0),
            GameWindow::Idle,
            first
        ),
        Err(SwitchHold::Unconfirmed),
        "新连接拿到的是确认计数，没有冷却"
    );
    assert_eq!(
        guard.decide(
            Some(("A", Some(200.0))),
            ("B", 60.0),
            GameWindow::Idle,
            first + SWITCH_CONFIRM_GAP_MS
        ),
        Ok(()),
        "确认够了就该切，不能被一次并不存在的冷却拦下"
    );
}
