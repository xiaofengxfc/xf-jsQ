//! 数据目录与文件读写。
//!
//! 路径必须和 0.7.5 完全一致，否则老用户升级后订阅、设置、累计时长全丢：
//! `%APPDATA%\xf-accelerator\data`（Electron 的 `app.getPath("userData")/data`）。

use std::path::{Path, PathBuf};
use xf_core::protocols::{proxy_from_clash, ProxyNode};
use xf_core::settings::Settings;
use xf_core::usage::UsageStats;

pub const APP_DIR_NAME: &str = "xf-accelerator";
pub const DATA_DIR_ENV: &str = "XF_DATA_DIR";

#[derive(Debug, Clone)]
pub struct DataStore {
    user_dir: PathBuf,
    data_dir: PathBuf,
}

impl DataStore {
    /// 优先 `XF_DATA_DIR`，否则 `%APPDATA%\xf-accelerator\data`。
    pub fn resolve() -> Self {
        if let Some(value) = std::env::var(DATA_DIR_ENV)
            .ok()
            .filter(|item| !item.trim().is_empty())
        {
            let data_dir = PathBuf::from(value.trim());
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

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)
    }

    pub fn load_settings(&self) -> Settings {
        match std::fs::read_to_string(self.settings_path()) {
            Ok(text) => Settings::parse(&text),
            Err(_) => Settings::default(),
        }
    }

    pub fn save_settings(&self, settings: &Settings) -> std::io::Result<()> {
        self.ensure_dirs()?;
        std::fs::write(self.settings_path(), settings.to_json_pretty())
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

    pub fn load_usage(&self) -> UsageStats {
        xf_core::usage::read(&self.usage_path())
    }

    /// 游戏清单：随包分发的 `shared/games-catalog.json`。
    ///
    /// 查找顺序和内核一致——先看可执行文件旁边（发布包），再往回退到开发目录。
    pub fn load_catalog(&self) -> Vec<xf_core::catalog::Game> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(value) = std::env::var("XF_CATALOG")
            .ok()
            .filter(|item| !item.trim().is_empty())
        {
            candidates.push(PathBuf::from(value.trim()));
        }
        if let Ok(exe) = std::env::current_exe() {
            let mut dir = exe.parent().map(Path::to_path_buf);
            while let Some(current) = dir {
                candidates.push(current.join("shared").join("games-catalog.json"));
                candidates.push(
                    current
                        .join("resources")
                        .join("shared")
                        .join("games-catalog.json"),
                );
                dir = current.parent().map(Path::to_path_buf);
            }
        }
        for candidate in candidates {
            let Ok(text) = std::fs::read_to_string(&candidate) else {
                continue;
            };
            if let Ok(catalog) = xf_core::catalog::Catalog::parse(&text) {
                if !catalog.pc.is_empty() {
                    return catalog.pc;
                }
            }
        }
        Vec::new()
    }

    /// 把 nodes.json 里的所有订阅节点摊平成一个列表。
    ///
    /// 结构是 `{subscriptions: [{nodes: [{proxy: {...}}]}]}`；
    /// 每条代理都重新过一遍清洗，旧缓存里的坏条目不会污染新配置。
    pub fn load_nodes(&self) -> Vec<ProxyNode> {
        let Ok(text) = std::fs::read_to_string(self.nodes_path()) else {
            return Vec::new();
        };
        let Ok(document) = serde_json::from_str::<serde_json::Value>(&text) else {
            return Vec::new();
        };
        let mut nodes = Vec::new();
        for subscription in entries_of(&document) {
            for entry in subscription
                .get("nodes")
                .and_then(|value| value.as_array())
                .cloned()
                .unwrap_or_default()
            {
                let Some(serde_json::Value::Object(proxy)) = entry.get("proxy").cloned() else {
                    continue;
                };
                nodes.push(proxy_from_clash(&proxy, nodes.len()));
            }
        }
        nodes
    }

    /// 读订阅列表（订阅页要显示每条订阅的来源、节点数、导入时间）。
    pub fn load_subscriptions(&self) -> Vec<SubscriptionEntry> {
        let Ok(text) = std::fs::read_to_string(self.nodes_path()) else {
            return Vec::new();
        };
        let Ok(document) = serde_json::from_str::<serde_json::Value>(&text) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (index, item) in entries_of(&document).into_iter().enumerate() {
            let nodes: Vec<ProxyNode> = item
                .get("nodes")
                .and_then(|value| value.as_array())
                .map(|list| list.as_slice())
                .unwrap_or_default()
                .iter()
                .enumerate()
                .filter_map(|(position, entry)| match entry.get("proxy") {
                    Some(serde_json::Value::Object(proxy)) => {
                        Some(proxy_from_clash(proxy, position))
                    }
                    _ => None,
                })
                .collect();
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
        std::fs::write(
            self.nodes_path(),
            serde_json::to_string_pretty(&document).unwrap_or_default(),
        )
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
                "nodes": [{"proxy": {"name": "n1", "type": "ss", "server": "1.1.1.1", "port": 1}}],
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
        std::fs::remove_dir_all(store.user_dir()).ok();
    }
}
