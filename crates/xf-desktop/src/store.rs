//! 数据目录与文件读写。
//!
//! 路径必须和 0.7.5 完全一致，否则老用户升级后订阅、设置、累计时长全丢：
//! `%APPDATA%\xf-accelerator\data`（Electron 的 `app.getPath("userData")/data`）。

use std::path::{Path, PathBuf};
use xf_core::protocols::{proxy_from_clash, ProxyNode};
use xf_core::settings::Settings;
use xf_core::subscription::SubscriptionQuota;

pub const APP_DIR_NAME: &str = "xf-accelerator";
pub const DATA_DIR_ENV: &str = "XF_DATA_DIR";

#[derive(Debug, Clone)]
pub struct DataStore {
    user_dir: PathBuf,
    data_dir: PathBuf,
}

/// 相对路径在这里转成绝对路径。
///
/// 内核是用 `-d <数据目录> -f <配置>` 拉起的，而且会把工作目录切到数据目录：
/// `-f` 传相对路径时内核按**新工作目录**解析，结果找不到配置、拿默认配置起内核，
/// 控制接口永远不响应，界面只看到"内核启动失败: 等待 API 超时"。
/// `--data-dir` 传相对路径（自检脚本常这么写）就会命中，所以这里统一转绝对。
fn absolute(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        return path;
    }
    std::env::current_dir()
        .map(|dir| dir.join(&path))
        .unwrap_or(path)
}

