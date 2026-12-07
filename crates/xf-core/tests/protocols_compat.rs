//! 协议解析兼容性：对照 0.7.5 的 test/protocols.test.js 逐条搬过来。

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use serde_json::{json, Map, Value};
use xf_core::protocols::{filter_clash_proxies, parse_node_uri, sanitize_proxy, Origin, ProxyNode};

fn text(node: &ProxyNode, key: &str) -> Option<String> {
    node.proxy
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn flag(node: &ProxyNode, key: &str) -> Option<bool> {
    node.proxy.get(key).and_then(Value::as_bool)
}

fn nested(node: &ProxyNode, outer: &str, inner: &str) -> Option<String> {
    node.proxy
        .get(outer)?
        .get(inner)?
        .as_str()
        .map(str::to_string)
}

fn proxy_map(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("需要对象，实际是 {other}"),
    }
}

#[test]
fn parses_hysteria2() {
    let node = parse_node_uri(
        "hysteria2://pass123@1.2.3.4:443?sni=example.com&insecure=1&obfs=salamander&obfs-password=abc&up=50&down=200#HY2%20Test",
        0,
    )
    .expect("应解析成功");
    assert_eq!(node.kind, "hysteria2");
    assert_eq!(node.server, "1.2.3.4");
    assert_eq!(node.port, 443);
    assert_eq!(node.name, "HY2 Test");
    assert_eq!(node.id, "n1");
    assert_eq!(node.origin, Origin::Uri);
    assert_eq!(text(&node, "password").as_deref(), Some("pass123"));
    assert_eq!(text(&node, "sni").as_deref(), Some("example.com"));
    assert_eq!(flag(&node, "skip-cert-verify"), Some(true));
    assert_eq!(text(&node, "obfs").as_deref(), Some("salamander"));
    assert_eq!(text(&node, "obfs-password").as_deref(), Some("abc"));
}

#[test]
fn parses_vless_ws_tls() {
    let node = parse_node_uri(
        "vless://uuid-1234@5.6.7.8:443?security=tls&type=ws&host=cdn.example.com&path=%2Fws&sni=cdn.example.com&fp=chrome#VLESS%20Test",
        0,
    )
    .expect("应解析成功");
    assert_eq!(node.kind, "vless");
    assert_eq!(text(&node, "uuid").as_deref(), Some("uuid-1234"));
    assert_eq!(text(&node, "network").as_deref(), Some("ws"));
    assert_eq!(nested(&node, "ws-opts", "path").as_deref(), Some("/ws"));
    assert_eq!(
        node.proxy["ws-opts"]["headers"]["Host"].as_str(),
        Some("cdn.example.com")
    );
    assert_eq!(
        text(&node, "servername").as_deref(),
        Some("cdn.example.com")
    );
    assert_eq!(text(&node, "client-fingerprint").as_deref(), Some("chrome"));
}

#[test]
fn parses_vmess_ws() {
    let payload = json!({
        "v": "2",
        "ps": "VMess Test",
        "add": "6.7.8.9",
        "port": 8080,
        "id": "vmess-uuid",
        "aid": 0,
        "scy": "auto",
        "net": "ws",
        "type": "none",
        "host": "vm.example.com",
        "path": "/vm",
        "tls": "tls",
    });
    let uri = format!("vmess://{}", STANDARD.encode(payload.to_string()));
    let node = parse_node_uri(&uri, 0).expect("应解析成功");
    assert_eq!(node.kind, "vmess");
    assert_eq!(node.server, "6.7.8.9");
    assert_eq!(node.port, 8080);
    assert_eq!(text(&node, "uuid").as_deref(), Some("vmess-uuid"));
    assert_eq!(text(&node, "network").as_deref(), Some("ws"));
    assert_eq!(nested(&node, "ws-opts", "path").as_deref(), Some("/vm"));
    assert_eq!(flag(&node, "tls"), Some(true));
    assert_eq!(node.name, "VMess Test");
}

#[test]
fn parses_shadowsocks() {
    let credentials = STANDARD.encode("aes-256-gcm:password");
    let uri = format!("ss://{credentials}@9.9.9.9:8388#SS%20Test");
    let node = parse_node_uri(&uri, 0).expect("应解析成功");
    assert_eq!(node.kind, "ss");
    assert_eq!(text(&node, "cipher").as_deref(), Some("aes-256-gcm"));
    assert_eq!(text(&node, "password").as_deref(), Some("password"));
    assert_eq!(node.port, 8388);
}

