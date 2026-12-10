//! 本地控制接口（`127.0.0.1:<control-port>`）的客户端。
//!
//! 内核的 RESTful 接口没有 TLS，只有 Bearer secret，所以这里只需要一个最小客户端。
//! 超时是硬要求：内核没起好时每个调用都要快速失败，否则界面会卡在"连接中"。

use serde_json::Value;
use std::fmt;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreError {
    pub message: String,
    /// 内核返回的业务错误码（如果有）。
    pub code: Option<String>,
}

impl CoreError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
        }
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CoreError {}

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);
pub const READY_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub struct CoreClient {
    base: String,
    secret: String,
    http: reqwest::Client,
}

impl CoreClient {
    pub fn new(port: u16, secret: &str) -> Self {
        // 必须显式禁用环境变量代理：用户机器上装着 `HTTP_PROXY`/`ALL_PROXY` 时，
        // 连 127.0.0.1 的控制面请求也会被送去那个代理，表现成"内核接口全超时、
        // 加速一直起不来"。这个接口只在本机回环上，绕代理没有意义。
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            base: format!("http://127.0.0.1:{port}"),
            secret: secret.to_string(),
            http,
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    async fn request(
        &self,
        method: reqwest::Method,
        endpoint: &str,
        body: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, CoreError> {
        let mut builder = self
            .http
            .request(method, format!("{}{endpoint}", self.base))
            .bearer_auth(&self.secret)
            .header("Content-Type", "application/json")
            .timeout(timeout);
        if let Some(payload) = body {
            builder = builder.json(&payload);
        }
        let response = builder.send().await.map_err(|error| {
            // reqwest 的错误信息里带 URL 和原因，直接透出来便于排查。
            CoreError::new(error.to_string())
        })?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let payload: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text.clone()))
        };
        if !status.is_success() {
            let message = payload
                .get("message")
                .or_else(|| payload.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(CoreError {
                message,
                code: Some(status.as_u16().to_string()),
            });
        }
        Ok(payload)
    }

    pub async fn version(&self) -> Result<Value, CoreError> {
        self.request(
            reqwest::Method::GET,
            "/version",
            None,
            Duration::from_secs(3),
        )
        .await
    }

    pub async fn proxies(&self) -> Result<Value, CoreError> {
        self.request(reqwest::Method::GET, "/proxies", None, DEFAULT_TIMEOUT)
            .await
    }

    /// 让内核自己走这个节点请求一次测速地址，返回真实往返延迟。
    pub async fn proxy_delay(
        &self,
        name: &str,
        url: &str,
        timeout_ms: u64,
    ) -> Result<u64, CoreError> {
        let endpoint = format!(
            "/proxies/{}/delay?url={}&timeout={}",
            urlencode(name),
            urlencode(url),
            timeout_ms
        );
        let payload = self
            .request(
                reqwest::Method::GET,
                &endpoint,
                None,
                Duration::from_millis(timeout_ms) + Duration::from_secs(4),
            )
            .await?;
        match payload.get("delay").and_then(Value::as_u64) {
            Some(delay) if delay > 0 => Ok(delay),
            _ => Err(CoreError::new("无效延迟")),
        }
    }

    pub async fn select(&self, group: &str, name: &str) -> Result<(), CoreError> {
        self.request(
            reqwest::Method::PUT,
            &format!("/proxies/{}", urlencode(group)),
            Some(serde_json::json!({ "name": name })),
            DEFAULT_TIMEOUT,
        )
        .await
        .map(|_| ())
    }

    pub async fn selection(&self, group: &str) -> Result<Option<String>, CoreError> {
        let payload = self
            .request(
                reqwest::Method::GET,
                &format!("/proxies/{}", urlencode(group)),
                None,
                Duration::from_secs(3),
            )
            .await?;
        Ok(payload
            .get("now")
            .and_then(Value::as_str)
            .map(str::to_string))
    }

    pub async fn connection_count(&self) -> Result<usize, CoreError> {
        let payload = self
            .request(
                reqwest::Method::GET,
                "/connections",
                None,
                Duration::from_secs(3),
            )
            .await?;
        Ok(payload
            .get("connections")
            .and_then(Value::as_array)
            .map(|items| items.len())
            .unwrap_or(0))
    }

    /// 内核累计收发字节数：两次采样相减就是当前代理上的实际速率。
    pub async fn traffic_totals(&self) -> Result<(u64, u64), CoreError> {
        let payload = self
            .request(
                reqwest::Method::GET,
                "/connections",
                None,
                Duration::from_secs(3),
            )
            .await?;
        let download = payload
            .get("downloadTotal")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let upload = payload
            .get("uploadTotal")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        Ok((download, upload))
    }

    /// 某个分组上的连接，以及每条连接自建立以来的累计收发字节。
    ///
    /// 换线影响的就是这一批连接：内核换组不拆已建立的连接，只有新连接走新线路，
    /// 所以"此刻有没有对局流量"就等价于"这组连接有没有在收发"。
    /// `chains` 是 `[节点名, 分组名]`（实测 1.19.34），按分组名精确匹配，不做子串判断。
    ///
    /// 返回**逐条**的累计字节而不是总量：连接会随请求不断新建/关闭，拿"两次采样的总量
    /// 相减"会把"旧连接关了、新连接刚开始"算成 0 增量——游戏里明明在跑，却被判成没流量。
    /// 调用方按 id 求增量才不会被连接的更替骗到（见 engine 的 `game_traffic`）。
    pub async fn game_connections(&self, group: &str) -> Result<Vec<(String, u64)>, CoreError> {
        let payload = self
            .request(
                reqwest::Method::GET,
                "/connections",
                None,
                Duration::from_secs(3),
            )
            .await?;
        let list = payload
            .get("connections")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut out = Vec::with_capacity(list.len());
        for item in list {
            let in_group = item
                .get("chains")
                .and_then(Value::as_array)
                .map(|chains| {
                    chains
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|name| name == group)
                })
                .unwrap_or(false);
            if !in_group {
                continue;
            }
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let bytes = item.get("download").and_then(Value::as_u64).unwrap_or(0)
                + item.get("upload").and_then(Value::as_u64).unwrap_or(0);
            out.push((id, bytes));
        }
        Ok(out)
    }

    /// 等到内核接口可用为止。带上进程存活检查：内核已经退出时立刻失败，
    /// 不要傻等到超时（旧版在这里白等了 20 秒才报"等待 API 超时"）。
    pub async fn wait_ready(
        &self,
        timeout: Duration,
        mut alive: impl FnMut() -> bool,
    ) -> Result<(), CoreError> {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut last = String::from("尚未响应");
        while tokio::time::Instant::now() < deadline {
            if !alive() {
                return Err(CoreError::new(format!("进程已退出（{last}）")));
            }
            match self.version().await {
                Ok(_) => return Ok(()),
                Err(error) => last = error.message,
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        Err(CoreError::new(format!("等待 API 超时: {last}")))
    }
}

/// 只转义会破坏查询串的字符；节点名里常有 `/`、`?`、`#`。
fn urlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}
