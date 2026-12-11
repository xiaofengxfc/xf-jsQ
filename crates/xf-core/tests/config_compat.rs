//! 内核配置生成的兼容性：对照 test/config.test.js 的 14 条断言。
//!
//! 这里锁的主要是"哪条流量该进代理"——规则顺序错了不会报错，
//! 只会表现为"局域网联机被卷进代理"或"只选了一个游戏整机都在加速"。

use serde_json::json;
use xf_core::config::{
    build_config, build_rules, profile_path_rules, region_first, render_yaml, ConfigSettings,
    GameProfile, TunnelMode,
};
use xf_core::protocols::ProxyNode;

fn node(name: &str, kind: &str, server: &str, password: &str) -> ProxyNode {
    let proxy = match json!({
        "name": name, "type": kind, "server": server, "port": 443, "password": password
    }) {
        serde_json::Value::Object(map) => map,
        _ => unreachable!(),
    };
    ProxyNode {
        id: format!("n-{name}"),
        name: name.to_string(),
        kind: kind.to_string(),
        server: server.to_string(),
        port: 443,
        uri: None,
        origin: xf_core::protocols::Origin::Clash,
        proxy,
    }
}

fn nodes() -> Vec<ProxyNode> {
    vec![
        node("A", "trojan", "1.1.1.1", "x"),
        node("B", "hysteria2", "2.2.2.2", "y"),
    ]
}

fn steam_profile() -> GameProfile {
    GameProfile {
        id: "steam".to_string(),
        name: "Steam".to_string(),
        processes: vec!["steam.exe".to_string(), "steamwebhelper.exe".to_string()],
        dirs: Vec::new(),
        domains: vec!["steampowered.com".to_string()],
    }
}

fn settings() -> ConfigSettings {
    ConfigSettings {
        secret: "s".to_string(),
        ..ConfigSettings::default()
    }
}

fn build(tunnel: TunnelMode, settings: &ConfigSettings) -> xf_core::config::MihomoConfig {
    build_config(&nodes(), tunnel, settings)
        .expect("应生成配置")
        .config
}

#[test]
fn system_mode_keeps_tun_off() {
    let config = build(TunnelMode::System, &settings());
    assert!(!config.tun.enable);
    assert_eq!(config.proxy_groups[0].name, "AUTO");
    // 不能再用 url-test：内核会对全部节点做健康检查，和应用的测速互相打架。
    assert_eq!(config.proxy_groups[0].kind, "select");
    assert_eq!(config.proxy_groups[0].proxies, vec!["A", "B"]);
    assert_eq!(config.find_process_mode, "strict");
    // 没有游戏、也不是全局代理时没有任何流量该进代理。
    assert_eq!(
        config.rules.last().map(String::as_str),
        Some("MATCH,DIRECT")
    );
}

#[test]
fn tun_mode_turns_on_the_adapter_and_fake_ip() {
    let mut settings = settings();
    settings.game_processes = vec!["game.exe".to_string()];
    let config = build(TunnelMode::Tun, &settings);
    assert!(config.tun.enable);
    assert_eq!(config.dns.enhanced_mode, "fake-ip");
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-NAME,game.exe,GAME"));
    assert_eq!(config.tun.mtu, 9000);
}

#[test]
fn yaml_keeps_chinese_and_emoji_names() {
    let mut list = nodes();
    list[0].name = "🇭🇰 香港节点".to_string();
    let built =
        build_config(&list, TunnelMode::System, &ConfigSettings::default()).expect("应生成配置");
    let text = render_yaml(&built.config).expect("应能序列化");
    assert!(text.contains("香港节点"), "YAML 丢了节点名:\n{text}");
}

