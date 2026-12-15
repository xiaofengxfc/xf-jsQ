//! 更新检查：读 GitHub Releases。
//!
//! 旧版用 electron-updater，它走的是 `latest.yml` + GitHub provider；
//! 新版自己读 Releases API，好处是不依赖 Electron 的发布产物格式。

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// 去掉 `v` 前缀的版本号，便于和本地版本比较。
    pub version: String,
    pub name: String,
    pub notes: String,
    pub assets: Vec<ReleaseAsset>,
}

pub const USER_AGENT: &str = "xf-accelerator-updater";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// `repo` 形如 `owner/name`。
pub async fn latest_release(repo: &str, token: Option<&str>) -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(DEFAULT_TIMEOUT)
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败: {error}"))?;
    let mut request = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(token) = token.filter(|value| !value.trim().is_empty()) {
        request = request.bearer_auth(token.trim());
    }
    let response = request
        .send()
        .await
        .map_err(|error| format!("请求 Releases 失败: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        let hint = match status.as_u16() {
            404 => "（仓库不存在，或是私有仓库且没有提供 Token）",
            403 | 429 => "（触发了 GitHub 限流，请稍后重试或配置 Token）",
            _ => "",
        };
        return Err(format!("查询最新版本失败: HTTP {}{hint}", status.as_u16()));
    }
    let payload: serde_json::Value = response
        .json()
        .await
        .map_err(|error| format!("解析 Releases 响应失败: {error}"))?;
    let tag = payload
        .get("tag_name")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    if tag.is_empty() {
        return Err("Releases 响应里没有 tag_name".to_string());
    }
    let version = tag.trim_start_matches('v').to_string();
    let name = payload
        .get("name")
        .and_then(|value| value.as_str())
        .unwrap_or(&tag)
        .to_string();
    let notes = payload
        .get("body")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let assets = payload
        .get("assets")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.to_string();
                    Some(ReleaseAsset {
                        name,
                        size: item
                            .get("size")
                            .and_then(|value| value.as_u64())
                            .unwrap_or(0),
                        url: item
                            .get("browser_download_url")
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Release {
        tag,
        version,
        name,
        notes,
        assets,
    })
}

/// 下载更新包到目标文件。
///
/// 和 GeoIP 一样先写 `.part` 再改名：安装包动辄 150MB，写一半失败留下半个 exe，
/// 用户双击只会看到"安装包已损坏"。给了 `expected_size` 就核对长度——GitHub 的
/// `browser_download_url` 会 302 到 CDN，中途被截断时长度对不上。
pub async fn download_to(
    url: &str,
    target: &std::path::Path,
    expected_size: Option<u64>,
) -> Result<u64, String> {
    download_to_with_progress(url, target, expected_size, |_, _| {}).await
}

/// 边下载边回报进度（已写字节数，总字节数）；电脑端更新弹窗靠它显示进度条。
///
/// 分块写盘，不再把整个安装包读进内存；任何失败都会清掉 `.part`，不留半截安装包。
pub async fn download_to_with_progress<F>(
    url: &str,
    target: &std::path::Path,
    expected_size: Option<u64>,
    mut on_progress: F,
) -> Result<u64, String>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    use std::io::{BufWriter, Write};

    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败: {error}"))?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("下载更新包失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "下载更新包失败: HTTP {}",
            response.status().as_u16()
        ));
    }
    let total = response
        .content_length()
        .filter(|value| *value > 0)
        .or(expected_size.filter(|value| *value > 0));
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建目录失败: {error}"))?;
    }
    let part = target.with_extension("part");
    let mut file = match std::fs::File::create(&part) {
        Ok(file) => BufWriter::new(file),
        Err(error) => return Err(format!("写入更新包失败: {error}")),
    };
    on_progress(0, total);
    let mut downloaded = 0_u64;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if let Err(error) = file.write_all(&chunk) {
                    drop(file);
                    let _ = std::fs::remove_file(&part);
                    return Err(format!("写入更新包失败: {error}"));
                }
                downloaded += chunk.len() as u64;
                on_progress(downloaded, total);
            }
            Ok(None) => break,
            Err(error) => {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(format!("读取更新包失败: {error}"));
            }
        }
    }
    if let Err(error) = file.flush() {
        drop(file);
        let _ = std::fs::remove_file(&part);
        return Err(format!("写入更新包失败: {error}"));
    }
    drop(file);
    if let Some(expected) = expected_size.filter(|value| *value > 0) {
        if downloaded != expected {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "更新包长度不对（期望 {expected} 字节，实际 {downloaded} 字节），可能下载被截断"
            ));
        }
    }
    if std::fs::rename(&part, target).is_err() {
        let _ = std::fs::remove_file(target);
        std::fs::rename(&part, target).map_err(|error| {
            let _ = std::fs::remove_file(&part);
            format!("替换更新包失败: {error}")
        })?;
    }
    Ok(downloaded)
}

/// 在产物里找安装包：优先级从高到低，找不到返回 None。
///
/// 旧版发布里同时有 `.exe`、`.blockmap`、`latest.yml`、`.apk`，
/// 按后缀挑比按顺序取第一个可靠。
pub fn pick_installer<'a>(
    assets: &'a [ReleaseAsset],
    suffixes: &[&str],
) -> Option<&'a ReleaseAsset> {
    for suffix in suffixes {
        if let Some(asset) = assets
            .iter()
            .find(|item| item.name.to_lowercase().ends_with(&suffix.to_lowercase()))
        {
            return Some(asset);
        }
    }
    None
}

/// 是否需要更新：只在远端确实更新时返回 `Some`。
pub fn newer_release<'a>(release: &'a Release, current: &str) -> Option<&'a Release> {
    if is_newer(&release.version, current) {
        Some(release)
    } else {
        None
    }
}

/// 把 release notes 拆成一条条可展示的条目。
///
/// GitHub 的 notes 通常是 markdown：`- xxx`、`* xxx`、`## 标题`、空行。
/// 直接整段塞进对话框会很难读，这里只取"有内容的行"，去掉列表符号与标题标记。
/// 没有列表符号的段落按整行保留——有些项目就写一段话。
pub fn changelog_items(notes: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in notes.lines() {
        let mut text = line.trim();
        if text.is_empty() {
            continue;
        }
        // 去掉 markdown 列表符与标题符。
        let mut is_heading = false;
        for prefix in ["- ", "* ", "+ "] {
            if let Some(stripped) = text.strip_prefix(prefix) {
                text = stripped.trim();
                break;
            }
        }
        while let Some(stripped) = text.strip_prefix('#') {
            text = stripped.trim_start();
            is_heading = true;
        }
        // 折叠成一行，避免长段落在弹窗里撑开。
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            continue;
        }
        // 只有标记没有内容的标题（`### 修复`）不单独成条：
        // 剥掉标记后只剩两个字的标题对用户没有信息量，真实 release notes 里很常见。
        if is_heading && collapsed.chars().count() <= 3 {
            continue;
        }
        if !out.iter().any(|item| item == &collapsed) {
            out.push(collapsed);
        }
    }
    out
}

/// 版本号比较：只比数字段，`0.7.10` 要大于 `0.7.9`。
pub fn is_newer(candidate: &str, current: &str) -> bool {
    fn parts(value: &str) -> Vec<u64> {
        value
            .trim_start_matches('v')
            .split(['.', '-', '+'])
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    }
    let left = parts(candidate);
    let right = parts(current);
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}
