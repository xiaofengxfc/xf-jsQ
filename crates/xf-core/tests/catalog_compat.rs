//! 游戏库兼容性：对照 test/game-library.test.js。
//!
//! 旧版这个文件里还有一半断言在测 HTML 字符串（`railItemHtml` / `pickListHtml`）。
//! 原生 UI 之后那部分作废，这里换成了它们背后的判定：排序优先级、选中态归属、文案。

use xf_core::catalog::{
    accel_uptime, accelerate_scope, accelerating_game_id, best_node, categories_of, exit_node_name,
    filter_games, format_duration, format_latency, format_loss, format_total_duration, game_by_id,
    global_connected, is_accelerating, is_auto_mode, latency_tone, library_counts,
    needs_accelerate_before_launch, network_label, network_text, node_signature, picker_order,
    region_is_direct, region_summary, select_game, sparkline_points, total_accel_ms, AccelStatus,
    Catalog, Game, NodeView, Scope, ALL_CATEGORIES, INSTALLED_CATEGORY,
};

fn game(id: &str, name: &str, category: &str, installed: bool) -> Game {
    Game {
        id: id.to_string(),
        name: name.to_string(),
        category: category.to_string(),
        installed,
        ..Game::default()
    }
}

fn sample_games() -> Vec<Game> {
    vec![
        Game {
            short: "CS2".to_string(),
            icon: "/a.png".to_string(),
            ..game("cs2", "CS2", "FPS", true)
        },
        Game {
            short: "LOL".to_string(),
            ..game("lol", "英雄联盟", "MOBA", true)
        },
        Game {
            short: "绝".to_string(),
            category: "动作".to_string(),
            ..game("zzz", "绝区零", "动作", false)
        },
    ]
}

fn node(name: &str, avg: Option<f64>) -> NodeView {
    NodeView {
        name: name.to_string(),
        kind: "vless".to_string(),
        server: "example.com".to_string(),
        region: None,
        avg,
        tested: avg.is_some(),
    }
}

fn sample_nodes() -> Vec<NodeView> {
    vec![
        NodeView {
            kind: "trojan".to_string(),
            ..node("SG-03", Some(135.0))
        },
        node("HK-01", Some(68.0)),
        NodeView {
            kind: "hysteria2".to_string(),
            tested: false,
            ..node("JP-02", None)
        },
    ]
}

fn ids(games: &[&Game]) -> Vec<String> {
    games.iter().map(|item| item.id.clone()).collect()
}

#[test]
fn latency_text_and_tone() {
    assert_eq!(format_latency(Some(68.0)), "68 ms");
    assert_eq!(format_latency(Some(68.6)), "69 ms");
    assert_eq!(format_latency(None), "--");
    assert_eq!(latency_tone(Some(50.0)), "good");
    assert_eq!(latency_tone(Some(150.0)), "mid");
    assert_eq!(latency_tone(Some(260.0)), "bad");
    assert_eq!(latency_tone(None), "none");
}

#[test]
fn categories_put_all_and_installed_first_then_by_count() {
    let list = vec![
        game("a", "a", "FPS", true),
        game("b", "b", "FPS", true),
        game("c", "c", "MOBA", false),
        game("d", "d", "动作", false),
    ];
    let all = categories_of(&list, false);
    assert_eq!(all[0], ALL_CATEGORIES);
    assert_eq!(all[1], INSTALLED_CATEGORY, "全部之后是「已安装」伪分类");
    assert_eq!(all[2], "FPS", "数量最多的分类排前面");
    assert!(all.contains(&"MOBA".to_string()) && all.contains(&"动作".to_string()));
    assert_eq!(categories_of(&list, true), vec![ALL_CATEGORIES, "FPS"]);
}

#[test]
fn filter_supports_installed_category_and_alias_search() {
    let list = vec![
        Game {
            aliases: vec!["反恐精英".to_string()],
            ..game("cs2", "CS2", "FPS", true)
        },
        game("zzz", "绝区零", "动作", false),
    ];
    assert_eq!(
        ids(&filter_games(&list, "", INSTALLED_CATEGORY, false)),
        ["cs2"]
    );
    assert_eq!(
        ids(&filter_games(&list, "反恐", ALL_CATEGORIES, false)),
        ["cs2"],
        "别名也能搜到"
    );
}