#[test]
fn parses_trojan() {
    let node = parse_node_uri("trojan://secret@1.1.1.1:443?sni=example.com#Trojan", 0)
        .expect("应解析成功");
    assert_eq!(node.kind, "trojan");
    assert_eq!(text(&node, "password").as_deref(), Some("secret"));
    assert_eq!(text(&node, "sni").as_deref(), Some("example.com"));
}

#[test]
fn parses_tuic() {
    let node = parse_node_uri(
        "tuic://uuid-1:pass-1@2.2.2.2:443?sni=example.com&congestion_control=bbr&alpn=h3#TUIC",
        0,
    )
    .expect("应解析成功");
    assert_eq!(node.kind, "tuic");
    assert_eq!(text(&node, "uuid").as_deref(), Some("uuid-1"));
    assert_eq!(text(&node, "password").as_deref(), Some("pass-1"));
    assert_eq!(text(&node, "congestion-controller").as_deref(), Some("bbr"));
}

#[test]
fn rejects_unknown_scheme() {
    let error = parse_node_uri("ftp://1.2.3.4:21#x", 0).expect_err("应被拒绝");
    assert!(
        error.message.contains("不支持的协议"),
        "实际信息: {}",
        error.message
    );
}

#[test]
fn https_link_becomes_http_proxy() {
    let node = parse_node_uri("https://user:pass@1.2.3.4:8443#HTTPS 代理", 0).expect("应解析成功");
    assert_eq!(node.kind, "http");
    assert_eq!(text(&node, "type").as_deref(), Some("http"));
    assert_eq!(text(&node, "username").as_deref(), Some("user"));
}

#[test]
fn rejects_invalid_reality_key_while_parsing() {
    let error = parse_node_uri(
        "vless://uuid@1.2.3.4:443?security=reality&pbk=abc&sid=1234&type=tcp#reality",
        0,
    )
    .expect_err("应被拒绝");
    assert!(
        error.message.contains("REALITY public-key 无效"),
        "实际信息: {}",
        error.message
    );
}

#[test]
fn keeps_valid_reality_key_and_fills_vision_flow() {
    let key = URL_SAFE_NO_PAD.encode([7_u8; 32]);
    let uri =
        format!("vless://uuid@1.2.3.4:443?security=reality&pbk={key}&sid=1234&type=tcp#reality");
    let node = parse_node_uri(&uri, 0).expect("应解析成功");
    assert_eq!(
        nested(&node, "reality-opts", "public-key").as_deref(),
        Some(key.as_str())
    );
    assert_eq!(text(&node, "flow").as_deref(), Some("xtls-rprx-vision"));
}

#[test]
fn sanitize_drops_types_the_core_rejects() {
    let https = proxy_map(json!({
        "name": "x", "type": "https", "server": "1.2.3.4", "port": 443
    }));
    let cleaned = sanitize_proxy(&https).expect("https 应被接受");
    assert_eq!(cleaned.get("type").and_then(Value::as_str), Some("http"));
    assert_eq!(cleaned.get("tls").and_then(Value::as_bool), Some(true));

    let unknown = proxy_map(json!({
        "name": "y", "type": "quic", "server": "1.2.3.4", "port": 443
    }));
    let error = sanitize_proxy(&unknown).expect_err("未知类型应被拒绝");
    assert!(error.contains("不支持的协议类型"), "实际信息: {error}");
}

#[test]
fn one_bad_clash_node_does_not_sink_the_rest() {
    let proxies = vec![
        json!({ "name": "好节点", "type": "vless", "server": "1.2.3.4", "port": 443, "uuid": "u" }),
        json!({
            "name": "坏 REALITY", "type": "vless", "server": "1.2.3.5", "port": 443, "uuid": "u",
            "reality-opts": { "public-key": "abc" }
        }),
        json!({ "name": "未知类型", "type": "quic", "server": "1.2.3.6", "port": 443 }),
    ];
    let (nodes, errors) = filter_clash_proxies(&proxies, 0);
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].name, "好节点");
    assert_eq!(nodes[0].id, "n1");
    assert_eq!(nodes[0].origin, Origin::Clash);
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].name, "坏 REALITY");
}
