//! 节点 URI 与 Clash 代理条目的解析、清洗。
//!
//! 这一层只做纯字符串与 JSON 处理，桌面端和 Android 端共用同一份实现。
//! 代理条目刻意保留成 `serde_json::Map`：Clash 订阅里有大量本程序不关心的字段，
//! 原样带进内核配置才是对的，逐个建类型反而会丢字段。
//!
//! 校验规则照抄 mihomo 自身的加载规则——配置里只要混进一个它不认识的条目，
//! 整份配置会校验失败，表现就是"所有协议忽然都不能用"。

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{Map, Number, Value};
use std::collections::HashMap;
use std::fmt;

pub type ProxyMap = Map<String, Value>;

/// mihomo 认的代理类型。不在这个集合里的一律丢弃并给出原因。
pub const MIHOMO_PROXY_TYPES: [&str; 14] = [
    "ss",
    "ssr",
    "vmess",
    "vless",
    "trojan",
    "hysteria",
    "hysteria2",
    "tuic",
    "socks5",
    "http",
    "wireguard",
    "snell",
    "anytls",
    "ssh",
];

/// `parse_node_uri` 能接的链接前缀。`https` 归到 http（mihomo 没有 https 这个代理类型）。
pub const SUPPORTED_PROTOCOLS: [&str; 12] = [
    "vless",
    "vmess",
    "trojan",
    "hysteria2",
    "hy2",
    "ss",
    "ssr",
    "tuic",
    "socks5",
    "socks",
    "http",
    "https",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError {
    pub message: String,
    pub uri: String,
}

impl ProtocolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            uri: String::new(),
        }
    }

    fn with_uri(message: impl Into<String>, uri: &str) -> Self {
        Self {
            message: message.into(),
            uri: uri.to_string(),
        }
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Uri,
    Clash,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Uri => "uri",
            Origin::Clash => "clash",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProxyNode {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub server: String,
    pub port: u16,
    pub uri: Option<String>,
    pub origin: Origin,
    pub proxy: ProxyMap,
}

/// 节点被丢弃的原因，保留节点名方便在界面上指名道姓。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClashError {
    pub name: String,
    pub message: String,
}

struct ParsedNode {
    kind: String,
    server: String,
    port: u16,
    proxy: ProxyMap,
    default_name: Option<String>,
}

// ---------------------------------------------------------------- 基础工具

/// 与 `decodeURIComponent` 对齐：解不出来就原样返回，不抛错。
pub fn safe_decode(value: &str) -> String {
    match percent_decode(value) {
        Some(text) => text,
        None => value.to_string(),
    }
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            out.push(high * 16 + low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn decode_base64(input: &str) -> Result<String, ProtocolError> {
    let normalized = input.trim().replace('-', "+").replace('_', "/");
    if normalized.is_empty() {
        return Err(ProtocolError::new("空的 Base64 内容"));
    }
    let legal = normalized
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '+' | '/' | '='));
    if !legal {
        return Err(ProtocolError::new("不是合法的 Base64"));
    }
    let mut padded = normalized;
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    let bytes = STANDARD
        .decode(padded.as_bytes())
        .map_err(|_| ProtocolError::new("不是合法的 Base64"))?;
    // Node 的 Buffer.toString("utf8") 对坏字节给替换字符，这里保持一致。
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 查询串解析成小写 key 的映射；`+` 不当作空格，和 `decodeURIComponent` 一致。
pub fn parse_query(query: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (key, value) = match part.find('=') {
            Some(index) => (&part[..index], &part[index + 1..]),
            None => (part, ""),
        };
        out.insert(safe_decode(key).to_lowercase(), safe_decode(value));
    }
    out
}

fn split_name(uri: &str) -> (&str, String) {
    match uri.find('#') {
        Some(index) => (
            &uri[..index],
            safe_decode(&uri[index + 1..]).trim().to_string(),
        ),
        None => (uri, String::new()),
    }
}

fn split_main_query(rest: &str) -> (&str, HashMap<String, String>) {
    match rest.find('?') {
        Some(index) => (
            rest[..index].trim_end_matches('/'),
            parse_query(&rest[index + 1..]),
        ),
        None => (rest.trim_end_matches('/'), HashMap::new()),
    }
}

fn split_credentials(main: &str) -> Result<(&str, &str), ProtocolError> {
    match main.rfind('@') {
        Some(index) => Ok((&main[..index], &main[index + 1..])),
        None => Err(ProtocolError::new("节点缺少认证信息")),
    }
}

fn split_host_port(value: &str) -> Result<(String, u16), ProtocolError> {
    let input = value.trim();
    let input = input.trim_start_matches('/');
    let input = input.trim_end_matches('/');
    let (host, port_text) = if let Some(stripped) = input.strip_prefix('[') {
        let end = stripped
            .find(']')
            .ok_or_else(|| ProtocolError::new("节点地址或端口无效"))?;
        let host = &stripped[..end];
        let port = stripped[end + 1..].strip_prefix(':').unwrap_or("");
        (host, port)
    } else {
        match input.rfind(':') {
            Some(index) => (&input[..index], &input[index + 1..]),
            None => (input, ""),
        }
    };
    if host.is_empty() {
        return Err(ProtocolError::new("节点地址或端口无效"));
    }
    let port: u32 = port_text
        .trim()
        .parse()
        .map_err(|_| ProtocolError::new("节点地址或端口无效"))?;
    if port == 0 || port > u16::MAX as u32 {
        return Err(ProtocolError::new("节点地址或端口无效"));
    }
    Ok((host.to_string(), port as u16))
}

