//! 订阅拉取。
//!
//! 只负责 HTTP 这一层：URL 校验、超时、UA、状态码；解析交给 `xf_core::subscription`。

use std::time::Duration;
use xf_core::subscription::{
    parse_subscription, parse_userinfo_header, Subscription, SubscriptionQuota,
};

/// 机场常按 UA 判客户端，沿用内核自己的标识最稳妥。
pub const USER_AGENT: &str = "mihomo/1.19.34";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

pub fn client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(timeout)
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败: {error}"))
}

pub async fn fetch(url: &str, timeout: Duration) -> Result<Subscription, String> {
    let text = url.trim();
    let target = reqwest::Url::parse(text).map_err(|_| "订阅链接格式不正确".to_string())?;
    if !matches!(target.scheme(), "http" | "https") {
        return Err("订阅链接必须是 http 或 https".to_string());
    }
    let client = client(timeout)?;
    let response = client
        .get(target.clone())
        .send()
        .await
        .map_err(|error| format!("订阅下载失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("订阅下载失败: HTTP {}", response.status().as_u16()));
    }
    // 机场通常在响应头里给准确的流量/到期；响应体读完就取不到了，先抄下来。
    let userinfo = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = response
        .text()
        .await
        .map_err(|error| format!("订阅内容读取失败: {error}"))?;
    let mut parsed = parse_subscription(&body, target.as_str(), crate::now_ms())
        .map_err(|error| error.message)?;
    if let Some(header) = userinfo.as_deref() {
        let header_quota = parse_userinfo_header(header);
        if !header_quota.is_empty() {
            // 信息条目原文留着做兜底：响应头可能缺到期时间等字段。
            parsed.quota = SubscriptionQuota {
                info: parsed.quota.info,
                ..header_quota
            };
        }
    }
    Ok(parsed)
}
