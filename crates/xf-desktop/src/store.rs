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
        let subscriptions = document
            .get("subscriptions")
            .and_then(|value| value.as_array())
            .cloned()
            .unwrap_or_default();
        for subscription in subscriptions {
            let entries = subscription
                .get("nodes")
                .and_then(|value| value.as_array())
                .cloned()
                .unwrap_or_default();
            for entry in entries {
                let Some(serde_json::Value::Object(proxy)) = entry.get("proxy").cloned() else {
                    continue;
                };
                nodes.push(proxy_from_clash(&proxy, nodes.len()));
            }
        }
        nodes
    }
}