fn map_str<'a>(map: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    map.get(key).map(String::as_str)
}

/// 空字符串在 JS 里是 falsy，查询串取值必须把空串当成"没有"。
fn query_value(map: &HashMap<String, String>, key: &str) -> Option<String> {
    map.get(key).filter(|value| !value.is_empty()).cloned()
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

fn put_str(map: &mut ProxyMap, key: &str, value: impl Into<String>) {
    map.insert(key.to_string(), Value::String(value.into()));
}

fn put_bool(map: &mut ProxyMap, key: &str, value: bool) {
    map.insert(key.to_string(), Value::Bool(value));
}

fn put_value(map: &mut ProxyMap, key: &str, value: Value) {
    map.insert(key.to_string(), value);
}

fn string_array(items: &[&str]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| Value::String((*item).to_string()))
            .collect(),
    )
}

// ---------------------------------------------------------------- 传输层

fn ws_options(query: &HashMap<String, String>, default_path: &str) -> Value {
    let mut options = ProxyMap::new();
    let path = query_value(query, "path").unwrap_or_else(|| default_path.to_string());
    put_str(&mut options, "path", path);
    let host = query_value(query, "host").or_else(|| query_value(query, "ws-host"));
    if let Some(host) = host {
        let mut headers = ProxyMap::new();
        put_str(&mut headers, "Host", host);
        put_value(&mut options, "headers", Value::Object(headers));
    }
    Value::Object(options)
}

fn tls_options(
    proxy: &mut ProxyMap,
    query: &HashMap<String, String>,
    fallback_host: &str,
    field: &str,
) {
    put_bool(proxy, "tls", true);
    let server_name = query_value(query, "sni")
        .or_else(|| query_value(query, "host"))
        .unwrap_or_else(|| fallback_host.to_string());
    put_str(proxy, field, server_name);
    let insecure = ["allowinsecure", "insecure", "allow_insecure"]
        .iter()
        .any(|key| map_str(query, key) == Some("1"));
    if insecure {
        put_bool(proxy, "skip-cert-verify", true);
    }
    if let Some(fingerprint) = query_value(query, "fp") {
        put_str(proxy, "client-fingerprint", fingerprint);
    }
    if let Some(alpn) = query_value(query, "alpn") {
        put_value(proxy, "alpn", split_list(&alpn));
    }
}

fn split_list(value: &str) -> Value {
    Value::Array(
        value
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(|item| Value::String(item.to_string()))
            .collect(),
    )
}

fn apply_transport(proxy: &mut ProxyMap, query: &HashMap<String, String>, network: &str) {
    match network {
        "ws" => {
            put_str(proxy, "network", "ws");
            put_value(proxy, "ws-opts", ws_options(query, "/"));
        }
        "grpc" => {
            put_str(proxy, "network", "grpc");
            let mut options = ProxyMap::new();
            let service = query_value(query, "servicename")
                .or_else(|| query_value(query, "service-name"))
                .unwrap_or_default();
            put_str(&mut options, "grpc-service-name", service);
            put_value(proxy, "grpc-opts", Value::Object(options));
        }
        "http" | "h2" => {
            put_str(proxy, "network", "http");
            let mut options = ProxyMap::new();
            put_str(&mut options, "method", "GET");
            let path = query_value(query, "path").unwrap_or_else(|| "/".to_string());
            put_value(&mut options, "path", string_array(&[path.as_str()]));
            if let Some(host) = query_value(query, "host") {
                let mut headers = ProxyMap::new();
                put_value(&mut headers, "Host", string_array(&[host.as_str()]));
                put_value(&mut options, "headers", Value::Object(headers));
            }
            put_value(proxy, "http-opts", Value::Object(options));
        }
        "" | "tcp" => {}
        other => {
            put_str(proxy, "network", other);
        }
    }
}

// ---------------------------------------------------------------- 各协议

fn parse_vless(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let (main, query) = split_main_query(&uri["vless://".len()..]);
    let (credentials, address) = split_credentials(main)?;
    let uuid = safe_decode(credentials).trim_start_matches('/').to_string();
    if uuid.is_empty() {
        return Err(ProtocolError::new("VLESS 缺少 UUID"));
    }
    let (host, port) = split_host_port(address)?;
    let network = map_str(&query, "type").unwrap_or("tcp").to_lowercase();
    let security = map_str(&query, "security").unwrap_or("none").to_lowercase();
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", "vless");
    put_str(&mut proxy, "server", host.clone());
    put_value(&mut proxy, "port", Value::Number(Number::from(port)));
    put_str(&mut proxy, "uuid", uuid);
    put_bool(&mut proxy, "udp", true);
    if let Some(flow) = query_value(&query, "flow") {
        put_str(&mut proxy, "flow", flow);
    }
    if matches!(security.as_str(), "tls" | "reality" | "xtls") {
        tls_options(&mut proxy, &query, &host, "servername");
    }
    if security == "reality" {
        let mut options = ProxyMap::new();
        put_str(
            &mut options,
            "public-key",
            map_str(&query, "pbk").unwrap_or(""),
        );
        put_str(
            &mut options,
            "short-id",
            map_str(&query, "sid").unwrap_or(""),
        );
        put_value(&mut proxy, "reality-opts", Value::Object(options));
    }
    apply_transport(&mut proxy, &query, &network);
    Ok(ParsedNode {
        kind: "vless".to_string(),
        server: host,
        port,
        proxy,
        default_name: None,
    })
}

