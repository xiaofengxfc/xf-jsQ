//! 网络层的兼容性测试：订阅拉取与 GeoIP 下载降级。
//!
//! 都用本机 mock 服务，不碰外网。

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;
use xf_net::geoip::{
    bytes_look_valid, download_first, ensure, file_looks_valid, install_bundled, GEOIP_FILE,
    GEOIP_MIN_BYTES,
};
use xf_net::subscription::fetch;

/// 按路径分发的 mock 服务，返回 base URL 和"请求原文"接收端。
fn start_mock(routes: Vec<(&'static str, u16, Vec<u8>)>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("应能绑定 mock 端口");
    let port = listener.local_addr().expect("本地地址").port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().expect("克隆连接"));
            let mut head = String::new();
            let mut request_line = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line.trim().is_empty() {
                    break;
                }
                if request_line.is_empty() {
                    request_line = line.clone();
                }
                head.push_str(&line);
            }
            let _ = tx.send(head);
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .to_string();
            let matched = routes
                .iter()
                .find(|(route, _, _)| *route == path)
                .map(|(_, status, body)| (*status, body.clone()))
                .unwrap_or((404, b"not found".to_vec()));
            let (status, body) = matched;
            let response = format!(
                "HTTP/1.1 {status} STATUS\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), rx)
}

/// 一份体积达标、尾部带 MMDB 标记的假数据库。
fn valid_geo_payload() -> Vec<u8> {
    let mut bytes = vec![0_u8; GEOIP_MIN_BYTES + 4096];
    let tail = b"MaxMind.com";
    let start = bytes.len() - 32;
    bytes[start..start + tail.len()].copy_from_slice(tail);
    bytes
}

#[tokio::test]
async fn subscription_fetches_and_parses() {
    let body = "trojan://pass@1.1.1.1:443?sni=example.com#A\nhysteria2://pass@2.2.2.2:443?sni=example.com#B\n";
    let (base, requests) = start_mock(vec![("/sub", 200, body.as_bytes().to_vec())]);
    let subscription = fetch(&format!("{base}/sub"), Duration::from_secs(5))
        .await
        .expect("应拉取成功");
    assert_eq!(subscription.nodes.len(), 2);
    assert_eq!(subscription.nodes[0].name, "A");
    let raw = requests.recv().expect("应收到请求");
    assert!(
        raw.to_lowercase().contains("user-agent: mihomo/1.19.34"),
        "机场常按 UA 判客户端: {raw}"
    );
}

#[tokio::test]
async fn subscription_reads_userinfo_header_and_info_entries() {
    let body = concat!(
        "proxies:\n",
        "  - name: \"剩余流量：900 GB\"\n    type: trojan\n    server: 1.1.1.1\n    port: 443\n    password: pass\n    sni: example.com\n",
        "  - name: \"套餐到期：长期有效\"\n    type: trojan\n    server: 2.2.2.2\n    port: 443\n    password: pass\n    sni: example.com\n",
        "  - name: \"A\"\n    type: trojan\n    server: 3.3.3.3\n    port: 443\n    password: pass\n    sni: example.com\n",
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("应能绑定 mock 端口");
    let port = listener.local_addr().expect("本地地址").port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut reader = BufReader::new(stream.try_clone().expect("克隆连接"));
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nSubscription-Userinfo: upload=100; download=400; total=100000000000; expire=1800000000\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(body.as_bytes());
            let _ = stream.flush();
        }
    });
    let subscription = fetch(
        &format!("http://127.0.0.1:{port}/sub"),
        Duration::from_secs(5),
    )
    .await
    .expect("应拉取成功");
    assert_eq!(subscription.nodes.len(), 1);
    assert_eq!(subscription.nodes[0].name, "A");
    assert_eq!(subscription.quota.upload, 100);
    assert_eq!(subscription.quota.download, 400);
    assert_eq!(subscription.quota.total, 100_000_000_000);
    assert_eq!(subscription.quota.expire_at, 1_800_000_000);
    assert_eq!(
        subscription.quota.info,
        vec!["剩余流量：900 GB", "套餐到期：长期有效"]
    );
}

#[tokio::test]
async fn subscription_errors_are_readable() {
    let (base, _rx) = start_mock(vec![]);
    let error = fetch(&format!("{base}/missing"), Duration::from_secs(5))
        .await
        .expect_err("404 应报错");
    assert!(error.contains("HTTP 404"), "{error}");

    let error = fetch("not a url", Duration::from_secs(5))
        .await
        .expect_err("非法 URL 应报错");
    assert!(error.contains("格式不正确"), "{error}");

    let error = fetch("ftp://example.com/sub", Duration::from_secs(5))
        .await
        .expect_err("非 http 应报错");
    assert!(error.contains("必须是 http 或 https"), "{error}");
}

