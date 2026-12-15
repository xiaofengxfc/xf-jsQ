//! GeoIP 数据库下载。
//!
//! 内核只在规则里出现 `GEOIP,` 时才需要 `geoip.metadb`，但缺了/坏了它会直接 fatal 退出
//! （`Parse config error: can't download MMDB`），测速和加速就一起用不了。
//! 所以这里既要尽量下到，也要保证下不到时上层能降级继续（删掉 GEOIP 规则照常启动）。
//!
//! 下载策略是踩出来的：全部并发会让 4 个镜像互相抢带宽（实测 1.4 秒变 11 秒），
//! 纯串行又会在被墙的镜像上白等几分钟。这里给每个镜像一个错开时间，谁先拿到有效文件用谁。
//!
//! 现在主要靠 `install_bundled`：库随安装包内置，启动时复制进数据目录，国内网络下
//! 首次运行也有 IP 级分流，下载只在没有内置库时才需要。

use std::path::{Path, PathBuf};
use std::time::Duration;

pub const GEOIP_FILE: &str = "geoip.metadb";
pub const GEOIP_MIN_BYTES: usize = 1_000_000;
pub const GEOIP_TIMEOUT: Duration = Duration::from_secs(15);
pub const GEOIP_STAGGER: Duration = Duration::from_millis(1500);

/// MMDB 的元数据标记在文件尾部：用它确认下来的是数据库，而不是镜像返回的错误页。
const MMDB_MARKER: &[u8] = b"MaxMind.com";

/// 加速器自己的出口还没建立时 GitHub 基本连不上，所以国内能直连的镜像排在前面。
pub const GEOIP_URLS: [&str; 4] = [
    "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb",
    "https://gh-proxy.com/https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb",
    "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb",
    "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb",
];

/// 内容像不像一个 MMDB：体积够大，且尾部 512 字节里有元数据标记。
pub fn bytes_look_valid(bytes: &[u8]) -> bool {
    if bytes.len() < GEOIP_MIN_BYTES {
        return false;
    }
    let start = bytes.len().saturating_sub(512);
    bytes[start..]
        .windows(MMDB_MARKER.len())
        .any(|window| window == MMDB_MARKER)
}