#[test]
fn counts_and_default_filtering() {
    let games = sample_games();
    let counts = library_counts(&games);
    assert_eq!(counts.installed, 2);
    assert_eq!(counts.total, 3);
    assert_eq!(library_counts(&[]).total, 0);

    assert_eq!(
        ids(&filter_games(&games, "", ALL_CATEGORIES, true)),
        ["cs2", "lol"]
    );
    assert_eq!(ids(&filter_games(&games, "", "MOBA", true)), ["lol"]);
    assert_eq!(
        ids(&filter_games(&games, "cs", ALL_CATEGORIES, true)),
        ["cs2"]
    );
    assert_eq!(
        ids(&filter_games(&games, "英雄", ALL_CATEGORIES, true)),
        ["lol"]
    );
    assert_eq!(
        ids(&filter_games(&games, "动作", ALL_CATEGORIES, false)),
        ["zzz"]
    );
    assert_eq!(
        ids(&filter_games(&games, "", ALL_CATEGORIES, false)),
        ["cs2", "lol", "zzz"]
    );
    assert!(game_by_id(&games, "zzz").is_some());
    assert!(game_by_id(&games, "gone").is_none());
}

#[test]
fn selection_only_remembers_installed_games() {
    let games = sample_games();
    assert_eq!(select_game(&games, "lol"), "lol");
    assert_eq!(select_game(&games, "zzz"), "cs2", "未安装的选择应回退");
    assert_eq!(
        select_game(&games, "gone"),
        "cs2",
        "失效的选择回退到第一个已安装游戏"
    );
    assert_eq!(select_game(&games, ""), "cs2");
    assert_eq!(select_game(&[], "x"), "");
}

#[test]
fn accelerate_scope_accepts_both_platform_shapes() {
    let none: Vec<String> = Vec::new();
    let idle = AccelStatus::default();
    assert_eq!(accelerate_scope(&idle), Scope::Idle);

    let desktop_global = AccelStatus {
        connected: true,
        global_proxy: true,
        active_game_id: Some("cs2"),
        game_packages: &none,
        ..Default::default()
    };
    assert_eq!(accelerate_scope(&desktop_global), Scope::Global);

    let desktop_game = AccelStatus {
        connected: true,
        active_game_id: Some("cs2"),
        game_packages: &none,
        ..Default::default()
    };
    assert_eq!(accelerate_scope(&desktop_game), Scope::Game);

    let packages = vec!["zzz".to_string()];
    let android_game = AccelStatus {
        connected: true,
        scope: Some("game"),
        game_packages: &packages,
        ..Default::default()
    };
    assert_eq!(accelerate_scope(&android_game), Scope::Game);

    let android_global = AccelStatus {
        connected: true,
        scope: Some("global"),
        game_packages: &packages,
        ..Default::default()
    };
    assert_eq!(accelerate_scope(&android_global), Scope::Global);
    assert!(global_connected(&android_global));
}

#[test]
fn f3_regression_global_proxy_accelerates_no_game() {
    let packages = vec!["zzz".to_string()];
    let android = AccelStatus {
        connected: true,
        scope: Some("global"),
        game_packages: &packages,
        ..Default::default()
    };
    assert_eq!(accelerating_game_id(&android), None);
    assert!(!is_accelerating(&android, "zzz"));

    let desktop = AccelStatus {
        connected: true,
        global_proxy: true,
        active_game_id: Some("cs2"),
        game_packages: &[],
        ..Default::default()
    };
    assert_eq!(accelerating_game_id(&desktop), None);
    assert!(!is_accelerating(&desktop, "cs2"));
}