#[test]
fn game_page_only_opens_the_game_itself() {
    let mut settings = settings();
    settings.profile = Some(steam_profile());
    let config = build(TunnelMode::Tun, &settings);
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-NAME,steam.exe,GAME"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-NAME,steamwebhelper.exe,GAME"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,steampowered.com,GAME"));
    // TUN 接管整机流量，非游戏流量必须显式直连，否则等于整机加速。
    assert_eq!(
        config.rules.last().map(String::as_str),
        Some("MATCH,DIRECT")
    );
    assert!(!config.rules.iter().any(|rule| rule == "MATCH,GAME"));
}

#[test]
fn system_mode_also_only_accelerates_the_game() {
    let mut settings = settings();
    settings.profile = Some(steam_profile());
    let config = build(TunnelMode::System, &settings);
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-NAME,steam.exe,GAME"));
    assert_eq!(
        config.rules.last().map(String::as_str),
        Some("MATCH,DIRECT")
    );
}

#[test]
fn private_networks_stay_direct_and_come_first() {
    let mut settings = settings();
    settings.profile = Some(steam_profile());
    let config = build(TunnelMode::Tun, &settings);
    let last_private = config
        .rules
        .iter()
        .position(|rule| rule == "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve")
        .expect("缺私网直连规则");
    let first_game = config
        .rules
        .iter()
        .position(|rule| rule.starts_with("PROCESS-NAME,"))
        .expect("缺进程规则");
    // 私网规则必须排在进程规则之前，否则局域网联机流量会被卷进代理。
    assert!(last_private < first_game, "私网规则应早于游戏进程规则");
}

#[test]
fn global_proxy_directs_bulk_downloads_even_without_the_china_split() {
    let mut settings = settings();
    settings.global_proxy = true;
    settings.split_china = false;
    let config = build(TunnelMode::Tun, &settings);
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(!config.rules.iter().any(|rule| rule == "MATCH,DIRECT"));
    // 国内大流量（视频/下载/商店 CDN）直连：它们占满的是节点带宽。
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,steamcontent.com,DIRECT"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,hdslb.com,DIRECT"));
    // 没开国内分流时，普通国内站点仍走节点。
    assert!(!config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,taobao.com,DIRECT"));
}

#[test]
fn global_proxy_splits_china_when_enabled() {
    let mut settings = settings();
    settings.global_proxy = true;
    settings.split_china = true;
    let config = build(TunnelMode::Tun, &settings);
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(!config.rules.iter().any(|rule| rule == "MATCH,DIRECT"));
    // 国内站点直连，下载不再被节点带宽拖慢。
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,steamcontent.com,DIRECT"));
    let split = config
        .rules
        .iter()
        .position(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT")
        .expect("缺国内直连规则");
    assert!(
        split < config.rules.len() - 1,
        "分流规则必须在 MATCH,GAME 之前"
    );
}

#[test]
fn game_mode_ignores_the_china_split_setting() {
    let mut settings = settings();
    settings.profile = Some(steam_profile());
    settings.split_china = true;
    let config = build(TunnelMode::Tun, &settings);
    assert_eq!(
        config.rules.last().map(String::as_str),
        Some("MATCH,DIRECT")
    );
    assert!(!config.rules.iter().any(|rule| rule.starts_with("GEOIP,CN")));
}

#[test]
fn a_single_game_does_not_drag_in_steam_domains() {
    let mut settings = settings();
    settings.profile = Some(GameProfile {
        id: "cs2".to_string(),
        name: "CS2".to_string(),
        processes: vec!["cs2.exe".to_string()],
        dirs: Vec::new(),
        domains: Vec::new(),
    });
    let config = build(TunnelMode::Tun, &settings);
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-NAME,cs2.exe,GAME"));
    assert!(!config
        .rules
        .iter()
        .any(|rule| rule.starts_with("DOMAIN-SUFFIX,steampowered")));
    assert_eq!(
        config.rules.last().map(String::as_str),
        Some("MATCH,DIRECT")
    );
}

#[test]
fn global_and_game_configs_differ_only_at_the_tail() {
    let mut game_settings = settings();
    game_settings.profile = Some(steam_profile());
    let mut global_settings = game_settings.clone();
    global_settings.global_proxy = true;

    let game = build(TunnelMode::System, &game_settings);
    let global = build(TunnelMode::System, &global_settings);
    assert_eq!(game.rules.last().map(String::as_str), Some("MATCH,DIRECT"));
    assert_eq!(global.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(!global
        .rules
        .iter()
        .any(|rule| rule.starts_with("PROCESS-NAME,")));
    assert!(game
        .rules
        .iter()
        .any(|rule| rule.starts_with("PROCESS-NAME,steam.exe")));
}

#[test]
fn install_dirs_produce_wildcard_rules() {
    let mut settings = settings();
    settings.profile = Some(GameProfile {
        id: "zzz".to_string(),
        name: "绝区零".to_string(),
        processes: vec!["ZenlessZoneZero.exe".to_string()],
        dirs: vec![
            "D:\\Games\\ZZZ".to_string(),
            "D:\\Games\\ZZZ\\Game".to_string(),
        ],
        domains: Vec::new(),
    });
    let config = build(TunnelMode::Tun, &settings);
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-NAME,ZenlessZoneZero.exe,GAME"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-PATH-WILDCARD,D:\\Games\\ZZZ\\*,GAME"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "PROCESS-PATH-WILDCARD,D:\\Games\\ZZZ\\Game\\*,GAME"));
    // 目录规则不能顶掉"非游戏流量直连"的收尾规则。
    assert_eq!(
        config.rules.last().map(String::as_str),
        Some("MATCH,DIRECT")
    );
}

