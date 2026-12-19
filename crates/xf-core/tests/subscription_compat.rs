//! 订阅解析兼容性：对照 0.7.5 的 test/subscription.test.js。

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use xf_core::protocols::Origin;
use xf_core::subscription::{
    looks_like_clash_yaml, parse_subscription, update_due, SubscriptionFormat,
};

const NOW_MS: i64 = 1_766_000_000_123;

#[test]
fn parses_base64_uri_list() {
    let lines = [
        "trojan://pass@1.1.1.1:443?sni=example.com#Trojan%20A",
        "hysteria2://pass@2.2.2.2:443?sni=example.com#HY2%20B",
    ];
    let encoded = STANDARD.encode(lines.join("\n"));
    let result = parse_subscription(&encoded, "", NOW_MS).expect("应解析成功");
    assert_eq!(result.format, SubscriptionFormat::Uri);
    assert_eq!(result.format.as_str(), "uri");
    assert_eq!(result.nodes.len(), 2);
    assert_eq!(result.nodes[0].name, "Trojan A");
    assert_eq!(result.nodes[1].kind, "hysteria2");
    assert_eq!(result.nodes[0].origin, Origin::Uri);
    assert_eq!(result.nodes[1].id, "n2");
    assert_eq!(result.imported_at, "2025-12-17T19:33:20.123Z");
}

#[test]
fn parses_clash_yaml() {
    let yaml = [
        "mixed-port: 7890",
        "proxies:",
        "  - name: Clash Trojan",
        "    type: trojan",
        "    server: 3.3.3.3",
        "    port: 443",
        "    password: pass",
        "    sni: example.com",
        "  - name: Clash SS",
        "    type: ss",
        "    server: 4.4.4.4",
        "    port: 8388",
        "    cipher: aes-256-gcm",
        "    password: pass",
    ]
    .join("\n");
    let result = parse_subscription(&yaml, "https://example.com/sub", NOW_MS).expect("应解析成功");
    assert_eq!(result.format, SubscriptionFormat::Clash);
    assert_eq!(result.nodes.len(), 2);
    assert_eq!(result.nodes[0].name, "Clash Trojan");
    assert_eq!(result.nodes[1].kind, "ss");
    assert_eq!(result.source, "https://example.com/sub");
    assert!(result.errors.is_empty());
}

#[test]
fn provider_info_entries_are_dropped_at_import() {
    // 机场会把「剩余流量 / 套餐到期」写成一条能测通的假节点，导入时就该丢掉：
    // 留着会被测速当成线路，还可能因为"最快"被自动选路挑中。
    let yaml = [
        "mixed-port: 7890",
        "proxies:",
        "  - name: 🇭🇰 香港 01",
        "    type: trojan",
        "    server: 3.3.3.3",
        "    port: 443",
        "    password: pass",
        "    sni: example.com",
        "  - name: 剩余流量：968.02 GB",
        "    type: trojan",
        "    server: 5.5.5.5",
        "    port: 443",
        "    password: pass",
        "  - name: 套餐到期：长期有效",
        "    type: trojan",
        "    server: 5.5.5.6",
        "    port: 443",
        "    password: pass",
        "  - name: 🇯🇵 HY2-shlii-日本大流量落地",
        "    type: trojan",
        "    server: 6.6.6.6",
        "    port: 443",
        "    password: pass",
    ]
    .join("\n");
    let result = parse_subscription(&yaml, "", NOW_MS).expect("应解析成功");
    let names: Vec<&str> = result.nodes.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(names, vec!["🇭🇰 香港 01", "🇯🇵 HY2-shlii-日本大流量落地"]);
}

#[test]
fn malformed_yaml_falls_back_to_the_lenient_section_parser() {
    // 用制表符缩进：YAML 规范禁止，解析器会直接拒绝整份文档。
    // 个别机场的配置就是这样，旧版为它们保留了一条手写段解析的回退。
    let text = "mixed-port: 7890\nproxies:\n\t- name: Fallback Trojan\n\t  type: trojan\n\t  server: 3.3.3.3\n\t  port: 443\n\t  password: pass\n\t- name: Fallback SS\n\t  type: ss\n\t  server: 4.4.4.4\n\t  port: 8388\n\t  cipher: aes-256-gcm\n\t  password: pass\nproxy-groups: []\n";
    let result = parse_subscription(text, "", NOW_MS).expect("回退应把节点捞出来");
    assert_eq!(result.format, SubscriptionFormat::Clash);
    assert_eq!(result.nodes.len(), 2, "两个节点都应被救回来");
    assert_eq!(result.nodes[0].name, "Fallback Trojan");
    assert_eq!(result.nodes[1].kind, "ss");
}