impl DataStore {
    /// 优先 `XF_DATA_DIR`，否则 `%APPDATA%\xf-accelerator\data`。
    pub fn resolve() -> Self {
        if let Some(value) = std::env::var(DATA_DIR_ENV)
            .ok()
            .filter(|item| !item.trim().is_empty())
        {
            let data_dir = absolute(PathBuf::from(value.trim()));
            let user_dir = data_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| data_dir.clone());
            return Self { user_dir, data_dir };
        }
        let app_data = std::env::var("APPDATA").unwrap_or_default();
        Self::at(PathBuf::from(app_data).join(APP_DIR_NAME))
    }

    pub fn at(user_dir: PathBuf) -> Self {
        let user_dir = absolute(user_dir);
        let data_dir = user_dir.join("data");
        Self { user_dir, data_dir }
    }

    pub fn user_dir(&self) -> &Path {
        &self.user_dir
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn nodes_path(&self) -> PathBuf {
        self.data_dir.join("nodes.json")
    }

    pub fn usage_path(&self) -> PathBuf {
        self.data_dir.join("usage.json")
    }

    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.yaml")
    }

    pub fn favorites_path(&self) -> PathBuf {
        self.data_dir.join("favorites.json")
    }

    /// 更新安装包下载目录：放在数据目录下，重启后还能继续安装，不会被系统清理临时目录。
    pub fn updates_dir(&self) -> PathBuf {
        self.data_dir.join("updates")
    }

    pub fn pending_update_path(&self) -> PathBuf {
        self.data_dir.join("pending-update.json")
    }

    /// 启动安装程序前记下版本与更新日志：更新完成后重启，界面据此弹出「更新完成」。
    pub fn save_pending_update(&self, version: &str, notes: &[String]) -> std::io::Result<()> {
        self.ensure_dirs()?;
        let document = serde_json::json!({
            "version": version,
            "notes": notes,
        });
        let text = serde_json::to_string_pretty(&document)
            .map_err(|error| std::io::Error::other(format!("更新记录序列化失败: {error}")))?;
        write_atomic(&self.pending_update_path(), &text)
    }

    /// 读取并删除待展示的更新日志：只在当前版本确实已经更新到位时返回。
    pub fn take_pending_update(&self) -> Option<(String, Vec<String>)> {
        let path = self.pending_update_path();
        let text = read_text(&path).ok()?;
        let _ = std::fs::remove_file(&path);
        let document: serde_json::Value = serde_json::from_str(&text).ok()?;
        let version = document
            .get("version")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        if version.is_empty() {
            return None;
        }
        let notes = document
            .get("notes")
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(|item| item.trim().to_string())
                    .filter(|item| !item.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Some((version, notes))
    }

    /// 收藏的节点名（与设置分开存：改收藏不该触发内核重载，也不该被设置保存覆盖）。
    pub fn load_favorites(&self) -> Vec<String> {
        let Ok(text) = read_text(&self.favorites_path()) else {
            return Vec::new();
        };
        let Ok(items) = serde_json::from_str::<Vec<String>>(&text) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items {
            let name = item.trim();
            if !name.is_empty() && !out.iter().any(|existing| existing == name) {
                out.push(name.to_string());
            }
        }
        out
    }

    pub fn save_favorites(&self, favorites: &[String]) -> std::io::Result<()> {
        self.ensure_dirs()?;
        let mut clean: Vec<String> = Vec::new();
        for item in favorites {
            let name = item.trim();
            if !name.is_empty() && !clean.iter().any(|existing| existing == name) {
                clean.push(name.to_string());
            }
        }
        let text = serde_json::to_string_pretty(&clean)
            .map_err(|error| std::io::Error::other(format!("收藏序列化失败: {error}")))?;
        write_atomic(&self.favorites_path(), &text)
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)
    }

    pub fn load_settings(&self) -> Settings {
        let Ok(text) = read_text(&self.settings_path()) else {
            return Settings::default();
        };
        // `Settings::parse` 对坏 JSON 也是"回默认值"，但那会把订阅地址一起丢掉且
        // 看不出原因；先把坏文件挪到一边留证，用户和客服才知道发生过什么。
        if serde_json::from_str::<serde_json::Value>(&text).is_err() && !text.trim().is_empty() {
            quarantine(&self.settings_path(), "settings.json 不是合法 JSON");
            return Settings::default();
        }
        Settings::parse(&text)
    }

    pub fn save_settings(&self, settings: &Settings) -> std::io::Result<()> {
        self.ensure_dirs()?;
        write_atomic(&self.settings_path(), &settings.to_json_pretty())
    }

    /// 追加一行到 `app.log`。
    ///
    /// 旧版也有这个文件，用户排查问题第一眼看它；超过 8MB 就轮转成 `app.log.1`，
    /// 只留一份历史——留太多份反而占地方，排查通常只需要刚出问题那一段。
    pub fn append_app_log(&self, line: &str) {
        xf_core::logging::log_line(
            &self.data_dir.join("app.log"),
            line,
            xf_core::logging::DEFAULT_MAX_BYTES,
        );
    }

    /// 导出诊断日志包：程序日志 + 内核日志（含各自轮转的历史文件）与一段环境信息。
    ///
    /// 优先写到用户的「下载」目录（界面上叫「下载日志」，用户去下载文件夹就能找到），
    /// 找不到下载目录或写入失败时退回数据目录下的 `logs/`。返回最终文件路径。
    pub fn export_logs(&self, header: &str) -> std::io::Result<PathBuf> {
        let stamp = xf_core::usage::local_datetime_ms(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|item| item.as_millis() as i64)
                .unwrap_or(0),
        )
        .chars()
        .filter(|item| item.is_ascii_digit())
        .collect::<String>();
        let name = format!("xf-accelerator-logs-{stamp}.txt");
        let mut dir = std::env::var("USERPROFILE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(|value| PathBuf::from(value).join("Downloads"))
            .filter(|path| path.is_dir())
            .unwrap_or_else(|| self.data_dir().join("logs"));
        let mut path = dir.join(&name);
        if let Err(error) = write_log_bundle(&path, self, header) {
            // 下载目录被策略挡住/不可写：退回数据目录，日志本身不能因此导不出来。
            dir = self.data_dir().join("logs");
            path = dir.join(&name);
            write_log_bundle(&path, self, header).map_err(|_| error)?;
        }
        Ok(path)
    }

    /// 把 nodes.json 里的所有订阅节点摊平成一个列表。
    ///
    /// 结构是 `{subscriptions: [{nodes: [{proxy: {...}}]}]}`；
    /// 每条代理都重新过一遍清洗，旧缓存里的坏条目不会污染新配置。
    pub fn load_nodes(&self) -> Vec<ProxyNode> {
        self.load_nodes_owned()
            .into_iter()
            .map(|(node, _)| node)
            .collect()
    }

    /// 摊平节点并带上所属订阅 ID：节点页按订阅筛选时按这个归属分组。
    pub fn load_nodes_owned(&self) -> Vec<(ProxyNode, u32)> {
        let Some(document) = self.load_nodes_document() else {
            return Vec::new();
        };
        let mut nodes: Vec<(ProxyNode, u32)> = Vec::new();
        // 节点名要全局唯一：分组按名字引用节点，重名时内核直接拒绝整份配置。
        // 两个机场用同样的名字（"香港 01"）很常见，所以在这里一次性改名。
        let mut used: std::collections::BTreeSet<String> = ["AUTO".to_string(), "GAME".to_string()]
            .into_iter()
            .collect();
        for (index, subscription) in entries_of(&document).into_iter().enumerate() {
            let owner = subscription
                .get("id")
                .and_then(|value| value.as_u64())
                .map(|value| value as u32)
                .unwrap_or(index as u32 + 1);
            for entry in subscription
                .get("nodes")
                .and_then(|value| value.as_array())
                .cloned()
                .unwrap_or_default()
            {
                let Some(serde_json::Value::Object(proxy)) = entry.get("proxy").cloned() else {
                    continue;
                };
                let Ok(mut clean) = xf_core::protocols::sanitize_proxy(&proxy) else {
                    continue;
                };
                let mut node = proxy_from_clash(&proxy, nodes.len());
                let base = match node.name.trim() {
                    "" => "未命名节点".to_string(),
                    value => value.to_string(),
                };
                // 旧数据里可能还留着机场的信息条目（剩余流量 / 套餐到期）：它们不是线路，
                // 留着会被测速当成节点、被自动选路挑中。
                if xf_core::protocols::is_info_entry(&base) {
                    continue;
                }
                let mut name = base.clone();
                let mut suffix = 1;
                while used.contains(&name) {
                    suffix += 1;
                    name = format!("{base} #{suffix}");
                }
                used.insert(name.clone());
                clean.insert("name".to_string(), serde_json::Value::String(name.clone()));
                node.name = name;
                node.proxy = clean;
                nodes.push((node, owner));
            }
        }
        nodes
    }

    fn load_nodes_document(&self) -> Option<serde_json::Value> {
        let Ok(text) = read_text(&self.nodes_path()) else {
            return None;
        };
        match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(document) => Some(document),
            Err(_) => {
                quarantine(&self.nodes_path(), "nodes.json 不是合法 JSON");
                None
            }
        }
    }

    /// 读订阅列表（订阅页要显示每条订阅的来源、节点数、导入时间）。
    pub fn load_subscriptions(&self) -> Vec<SubscriptionEntry> {
        let Some(document) = self.load_nodes_document() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (index, item) in entries_of(&document).into_iter().enumerate() {
            let mut info_names: Vec<String> = Vec::new();
            let nodes: Vec<ProxyNode> = item
                .get("nodes")
                .and_then(|value| value.as_array())
                .map(|list| list.as_slice())
                .unwrap_or_default()
                .iter()
                .enumerate()
                .filter_map(|(position, entry)| match entry.get("proxy") {
                    Some(serde_json::Value::Object(proxy)) => {
                        let node = proxy_from_clash(proxy, position);
                        // 信息条目不算线路：订阅页的节点数要和节点页显示的一致；
                        // 同时把原文留下来，旧订阅没有 quota 字段时仍能显示流量/到期。
                        if xf_core::protocols::is_info_entry(&node.name) {
                            info_names.push(node.name.clone());
                            None
                        } else {
                            Some(node)
                        }
                    }
                    _ => None,
                })
                .collect();
            let mut quota: SubscriptionQuota = item
                .get("quota")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default();
            if quota.info.is_empty() {
                quota.info = xf_core::subscription::info_entries(&info_names);
            }
            out.push(SubscriptionEntry {
                id: item
                    .get("id")
                    .and_then(|value| value.as_u64())
                    .map(|value| value as u32)
                    .unwrap_or(index as u32 + 1),
                url: text_of(item.get("url")),
                name: {
                    let name = text_of(item.get("name"));
                    if name.is_empty() {
                        // 旧版订阅没有 name 字段：用域名代替「订阅 1」，用户能认出是哪个机场。
                        let url = text_of(item.get("url"));
                        host_name(&url).unwrap_or_else(|| format!("订阅 {}", index + 1))
                    } else {
                        name
                    }
                },
                format: text_of(item.get("format")),
                imported_at: text_of(item.get("importedAt")),
                nodes,
                quota,
            });
        }
        out
    }

    /// 写回订阅列表。
    ///
    /// 同时写三处：`subscriptions`（本程序与旧版共用）、摊平的 `nodes`、
    /// 以及聚合的 `subscription` 摘要——旧版工具和上一版客户端都读这几个键，
    /// 只写其中一半会让回退到旧版时看到「没有订阅」。
    pub fn save_subscriptions(&self, entries: &[SubscriptionEntry]) -> std::io::Result<()> {
        self.ensure_dirs()?;
        let mut subscriptions = Vec::with_capacity(entries.len());
        let mut flat: Vec<serde_json::Value> = Vec::new();
        for entry in entries {
            let nodes: Vec<serde_json::Value> = entry
                .nodes
                .iter()
                .map(|node| {
                    serde_json::json!({
                        "id": node.id,
                        "name": node.name,
                        "proxy": node.proxy,
                    })
                })
                .collect();
            flat.extend(nodes.iter().cloned());
            subscriptions.push(serde_json::json!({
                "id": entry.id,
                "url": entry.url,
                "name": entry.name,
                "format": entry.format,
                "importedAt": entry.imported_at,
                "count": entry.nodes.len(),
                "nodes": nodes,
                "quota": &entry.quota,
            }));
        }
        let latest = entries
            .iter()
            .map(|entry| entry.imported_at.clone())
            .max()
            .unwrap_or_default();
        let urls = entries
            .iter()
            .map(|entry| entry.url.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let formats: Vec<String> = entries
            .iter()
            .map(|entry| entry.format.clone())
            .filter(|item| !item.is_empty())
            .collect();
        let document = serde_json::json!({
            "subscriptions": subscriptions,
            "nodes": flat,
            "subscription": {
                "url": urls,
                "importedAt": latest,
                "format": formats.join("+"),
                "count": flat.len(),
            },
        });
        // 序列化失败绝不能写空文件：那等于把用户的订阅全删了。
        let text = serde_json::to_string_pretty(&document)
            .map_err(|error| std::io::Error::other(format!("订阅序列化失败: {error}")))?;
        write_atomic(&self.nodes_path(), &text)
    }
}