/// 只读尾部 512 字节就能判断已有文件是不是好的，不必每次启动都把 8MB 读进内存。
pub fn file_looks_valid(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    let size = metadata.len() as usize;
    if size < GEOIP_MIN_BYTES {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let length = size.min(512) as u64;
    if file.seek(SeekFrom::Start((size as u64) - length)).is_err() {
        return false;
    }
    let mut tail = vec![0_u8; length as usize];
    if file.read_exact(&mut tail).is_err() {
        return false;
    }
    tail.windows(MMDB_MARKER.len())
        .any(|window| window == MMDB_MARKER)
}

/// 内置那份是不是比现用的新。
///
/// 安装包解压出来的 mtime 随版本更新，靠它做"新版随包刷新库"；拿不到时间戳时按
/// "以现用那份为准"处理——宁可用老库，也不要每次启动都重写 8MB。
fn newer_than(candidate: &Path, current: &Path) -> bool {
    fn stamp(path: &Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    }
    match (stamp(candidate), stamp(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// 把随包内置的数据库落到数据目录。
///
/// 内核只从 `-d` 目录读 `geoip.metadb`，装在安装目录里的那份它看不到，所以启动时要复制过去。
/// 数据目录已有合法库且不比内置那份旧时不动它；首次启动、库损坏/残缺、或者新版安装包
/// 带了更新的库时才写。返回是否真的写了文件；内置库本身不合法时报错，调用方照旧走
/// "没有库就用域名清单"的降级路径。
pub fn install_bundled(bundled: &Path, data_dir: &Path) -> Result<bool, String> {
    if !file_looks_valid(bundled) {
        return Err(format!("内置的 GeoIP 数据库不可用: {}", bundled.display()));
    }
    let target = data_dir.join(GEOIP_FILE);
    if file_looks_valid(&target) && !newer_than(bundled, &target) {
        return Ok(false);
    }
    std::fs::create_dir_all(data_dir).map_err(|error| format!("创建数据目录失败: {error}"))?;
    // 和下载一样先写 `.part` 再改名：内核正读着旧库时直接覆盖会失败，写一半还会留下坏文件。
    let part = data_dir.join(format!("{GEOIP_FILE}.part"));
    std::fs::copy(bundled, &part).map_err(|error| {
        let _ = std::fs::remove_file(&part);
        format!("复制内置 GeoIP 数据库失败: {error}")
    })?;
    if std::fs::rename(&part, &target).is_err() {
        let _ = std::fs::remove_file(&target);
        std::fs::rename(&part, &target).map_err(|error| {
            let _ = std::fs::remove_file(&part);
            format!("替换 GeoIP 数据库失败: {error}")
        })?;
    }
    Ok(true)
}

async fn fetch_one(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| error.to_string())?
        .to_vec();
    if !bytes_look_valid(&bytes) {
        return Err("下载内容不是有效的 GeoIP 数据库".to_string());
    }
    Ok(bytes)
}

/// 错开启动各镜像，谁先拿到有效文件用谁。
pub async fn download_first(
    urls: &[&str],
    timeout: Duration,
    stagger: Duration,
) -> Result<(String, Vec<u8>), String> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败: {error}"))?;
    let (sender, mut receiver) = tokio::sync::mpsc::channel(urls.len().max(1));
    let mut handles = Vec::new();
    for (index, url) in urls.iter().enumerate() {
        let url = (*url).to_string();
        let client = client.clone();
        let sender = sender.clone();
        let delay = stagger * index as u32;
        handles.push(tokio::spawn(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let result = fetch_one(&client, &url).await;
            let _ = sender.send((url, result)).await;
        }));
    }
    drop(sender);

    let mut failures: Vec<String> = Vec::new();
    let mut picked: Option<(String, Vec<u8>)> = None;
    while let Some((url, result)) = receiver.recv().await {
        match result {
            Ok(bytes) => {
                picked = Some((url, bytes));
                break;
            }
            Err(message) => failures.push(format!("{url}: {message}")),
        }
    }
    for handle in handles {
        handle.abort();
    }
    match picked {
        Some(found) => Ok(found),
        None => Err(if failures.is_empty() {
            "所有镜像都下载失败".to_string()
        } else {
            format!("所有镜像都下载失败（{}）", failures.join("；"))
        }),
    }
}

/// 确保数据目录里有一份可用的 GeoIP 数据库，返回实际使用的镜像地址。
///
/// 写入用 `.part` 再改名：直接写目标文件时，写一半失败会留下半个库，内核读它直接起不来。
pub async fn ensure(
    data_dir: &Path,
    urls: &[&str],
    timeout: Duration,
    stagger: Duration,
) -> Result<PathBuf, String> {
    let target = data_dir.join(GEOIP_FILE);
    if file_looks_valid(&target) {
        return Ok(target);
    }
    let (url, bytes) = download_first(urls, timeout, stagger).await?;
    std::fs::create_dir_all(data_dir).map_err(|error| format!("创建数据目录失败: {error}"))?;
    let part = data_dir.join(format!("{GEOIP_FILE}.part"));
    std::fs::write(&part, &bytes).map_err(|error| {
        let _ = std::fs::remove_file(&part);
        format!("写入 GeoIP 数据库失败: {error}")
    })?;
    // Windows 上覆盖被内核占着的旧文件会失败，先删再改名。
    if std::fs::rename(&part, &target).is_err() {
        let _ = std::fs::remove_file(&target);
        std::fs::rename(&part, &target).map_err(|error| {
            let _ = std::fs::remove_file(&part);
            format!("替换 GeoIP 数据库失败（{url}）: {error}")
        })?;
    }
    Ok(target)
}