fn parse_vmess(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let (main, _query) = split_main_query(&uri["vmess://".len()..]);
    let encoded = main.split(':').next().unwrap_or_default();
    let data: Value = decode_base64(encoded)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or_else(|| ProtocolError::new("VMess 链接不是合法的 Base64 JSON"))?;
    let host = json_field_str(&data, "add").trim().to_string();
    let port = json_field_number(&data, "port");
    let uuid = json_field_str(&data, "id");
    let port_valid = matches!(port, Some(value) if value >= 1.0 && value <= u16::MAX as f64);
    if host.is_empty() || !port_valid || uuid.trim().is_empty() {
        return Err(ProtocolError::new("VMess 缺少服务器地址、端口或 UUID"));
    }
    let port = port.unwrap_or_default() as u16;
    let network = {
        let raw = json_field_str(&data, "net");
        if raw.trim().is_empty() {
            "tcp".to_string()
        } else {
            raw.to_lowercase()
        }
    };
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", "vmess");
    put_str(&mut proxy, "server", host.clone());
    put_value(&mut proxy, "port", Value::Number(Number::from(port)));
    put_str(&mut proxy, "uuid", uuid);
    put_value(
        &mut proxy,
        "alterId",
        Value::Number(Number::from(
            json_field_number(&data, "aid").unwrap_or(0.0) as i64
        )),
    );
    let cipher = json_field_str(&data, "scy");
    put_str(
        &mut proxy,
        "cipher",
        if cipher.trim().is_empty() {
            "auto"
        } else {
            cipher
        },
    );
    put_bool(&mut proxy, "udp", true);
    let tls_value = data.get("tls");
    let tls_on = match tls_value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text.eq_ignore_ascii_case("tls"),
        _ => false,
    };
    if tls_on {
        put_bool(&mut proxy, "tls", true);
        let server_name = first_non_empty(&[
            json_field_str(&data, "sni"),
            json_field_str(&data, "host"),
            host.as_str(),
        ]);
        put_str(&mut proxy, "servername", server_name);
        put_bool(&mut proxy, "skip-cert-verify", true);
    }
    match network.as_str() {
        "ws" => {
            put_str(&mut proxy, "network", "ws");
            let mut options = ProxyMap::new();
            let path = json_field_str(&data, "path");
            put_str(
                &mut options,
                "path",
                if path.is_empty() { "/" } else { path },
            );
            let host_header = json_field_str(&data, "host");
            if !host_header.is_empty() {
                let mut headers = ProxyMap::new();
                put_str(&mut headers, "Host", host_header);
                put_value(&mut options, "headers", Value::Object(headers));
            }
            put_value(&mut proxy, "ws-opts", Value::Object(options));
        }
        "grpc" => {
            put_str(&mut proxy, "network", "grpc");
            let mut options = ProxyMap::new();
            put_str(
                &mut options,
                "grpc-service-name",
                json_field_str(&data, "path"),
            );
            put_value(&mut proxy, "grpc-opts", Value::Object(options));
        }
        "tcp" | "" => {}
        other => {
            put_str(&mut proxy, "network", other);
        }
    }
    let default_name = json_field_str(&data, "ps").trim().to_string();
    Ok(ParsedNode {
        kind: "vmess".to_string(),
        server: host,
        port,
        proxy,
        default_name: Some(default_name),
    })
}

fn parse_trojan(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let (main, query) = split_main_query(&uri["trojan://".len()..]);
    let (credentials, address) = split_credentials(main)?;
    let password = safe_decode(credentials);
    let (host, port) = split_host_port(address)?;
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", "trojan");
    put_str(&mut proxy, "server", host.clone());
    put_value(&mut proxy, "port", Value::Number(Number::from(port)));
    put_str(&mut proxy, "password", password);
    put_bool(&mut proxy, "udp", true);
    tls_options(&mut proxy, &query, &host, "sni");
    let network = map_str(&query, "type").unwrap_or("tcp").to_lowercase();
    apply_transport(&mut proxy, &query, &network);
    Ok(ParsedNode {
        kind: "trojan".to_string(),
        server: host,
        port,
        proxy,
        default_name: None,
    })
}

fn parse_hysteria2(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let scheme_end = uri
        .find("://")
        .ok_or_else(|| ProtocolError::new("不是合法的节点链接"))?;
    let (main, query) = split_main_query(&uri[scheme_end + 3..]);
    let (credentials, address) = split_credentials(main)?;
    let password = safe_decode(credentials);
    let (host, port) = split_host_port(address)?;
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", "hysteria2");
    put_str(&mut proxy, "server", host.clone());
    put_value(&mut proxy, "port", Value::Number(Number::from(port)));
    put_str(&mut proxy, "password", password);
    put_bool(&mut proxy, "udp", true);
    if let Some(sni) = query_value(&query, "sni") {
        put_str(&mut proxy, "sni", sni);
    }
    if ["insecure", "allowinsecure"]
        .iter()
        .any(|key| map_str(&query, key) == Some("1"))
    {
        put_bool(&mut proxy, "skip-cert-verify", true);
    }
    if let Some(obfs) = query_value(&query, "obfs") {
        put_str(&mut proxy, "obfs", obfs);
        if let Some(password) = query_value(&query, "obfs-password") {
            put_str(&mut proxy, "obfs-password", password);
        }
    }
    if let Some(fingerprint) = query_value(&query, "pinsha256") {
        put_str(&mut proxy, "fingerprint", fingerprint);
    }
    // 链路用的是端口跳跃：URI 里叫 mport，内核配置字段叫 ports；丢了它只会连固定端口超时。
    if let Some(ports) = query_value(&query, "mport").or_else(|| query_value(&query, "ports")) {
        put_str(&mut proxy, "ports", ports);
    }
    for key in ["up", "down"] {
        if let Some(raw) = query_value(&query, key) {
            let value = match raw.parse::<f64>() {
                Ok(number) if number.is_finite() => number_to_value(number),
                _ => Value::String(raw),
            };
            put_value(&mut proxy, key, value);
        }
    }
    Ok(ParsedNode {
        kind: "hysteria2".to_string(),
        server: host,
        port,
        proxy,
        default_name: None,
    })
}