/// 读文本文件并去掉 UTF-8 BOM。
///
/// 用记事本或 PowerShell 5.1 的 `-Encoding UTF8` 改过这两个文件会带 BOM，
/// `serde_json::from_str` 遇到 BOM 会整份失败——表现成"订阅全没了"。
fn read_text(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

/// 写一份可读的日志包：环境信息 + 程序日志（含 .1）+ 内核日志（含 .1）。
fn write_log_bundle(path: &Path, store: &DataStore, header: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let mut out = std::io::BufWriter::new(file);
    writeln!(out, "XF Accelerator 诊断日志")?;
    writeln!(
        out,
        "导出时间: {}",
        xf_core::usage::local_datetime_ms(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|item| item.as_millis() as i64)
                .unwrap_or(0),
        )
    )?;
    if !header.trim().is_empty() {
        writeln!(out, "\n===== 环境信息 =====")?;
        writeln!(out, "{}", header.trim())?;
    }
    for (title, names) in [
        ("程序日志 app.log", ["app.log.1", "app.log"]),
        ("内核日志 core.log", ["core.log.1", "core.log"]),
    ] {
        writeln!(out, "\n===== {title} =====")?;
        for name in names {
            let path = store.data_dir().join(name);
            match std::fs::File::open(&path) {
                Ok(mut source) => {
                    writeln!(out, "--- {name} ---")?;
                    std::io::copy(&mut source, &mut out)?;
                    writeln!(out)?;
                }
                Err(_) => {
                    writeln!(out, "--- {name}（不存在） ---")?;
                }
            }
        }
    }
    out.flush()
}