#[test]
fn game_scope_only_accelerates_that_game() {
    let packages = vec!["zzz".to_string()];
    let game_status = AccelStatus {
        connected: true,
        scope: Some("game"),
        game_packages: &packages,
        ..Default::default()
    };
    assert_eq!(accelerating_game_id(&game_status), Some("zzz"));
    assert!(is_accelerating(&game_status, "zzz"));
    assert!(!is_accelerating(&game_status, "cs2"));

    let desktop = AccelStatus {
        connected: true,
        active_game_id: Some("lol"),
        game_packages: &[],
        ..Default::default()
    };
    assert!(is_accelerating(&desktop, "lol"));
    assert!(!is_accelerating(&desktop, "cs2"));
}

#[test]
fn g1_regression_launch_needs_connection_only_when_idle() {
    assert!(
        needs_accelerate_before_launch(None),
        "状态未知时按需要衔接处理"
    );
    assert!(needs_accelerate_before_launch(Some(false)));
    assert!(!needs_accelerate_before_launch(Some(true)));
}

#[test]
fn node_signature_distinguishes_lists() {
    let left = [node("a", Some(1.0)), node("b", Some(2.0))];
    let right = [node("ab", Some(1.0))];
    assert_ne!(node_signature(&left), node_signature(&right));
}

#[test]
fn best_node_ignores_untested_entries() {
    let nodes = vec![
        node("a", Some(120.0)),
        node("b", None),
        node("c", Some(40.0)),
    ];
    assert_eq!(best_node(&nodes).map(|item| item.name.as_str()), Some("c"));
    assert!(best_node(&[]).is_none());
}

#[test]
fn durations_and_loss_formatting() {
    assert_eq!(format_duration(0), "00:00:00");
    assert_eq!(format_duration(23_000), "00:00:23");
    assert_eq!(format_duration(3_661_000), "01:01:01");
    assert_eq!(format_duration(-5), "00:00:00");
    assert_eq!(format_loss(Some(0.0)), "0%");
    assert_eq!(format_loss(Some(0.026)), "3%");
    assert_eq!(format_loss(None), "--");

    assert_eq!(format_total_duration(0), "0 分钟");
    assert_eq!(format_total_duration(2_540_000), "42 分钟");
    assert_eq!(format_total_duration(3_600_000), "1 小时");
    assert_eq!(format_total_duration(5_400_000), "1 小时 30 分钟");
}

#[test]
fn sparkline_points_stay_inside_the_canvas() {
    assert!(
        sparkline_points(&[42.0], 100.0, 32.0, 0.0).is_empty(),
        "少于两个采样点不画"
    );
    let points = sparkline_points(&[10.0, 20.0, 30.0], 100.0, 32.0, 0.0);
    assert_eq!(points.len(), 3);
    assert_eq!(points[0], (0.0, 23.1), "最低值按比例落点，不贴底");
    assert!(
        points[0].1 > points[1].1 && points[1].1 > points[2].1,
        "延迟越高画得越高"
    );
    for (x, y) in &points {
        assert!(*x >= 0.0 && *x <= 100.0, "x 越界: {x}");
        assert!(*y >= 0.0 && *y <= 32.0, "y 越界: {y}");
    }
    let fixed = sparkline_points(&[1.0, 2.0, 3.0], 100.0, 32.0, 100.0);
    assert_eq!(fixed[0], (0.0, 31.7));
    assert_eq!(fixed[1], (50.0, 31.4));
}

#[test]
fn network_labels_use_real_types_only() {
    assert_eq!(network_label(Some("wifi"), None), "Wi-Fi");
    assert_eq!(network_label(Some("cellular"), None), "移动网络");
    assert_eq!(network_label(Some("cellular"), Some("5g")), "移动网络 · 5G");
    assert_eq!(network_label(Some("ethernet"), None), "有线网络");
    assert_eq!(network_label(Some("none"), None), "离线");
    assert_eq!(network_label(None, None), "");
    // 回归：桌面端浏览器只有 effectiveType，以前被标成「4G」。
    assert_eq!(network_label(None, Some("4g")), "");

    assert_eq!(network_text(Some("ethernet"), None), "有线网络");
    assert_eq!(network_text(None, None), "未知网络");
}

