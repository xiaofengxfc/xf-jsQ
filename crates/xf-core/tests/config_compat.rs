//! 内核配置生成的兼容性：对照 test/config.test.js 的断言。
//!
//! 这里锁的主要是"哪条流量该进代理"——规则顺序错了不会报错，
//! 只会表现为"局域网访问被卷进代理"或"国内视频/下载也绕了一圈境外节点"。

use serde_json::json;
use xf_core::config::{build_config, build_rules, render_yaml, ConfigSettings, TunnelMode};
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
    // 连接目标只有全局代理：兜底规则把流量交给节点组。
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
}

#[test]
fn tun_mode_turns_on_the_adapter_and_fake_ip() {
    let settings = settings();
    let config = build(TunnelMode::Tun, &settings);
    assert!(config.tun.enable);
    assert_eq!(config.dns.enhanced_mode, "fake-ip");
    assert_eq!(config.tun.mtu, 9000);
    // TUN 接管整机流量后，国内大流量仍要留在本地。
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,hdslb.com,DIRECT"));
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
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
fn private_networks_stay_direct_and_come_first() {
    let settings = settings();
    let config = build(TunnelMode::Tun, &settings);
    let last_private = config
        .rules
        .iter()
        .position(|rule| rule == "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve")
        .expect("缺私网直连规则");
    let first_direct = config
        .rules
        .iter()
        .position(|rule| rule.starts_with("DOMAIN-SUFFIX,") && rule.ends_with(",DIRECT"))
        .expect("缺国内直连规则");
    // 私网规则必须排在所有国内直连规则之前，否则局域网访问会被判成国内站点。
    assert!(
        last_private < first_direct,
        "私网规则应排在国内直连规则之前"
    );
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
}

#[test]
fn global_directs_bulk_downloads_without_the_china_split() {
    let settings = settings();
    let config = build(TunnelMode::Tun, &settings);
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(!config.rules.iter().any(|rule| rule == "MATCH,DIRECT"));
    // 国内大流量（视频/下载/商店 CDN）直连：它们占满的是节点带宽。
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,hdslb.com,DIRECT"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,pan.baidu.com,DIRECT"));
    // 没开国内分流时，普通国内站点仍走节点。
    assert!(!config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,taobao.com,DIRECT"));
    // 游戏平台的下载节点不再单独直连。
    assert!(!config.rules.iter().any(|rule| rule.contains("steam")));
}

#[test]
fn global_splits_china_when_enabled() {
    let mut settings = settings();
    settings.split_china = true;
    let config = build(TunnelMode::Tun, &settings);
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(!config.rules.iter().any(|rule| rule == "MATCH,DIRECT"));
    // 国内站点直连，下载不再被节点带宽拖慢。
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT"));
    let split = config
        .rules
        .iter()
        .position(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT")
        .expect("缺国内直连规则");
    assert!(
        split < config.rules.len() - 1,
        "分流规则必须在 MATCH,GAME 之前"
    );
    assert!(!config.rules.iter().any(|rule| rule.starts_with("GEOIP,CN")));
}

#[test]
fn rules_only_reference_the_two_proxy_groups() {
    let config = build(TunnelMode::System, &settings());
    let group_names: Vec<&str> = config
        .proxy_groups
        .iter()
        .map(|group| group.name.as_str())
        .collect();
    assert_eq!(group_names, vec!["AUTO", "GAME"]);
    // 没有按进程/目录分流的规则：连接目标只有全局代理。
    assert!(!config
        .rules
        .iter()
        .any(|rule| rule.starts_with("PROCESS-NAME")));
    assert!(!config
        .rules
        .iter()
        .any(|rule| rule.starts_with("PROCESS-PATH-WILDCARD")));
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
fn android_platform_rules_keep_play_cache_direct() {
    let mut settings = settings();
    settings.platform.extra_direct_rules =
        vec!["IP-CIDR,203.208.32.0/19,DIRECT,no-resolve".to_string()];
    let config = build(TunnelMode::Tun, &settings);
    assert!(
        config
            .rules
            .iter()
            .any(|rule| rule == "IP-CIDR,203.208.32.0/19,DIRECT,no-resolve"),
        "Play 缓存段应直连"
    );
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
}

#[test]
fn config_defaults_match_the_legacy_file() {
    let config = build_rules(&ConfigSettings::default());
    assert_eq!(config.last().map(String::as_str), Some("MATCH,GAME"));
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