#[test]
fn wildcard_rules_normalize_slashes_to_avoid_duplicates() {
    let rules = profile_path_rules(&["D:/Games/X".to_string(), "D:\\Games\\X\\".to_string()]);
    assert_eq!(rules, vec!["PROCESS-PATH-WILDCARD,D:\\Games\\X\\*,GAME"]);
}

#[test]
fn global_proxy_skips_install_dir_rules() {
    let mut settings = settings();
    settings.global_proxy = true;
    settings.profile = Some(GameProfile {
        id: "zzz".to_string(),
        name: "绝区零".to_string(),
        processes: vec!["ZenlessZoneZero.exe".to_string()],
        dirs: vec!["D:\\Games\\ZZZ".to_string()],
        domains: Vec::new(),
    });
    let config = build(TunnelMode::Tun, &settings);
    assert!(!config
        .rules
        .iter()
        .any(|rule| rule.starts_with("PROCESS-PATH-WILDCARD")));
}

#[test]
fn game_group_puts_region_nodes_first_without_dropping_others() {
    let mut settings = settings();
    settings.region_nodes = vec!["B".to_string()];
    let config = build(TunnelMode::Tun, &settings);
    let game = config
        .proxy_groups
        .iter()
        .find(|group| group.name == "GAME")
        .expect("缺 GAME 组");
    assert_eq!(game.proxies, vec!["AUTO", "B", "A"]);
}

#[test]
fn region_first_only_reorders() {
    let names = vec!["A".to_string(), "B".to_string(), "C".to_string()];
    let preferred = vec!["C".to_string(), "A".to_string(), "Z".to_string()];
    assert_eq!(region_first(&names, &preferred), vec!["C", "A", "B"]);
    assert_eq!(region_first(&names, &[]), vec!["A", "B", "C"]);
}

#[test]
fn config_rejects_bad_nodes_and_reports_them() {
    let mut list = nodes();
    list.push(node("坏节点", "quic", "3.3.3.3", "z"));
    let built = build_config(&list, TunnelMode::System, &settings()).expect("好节点还在");
    assert_eq!(built.config.proxies.len(), 2);
    assert_eq!(built.rejected.len(), 1);
    assert_eq!(built.rejected[0].name, "坏节点");

    let only_bad = vec![node("坏节点", "quic", "3.3.3.3", "z")];
    let error = build_config(&only_bad, TunnelMode::System, &settings()).expect_err("应报错");
    assert!(error.contains("全部被内核拒绝"), "{}", error);
    assert!(build_config(&[], TunnelMode::System, &settings()).is_err());
}

