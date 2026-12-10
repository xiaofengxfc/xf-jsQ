//! 订阅解析：Clash YAML 与 Base64 节点列表两种格式。
//!
//! 只负责"把一段文本变成节点列表"，网络请求不在这里——
//! 这样这一层可以被两端共用，也能离线跑测试。

use crate::protocols::{
    decode_base64, filter_clash_proxies, is_info_entry, parse_node_uri, ProxyNode,
};
use crate::usage::iso_from_ms;
use serde_json::Value;
use std::collections::HashSet;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscriptionFormat {
    Uri,
    Clash,
}

impl SubscriptionFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            SubscriptionFormat::Uri => "uri",
            SubscriptionFormat::Clash => "clash",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionError {
    pub line: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Subscription {
    pub nodes: Vec<ProxyNode>,
    pub errors: Vec<SubscriptionError>,
    pub format: SubscriptionFormat,
    pub source: String,
    pub imported_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionParseError {
    pub message: String,
}

impl SubscriptionParseError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SubscriptionParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SubscriptionParseError {}

const CLASH_MARKERS: [&str; 6] = [
    "proxies",
    "proxy-groups",
    "mixed-port",
    "port",
    "socks-port",
    "proxy-providers",
];

/// 判断一段文本是不是 Clash 配置：只看行首的顶层键，避免把节点名里的词当成格式标记。
pub fn looks_like_clash_yaml(text: &str) -> bool {
    for line in text.lines() {
        let trimmed = line.trim_start();
        for marker in CLASH_MARKERS {
            if let Some(rest) = trimmed.strip_prefix(marker) {
                if rest.trim_start().starts_with(':') {
                    return true;
                }
            }
        }
    }
    false
}

pub fn parse_subscription(
    content: &str,
    source_url: &str,
    now_ms: i64,
) -> Result<Subscription, SubscriptionParseError> {
    let text = content.trim().trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err(SubscriptionParseError::new("订阅内容为空"));
    }
    let mut errors: Vec<SubscriptionError> = Vec::new();
    let mut nodes: Vec<ProxyNode> = Vec::new();
    let format;

    if looks_like_clash_yaml(text) {
        format = SubscriptionFormat::Clash;
        // 个别机场的 YAML 会让解析器直接失败（旧版 Kotlin 注释：SnakeYAML 内部越界）。
        // 这时退回宽松的 proxies 段落解析，保证这类订阅不会整体不可用。
        let proxies = serde_yaml::from_str::<Value>(text)
            .ok()
            .and_then(|document| document.get("proxies").and_then(Value::as_array).cloned())
            .filter(|items| !items.is_empty())
            .unwrap_or_else(|| fallback_proxies(text));
        if proxies.is_empty() {
            return Err(SubscriptionParseError::new(
                "Clash 订阅中没有可用的 proxies 节点",
            ));
        }
        // 先按 mihomo 的加载规则清洗：一条不认识的类型或无效 REALITY 公钥会让整份配置起不来。
        let (parsed, rejected) = filter_clash_proxies(&proxies, 0);
        nodes = parsed;
        for item in rejected {
            errors.push(SubscriptionError {
                line: item.name,
                message: item.message,
            });
        }
    } else {
        format = SubscriptionFormat::Uri;
        let mut payload = text.to_string();
        if !payload.contains("://") {
            payload = decode_base64(&payload).map_err(|_| {
                SubscriptionParseError::new("订阅既不是 Clash YAML，也不是可解码的 Base64 节点列表")
            })?;
        }
        if !payload.contains("://") {
            return Err(SubscriptionParseError::new("订阅中没有找到节点链接"));
        }
        for (index, line) in payload
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .enumerate()
        {
            if line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            match parse_node_uri(line, index) {
                Ok(node) => nodes.push(node),
                Err(error) => errors.push(SubscriptionError {
                    line: truncate_chars(line, 120),
                    message: error.message,
                }),
            }
        }
    }

    // 机场把「剩余流量 / 套餐到期」这类信息写成假节点，它们能测通、还可能比真线路快，
    // 留着会被测速当成线路、被自动选路挑中。导入时就丢掉，两端共用这一处判定。
    nodes.retain(|node| !is_info_entry(&node.name));

    if nodes.is_empty() {
        let suffix = errors
            .first()
            .map(|item| format!("（{}）", item.message))
            .unwrap_or_default();
        return Err(SubscriptionParseError::new(format!(
            "没有解析出任何节点{suffix}"
        )));
    }

    // 名字必须唯一：面板自己就会给节点起 `#2` 后缀，按"同名前缀计数"去重会撞出两个
    // 一样的名字，而内核遇到重名直接拒绝整份配置。
    let mut used: HashSet<String> = HashSet::new();
    let nodes = nodes
        .into_iter()
        .enumerate()
        .map(|(index, node)| {
            let base = node.name.trim();
            let base = if base.is_empty() {
                "未命名节点"
            } else {
                base
            };
            let mut name = base.to_string();
            let mut suffix = 1;
            while used.contains(&name) {
                suffix += 1;
                name = format!("{base} #{suffix}");
            }
            used.insert(name.clone());
            let mut proxy = node.proxy.clone();
            proxy.insert("name".to_string(), Value::String(name.clone()));
            ProxyNode {
                id: format!("n{}", index + 1),
                name,
                proxy,
                ..node
            }
        })
        .collect();

    Ok(Subscription {
        nodes,
        errors,
        format,
        source: source_url.to_string(),
        imported_at: iso_from_ms(now_ms),
    })
}

fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// 宽松的 `proxies:` 段落解析：YAML 解析器整体失败时的兜底。
///
/// 只认扁平的 `- key: value`。嵌套结构（`reality-opts`、`ws-opts`）在这里会丢，
/// 相应地那些节点会被随后的清洗判为不可用并记进 errors——**丢掉个别节点好过整份订阅导不进来**，
/// 这正是旧版保留这条回退的原因。
fn fallback_proxies(text: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut in_section = false;
    let mut current: Option<serde_json::Map<String, Value>> = None;
    // 嵌套块的缩进：`ws-opts:` 这类只有键没有值的行下面是子字段，
    // 把它们当成同级键值会把 ws-opts 变成字符串，内核随后拒绝整份配置。
    let mut nested_indent: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim_end();
        if !in_section {
            if trimmed.trim_start().starts_with("proxies:") {
                in_section = true;
            }
            continue;
        }
        if trimmed.trim().is_empty() || trimmed.trim_start().starts_with('#') {
            continue;
        }
        let indent = trimmed.len() - trimmed.trim_start().len();
        let content = trimmed.trim_start();
        // 回到顶层且不是列表项：proxies 段落结束。
        if indent == 0 && !content.starts_with('-') {
            break;
        }
        if let Some(parent) = nested_indent {
            if indent > parent {
                continue;
            }
            nested_indent = None;
        }
        if !content.starts_with('-') && is_nested_header(content) {
            nested_indent = Some(indent);
            continue;
        }
        if let Some(rest) = content.strip_prefix('-') {
            if let Some(map) = current.take() {
                out.push(Value::Object(map));
            }
            let mut map = serde_json::Map::new();
            if let Some((key, value)) = split_key_value(rest) {
                map.insert(key, value);
            }
            current = Some(map);
        } else if let Some((key, value)) = split_key_value(content) {
            if let Some(map) = current.as_mut() {
                map.insert(key, value);
            }
        }
    }
    if let Some(map) = current.take() {
        out.push(Value::Object(map));
    }
    out
}

/// `ws-opts:` / `reality-opts:` 这种「只有键、没有值」的行是嵌套块的开始。
///
/// 只对不以 `-` 开头的行生效：`- name:` 是"新条目、名字为空"，按嵌套头跳过会把
/// 后面几个键写进上一条节点里，节点错乱还不报错。
fn is_nested_header(content: &str) -> bool {
    let text = content.trim_start_matches('-').trim();
    let Some((_, value)) = text.split_once(':') else {
        return false;
    };
    value.trim().is_empty()
}

fn split_key_value(line: &str) -> Option<(String, Value)> {
    let (key, value) = line.split_once(':')?;
    let key = key.trim().trim_matches('"').to_string();
    if key.is_empty() {
        return None;
    }
    let raw = value.trim().trim_matches('"');
    let parsed = if let Ok(number) = raw.parse::<i64>() {
        Value::from(number)
    } else if raw == "true" {
        Value::Bool(true)
    } else if raw == "false" {
        Value::Bool(false)
    } else {
        Value::String(raw.to_string())
    };
    Some((key, parsed))
}
