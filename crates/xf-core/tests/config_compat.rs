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
    // 全局代理不做规则：不能出现任何非 MATCH 规则。
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
}

#[test]
fn tun_mode_turns_on_the_adapter_and_fake_ip() {
    let settings = settings();
    let config = build(TunnelMode::Tun, &settings);
    assert!(config.tun.enable);
    assert_eq!(config.dns.enhanced_mode, "fake-ip");
    assert_eq!(config.tun.mtu, 9000);
    // 全局代理不加国内分流，但仍保留私网与系统探测这些基础设施直连。
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(!config
        .rules
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT"));
    assert!(config
        .rules
        .iter()
        .any(|rule| rule == "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve"));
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
    let mut settings = settings();
    settings.split_china = true;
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
fn global_mode_keeps_only_infrastructure_direct_rules() {
    let mut settings = settings();
    settings.custom_rules = vec!["DOMAIN-SUFFIX,example.test,DIRECT".to_string()];
    settings.platform.extra_direct_rules = vec!["IP-CIDR,1.2.3.4/32,DIRECT".to_string()];
    settings.platform.geosite_available = true;
    settings.platform.geoip_available = true;
    let config = build(TunnelMode::Tun, &settings);
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    // 私网、系统探测、平台必需项都直连。
    for rule in [
        "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve",
        "DOMAIN-SUFFIX,msftconnecttest.com,DIRECT",
        "IP-CIDR,1.2.3.4/32,DIRECT",
    ] {
        assert!(
            config.rules.iter().any(|item| item == rule),
            "缺规则: {rule}"
        );
    }
    // 普通国内分流、GeoIP/GeoSite 与自定义规则不进全局模式。
    for absent in [
        "DOMAIN-SUFFIX,cn,DIRECT",
        "DOMAIN-SUFFIX,taobao.com,DIRECT",
        "GEOIP,CN,DIRECT",
        "GEOSITE,cn,DIRECT",
        "DOMAIN-SUFFIX,example.test,DIRECT",
    ] {
        assert!(
            !config.rules.iter().any(|item| item == absent),
            "全局模式不该有: {absent}"
        );
    }
    // DNS 只保留系统/局域网与系统探测策略。
    assert_eq!(
        config.dns.nameserver_policy.get("+.lan").map(Vec::as_slice),
        Some(["system".to_string()].as_slice())
    );
    assert!(config
        .dns
        .nameserver_policy
        .contains_key("+.msftconnecttest.com"));
    assert!(!config.dns.nameserver_policy.contains_key("geosite:cn"));
    assert!(!config.dns.nameserver_policy.contains_key("+.taobao.com"));
}

#[test]
fn rule_proxy_splits_china() {
    let mut settings = settings();
    settings.split_china = true;
    let config = build(TunnelMode::Tun, &settings);
    assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(!config.rules.iter().any(|rule| rule == "MATCH,DIRECT"));
    // 规则代理同样保留基础设施直连。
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
    settings.split_china = true;
    settings.platform.extra_direct_rules =
        vec!["IP-CIDR,203.208.32.0/19,DIRECT,no-resolve".to_string()];
    for split_china in [true, false] {
        settings.split_china = split_china;
        let config = build(TunnelMode::Tun, &settings);
        assert!(
            config
                .rules
                .iter()
                .any(|rule| rule == "IP-CIDR,203.208.32.0/19,DIRECT,no-resolve"),
            "Play 缓存段在 split_china={split_china} 时应直连"
        );
        assert_eq!(config.rules.last().map(String::as_str), Some("MATCH,GAME"));
    }
}

#[test]
fn config_defaults_keep_infrastructure_direct_rules() {
    let config = build_rules(&ConfigSettings::default());
    assert_eq!(config.last().map(String::as_str), Some("MATCH,GAME"));
    assert!(config
        .iter()
        .any(|rule| rule == "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve"));
    assert!(config
        .iter()
        .any(|rule| rule == "DOMAIN-SUFFIX,msftconnecttest.com,DIRECT"));
    assert!(!config.iter().any(|rule| rule.contains("taobao.com")));
}

#[test]
fn cn_direct_list_has_no_duplicates() {
    use xf_core::config::{CN_BULK_DIRECT_RULES, CN_DIRECT_RULES};
    for list in [CN_DIRECT_RULES, CN_BULK_DIRECT_RULES] {
        let unique: std::collections::BTreeSet<&str> = list.iter().copied().collect();
        assert_eq!(unique.len(), list.len(), "国内直连清单里有重复项");
    }
}

#[test]
fn custom_rules_are_validated_and_land_before_the_china_list() {
    use xf_core::config::{normalize_custom_rule, normalize_custom_rules};
    assert!(normalize_custom_rule("MATCH,GAME").is_err());
    assert!(normalize_custom_rule("DOMAIN-SUFFIX,example.com,PROXY").is_err());
    assert!(normalize_custom_rule("IP-CIDR,999.1.1.1/24,DIRECT").is_err());
    assert_eq!(
        normalize_custom_rule("  ip-cidr , 10.0.0.0/8 , game , no-resolve ").unwrap(),
        "IP-CIDR,10.0.0.0/8,GAME,no-resolve"
    );
    assert_eq!(
        normalize_custom_rule("DOMAIN,local.test,direct").unwrap(),
        "DOMAIN,local.test,DIRECT"
    );
    assert!(normalize_custom_rule("DOMAIN,local.test,DIRECT,extra").is_err());

    let mut settings = settings();
    settings.split_china = true;
    settings.custom_rules = vec![
        "  domain-suffix, example.com , direct ".to_string(),
        "# 注释与空行跳过".to_string(),
        "bad-rule".to_string(),
        "DOMAIN,taobao.com,GAME".to_string(),
        "DOMAIN-SUFFIX,example.com,DIRECT".to_string(),
    ];
    let rules = build_rules(&settings);
    let custom = rules
        .iter()
        .position(|rule| rule == "DOMAIN-SUFFIX,example.com,DIRECT")
        .expect("自定义规则应进规则表");
    let cn = rules
        .iter()
        .position(|rule| rule == "DOMAIN-SUFFIX,taobao.com,DIRECT")
        .expect("缺国内直连规则");
    assert!(custom < cn, "自定义规则应排在国内直连清单之前");
    assert_eq!(
        rules
            .iter()
            .filter(|rule| *rule == "DOMAIN-SUFFIX,example.com,DIRECT")
            .count(),
        1,
        "重复规则应去重"
    );
    assert!(!rules.iter().any(|rule| rule.contains("bad-rule")));
    // 写错的规则不能连累别的规则：taobao 自定义规则仍在。
    assert!(rules.iter().any(|rule| rule == "DOMAIN,taobao.com,GAME"));
    assert!(
        normalize_custom_rules(&["# x".to_string(), "DOMAIN,a.com,DIRECT".to_string()]).is_ok()
    );
}

#[test]
fn geosite_and_geoip_are_added_only_when_the_database_is_available() {
    let mut settings = settings();
    settings.split_china = true;
    let without = build(TunnelMode::Tun, &settings);
    assert!(!without.rules.iter().any(|rule| rule == "GEOSITE,cn,DIRECT"));
    assert!(!without.rules.iter().any(|rule| rule == "GEOIP,CN,DIRECT"));

    settings.platform.geosite_available = true;
    settings.platform.geoip_available = true;
    let with_db = build(TunnelMode::Tun, &settings);
    let geosite = with_db
        .rules
        .iter()
        .position(|rule| rule == "GEOSITE,cn,DIRECT")
        .expect("有 GeoSite 库时应加 GEOSITE,cn");
    let geoip = with_db
        .rules
        .iter()
        .position(|rule| rule == "GEOIP,CN,DIRECT")
        .expect("有 GeoIP 库时应加 GEOIP,CN");
    let domain = with_db
        .rules
        .iter()
        .position(|rule| rule == "DOMAIN-SUFFIX,cn,DIRECT")
        .expect("缺国内域名直连");
    assert!(
        domain < geosite && geosite < geoip,
        "域名 → GeoSite → GeoIP 顺序不对"
    );
    assert_eq!(with_db.rules.last().map(String::as_str), Some("MATCH,GAME"));

    // 自定义 GEOIP/GEOSITE 规则同样跟着数据库开关。
    settings.custom_rules = vec!["GEOSITE,cn,GAME".to_string(), "GEOIP,US,GAME".to_string()];
    let custom_without = build(TunnelMode::Tun, &{
        let mut settings = settings.clone();
        settings.platform.geosite_available = false;
        settings.platform.geoip_available = false;
        settings
    });
    assert!(!custom_without
        .rules
        .iter()
        .any(|rule| rule == "GEOIP,US,GAME"));
}

#[test]
fn dns_splits_china_and_foreign_and_returns_local_names_to_system() {
    let mut settings = settings();
    settings.split_china = true;
    settings.platform.geosite_available = true;
    let config = build(TunnelMode::Tun, &settings);
    // 默认 nameserver 带 #GAME：境外域名经节点解析，不经国内 DNS。
    assert!(config
        .dns
        .nameserver
        .iter()
        .all(|server| server.ends_with("#GAME")));
    let policy = &config.dns.nameserver_policy;
    assert_eq!(
        policy.get("geosite:cn").map(Vec::len),
        Some(2),
        "国内域名应走国内 DoH"
    );
    assert!(
        policy.contains_key("+.taobao.com"),
        "国内直连域名应有 DNS 策略"
    );
    assert_eq!(
        policy.get("+.lan").map(|servers| servers.as_slice()),
        Some(["system".to_string()].as_slice())
    );
    assert_eq!(
        policy.get("+.local").map(|servers| servers.as_slice()),
        Some(["system".to_string()].as_slice())
    );

    // 没用上 GeoSite 库时不能写 geosite:cn（内核会去现场下载 geosite.dat）。
    let mut plain = settings.clone();
    plain.platform.geosite_available = false;
    let config = build(TunnelMode::Tun, &plain);
    assert!(!config.dns.nameserver_policy.contains_key("geosite:cn"));
    assert!(config.dns.nameserver_policy.contains_key("+.baidu.com"));
}

#[test]
fn sniffer_is_enabled_in_the_generated_config() {
    let config = build(TunnelMode::Tun, &settings());
    assert!(config.sniffer.enable);
    assert!(config.sniffer.parse_pure_ip);
    for protocol in ["TLS", "HTTP", "QUIC"] {
        assert!(
            config.sniffer.sniff.contains_key(protocol),
            "缺 {protocol} 嗅探"
        );
    }
    let yaml = render_yaml(&config).expect("应能序列化");
    assert!(yaml.contains("sniffer:"), "{yaml}");
    assert!(yaml.contains("nameserver-policy:"), "{yaml}");
}

#[test]
fn explain_rule_reports_domain_ip_and_database_fallbacks() {
    use xf_core::config::explain_rule;
    let mut settings = settings();
    settings.split_china = true;
    let rules = build_rules(&settings);
    let cn = explain_rule(&rules, "www.example.cn");
    assert!(cn.contains("DOMAIN-SUFFIX,cn,DIRECT"), "{cn}");
    let private = explain_rule(&rules, "192.168.1.10");
    assert!(
        private.contains("IP-CIDR,192.168.0.0/16,DIRECT"),
        "{private}"
    );
    let foreign = explain_rule(&rules, "github.com");
    assert!(foreign.contains("MATCH,GAME"), "{foreign}");
    assert!(explain_rule(&rules, "  ").contains("请输入"));
}