#[test]
fn geo_rules_are_dropped_when_the_database_is_missing() {
    use xf_core::config::{drop_geo_rules, is_geo_rule};
    assert!(is_geo_rule("GEOIP,CN,DIRECT"));
    assert!(is_geo_rule("  geoip,cn,DIRECT  "));
    assert!(!is_geo_rule("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"));

    let rules = vec![
        "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve".to_string(),
        "GEOIP,CN,DIRECT".to_string(),
        "MATCH,GAME".to_string(),
    ];
    let (kept, dropped) = drop_geo_rules(&rules);
    assert_eq!(dropped, 1);
    assert_eq!(kept.len(), 2);
    assert!(!kept.iter().any(|rule| rule.starts_with("GEOIP")));
    // 其余规则顺序不变，兜底规则还在最后。
    assert_eq!(kept.last().map(String::as_str), Some("MATCH,GAME"));
}

#[test]
fn desktop_config_has_no_android_only_tun_fields() {
    let config = build(TunnelMode::Tun, &settings());
    let yaml = render_yaml(&config).expect("应能序列化");
    // 桌面端自己建网卡：这两个键必须整条不出现，否则内核会去用不存在的 fd。
    assert!(!yaml.contains("file-descriptor"), "{yaml}");
    assert!(!yaml.contains("dns-mode"), "{yaml}");
    assert!(yaml.contains("auto-route: true"));
}

#[test]
fn android_platform_options_are_serialized() {
    let mut settings = settings();
    settings.platform = xf_core::config::PlatformOptions {
        tun_file_descriptor: Some(3),
        auto_route: false,
        dns_mode: Some("hijack".to_string()),
        ..Default::default()
    };
    settings.tun_mtu = 1500;
    let built = build_config(&nodes(), TunnelMode::Tun, &settings).expect("应生成配置");
    let yaml = render_yaml(&built.config).expect("应能序列化");
    assert!(yaml.contains("file-descriptor: 3"), "{yaml}");
    assert!(yaml.contains("dns-mode: hijack"), "{yaml}");
    assert!(yaml.contains("auto-route: false"), "{yaml}");
    assert!(yaml.contains("mtu: 1500"), "{yaml}");
}

#[test]
fn android_platform_rules_are_global_with_play_cache_direct() {
    let mut settings = settings();
    // Android 不支持按进程分流：整机走 GAME，并且给 Play 的国内缓存段开直连。
    settings.platform.per_process_rules = false;
    settings.platform.extra_direct_rules =
        vec!["IP-CIDR,203.208.32.0/19,DIRECT,no-resolve".to_string()];
    settings.profile = Some(steam_profile());
    let config = build(TunnelMode::Tun, &settings);
    assert!(
        config
            .rules
            .iter()
            .any(|rule| rule == "IP-CIDR,203.208.32.0/19,DIRECT,no-resolve"),
        "Play 缓存段应直连"
    );
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(
        !config
            .rules
            .iter()
            .any(|rule| rule.starts_with("PROCESS-NAME,")),
        "Android 上不该出现进程规则"
    );
}

#[test]
fn config_defaults_match_the_legacy_file() {
    let config = build_rules(&ConfigSettings::default());
    // 没有游戏、不在全局代理：只有私网/探测域名直连 + 兜底直连。
    assert_eq!(config.last().map(String::as_str), Some("MATCH,DIRECT"));
    // 私网规则 10 条：5 条 IPv4 + 2 条 IPv6（前缀都是 IP-CIDR）+ 3 条域名。
    assert_eq!(
        config
            .iter()
            .filter(|rule| rule.starts_with("IP-CIDR"))
            .count(),
        7
    );
    assert!(config.iter().any(|rule| rule == "DOMAIN,localhost,DIRECT"));
}
