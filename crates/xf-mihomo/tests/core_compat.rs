//! 内核客户端与进程管理的兼容性测试。
//!
//! 客户端用本机 mock 服务验证协议细节（Bearer、路径转义、超时、错误信息），
//! 真实内核的联调放在 `examples/check_core.rs`，不污染 CI。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;
use xf_mihomo::client::CoreClient;
use xf_mihomo::core_path::{core_dir, core_path};
use xf_mihomo::process::{normalize_log_line, reap_stale};

/// 起一个只回固定应答的 HTTP 服务，返回端口和"请求原文"接收端。
fn start_mock(responses: Vec<(u16, String)>) -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("应能绑定 mock 端口");
    let port = listener.local_addr().expect("本地地址").port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for (status, body) in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(stream.try_clone().expect("克隆连接"));
            let mut head = String::new();
            let mut content_length = 0_usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line.trim().is_empty() {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    content_length = value.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            if content_length > 0 {
                let mut payload = vec![0_u8; content_length];
                let _ = reader.read_exact(&mut payload);
                head.push_str(&String::from_utf8_lossy(&payload));
            }
            let _ = tx.send(head);
            let response = format!(
                "HTTP/1.1 {status} STATUS\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (port, rx)
}

fn client(port: u16) -> CoreClient {
    CoreClient::new(port, "s3cret")
}

#[tokio::test]
async fn version_reads_the_kernel_build() {
    let (port, requests) = start_mock(vec![(200, r#"{"version":"v1.19.34"}"#.to_string())]);
    let payload = client(port).version().await.expect("应成功");
    assert_eq!(
        payload.get("version").and_then(|v| v.as_str()),
        Some("v1.19.34")
    );
    let raw = requests.recv().expect("应收到请求");
    assert!(raw.starts_with("GET /version "), "请求行不对: {raw}");
    assert!(
        raw.contains("authorization: Bearer s3cret"),
        "缺少 Bearer: {raw}"
    );
}

#[tokio::test]
async fn kernel_errors_surface_their_message() {
    let (port, _rx) = start_mock(vec![(400, r#"{"message":"Proxy Not Exist"}"#.to_string())]);
    let error = client(port).selection("GAME").await.expect_err("应报错");
    assert_eq!(error.message, "Proxy Not Exist");
    assert_eq!(error.code.as_deref(), Some("400"));
}

#[tokio::test]
async fn proxy_delay_requires_a_positive_value() {
    let (port, requests) = start_mock(vec![
        (200, r#"{"delay":88}"#.to_string()),
        (200, r#"{"delay":0}"#.to_string()),
    ]);
    let client = client(port);
    assert_eq!(
        client
            .proxy_delay("香港 01", "https://www.gstatic.com/generate_204", 5000)
            .await
            .expect("应成功"),
        88
    );
    let raw = requests.recv().expect("应收到请求");
    // 节点名里有空格和中文，必须转义，否则内核把它当成另一个节点。
    assert!(
        raw.contains("%E9%A6%99%E6%B8%AF%2001"),
        "节点名没转义: {raw}"
    );
    assert!(
        raw.contains("url=https%3A%2F%2Fwww.gstatic.com"),
        "测速地址没转义: {raw}"
    );

    let error = client
        .proxy_delay("坏节点", "https://x/generate_204", 5000)
        .await
        .expect_err("delay=0 应判无效");
    assert_eq!(error.message, "无效延迟");
}

#[tokio::test]
async fn select_sends_a_put_with_the_target_name() {
    let (port, requests) = start_mock(vec![(204, String::new())]);
    client(port)
        .select("GAME", "香港 01")
        .await
        .expect("应成功");
    let raw = requests.recv().expect("应收到请求");
    assert!(raw.starts_with("PUT /proxies/GAME "), "请求行不对: {raw}");
    assert!(raw.contains(r#"{"name":"香港 01"}"#), "请求体不对: {raw}");
}

#[tokio::test]
async fn close_connections_sends_delete_connections() {
    let (port, requests) = start_mock(vec![(204, String::new())]);
    client(port).close_connections().await.expect("应成功");
    let raw = requests.recv().expect("应收到请求");
    assert!(raw.starts_with("DELETE /connections "), "请求行不对: {raw}");
}

#[tokio::test]
async fn core_errors_display_include_the_http_status() {
    let (port, _rx) = start_mock(vec![(400, r#"{"message":"Proxy Not Exist"}"#.to_string())]);
    let error = client(port).selection("GAME").await.expect_err("应报错");
    let text = error.to_string();
    assert!(text.contains("Proxy Not Exist"), "{text}");
    assert!(text.contains("400"), "报错要带上 HTTP 状态码: {text}");
}

#[tokio::test]
async fn traffic_totals_feed_the_busy_check() {
    let (port, _rx) = start_mock(vec![(
        200,
        r#"{"downloadTotal":1024,"uploadTotal":64,"connections":[{},{}]}"#.to_string(),
    )]);
    let (download, upload) = client(port).traffic_totals().await.expect("应成功");
    assert_eq!((download, upload), (1024, 64));
}

#[tokio::test]
async fn traffic_snapshot_includes_active_connections() {
    let (port, _rx) = start_mock(vec![(
        200,
        r#"{"downloadTotal":1024,"uploadTotal":64,"connections":[{}, {}, {}]}"#.to_string(),
    )]);
    let (download, upload, connections) = client(port).traffic_snapshot().await.expect("应成功");
    assert_eq!((download, upload, connections), (1024, 64, 3));
}

#[tokio::test]
async fn ready_probe_gives_up_when_the_process_died() {
    let (port, _rx) = start_mock(Vec::new());
    let error = client(port)
        .wait_ready(Duration::from_secs(5), || false)
        .await
        .expect_err("进程已退出应立刻失败");
    assert!(error.message.contains("进程已退出"), "{}", error.message);
}

#[tokio::test]
async fn ready_probe_can_be_cancelled_by_a_user_action() {
    let (port, _rx) = start_mock(Vec::new());
    let started = std::time::Instant::now();
    let error = client(port)
        .wait_ready_cancelled(Duration::from_secs(5), || true, || true)
        .await
        .expect_err("取消后应立刻失败");
    assert!(error.message.contains("取消"), "{}", error.message);
    assert!(started.elapsed() < Duration::from_secs(1), "不该等满超时");
}

#[tokio::test]
async fn ready_probe_succeeds_once_the_api_answers() {
    let (port, _rx) = start_mock(vec![(200, r#"{"version":"v1"}"#.to_string())]);
    client(port)
        .wait_ready(Duration::from_secs(5), || true)
        .await
        .expect("首个探测就该成功");
}

#[test]
fn kernel_log_lines_drop_the_field_prefix() {
    assert_eq!(
        normalize_log_line("time=\"2026-01-01T00:00:00Z\" level=warn msg=\"dns: cache miss\""),
        "[warn] dns: cache miss"
    );
    // 不是内核格式的行原样保留。
    assert_eq!(normalize_log_line("plain output"), "plain output");
}

#[test]
fn core_path_picks_the_first_existing_candidate() {
    let dir = std::env::temp_dir().join(format!("xf-mihomo-path-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    assert!(core_path(&dir).is_none(), "空目录不应找到内核");

    let target = dir.join("mihomo-windows-amd64-compatible.exe");
    std::fs::write(&target, b"stub").expect("写桩文件");
    assert_eq!(core_path(&dir), Some(target.clone()));

    // 加上首选名后应当优先选它。
    let preferred = dir.join("mihomo.exe");
    std::fs::write(&preferred, b"stub").expect("写桩文件");
    assert_eq!(core_path(&dir), Some(preferred));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_dir_prefers_the_env_override() {
    let root = std::path::Path::new("D:\\app");
    std::env::set_var("XF_CORE_DIR", "D:\\custom-core");
    assert_eq!(core_dir(root), std::path::PathBuf::from("D:\\custom-core"));
    std::env::remove_var("XF_CORE_DIR");
    assert_eq!(
        core_dir(root),
        std::path::PathBuf::from("D:\\app").join("core")
    );
}

#[test]
fn reaping_never_touches_unrelated_processes() {
    // 指向一个不存在的可执行文件：不该结束任何进程。
    let nowhere = std::env::temp_dir().join("definitely-not-a-real-core.exe");
    assert!(reap_stale(&nowhere, None).is_empty());
    // 空路径直接跳过，不能退化成"按名字清"。
    assert!(reap_stale(std::path::Path::new(""), None).is_empty());
}