/// 先写临时文件再改名：中途被杀/断电不会留下半截 JSON。
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&temp, path)
}

/// 坏文件挪到一边留证，别让它继续挡着后面的读写。
fn quarantine(path: &Path, reason: &str) {
    if !path.exists() {
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|item| item.as_secs())
        .unwrap_or(0);
    let backup = path.with_extension(format!("json.corrupt-{stamp}"));
    if std::fs::rename(path, &backup).is_ok() {
        if let Some(dir) = path.parent() {
            xf_core::logging::log_line(
                &dir.join("app.log"),
                &format!("[store] {reason}，已另存为 {}", backup.display()),
                xf_core::logging::DEFAULT_MAX_BYTES,
            );
        }
    }
}

/// nodes.json 里的一条订阅（节点本体只留计数，界面不需要在列表页展开几百个节点）。
#[derive(Debug, Clone, Default)]
pub struct SubscriptionEntry {
    pub id: u32,
    pub url: String,
    pub name: String,
    pub format: String,
    /// ISO 时间字符串，与旧版一致，直接显示即可。
    pub imported_at: String,
    pub nodes: Vec<ProxyNode>,
    /// 流量/到期信息：响应头数值 + 节点信息条目原文。
    pub quota: SubscriptionQuota,
}

fn host_name(url: &str) -> Option<String> {
    let host = url.split("://").nth(1).unwrap_or(url);
    let host = host.split(['/', '?']).next().unwrap_or(host);
    let host = host
        .split(':')
        .next()
        .unwrap_or(host)
        .trim_start_matches("www.");
    if host.is_empty() || !host.contains('.') {
        None
    } else {
        Some(host.to_string())
    }
}