#[test]
fn uptime_restarts_after_reconnect() {
    let now = 1_700_000_000_000;
    assert_eq!(accel_uptime(true, now - 23_000, now), 23_000);
    assert_eq!(
        accel_uptime(true, now + 5_000, now),
        0,
        "时钟回拨不能出现负数"
    );
    assert_eq!(accel_uptime(false, now - 23_000, now), 0, "断开后归零");
    assert_eq!(accel_uptime(true, 0, now), 0);

    assert_eq!(total_accel_ms(9_000, true, now - 1_000, now), 10_000);
    assert_eq!(total_accel_ms(9_000, false, now - 1_000, now), 9_000);
}

#[test]
fn auto_mode_ignores_pinned_nodes() {
    assert!(is_auto_mode(true, false));
    assert!(!is_auto_mode(true, true));
    assert!(!is_auto_mode(false, false));
}

#[test]
fn g4_regression_exit_node_shows_the_real_line() {
    let nodes = sample_nodes();
    assert_eq!(
        exit_node_name(&nodes, None),
        "HK-01",
        "自动模式用实测最低延迟兜底"
    );
    assert_eq!(exit_node_name(&nodes, Some("SG-03")), "SG-03");
    assert_eq!(exit_node_name(&[], None), "自动选择");
    // 指向已不在列表里的旧节点名时仍然显示它，不回退成占位文案。
    assert_eq!(exit_node_name(&nodes, Some("旧节点")), "旧节点");
}

#[test]
fn picker_order_is_region_then_latency_then_untested_last() {
    let nodes = sample_nodes();
    let order: Vec<&str> = picker_order(&nodes, None)
        .into_iter()
        .map(|index| nodes[index].name.as_str())
        .collect();
    assert_eq!(
        order,
        vec!["HK-01", "SG-03", "JP-02"],
        "按延迟升序，未测速排最后"
    );

    // 区外节点再快也排在区内节点后面。
    let mixed = vec![
        node("美国 洛杉矶", Some(30.0)),
        node("香港 01", Some(300.0)),
    ];
    let region = xf_core::regions::Region {
        id: "asia".to_string(),
        name: "亚服".to_string(),
        target: "asia".to_string(),
        domains: Vec::new(),
    };
    let order: Vec<&str> = picker_order(&mixed, Some(&region))
        .into_iter()
        .map(|index| mixed[index].name.as_str())
        .collect();
    assert_eq!(order, vec!["香港 01", "美国 洛杉矶"]);
}

#[test]
fn region_summary_and_direct_flag() {
    assert_eq!(region_sub_text_of("node", 12), "12 条线路");
    assert_eq!(region_sub_text_of("direct", 0), "直连");
    assert_eq!(region_sub_text_of("fallback", 0), "无区内线路");
    assert_eq!(region_summary("亚服", Some("node"), 12), "亚服 · 12 条线路");
    assert_eq!(region_summary("国服", Some("direct"), 0), "国服 · 直连");
    assert_eq!(region_summary("欧服", Some("node"), 0), "欧服");
    assert!(region_is_direct(Some("direct")));
    assert!(!region_is_direct(Some("node")));
}

fn region_sub_text_of(mode: &str, nodes: usize) -> String {
    xf_core::catalog::region_sub_text(Some(mode), nodes)
}

#[test]
fn real_catalog_file_parses() {
    // 迁移期直接校验仓库里那份真实清单：568 款 PC 游戏 + 38 款手游。
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../shared/games-catalog.json"
    );
    let text = std::fs::read_to_string(path).expect("读不到 games-catalog.json");
    let catalog = Catalog::parse(&text).expect("清单应能解析");
    assert_eq!(catalog.pc_len(), 568);
    assert_eq!(catalog.android_len(), 38);
    assert!(catalog.pc.iter().all(|item| !item.id.is_empty()));
    assert!(catalog.android.iter().all(|item| !item.packages.is_empty()));
    let steam = catalog
        .pc
        .iter()
        .find(|item| item.id == "steam")
        .expect("应有 steam 条目");
    assert!(steam.steam);
    assert!(steam.processes.iter().any(|item| item == "steam.exe"));
}