#[test]
fn duplicate_names_get_a_suffix() {
    let lines = ["trojan://a@1.1.1.1:443#相同", "trojan://b@2.2.2.2:443#相同"];
    let encoded = STANDARD.encode(lines.join("\n"));
    let result = parse_subscription(&encoded, "", NOW_MS).expect("应解析成功");
    let names: Vec<&str> = result.nodes.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(names, vec!["相同", "相同 #2"]);
    // 改名后 proxy 里的 name 也要同步，否则内核里会出现两个同名节点。
    assert_eq!(
        result.nodes[1].proxy.get("name").and_then(|v| v.as_str()),
        Some("相同 #2")
    );
}

#[test]
fn skips_broken_links_but_keeps_good_ones() {
    let lines = ["ftp://bad", "trojan://pass@1.1.1.1:443#Good"];
    let encoded = STANDARD.encode(lines.join("\n"));
    let result = parse_subscription(&encoded, "", NOW_MS).expect("应解析成功");
    assert_eq!(result.nodes.len(), 1);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(result.errors[0].line, "ftp://bad");
}

#[test]
fn empty_or_unusable_content_is_an_error() {
    assert!(parse_subscription("", "", NOW_MS).is_err());
    assert!(parse_subscription("   ", "", NOW_MS).is_err());
    // 既不是 Clash，也不是能解出链接的 Base64。
    let error = parse_subscription("hello world", "", NOW_MS).expect_err("应报错");
    assert!(
        error.message.contains("既不是 Clash YAML"),
        "{}",
        error.message
    );
    // 全部节点都是坏的：要把第一条错误带出来，而不是只说"没有节点"。
    let all_bad = STANDARD.encode("ftp://bad\nquic://bad");
    let error = parse_subscription(&all_bad, "", NOW_MS).expect_err("应报错");
    assert!(
        error.message.contains("没有解析出任何节点"),
        "{}",
        error.message
    );
    assert!(error.message.contains("不支持的协议"), "{}", error.message);
}

#[test]
fn auto_update_due_follows_import_time_and_interval() {
    let imported = "2025-12-17T19:33:20.123Z";
    let hour = 60;
    // 刚导入不到一小时：不刷新。
    assert!(!update_due(imported, NOW_MS + 30 * 60_000, hour));
    // 满一小时：到期。
    assert!(update_due(imported, NOW_MS + 60 * 60_000, hour));
    // 超过一天：肯定到期。
    assert!(update_due(imported, NOW_MS + 25 * 60 * 60_000, 24 * hour));
    // 缺失/损坏的时间按到期处理，旧数据至少会被自动刷新一次。
    assert!(update_due("", NOW_MS, hour));
    assert!(update_due("not a date", NOW_MS, hour));
    // 时间在未来（时钟回拨）不算到期，避免刚导入就被反复刷新。
    assert!(!update_due(imported, NOW_MS - 60_000, hour));
    // 间隔低于下限时按 5 分钟算。
    assert!(!update_due(imported, NOW_MS + 60_000, 0));
    assert!(update_due(imported, NOW_MS + 5 * 60_000, 0));
}

#[test]
fn detects_clash_by_top_level_keys_only() {
    assert!(looks_like_clash_yaml("proxies:\n  - name: a"));
    assert!(looks_like_clash_yaml("mixed-port: 7890"));
    assert!(looks_like_clash_yaml("  proxy-groups: []"));
    // 节点名里出现同样的词不算 Clash 配置。
    assert!(!looks_like_clash_yaml("# proxies: 这只是一行注释"));
    assert!(!looks_like_clash_yaml("trojan://a@1.1.1.1:443#port"));
}