fn entries_of(document: &serde_json::Value) -> Vec<serde_json::Value> {
    let list = document
        .get("subscriptions")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    list.into_iter()
        .filter(|item| {
            item.get("nodes")
                .map(|nodes| nodes.is_array())
                .unwrap_or(false)
        })
        .collect()
}

fn text_of(value: Option<&serde_json::Value>) -> String {
    value
        .and_then(|item| item.as_str())
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--data-dir` 传相对路径时也要落到绝对路径：内核用 cwd 解析 `-f`，
    /// 相对路径会让它找不到配置、拿默认配置起内核，控制接口永远不响应。
    #[test]
    fn relative_data_dir_becomes_absolute() {
        let store = DataStore::at(PathBuf::from("relative-probe"));
        assert!(
            store.data_dir().is_absolute(),
            "数据目录必须是绝对路径: {}",
            store.data_dir().display()
        );
        assert!(store.config_path().is_absolute());
        // 绝对路径原样保留，不会被再拼一次。
        let absolute = DataStore::at(PathBuf::from(r"D:\xf"));
        assert_eq!(absolute.user_dir(), std::path::Path::new(r"D:\xf"));
    }

    fn temp_store() -> DataStore {
        // 纳秒时间戳在并行测试里会撞车（同一时刻建两个库，一个删目录另一个就读不到），
        // 所以再串一个进程内自增序号。
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|item| item.as_nanos())
            .unwrap_or(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        DataStore::at(std::env::temp_dir().join(format!("xf-store-test-{stamp}-{seq}")))
    }

    /// 订阅落盘后再读回来要一模一样：节点名、类型、服务器都不能丢，
    /// 否则「导入成功但节点列表是空的」这种问题会藏在写盘格式里。
    #[test]
    fn subscription_round_trip() {
        let store = temp_store();
        let mut proxy = serde_json::Map::new();
        proxy.insert("name".into(), serde_json::Value::String("香港 01".into()));
        proxy.insert("type".into(), serde_json::Value::String("ss".into()));
        proxy.insert("server".into(), serde_json::Value::String("1.2.3.4".into()));
        proxy.insert("port".into(), serde_json::json!(8388));
        proxy.insert(
            "cipher".into(),
            serde_json::Value::String("aes-128-gcm".into()),
        );
        proxy.insert("password".into(), serde_json::Value::String("pw".into()));
        let entry = SubscriptionEntry {
            id: 3,
            url: "https://example.com/sub".into(),
            name: "example.com".into(),
            format: "clash".into(),
            imported_at: "2026-12-08T00:00:00.000Z".into(),
            nodes: vec![xf_core::protocols::proxy_from_clash(&proxy, 0)],
            quota: xf_core::subscription::SubscriptionQuota {
                upload: 100,
                download: 200,
                total: 1000,
                expire_at: 1_800_000_000,
                info: vec!["剩余流量：700 B".into()],
            },
        };
        store
            .save_subscriptions(std::slice::from_ref(&entry))
            .unwrap();

        let loaded = store.load_subscriptions();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, 3);
        assert_eq!(loaded[0].url, entry.url);
        assert_eq!(loaded[0].name, entry.name);
        assert_eq!(loaded[0].nodes.len(), 1);
        assert_eq!(loaded[0].nodes[0].name, "香港 01");
        assert_eq!(loaded[0].nodes[0].port, 8388);
        assert_eq!(loaded[0].quota.upload, 100);
        assert_eq!(loaded[0].quota.download, 200);
        assert_eq!(loaded[0].quota.total, 1000);
        assert_eq!(loaded[0].quota.expire_at, 1_800_000_000);
        assert_eq!(loaded[0].quota.info, vec!["剩余流量：700 B"]);

        let nodes = store.load_nodes();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name, "香港 01");

        std::fs::remove_dir_all(store.user_dir()).ok();
    }

    /// 老版本订阅没有 name 字段：列表里要显示域名，而不是千篇一律「订阅 1」。
    #[test]
    fn legacy_subscription_gets_host_name() {
        let store = temp_store();
        store.ensure_dirs().unwrap();
        let document = serde_json::json!({
            "subscriptions": [{
                "id": 1,
                "url": "https://misub.example.xyz/profiles/jk",
                "nodes": [
                    {"proxy": {"name": "n1", "type": "ss", "server": "1.1.1.1", "port": 1}},
                    {"proxy": {"name": "剩余流量：1 GB", "type": "ss", "server": "2.2.2.2", "port": 1}},
                ],
            }],
        });
        std::fs::write(
            store.nodes_path(),
            serde_json::to_string_pretty(&document).unwrap(),
        )
        .unwrap();
        let loaded = store.load_subscriptions();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "misub.example.xyz");
        assert_eq!(loaded[0].nodes.len(), 1);
        assert_eq!(loaded[0].quota.info, vec!["剩余流量：1 GB"]);
        std::fs::remove_dir_all(store.user_dir()).ok();
    }

    fn write_json_with_bom(path: &std::path::Path, document: serde_json::Value) {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(serde_json::to_string_pretty(&document).unwrap().as_bytes());
        std::fs::write(path, bytes).unwrap();
    }

    /// 记事本/PowerShell 5.1 存过的 JSON 会带 BOM：带上就不能把订阅当成空的。
    #[test]
    fn a_byte_order_mark_does_not_empty_the_node_list() {
        let store = temp_store();
        store.ensure_dirs().unwrap();
        write_json_with_bom(
            &store.nodes_path(),
            serde_json::json!({
                "subscriptions": [{
                    "id": 1,
                    "url": "https://example.com/sub",
                    "nodes": [{"proxy": {"name": "香港 01", "type": "ss", "server": "1.1.1.1", "port": 8388, "cipher": "aes-128-gcm", "password": "p"}}],
                }],
            }),
        );
        assert_eq!(store.load_nodes().len(), 1);
        assert_eq!(store.load_subscriptions().len(), 1);
        std::fs::remove_dir_all(store.user_dir()).ok();
    }

    /// 坏掉的 nodes.json 要挪到一边留证，而不是让后面的导入把它覆盖成只剩下的那一条。
    #[test]
    fn a_corrupt_nodes_file_is_quarantined() {
        let store = temp_store();
        store.ensure_dirs().unwrap();
        std::fs::write(store.nodes_path(), "{\"subscriptions\": [").unwrap();
        assert!(store.load_nodes().is_empty());
        assert!(!store.nodes_path().exists(), "坏文件应被挪走");
        let quarantined = std::fs::read_dir(store.data_dir())
            .unwrap()
            .filter_map(|item| item.ok())
            .any(|item| item.file_name().to_string_lossy().contains("corrupt"));
        assert!(quarantined, "应留下 .corrupt-<时间戳> 备份");
        std::fs::remove_dir_all(store.user_dir()).ok();
    }

    /// 收藏列表落盘后读回一致；重复项与空名会被清理，坏文件回落为空列表。
    #[test]
    fn favorites_round_trip_and_bad_file_is_empty() {
        let store = temp_store();
        store
            .save_favorites(&[
                "香港 01".to_string(),
                " 香港 01 ".to_string(),
                "".to_string(),
                "日本 02".to_string(),
            ])
            .unwrap();
        assert_eq!(
            store.load_favorites(),
            vec!["香港 01".to_string(), "日本 02".to_string()]
        );
        std::fs::write(store.favorites_path(), "{ broken").unwrap();
        assert!(store.load_favorites().is_empty());
        std::fs::remove_dir_all(store.user_dir()).ok();
    }

    /// 写盘先写临时文件再改名：中途被杀不会留下半截 JSON。
    #[test]
    fn settings_are_written_through_a_temp_file() {
        let store = temp_store();
        let settings = Settings {
            mixed_port: 7891,
            ..Settings::default()
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().mixed_port, 7891);
        assert!(
            !store.settings_path().with_extension("json.tmp").exists(),
            "临时文件不该留在数据目录里"
        );
        std::fs::remove_dir_all(store.user_dir()).ok();
    }

    /// 更新完成后重启要能弹出这一版的更新日志；读一次就清掉，不重复打扰。
    #[test]
    fn pending_update_round_trip_is_consumed_once() {
        let store = temp_store();
        store
            .save_pending_update(
                "0.9.0",
                &["修复更新弹窗".to_string(), "软件内下载安装".to_string()],
            )
            .unwrap();
        let pending = store.take_pending_update().expect("应读到待展示更新");
        assert_eq!(pending.0, "0.9.0");
        assert_eq!(pending.1, vec!["修复更新弹窗", "软件内下载安装"]);
        assert!(store.take_pending_update().is_none(), "读过后应清掉");
        assert!(!store.pending_update_path().exists());
        std::fs::remove_dir_all(store.user_dir()).ok();
    }

    /// 下载日志包要包含环境信息、程序日志与内核日志（含各自的历史文件）。
    #[test]
    fn exported_log_bundle_contains_app_core_and_history() {
        let store = temp_store();
        store.append_app_log("[2026-12-19 11:00:00.001] [info] 程序日志当前");
        std::fs::write(store.data_dir().join("app.log.1"), "[old] 程序日志历史").unwrap();
        std::fs::write(store.data_dir().join("core.log"), "[now] 内核日志当前").unwrap();
        std::fs::write(store.data_dir().join("core.log.1"), "[old] 内核日志历史").unwrap();
        let path = store.data_dir().join("logs").join("bundle.txt");
        write_log_bundle(&path, &store, "程序版本: 0.9.1").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("程序版本: 0.9.1"), "{text}");
        assert!(text.contains("程序日志当前"), "{text}");
        assert!(text.contains("程序日志历史"), "{text}");
        assert!(text.contains("内核日志当前"), "{text}");
        assert!(text.contains("内核日志历史"), "{text}");
        std::fs::remove_dir_all(store.user_dir()).ok();
    }
}
