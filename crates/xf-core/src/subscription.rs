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

/// 订阅流量与到期信息。
///
/// 来源有两处：HTTP 响应头 `subscription-userinfo`（准确，含已用/总量/到期），
/// 以及机场混在节点列表里的信息条目（「剩余流量：968.02 GB」这类原文，作兜底）。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubscriptionQuota {
    /// 上传字节数（响应头）。
    pub upload: u64,
    /// 下载字节数（响应头）。
    pub download: u64,
    /// 总流量字节数；0 表示未知。
    pub total: u64,
    /// 到期时间 Unix 秒；0 表示未知。
    pub expire_at: u64,
    /// 信息条目原文，响应头缺字段时兜底显示。
    pub info: Vec<String>,
}

impl SubscriptionQuota {
    pub fn used(&self) -> u64 {
        self.upload.saturating_add(self.download)
    }

    pub fn remaining(&self) -> Option<u64> {
        (self.total > 0).then(|| self.total.saturating_sub(self.used()))
    }

    pub fn is_empty(&self) -> bool {
        self.upload == 0
            && self.download == 0
            && self.total == 0
            && self.expire_at == 0
            && self.info.is_empty()
    }
}

/// 解析 `subscription-userinfo: upload=1; download=2; total=3; expire=1700000000`。
///
/// 键大小写不敏感、未知键忽略；`expire` 若是毫秒（> 1e11）换算成秒
/// —— 个别机场写成毫秒，不换算会显示成几万年以后。
pub fn parse_userinfo_header(header: &str) -> SubscriptionQuota {
    let mut quota = SubscriptionQuota::default();
    for part in header.split(';') {
        let Some((key, value)) = part.trim().split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let Ok(number) = value.trim().trim_matches('"').parse::<u64>() else {
            continue;
        };
        match key.as_str() {
            "upload" => quota.upload = number,
            "download" => quota.download = number,
            "total" => quota.total = number,
            "expire" => {
                quota.expire_at = if number > 100_000_000_000 {
                    number / 1000
                } else {
                    number
                }
            }
            _ => {}
        }
    }
    quota
}

/// 从节点名里收出信息条目原文：去重、最多 6 条，只留用户能直接看懂的摘要。
pub fn info_entries(names: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for name in names {
        let text = name.trim();
        if text.is_empty() || !is_info_entry(text) {
            continue;
        }
        if seen.insert(text.to_string()) {
            out.push(text.to_string());
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

/// 这条订阅是否到了自动更新时间。
///
/// 导入时间缺失/损坏时按到期处理：旧版本写下的订阅至少会被自动刷新一次。
/// 时间在未来（系统时钟回拨、服务器时钟超前）不算到期，避免刚导入就反复刷新。
pub fn update_due(imported_at: &str, now_ms: i64, interval_minutes: u64) -> bool {
    let interval_ms = interval_minutes
        .max(crate::settings::MIN_SUBSCRIPTION_UPDATE_INTERVAL)
        .saturating_mul(60_000) as i64;
    match crate::usage::ms_from_iso(imported_at) {
        Some(last) if last > 0 => now_ms.saturating_sub(last) >= interval_ms,
        _ => true,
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
    /// 流量/到期信息：节点里的信息条目原文先收集，响应头（xf-net）拿到后再覆盖数值。
    pub quota: SubscriptionQuota,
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
    // 留着会被测速当成线路、被自动选路挑中。导入时就丢掉，两端共用这一处判定；
    // 丢掉前把原文收进 quota，订阅列表仍能把它们显示给用户。
    let info = info_entries(
        &nodes
            .iter()
            .map(|node| node.name.clone())
            .collect::<Vec<_>>(),
    );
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
        quota: SubscriptionQuota {
            info,
            ..SubscriptionQuota::default()
        },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userinfo_header_parses_and_tolerates_noise() {
        let quota =
            parse_userinfo_header(" upload=100; download=200; total=1000; expire=1800000000 ");
        assert_eq!(quota.upload, 100);
        assert_eq!(quota.download, 200);
        assert_eq!(quota.total, 1000);
        assert_eq!(quota.expire_at, 1_800_000_000);
        assert_eq!(quota.used(), 300);
        assert_eq!(quota.remaining(), Some(700));
        assert!(quota.info.is_empty());

        // 毫秒级 expire 换算成秒；未知键、坏值不影响其它字段
        let ms = parse_userinfo_header("UPLOAD=1; foo=bar; expire=1800000000000; total=abc");
        assert_eq!(ms.upload, 1);
        assert_eq!(ms.expire_at, 1_800_000_000);
        assert_eq!(ms.total, 0);
        assert!(parse_userinfo_header("").is_empty());
    }

    #[test]
    fn info_entries_are_kept_as_quota_text_and_not_as_nodes() {
        let text = concat!(
            "proxies:\n",
            "  - name: \"剩余流量：968.02 GB\"\n    type: ss\n    server: 1.1.1.1\n    port: 443\n    cipher: aes-128-gcm\n    password: p\n",
            "  - name: \"套餐到期：2027-01-01\"\n    type: ss\n    server: 2.2.2.2\n    port: 443\n    cipher: aes-128-gcm\n    password: p\n",
            "  - name: \"香港 01\"\n    type: ss\n    server: 3.3.3.3\n    port: 443\n    cipher: aes-128-gcm\n    password: p\n",
        );
        let parsed = parse_subscription(text, "", 0).expect("应解析成功");
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.nodes[0].name, "香港 01");
        assert_eq!(
            parsed.quota.info,
            vec!["剩余流量：968.02 GB", "套餐到期：2027-01-01"]
        );

        let names = vec![
            "剩余流量：1 GB".to_string(),
            "剩余流量：1 GB".to_string(),
            "日本大流量落地".to_string(),
        ];
        assert_eq!(info_entries(&names), vec!["剩余流量：1 GB"]);
    }
}