fn parse_shadowsocks(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let rest = &uri["ss://".len()..];
    let (main, query) = split_main_query(rest);
    let (credentials_text, address);
    if main.contains('@') {
        let (credentials, address_part) = split_credentials(main)?;
        credentials_text = if credentials.contains(':') {
            safe_decode(credentials)
        } else {
            decode_base64(credentials)?
        };
        address = address_part.to_string();
    } else {
        let decoded = decode_base64(main)?;
        let (credentials, address_part) = split_credentials(&decoded)?;
        credentials_text = credentials.to_string();
        address = address_part.to_string();
    }
    let (host, port) = split_host_port(&address)?;
    let Some(colon) = credentials_text.find(':') else {
        return Err(ProtocolError::new("Shadowsocks 缺少加密方式或密码"));
    };
    let method = credentials_text[..colon].trim().to_string();
    let password = credentials_text[colon + 1..].to_string();
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", "ss");
    put_str(&mut proxy, "server", host.clone());
    put_value(&mut proxy, "port", Value::Number(Number::from(port)));
    put_str(&mut proxy, "cipher", method);
    put_str(&mut proxy, "password", password);
    put_bool(&mut proxy, "udp", true);
    let plugin = map_str(&query, "plugin").unwrap_or("");
    if plugin.starts_with("obfs-local") || plugin.starts_with("simple-obfs") {
        let options = parse_query(&plugin.split(';').skip(1).collect::<Vec<_>>().join("&"));
        put_str(&mut proxy, "plugin", "obfs");
        let mut plugin_opts = ProxyMap::new();
        put_str(
            &mut plugin_opts,
            "mode",
            query_value(&options, "obfs").unwrap_or_else(|| "http".to_string()),
        );
        put_str(
            &mut plugin_opts,
            "host",
            map_str(&options, "obfs-host").unwrap_or(""),
        );
        put_value(&mut proxy, "plugin-opts", Value::Object(plugin_opts));
    } else if plugin.starts_with("v2ray-plugin") {
        let options = parse_query(&plugin.split(';').skip(1).collect::<Vec<_>>().join("&"));
        put_str(&mut proxy, "plugin", "v2ray-plugin");
        let mut plugin_opts = ProxyMap::new();
        put_str(&mut plugin_opts, "mode", "websocket");
        put_str(
            &mut plugin_opts,
            "host",
            map_str(&options, "host").unwrap_or(""),
        );
        put_str(
            &mut plugin_opts,
            "path",
            query_value(&options, "path").unwrap_or_else(|| "/".to_string()),
        );
        put_bool(
            &mut plugin_opts,
            "tls",
            map_str(&options, "tls") == Some("true"),
        );
        put_value(&mut proxy, "plugin-opts", Value::Object(plugin_opts));
    }
    Ok(ParsedNode {
        kind: "ss".to_string(),
        server: host,
        port,
        proxy,
        default_name: None,
    })
}

fn parse_shadowsocks_r(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let decoded = decode_base64(&uri["ssr://".len()..])?;
    let (main, query_text) = match decoded.find("/?") {
        Some(index) => (&decoded[..index], &decoded[index + 2..]),
        None => (decoded.as_str(), ""),
    };
    let fields: Vec<&str> = main.split(':').collect();
    if fields.len() < 6 {
        return Err(ProtocolError::new("SSR 链接字段不完整"));
    }
    let password = decode_base64(fields[5])?;
    let port: u32 = fields[1]
        .trim()
        .parse()
        .map_err(|_| ProtocolError::new("节点地址或端口无效"))?;
    if port == 0 || port > u16::MAX as u32 {
        return Err(ProtocolError::new("节点地址或端口无效"));
    }
    let query = parse_query(query_text);
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", "ssr");
    put_str(&mut proxy, "server", fields[0]);
    put_value(&mut proxy, "port", Value::Number(Number::from(port as u16)));
    put_str(&mut proxy, "protocol", fields[2]);
    put_str(&mut proxy, "cipher", fields[3]);
    put_str(&mut proxy, "obfs", fields[4]);
    put_str(&mut proxy, "password", password);
    if let Some(param) = query_value(&query, "protocolparam") {
        let decoded = decode_base64(&param).unwrap_or_default();
        put_str(&mut proxy, "protocol-param", safe_decode(&decoded));
    }
    if let Some(param) = query_value(&query, "obfsparam") {
        let decoded = decode_base64(&param).unwrap_or_default();
        put_str(&mut proxy, "obfs-param", safe_decode(&decoded));
    }
    Ok(ParsedNode {
        kind: "ssr".to_string(),
        server: fields[0].to_string(),
        port: port as u16,
        proxy,
        default_name: None,
    })
}

