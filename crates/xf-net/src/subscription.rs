//! 订阅拉取。
//!
//! 只负责 HTTP 这一层：URL 校验、超时、UA、状态码；解析交给 `xf_core::subscription`。

use std::time::Duration;
use xf_core::subscription::{parse_subscription, Subscription};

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
    let body = response
        .text()
        .await
        .map_err(|error| format!("订阅内容读取失败: {error}"))?;
    parse_subscription(&body, target.as_str(), crate::now_ms()).map_err(|error| error.message)
}