#[test]
fn geo_payloads_must_be_big_enough_and_carry_the_marker() {
    assert!(bytes_look_valid(&valid_geo_payload()));
    // 太小的文件不算（镜像返回的错误页往往只有几百字节）。
    assert!(!bytes_look_valid(b"MaxMind.com"));
    // 体积够但没有标记：多半是错误页或半截文件。
    let mut no_marker = vec![0_u8; GEOIP_MIN_BYTES + 10];
    let tail = b"error page";
    let start = no_marker.len() - 32;
    no_marker[start..start + tail.len()].copy_from_slice(tail);
    assert!(!bytes_look_valid(&no_marker));
}

#[test]
fn existing_files_are_checked_by_their_tail() {
    let dir = std::env::temp_dir().join(format!("xf-geo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建目录");
    let path = dir.join("geoip.metadb");
    std::fs::write(&path, valid_geo_payload()).expect("写文件");
    assert!(file_looks_valid(&path));
    std::fs::write(&path, b"tiny").expect("写小文件");
    assert!(!file_looks_valid(&path));
    assert!(!file_looks_valid(&dir.join("missing.metadb")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 每个用例一套独立的目录：并行跑时用同一路径会互相踩。
fn bundle_case(name: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let root =
        std::env::temp_dir().join(format!("xf-geo-bundle-{name}-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let core = root.join("core");
    let data = root.join("data");
    std::fs::create_dir_all(&core).expect("建内置目录");
    (root, core.join(GEOIP_FILE), data)
}

/// 数据目录里没有库（首次启动）时，把随包内置那份复制过去。
#[test]
fn bundled_database_fills_an_empty_data_dir() {
    let (root, bundled, data) = bundle_case("empty");
    std::fs::write(&bundled, valid_geo_payload()).expect("写内置库");

    assert!(install_bundled(&bundled, &data).expect("应复制成功"));
    assert!(file_looks_valid(&data.join(GEOIP_FILE)));
    // 半个库会让内核直接起不来，.part 不能留下。
    assert!(!data.join(format!("{GEOIP_FILE}.part")).exists());
    // 已经有了就不再重写：每次启动抄 8MB 没必要。
    assert!(!install_bundled(&bundled, &data).expect("应跳过"));
    let _ = std::fs::remove_dir_all(&root);
}

/// 数据目录里是残库（下了一半/被写坏）时必须替换，否则内核加载失败连接直接卡死。
#[test]
fn bundled_database_replaces_a_broken_one() {
    let (root, bundled, data) = bundle_case("broken");
    std::fs::write(&bundled, valid_geo_payload()).expect("写内置库");
    std::fs::create_dir_all(&data).expect("建数据目录");
    std::fs::write(data.join(GEOIP_FILE), b"half").expect("写残库");

    assert!(install_bundled(&bundled, &data).expect("应替换"));
    assert!(file_looks_valid(&data.join(GEOIP_FILE)));
    let _ = std::fs::remove_dir_all(&root);
}

/// 新版安装包带了一份更新的库：覆盖旧库，用户不用重新下载。
#[test]
fn bundled_database_replaces_a_stale_one() {
    let (root, bundled, data) = bundle_case("stale");
    // 先落旧库，再落内置库：内置那份 mtime 更新，代表"安装包随版本刷新"。
    std::fs::create_dir_all(&data).expect("建数据目录");
    let mut old = valid_geo_payload();
    old[0] = 0xAA;
    std::fs::write(data.join(GEOIP_FILE), &old).expect("写旧库");
    std::thread::sleep(Duration::from_millis(20));
    let mut fresh = valid_geo_payload();
    fresh[0] = 0xBB;
    std::fs::write(&bundled, &fresh).expect("写内置库");

    assert!(install_bundled(&bundled, &data).expect("应刷新"));
    let installed = std::fs::read(data.join(GEOIP_FILE)).expect("读回");
    assert_eq!(installed[0], 0xBB);
    let _ = std::fs::remove_dir_all(&root);
}

/// 现用的库比内置那份新（用户自己更新过）时不动它。
#[test]
fn a_newer_database_in_the_data_dir_is_kept() {
    let (root, bundled, data) = bundle_case("newer");
    let mut bundled_bytes = valid_geo_payload();
    bundled_bytes[0] = 0xAA;
    std::fs::write(&bundled, &bundled_bytes).expect("写内置库");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::create_dir_all(&data).expect("建数据目录");
    let mut current = valid_geo_payload();
    current[0] = 0xBB;
    std::fs::write(data.join(GEOIP_FILE), &current).expect("写现用库");

    assert!(!install_bundled(&bundled, &data).expect("应保持不动"));
    let installed = std::fs::read(data.join(GEOIP_FILE)).expect("读回");
    assert_eq!(installed[0], 0xBB);
    let _ = std::fs::remove_dir_all(&root);
}

/// 内置库本身坏了（打包出问题）时报错，且不能碰数据目录里已经能用的那份。
#[test]
fn a_broken_bundled_database_is_reported() {
    let (root, bundled, data) = bundle_case("broken-bundled");
    std::fs::write(&bundled, b"not a database").expect("写坏内置库");
    std::fs::create_dir_all(&data).expect("建数据目录");
    std::fs::write(data.join(GEOIP_FILE), valid_geo_payload()).expect("写现用库");

    let error = install_bundled(&bundled, &data).expect_err("坏内置库应报错");
    assert!(error.contains("内置的 GeoIP 数据库不可用"), "{error}");
    assert!(file_looks_valid(&data.join(GEOIP_FILE)), "现用的库不该被删");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn update_download_checks_length_and_writes_atomically() {
    let (base, _rx) = start_mock(vec![("/pkg", 200, b"installer-bytes".to_vec())]);
    let dir = std::env::temp_dir().join(format!("xf-dl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let target = dir.join("setup.exe");
    let url = format!("{base}/pkg");

    let written = xf_net::updates::download_to(&url, &target, Some(15))
        .await
        .expect("应下载成功");
    assert_eq!(written, 15);
    assert_eq!(
        std::fs::read(&target).expect("文件应存在"),
        b"installer-bytes"
    );
    // 半成品文件不能留下。
    assert!(!dir.join("setup.part").exists());

    // 长度对不上（下载被截断）必须报错，不能写出一个坏安装包。
    let error = xf_net::updates::download_to(&url, &target, Some(999))
        .await
        .expect_err("长度不符应报错");
    assert!(error.contains("长度不对"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn update_download_reports_progress_while_streaming() {
    let (base, _rx) = start_mock(vec![("/pkg", 200, b"installer-bytes".to_vec())]);
    let dir = std::env::temp_dir().join(format!("xf-dl-progress-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let target = dir.join("setup.exe");
    let url = format!("{base}/pkg");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    let written = xf_net::updates::download_to_with_progress(
        &url,
        &target,
        Some(15),
        move |downloaded, total| {
            sink.lock().unwrap().push((downloaded, total));
        },
    )
    .await
    .expect("下载应成功");
    assert_eq!(written, 15);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.first(), Some(&(0, Some(15))));
    assert_eq!(seen.last(), Some(&(15, Some(15))));
    assert!(seen.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert_eq!(
        std::fs::read(&target).expect("文件应存在"),
        b"installer-bytes"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn download_skips_a_broken_mirror() {
    let (base, _rx) = start_mock(vec![
        ("/bad", 500, b"server error".to_vec()),
        ("/good", 200, valid_geo_payload()),
    ]);
    let bad = format!("{base}/bad");
    let good = format!("{base}/good");
    let (url, bytes) = download_first(
        &[bad.as_str(), good.as_str()],
        Duration::from_secs(5),
        Duration::from_millis(10),
    )
    .await
    .expect("第二个镜像应成功");
    assert_eq!(url, good);
    assert!(bytes_look_valid(&bytes));
}

#[tokio::test]
async fn download_reports_when_every_mirror_fails() {
    let (base, _rx) = start_mock(vec![("/bad", 500, b"nope".to_vec())]);
    let url = format!("{base}/bad");
    let error = download_first(
        &[url.as_str()],
        Duration::from_secs(5),
        Duration::from_millis(0),
    )
    .await
    .expect_err("应全失败");
    assert!(error.contains("所有镜像都下载失败"), "{error}");
}

#[tokio::test]
async fn ensure_writes_the_database_atomically() {
    let dir = std::env::temp_dir().join(format!("xf-geo-ensure-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (base, _rx) = start_mock(vec![("/good", 200, valid_geo_payload())]);
    let url = format!("{base}/good");
    let path = ensure(
        &dir,
        &[url.as_str()],
        Duration::from_secs(5),
        Duration::from_millis(0),
    )
    .await
    .expect("应下载成功");
    assert_eq!(path, dir.join("geoip.metadb"));
    assert!(file_looks_valid(&path));
    // 半成品文件不能留在目录里。
    assert!(!dir.join("geoip.metadb.part").exists());

    // 第二次调用应当直接复用，不再请求（mock 已经拿不到新连接也不影响）。
    let again = ensure(
        &dir,
        &[url.as_str()],
        Duration::from_secs(5),
        Duration::from_millis(0),
    )
    .await
    .expect("应直接复用");
    assert_eq!(again, path);
    let _ = std::fs::remove_dir_all(&dir);
}