fn parse_tuic(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let (main, query) = split_main_query(&uri["tuic://".len()..]);
    let (credentials, address) = split_credentials(main)?;
    let Some(colon) = credentials.find(':') else {
        return Err(ProtocolError::new("TUIC 缺少 UUID 或密码"));
    };
    let uuid = safe_decode(&credentials[..colon]);
    let password = safe_decode(&credentials[colon + 1..]);
    let (host, port) = split_host_port(address)?;
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", "tuic");
    put_str(&mut proxy, "server", host.clone());
    put_value(&mut proxy, "port", Value::Number(Number::from(port)));
    put_str(&mut proxy, "uuid", uuid);
    put_str(&mut proxy, "password", password);
    put_str(&mut proxy, "udp-relay-mode", "native");
    let controller = query_value(&query, "congestion_control")
        .or_else(|| query_value(&query, "congestion"))
        .unwrap_or_else(|| "bbr".to_string());
    put_str(&mut proxy, "congestion-controller", controller);
    if let Some(sni) = query_value(&query, "sni") {
        put_str(&mut proxy, "sni", sni);
    }
    if ["allowinsecure", "insecure"]
        .iter()
        .any(|key| map_str(&query, key) == Some("1"))
    {
        put_bool(&mut proxy, "skip-cert-verify", true);
    }
    if let Some(alpn) = query_value(&query, "alpn") {
        put_value(&mut proxy, "alpn", split_list(&alpn));
    }
    Ok(ParsedNode {
        kind: "tuic".to_string(),
        server: host,
        port,
        proxy,
        default_name: None,
    })
}

fn parse_socks(uri: &str, name: &str) -> Result<ParsedNode, ProtocolError> {
    let scheme_end = uri
        .find("://")
        .ok_or_else(|| ProtocolError::new("不是合法的节点链接"))?;
    let scheme = uri[..scheme_end].to_lowercase();
    let (main, _query) = split_main_query(&uri[scheme_end + 3..]);
    let mut username = String::new();
    let mut password = String::new();
    let address = match main.rfind('@') {
        Some(index) => {
            let userinfo = &main[..index];
            match userinfo.find(':') {
                Some(colon) => {
                    username = safe_decode(&userinfo[..colon]);
                    password = safe_decode(&userinfo[colon + 1..]);
                }
                None => username = safe_decode(userinfo),
            }
            &main[index + 1..]
        }
        None => main,
    };
    let (host, port) = split_host_port(address)?;
    let kind = match scheme.as_str() {
        "socks" => "socks5",
        "https" => "http",
        other => other,
    };
    let mut proxy = ProxyMap::new();
    put_str(&mut proxy, "name", name);
    put_str(&mut proxy, "type", kind);
    put_str(&mut proxy, "server", host.clone());
    put_value(&mut proxy, "port", Value::Number(Number::from(port)));
    put_bool(&mut proxy, "udp", kind == "socks5");
    // `https://user:pass@host:443` 的 443 上跑的是 TLS，不打开就变成明文 HTTP 打到 443，
    // 表现为"这条节点永远连不上"。mihomo 没有 https 类型，只能是 http + tls。
    if scheme == "https" {
        put_bool(&mut proxy, "tls", true);
    }
    if !username.is_empty() {
        put_str(&mut proxy, "username", username);
    }
    if !password.is_empty() {
        put_str(&mut proxy, "password", password);
    }
    Ok(ParsedNode {
        kind: kind.to_string(),
        server: host,
        port,
        proxy,
        default_name: None,
    })
}

fn json_field_str<'a>(data: &'a Value, key: &str) -> &'a str {
    data.get(key).and_then(Value::as_str).unwrap_or("")
}

fn json_field_number(data: &Value, key: &str) -> Option<f64> {
    match data.get(key) {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse().ok(),
        _ => None,
    }
}

fn number_to_value(number: f64) -> Value {
    match Number::from_f64(number) {
        Some(value) => Value::Number(value),
        None => Value::Null,
    }
}

fn first_non_empty(candidates: &[&str]) -> String {
    candidates
        .iter()
        .map(|item| item.trim())
        .find(|item| !item.is_empty())
        .unwrap_or("")
        .to_string()
}

// ---------------------------------------------------------------- 清洗与入口

fn base64_byte_length(value: &str) -> usize {
    let clean = value
        .trim_end_matches('=')
        .replace('-', "+")
        .replace('_', "/");
    clean.len() * 3 / 4
}

