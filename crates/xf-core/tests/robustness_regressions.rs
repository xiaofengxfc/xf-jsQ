//! 0.8.2 可用性修复的回归测试。
//!
//! 这些用例对应"一条坏数据就让整份内核配置非法"或"选路选到错的地方"的历史故障：
//! 内核只校验一次整份配置，任何一条节点不合法都会让**所有**节点都用不了。

use serde_json::{json, Map, Value};
use xf_core::config::{build_config, ConfigSettings, TunnelMode};
use xf_core::protocols::{parse_node_uri, proxy_from_clash, sanitize_proxy, ProxyNode};
use xf_core::settings::Settings;
use xf_core::subscription::parse_subscription;

fn node_from(value: Value) -> ProxyNode {
    let map: Map<String, Value> = match value {
        Value::Object(map) => map,
        other => panic!("需要对象，实际是 {other}"),
    };
    proxy_from_clash(&map, 0)
}

fn names(config: &xf_core::config::MihomoConfig) -> Vec<String> {
    config
        .proxies
        .iter()
        .filter_map(|item| item.get("name").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

fn group(config: &xf_core::config::MihomoConfig, name: &str) -> Vec<String> {
    config
        .proxy_groups
        .iter()
        .find(|item| item.name == name)
        .map(|item| item.proxies.clone())
        .unwrap_or_default()
}

/// 两个订阅里有同名节点时不能撞名：重名会让内核拒绝整份配置。
#[test]
fn duplicate_node_names_are_made_unique() {
    let nodes = vec![
        node_from(
            json!({"name": "香港 01", "type": "ss", "server": "1.1.1.1", "port": 8388, "cipher": "aes-128-gcm", "password": "p"}),
        ),
        node_from(
            json!({"name": "香港 01", "type": "ss", "server": "2.2.2.2", "port": 8388, "cipher": "aes-128-gcm", "password": "p"}),
        ),
    ];
    let built =
        build_config(&nodes, TunnelMode::System, &ConfigSettings::default()).expect("应生成成功");
    let unique = names(&built.config);
    assert_eq!(unique.len(), 2);
    assert_ne!(unique[0], unique[1], "重名节点必须改名: {unique:?}");
    // 分组引用的是改名后的名字，否则内核会报 proxy not found。
    let referenced = group(&built.config, "GAME");
    for name in &unique {
        assert!(
            referenced.contains(name),
            "GAME 组缺少 {name}: {referenced:?}"
        );
    }
}

/// 节点名叫 AUTO / GAME 时不能进同名分组：那会构成自引用环，整份配置非法。
#[test]
fn node_names_cannot_collide_with_group_names() {
    let nodes = vec![
        node_from(
            json!({"name": "AUTO", "type": "ss", "server": "1.1.1.1", "port": 8388, "cipher": "aes-128-gcm", "password": "p"}),
        ),
        node_from(
            json!({"name": "GAME", "type": "ss", "server": "2.2.2.2", "port": 8388, "cipher": "aes-128-gcm", "password": "p"}),
        ),
    ];
    let built =
        build_config(&nodes, TunnelMode::System, &ConfigSettings::default()).expect("应生成成功");
    for name in names(&built.config) {
        assert_ne!(name, "AUTO");
        assert_ne!(name, "GAME");
    }
    for name in ["AUTO", "GAME"] {
        let members = group(&built.config, name);
        assert!(
            !members.iter().any(|item| item == name),
            "{name} 组不能引用自己: {members:?}"
        );
    }
}

/// 宽松回退解析遇到嵌套块（`ws-opts:`）时不能把它拍成字符串：内核会拒绝整份配置。
#[test]
fn loose_yaml_fallback_does_not_flatten_nested_options() {
    // 制表符缩进会让 serde_yaml 整体失败，从而走到 fallback 解析。
    let text = concat!(
        "proxies:\n",
        "\t- name: HK ws node\n",
        "\t  type: vless\n",
        "\t  server: 1.2.3.4\n",
        "\t  port: 443\n",
        "\t  uuid: 11111111-1111-1111-1111-111111111111\n",
        "\t  network: ws\n",
        "\t  ws-opts:\n",
        "\t    path: /ws\n",
        "\t    headers:\n",
        "\t      Host: b.example.com\n",
    );
    let parsed = parse_subscription(text, "https://example.com/sub", 0).expect("应能回退解析");
    assert_eq!(parsed.nodes.len(), 1);
    for node in &parsed.nodes {
        if let Some(value) = node.proxy.get("ws-opts") {
            assert!(
                value.is_object(),
                "ws-opts 必须是对象，否则内核拒绝整份配置: {value}"
            );
        }
        // 子字段不该被摊到节点顶层。
        assert!(node.proxy.get("path").is_none(), "嵌套字段被摊平了");
    }
}

/// 节点名已经带 `#2` 时，去重仍要产出唯一名字（面板自己就会这么起名）。
#[test]
fn subscription_dedupe_handles_existing_suffixes() {
    let body = base64_ss_list();
    let parsed = parse_subscription(&body, "https://example.com/sub", 0).expect("应解析成功");
    let names: Vec<&str> = parsed.nodes.iter().map(|node| node.name.as_str()).collect();
    let unique: std::collections::HashSet<&&str> = names.iter().collect();
    assert_eq!(names.len(), 3);
    assert_eq!(unique.len(), 3, "重名没去干净: {names:?}");
}

fn base64_ss_list() -> String {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    let lines = [
        "ss://YWVzLTEyOC1nY206cA==@1.1.1.1:8388#A",
        "ss://YWVzLTEyOC1nY206cA==@2.2.2.2:8388#A",
        "ss://YWVzLTEyOC1nY206cA==@3.3.3.3:8388#A%20%232",
    ];
    STANDARD.encode(lines.join("\n"))
}

/// `https://` 节点必须在 443 上走 TLS，否则永远连不上。
#[test]
fn https_proxy_nodes_enable_tls() {
    let node = parse_node_uri("https://user:pass@1.2.3.4:8443#HTTPS", 0).expect("应解析成功");
    assert_eq!(node.kind, "http");
    assert_eq!(
        node.proxy.get("tls").and_then(Value::as_bool),
        Some(true),
        "https 节点没有打开 tls"
    );
}

/// 加密方式大小写不统一、或是内核不认识的名字，都会让整份配置失败。
#[test]
fn shadowsocks_cipher_is_normalized_or_rejected() {
    let ok = sanitize_proxy(&Map::from_iter(
        [("type".to_string(), Value::String("ss".to_string()))]
            .into_iter()
            .chain(Map::from_iter([
                ("server".to_string(), Value::String("1.2.3.4".to_string())),
                ("port".to_string(), json!(8388)),
                (
                    "cipher".to_string(),
                    Value::String("AES-256-GCM".to_string()),
                ),
                ("password".to_string(), Value::String("p".to_string())),
            ])),
    ))
    .expect("大小写不同的合法加密方式应被接受");
    assert_eq!(
        ok.get("cipher").and_then(Value::as_str),
        Some("aes-256-gcm")
    );

    let mut bad = vec![
        ("type".to_string(), Value::String("ss".to_string())),
        ("server".to_string(), Value::String("1.2.3.4".to_string())),
        ("port".to_string(), json!(8388)),
        (
            "cipher".to_string(),
            Value::String("rc4-md5-xxx".to_string()),
        ),
    ];
    bad.push(("password".to_string(), Value::String("p".to_string())));
    assert!(
        sanitize_proxy(&Map::from_iter(bad)).is_err(),
        "内核不认识的加密方式应丢弃该节点"
    );
}

/// REALITY short-id 必须是十六进制，且不能超过 8 字节。
#[test]
fn reality_short_id_is_validated() {
    let build = |short_id: &str| {
        let mut proxy = Map::new();
        proxy.insert("type".to_string(), Value::String("vless".to_string()));
        proxy.insert("server".to_string(), Value::String("1.2.3.4".to_string()));
        proxy.insert("port".to_string(), json!(443));
        proxy.insert("tls".to_string(), Value::Bool(true));
        proxy.insert(
            "reality-opts".to_string(),
            json!({"public-key": "A".repeat(43), "short-id": short_id}),
        );
        proxy
    };
    assert!(sanitize_proxy(&build("")).is_ok());
    assert!(sanitize_proxy(&build("0123abcd")).is_ok());
    assert!(
        sanitize_proxy(&build("zzzz")).is_err(),
        "非十六进制应被拒绝"
    );
    assert!(
        sanitize_proxy(&build("0123456789abcdef0123")).is_err(),
        "超长 short-id 应被拒绝"
    );
}

/// hysteria2 开了 obfs 却没有密码：内核会拒整份配置。
#[test]
fn hysteria2_obfs_requires_password() {
    let mut proxy = Map::new();
    proxy.insert("type".to_string(), Value::String("hysteria2".to_string()));
    proxy.insert("server".to_string(), Value::String("1.2.3.4".to_string()));
    proxy.insert("port".to_string(), json!(443));
    proxy.insert("password".to_string(), Value::String("p".to_string()));
    proxy.insert("obfs".to_string(), Value::String("salamander".to_string()));
    assert!(sanitize_proxy(&proxy).is_err(), "缺 obfs-password 应被拒绝");

    proxy.insert(
        "obfs-password".to_string(),
        Value::String("secret".to_string()),
    );
    assert!(sanitize_proxy(&proxy).is_ok());

    proxy.insert("obfs".to_string(), Value::String("bogus".to_string()));
    assert!(sanitize_proxy(&proxy).is_err(), "不认识的 obfs 应被拒绝");
}

/// hysteria2 的端口跳跃在 Clash 条目里可能只写 mport：内核只认 ports，必须转过去。
#[test]
fn hysteria2_mport_becomes_ports() {
    let mut proxy = Map::new();
    proxy.insert("type".to_string(), Value::String("hysteria2".to_string()));
    proxy.insert("server".to_string(), Value::String("1.2.3.4".to_string()));
    proxy.insert("port".to_string(), json!(35000));
    proxy.insert(
        "mport".to_string(),
        Value::String("35000-39000".to_string()),
    );
    proxy.insert("password".to_string(), Value::String("p".to_string()));
    let cleaned = sanitize_proxy(&proxy).expect("应通过清洗");
    assert_eq!(
        cleaned.get("ports").and_then(Value::as_str),
        Some("35000-39000")
    );
    assert!(cleaned.get("mport").is_none(), "内核不认的 mport 不应保留");

    proxy.insert("mport".to_string(), Value::String("bad".to_string()));
    let cleaned = sanitize_proxy(&proxy).expect("坏范围不能让整份配置失效");
    assert!(cleaned.get("ports").is_none());
    assert!(cleaned.get("mport").is_none());
}

/// `chacha20-poly1305` 是 `chacha20-ietf-poly1305` 的别名：内核只认后者。
#[test]
fn a_broken_number_does_not_drop_the_subscription_url() {
    let text = r#"{"subscriptionUrl":"https://example.com/sub","samples":-1,"mixedPort":60.5,"selectedNode":"香港 01"}"#;
    let settings = Settings::parse(text);
    assert_eq!(settings.subscription_url, "https://example.com/sub");
    assert_eq!(settings.selected_node, "香港 01");
    assert_eq!(settings.samples, 0);
}

/// 某个字段类型不对（这里塞了个数组）时，只能丢那一个字段，别连带丢掉订阅地址。
#[test]
fn a_broken_field_keeps_the_other_settings() {
    let text = r#"{"subscriptionUrl":"https://example.com/sub","selectedNode":"香港 01","autoSelect":[1,2],"tunStack":{"a":1}}"#;
    let settings = Settings::parse(text);
    assert_eq!(settings.subscription_url, "https://example.com/sub");
    assert_eq!(settings.selected_node, "香港 01");
    assert!(settings.auto_select, "坏字段应回落默认");
    assert_eq!(settings.tun_stack, "mixed", "坏字段应回落默认");
}

/// `chacha20-poly1305` 是 `chacha20-ietf-poly1305` 的别名：内核只认后者。
#[test]
fn shadowsocks_cipher_aliases_are_canonicalized() {
    let mut proxy = Map::new();
    proxy.insert("type".to_string(), Value::String("ss".to_string()));
    proxy.insert("server".to_string(), Value::String("1.2.3.4".to_string()));
    proxy.insert("port".to_string(), json!(8388));
    proxy.insert(
        "cipher".to_string(),
        Value::String("chacha20-poly1305".to_string()),
    );
    proxy.insert("password".to_string(), Value::String("p".to_string()));
    let clean = sanitize_proxy(&proxy).expect("别名应被接受");
    assert_eq!(
        clean.get("cipher").and_then(Value::as_str),
        Some("chacha20-ietf-poly1305")
    );
}

/// `2022-blake3-*` 的密码是密钥：长度不对时内核拒绝整份配置，只能丢这条节点。
#[test]
fn shadowsocks_2022_requires_a_proper_key() {
    let build = |cipher: &str, password: &str| {
        let mut proxy = Map::new();
        proxy.insert("type".to_string(), Value::String("ss".to_string()));
        proxy.insert("server".to_string(), Value::String("1.2.3.4".to_string()));
        proxy.insert("port".to_string(), json!(8388));
        proxy.insert("cipher".to_string(), Value::String(cipher.to_string()));
        proxy.insert("password".to_string(), Value::String(password.to_string()));
        proxy
    };
    // 16 字节密钥配 aes-128 合法；配 aes-256 需要 32 字节。
    assert!(sanitize_proxy(&build(
        "2022-blake3-aes-128-gcm",
        "AAAAAAAAAAAAAAAAAAAAAA=="
    ))
    .is_ok());
    assert!(sanitize_proxy(&build(
        "2022-blake3-aes-256-gcm",
        "AAAAAAAAAAAAAAAAAAAAAA=="
    ))
    .is_err());
    assert!(sanitize_proxy(&build("2022-blake3-aes-128-gcm", "plain-password")).is_err());
}

/// 一条含空字段或逗号的规则会让内核拒绝整份配置：所有规则都必须是完整的三段式。
#[test]
fn every_generated_rule_is_a_well_formed_triple() {
    let settings = ConfigSettings::default();
    let rules = xf_core::config::build_rules(&settings);
    assert!(!rules.is_empty());
    for rule in &rules {
        let parts: Vec<&str> = rule.split(',').collect();
        assert!(parts.len() >= 2, "规则缺少逗号分隔: {rule}");
        assert!(
            parts.iter().all(|part| !part.trim().is_empty()),
            "规则里出现空字段: {rule}"
        );
        if parts[0].starts_with("MATCH") {
            assert_eq!(parts.len(), 2, "MATCH 规则只带一个目标: {rule}");
        } else {
            assert!(parts.len() >= 3, "分流规则缺少策略段: {rule}");
        }
    }
}