/// 机场写在节点列表里的「信息条目」，不是可以加速的线路。
///
/// 常见写法是 `剩余流量：968.02 GB`、`套餐到期：长期有效`：它们往往还指向一个真实入口，
/// 所以测速能测通，甚至可能比真正的线路还快——于是自动选路会把当前线路切到
/// 「套餐到期：长期有效」上，节点列表里也多出几条永远不该点的条目。
///
/// 判定刻意收窄成「关键词 + 分隔符或数值」：正常节点名里出现「流量」「官网」
/// （例如 `日本大流量落地`、`官网加速`）不能被误伤。
pub fn is_info_entry(name: &str) -> bool {
    // 长关键词在前：`套餐到期时间：…` 要先被 `套餐到期时间` 认掉，
    // 否则会被 `套餐到期` 截成「时间：…」而判不出来。
    const KEYWORDS: [&str; 11] = [
        "距离下次重置时间",
        "距离下次重置",
        "套餐到期时间",
        "流量重置时间",
        "剩余流量",
        "套餐到期",
        "到期时间",
        "下次重置",
        "订阅链接",
        "流量重置",
        "官网",
    ];
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    for keyword in KEYWORDS {
        let Some(rest) = name.strip_prefix(keyword) else {
            continue;
        };
        let rest = rest.trim_start();
        let first = rest.chars().next();
        // 关键词后面紧跟冒号或数字/日期，才是信息条目的写法。
        if first.is_none()
            || first.is_some_and(|value| "：:".contains(value) || value.is_ascii_digit())
        {
            return true;
        }
    }
    let lower = name.to_ascii_lowercase();
    [
        "traffic:",
        "expire:",
        "expire date:",
        "expires:",
        "website:",
        "reset:",
        "subscription:",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

/// 校验并清洗一条代理配置。返回清洗后的条目，或一条可读的丢弃原因。
pub fn sanitize_proxy(proxy: &ProxyMap) -> Result<ProxyMap, String> {
    let mut out = proxy.clone();
    let raw_type = value_to_string(proxy.get("type").unwrap_or(&Value::Null))
        .trim()
        .to_lowercase();
    // Clash 订阅里偶尔出现 "https" 类型，mihomo 没有这个名字，按 http + TLS 处理。
    let from_https = raw_type == "https";
    let kind = if from_https {
        "http".to_string()
    } else {
        raw_type
    };
    if !MIHOMO_PROXY_TYPES.contains(&kind.as_str()) {
        let shown = if kind.is_empty() {
            "未知"
        } else {
            kind.as_str()
        };
        return Err(format!("不支持的协议类型: {shown}"));
    }
    let server = value_to_string(proxy.get("server").unwrap_or(&Value::Null))
        .trim()
        .to_string();
    if server.is_empty() {
        return Err("缺少服务器地址".to_string());
    }
    as_port(proxy.get("port"))?;
    put_str(&mut out, "type", kind.as_str());
    if from_https {
        put_bool(&mut out, "tls", true);
    }
    // 这些字段在 Clash 里是嵌套 map，被写成字符串（宽松回退解析、手改订阅都会）时
    // 内核会拒绝**整份**配置——一条坏节点就让所有节点都起不来，所以先挡在这里。
    for key in [
        "ws-opts",
        "reality-opts",
        "grpc-opts",
        "http-opts",
        "plugin-opts",
        "smux-opts",
    ] {
        match out.get(key) {
            Some(Value::Object(_)) | None => {}
            Some(_) => return Err(format!("{key} 必须是对象")),
        }
    }
    match kind.as_str() {
        "vless" => normalize_reality(&mut out)?,
        "hysteria2" => normalize_hysteria2(&mut out)?,
        "ss" => normalize_ss(&mut out)?,
        "ssr" => {
            normalize_ss(&mut out)?;
            normalize_cipher(&mut out, "protocol", SSR_PROTOCOLS)?;
            normalize_cipher(&mut out, "obfs", SSR_OBFS)?;
        }
        _ => {}
    }
    normalize_ws_path(&mut out);
    normalize_alpn(&mut out);
    Ok(out)
}

/// mihomo 认的 Shadowsocks 加密方式（逐条用 `mihomo -t` 核对过）。
///
/// 写成大写（`AES-256-GCM`）在 Clash 订阅里很常见，统一转小写；剩下不认识的名字
/// 只能丢节点——留着它内核会拒绝整份配置。注意 `rc4`、`plain`、`*-cfb8` 这些
/// 看着像老写法，当前内核并不接受。
const SS_CIPHERS: &[&str] = &[
    "aes-128-gcm",
    "aes-192-gcm",
    "aes-256-gcm",
    "aes-128-gcm-siv",
    "aes-256-gcm-siv",
    "aes-128-ccm",
    "aes-192-ccm",
    "aes-256-ccm",
    "aes-128-cfb",
    "aes-192-cfb",
    "aes-256-cfb",
    "aes-128-ctr",
    "aes-192-ctr",
    "aes-256-ctr",
    "rc4-md5",
    "chacha20",
    "chacha20-ietf",
    "xchacha20",
    "chacha20-ietf-poly1305",
    "xchacha20-ietf-poly1305",
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305",
    "none",
];

/// 两种写法在内核里是同一套算法，但只认 `-ietf-` 那个名字。
fn canonical_cipher(name: &str) -> String {
    match name {
        "chacha20-poly1305" => "chacha20-ietf-poly1305".to_string(),
        "xchacha20-poly1305" => "xchacha20-ietf-poly1305".to_string(),
        other => other.to_string(),
    }
}

/// Shadowsocks 的加密方式校验 + 归一。
///
/// `2022-blake3-*` 的密码是**密钥**：必须是 16/32 字节的 base64，长度不对内核同样
/// 拒绝整份配置（报 bad key length），所以这里一并校验。
fn normalize_ss(out: &mut ProxyMap) -> Result<(), String> {
    let Some(value) = out.get("cipher").cloned() else {
        return Ok(());
    };
    let raw = value_to_string(&value).trim().to_lowercase();
    if raw.is_empty() {
        return Ok(());
    }
    let name = canonical_cipher(&raw);
    if !SS_CIPHERS.contains(&name.as_str()) {
        return Err(format!("不支持的 cipher: {name}"));
    }
    if name.starts_with("2022-blake3-") {
        let password = out.get("password").map(value_to_string).unwrap_or_default();
        let required = if name.contains("aes-128") { 16 } else { 32 };
        let decoded = STANDARD.decode(password.trim()).ok();
        if decoded.map(|bytes| bytes.len()) != Some(required) {
            return Err(format!("{name} 的密码必须是 {required} 字节的 base64 密钥"));
        }
    }
    put_str(out, "cipher", name.as_str());
    Ok(())
}

const SSR_PROTOCOLS: &[&str] = &[
    "origin",
    "verify_simple",
    "verify_sha1",
    "auth_sha1_v4",
    "auth_aes128_md5",
    "auth_aes128_sha1",
    "auth_chain_a",
    "auth_chain_b",
];

const SSR_OBFS: &[&str] = &[
    "plain",
    "http_simple",
    "http_post",
    "random_head",
    "tls1.2_ticket_auth",
    "tls1.2_ticket_fastauth",
];

/// 内核认的端口跳跃范围：`35000-39000` 或 `35000,39000`，逗号分隔，允许首尾空格。
/// 非法值会让内核拒绝整份配置，解不出来时只能丢掉这个字段。
fn clean_port_ranges(value: &str) -> Option<String> {
    let mut parts = Vec::new();
    for raw in value.split(',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let valid = if let Some((start, end)) = token.split_once('-') {
            match (start.trim().parse::<u16>(), end.trim().parse::<u16>()) {
                (Ok(start), Ok(end)) => start >= 1 && start <= end,
                _ => false,
            }
        } else {
            matches!(token.parse::<u16>(), Ok(port) if port >= 1)
        };
        if !valid {
            return None;
        }
        parts.push(token.to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(","))
    }
}

/// hysteria2 的 obfs 只支持 salamander，且必须带 obfs-password。
fn normalize_hysteria2(out: &mut ProxyMap) -> Result<(), String> {
    // 部分 Clash 订阅只写 mport（端口跳跃范围）：内核只认 ports，不转换就会一直连 base port。
    let from_ports = out.get("ports").map(value_to_string);
    let from_mport = out.get("mport").map(value_to_string);
    out.remove("ports");
    out.remove("mport");
    let ports = from_ports
        .as_deref()
        .and_then(clean_port_ranges)
        .or_else(|| from_mport.as_deref().and_then(clean_port_ranges));
    if let Some(ports) = ports {
        put_str(out, "ports", ports);
    }
    let obfs = out
        .get("obfs")
        .map(value_to_string)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if obfs.is_empty() {
        out.remove("obfs");
        return Ok(());
    }
    if obfs != "salamander" {
        return Err(format!("不支持的 hysteria2 obfs: {obfs}"));
    }
    let password = out
        .get("obfs-password")
        .map(value_to_string)
        .unwrap_or_default();
    if password.trim().is_empty() {
        return Err("hysteria2 开了 obfs 但缺少 obfs-password".to_string());
    }
    put_str(out, "obfs", obfs.as_str());
    put_str(out, "obfs-password", password.trim());
    Ok(())
}

/// 加密方式/协议/混淆方式统一转小写并对照内核支持列表。
///
/// 名字不在列表里时只能丢这一个节点：留着它内核会拒绝整份配置。
fn normalize_cipher(out: &mut ProxyMap, key: &str, allowed: &[&str]) -> Result<(), String> {
    let Some(value) = out.get(key).cloned() else {
        return Ok(());
    };
    let text = value_to_string(&value).trim().to_lowercase();
    if text.is_empty() {
        return Ok(());
    }
    if !allowed.contains(&text.as_str()) {
        return Err(format!("不支持的 {key}: {text}"));
    }
    put_str(out, key, text.as_str());
    Ok(())
}

/// `short-id` 必须是十六进制；写错时内核拒绝整份配置。
fn normalize_short_id(options: &mut ProxyMap) -> Result<(), String> {
    let Some(value) = options.get("short-id") else {
        return Ok(());
    };
    let text = value_to_string(value).trim().to_string();
    if text.is_empty() {
        options.remove("short-id");
        return Ok(());
    }
    if text.len() > 16 || !text.chars().all(|character| character.is_ascii_hexdigit()) {
        return Err("REALITY short-id 无效（最多 16 位十六进制）".to_string());
    }
    put_str(options, "short-id", text.as_str());
    Ok(())
}

/// REALITY 公钥必须是 32 字节的 base64url，长度不对时 mihomo 会拒绝整份配置。
fn normalize_reality(out: &mut ProxyMap) -> Result<(), String> {
    let Some(Value::Object(options)) = out.get("reality-opts").cloned() else {
        return Ok(());
    };
    let public_key = value_to_string(options.get("public-key").unwrap_or(&Value::Null))
        .trim()
        .to_string();
    if base64_byte_length(&public_key) != 32 {
        return Err("REALITY public-key 无效（需要 32 字节 base64）".to_string());
    }
    let mut next = options;
    put_str(&mut next, "public-key", public_key);
    normalize_short_id(&mut next)?;
    out.insert("reality-opts".to_string(), Value::Object(next));
    // vision flow 只对裸 TCP 有意义：ws/grpc 上加了它节点直接连不上。
    let network = out
        .get("network")
        .map(value_to_string)
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let flow = out.get("flow").map(value_to_string).unwrap_or_default();
    if flow.is_empty() && (network.is_empty() || network == "tcp") {
        put_str(out, "flow", "xtls-rprx-vision");
    }
    put_bool(out, "tls", true);
    Ok(())
}

/// 内核要求 ws path 以 `/` 开头，缺了会整份配置校验失败。
fn normalize_ws_path(out: &mut ProxyMap) {
    let path = out
        .get("ws-opts")
        .and_then(|value| value.get("path"))
        .map(value_to_string);
    let Some(path) = path else { return };
    if path.is_empty() || path.starts_with('/') {
        return;
    }
    let Some(Value::Object(mut options)) = out.get("ws-opts").cloned() else {
        return;
    };
    put_str(&mut options, "path", format!("/{path}"));
    out.insert("ws-opts".to_string(), Value::Object(options));
}

fn normalize_alpn(out: &mut ProxyMap) {
    let Some(Value::String(alpn)) = out.get("alpn").cloned() else {
        return;
    };
    put_value(out, "alpn", split_list(&alpn));
}

fn as_port(value: Option<&Value>) -> Result<u16, String> {
    let number = match value {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        _ => None,
    };
    match number {
        Some(value) if value.is_finite() && value >= 1.0 && value <= u16::MAX as f64 => {
            Ok(value as u16)
        }
        _ => Err("端口无效".to_string()),
    }
}

pub fn parse_node_uri(uri: &str, index: usize) -> Result<ProxyNode, ProtocolError> {
    let trimmed = uri.trim();
    let Some(scheme_end) = trimmed.find("://") else {
        return Err(ProtocolError::with_uri("不是合法的节点链接", trimmed));
    };
    let scheme = trimmed[..scheme_end].to_lowercase();
    let (body, name) = split_name(trimmed);
    let parsed = match scheme.as_str() {
        "vless" => parse_vless(body, &name),
        "vmess" => parse_vmess(body, &name),
        "trojan" => parse_trojan(body, &name),
        "hysteria2" | "hy2" => parse_hysteria2(body, &name),
        "ss" => parse_shadowsocks(body, &name),
        "ssr" => parse_shadowsocks_r(body, &name),
        "tuic" => parse_tuic(body, &name),
        "socks5" | "socks" | "http" | "https" => parse_socks(body, &name),
        _ => {
            return Err(ProtocolError::with_uri(
                format!("不支持的协议: {scheme}"),
                trimmed,
            ))
        }
    }
    .map_err(|error| ProtocolError::with_uri(error.message, trimmed))?;
    let fallback = parsed.default_name.clone().unwrap_or_default();
    let display_name = first_non_empty(&[name.as_str(), fallback.as_str()]);
    let display_name = if display_name.is_empty() {
        format!("{}-{}:{}", parsed.kind, parsed.server, parsed.port)
    } else {
        display_name
    };
    let mut proxy = parsed.proxy.clone();
    put_str(&mut proxy, "name", display_name.as_str());
    let checked = sanitize_proxy(&proxy).map_err(|message| {
        ProtocolError::with_uri(format!("{message}（{display_name}）"), trimmed)
    })?;
    Ok(ProxyNode {
        id: format!("n{}", index + 1),
        name: display_name,
        kind: value_to_string(checked.get("type").unwrap_or(&Value::Null)),
        server: parsed.server,
        port: parsed.port,
        uri: Some(trimmed.to_string()),
        origin: Origin::Uri,
        proxy: checked,
    })
}

pub fn proxy_from_clash(proxy: &ProxyMap, index: usize) -> ProxyNode {
    let fallback_name = format!(
        "{}-{}-{}",
        value_to_string(proxy.get("type").unwrap_or(&Value::Null)),
        value_to_string(proxy.get("server").unwrap_or(&Value::Null)),
        index
    );
    let name = match proxy.get("name").map(value_to_string) {
        Some(value) if !value.is_empty() => value,
        _ => fallback_name,
    };
    let mut out = proxy.clone();
    put_str(&mut out, "name", name.as_str());
    ProxyNode {
        id: format!("n{}", index + 1),
        name,
        kind: value_to_string(proxy.get("type").unwrap_or(&Value::Null)),
        server: value_to_string(proxy.get("server").unwrap_or(&Value::Null)),
        port: as_port(proxy.get("port")).unwrap_or(0),
        uri: None,
        origin: Origin::Clash,
        proxy: out,
    }
}

/// 从 Clash 订阅里筛出能用的节点：保留顺序、跳过内核不认识的条目并记录原因。
pub fn filter_clash_proxies(
    proxies: &[Value],
    start_index: usize,
) -> (Vec<ProxyNode>, Vec<ClashError>) {
    let mut nodes = Vec::new();
    let mut errors = Vec::new();
    for proxy in proxies {
        let Value::Object(map) = proxy else {
            continue;
        };
        let name = map.get("name").map(value_to_string).unwrap_or_default();
        let kind = map.get("type").map(value_to_string).unwrap_or_default();
        let server = map.get("server").map(value_to_string).unwrap_or_default();
        if name.is_empty() || kind.is_empty() || server.is_empty() {
            continue;
        }
        match sanitize_proxy(map) {
            Ok(cleaned) => nodes.push(proxy_from_clash(&cleaned, start_index + nodes.len())),
            Err(message) => errors.push(ClashError { name, message }),
        }
    }
    (nodes, errors)
}
