//! settings.json 的模型、默认值与升级规则。
//!
//! 兼容目标：0.7.5 写出的文件读进来语义一致，回写时未知字段不丢。
//! 单个字段被改坏时只让该字段回落成默认值——整份文件回落会把订阅地址一起丢掉。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use url::Url;

pub const DEFAULT_TEST_URL: &str = "https://www.gstatic.com/generate_204";
pub const DEFAULT_TUN_MTU: u32 = 9000;

/// 老版本把 TUN MTU 写死成 1500（mihomo 自己的默认值是 9000）。
/// 设置页从来没有 MTU 开关，所以文件里存着的 1500 只可能来自旧默认值。
const LEGACY_TUN_MTU: u32 = 1500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub subscription_url: String,
    pub mode: String,
    pub auto_select: bool,
    pub test_url: String,
    pub auto_interval: u64,
    pub full_test_interval: u64,
    pub samples: u32,
    pub switch_margin: u32,
    pub mixed_port: u32,
    pub control_port: u32,
    pub split_china: bool,
    pub game_processes: Vec<String>,
    pub steam_path: String,
    pub game_paths: BTreeMap<String, String>,
    pub selected_node: String,
    pub pinned_node: bool,
    pub tun_stack: String,
    pub tun_mtu: u32,
    pub url_test_interval: u64,
    pub tolerance: u32,
    pub game_regions: BTreeMap<String, String>,
    /// 本版本不认识的键原样保留，避免回写时把用户另一条分支的数据抹掉。
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            subscription_url: String::new(),
            mode: "tun".to_string(),
            auto_select: true,
            test_url: DEFAULT_TEST_URL.to_string(),
            auto_interval: 60,
            full_test_interval: 300,
            samples: 3,
            switch_margin: 20,
            mixed_port: 7890,
            control_port: 9090,
            // 全局代理默认走「境外全走节点、国内只有大流量 CDN 直连」：
            // 想连国内普通站点也直连的用户用规则代理，或在设置里打开「全局也直连国内」。
            split_china: false,
            game_processes: Vec::new(),
            steam_path: String::new(),
            game_paths: BTreeMap::new(),
            selected_node: String::new(),
            pinned_node: false,
            tun_stack: "mixed".to_string(),
            tun_mtu: DEFAULT_TUN_MTU,
            url_test_interval: 300,
            tolerance: 30,
            game_regions: BTreeMap::new(),
            extra: Map::new(),
        }
    }
}

impl Settings {
    /// 从磁盘内容解析：等价于旧版的 `upgradeSettings({...DEFAULT, ...readJson()})`
    /// 再跑一遍 `normalizeTestUrl`。
    pub fn parse(text: &str) -> Self {
        let defaults = Self::default();
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
            return defaults.normalized();
        };
        let default_map = match defaults.to_json_value() {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        let mut usable = Map::new();
        for (key, value) in map {
            match default_map.get(&key) {
                // 类型对不上的字段直接丢弃，让它用默认值（旧版是在使用处 Number(x)||默认）。
                Some(expected) if json_kind(expected) != json_kind(&value) => {}
                _ => {
                    usable.insert(key, value);
                }
            }
        }
        // 数值字段可能是负数/小数/溢出（手改、跨版本同步都会），这类值能过类型检查但
        // 反序列化会整份失败——一失败就把订阅地址也一起丢了。先夹到合法范围。
        for (key, value) in usable.iter_mut() {
            let Some(Value::Number(expected)) = default_map.get(key) else {
                continue;
            };
            let Value::Number(number) = value else {
                continue;
            };
            let raw = number.as_f64().unwrap_or(0.0);
            let clamped = if raw.is_finite() {
                raw.max(0.0)
                    .min(expected.as_f64().unwrap_or(0.0).max(0.0) * 1000.0)
            } else {
                0.0
            };
            *value = Value::from(clamped.trunc() as u64);
        }
        // 逐个字段单独验：结构体带 `#[serde(default)]`，单键能解析就说明这个字段本身没问题。
        // 只有解析失败的字段才丢掉——整份重试再逐键回退会连带删掉字母序排在后面的好字段
        //（`gamePaths` 坏掉就能把 `subscriptionUrl` 一起扔了，正好是这里想避免的事）。
        for key in usable.keys().cloned().collect::<Vec<_>>() {
            let Some(value) = usable.get(&key).cloned() else {
                continue;
            };
            let mut single = Map::new();
            single.insert(key.clone(), value);
            if serde_json::from_value::<Self>(Value::Object(single)).is_err() {
                usable.remove(&key);
            }
        }
        serde_json::from_value::<Self>(Value::Object(usable))
            .unwrap_or(defaults)
            .normalized()
    }

    pub fn to_json_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// 与旧版 `JSON.stringify(value, null, 2)` 对齐：两空格缩进、末尾不带换行。
    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string())
    }

    fn normalized(mut self) -> Self {
        if self.tun_mtu == LEGACY_TUN_MTU {
            self.tun_mtu = DEFAULT_TUN_MTU;
        }
        self.test_url = normalize_test_url(&self.test_url);
        self
    }

    pub fn tun_enabled(&self) -> bool {
        self.mode.eq_ignore_ascii_case("tun")
    }

    /// 端口可能是被改坏的旧数据（0、越界），这里统一夹到可用范围。
    pub fn mixed_port(&self) -> u16 {
        clamp_port(self.mixed_port, 7890)
    }

    pub fn control_port(&self) -> u16 {
        clamp_port(self.control_port, 9090)
    }
}

fn clamp_port(value: u32, fallback: u16) -> u16 {
    match u16::try_from(value) {
        Ok(port) if port >= 1024 => port,
        _ => fallback,
    }
}

/// 测速目标必须是完整的 http/https 链接。
/// 存着「www.gstatic.com/generate_204」这类缺协议的写法时，内核每一次测速都会失败，
/// 界面上一百多个节点就全成了「不可用」，而节点其实好好的。
pub fn normalize_test_url(value: &str) -> String {
    let text = value.trim();
    if text.is_empty() {
        return DEFAULT_TEST_URL.to_string();
    }
    match Url::parse(text) {
        Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => parsed.to_string(),
        _ => DEFAULT_TEST_URL.to_string(),
    }
}

fn json_kind(value: &Value) -> u8 {
    match value {
        Value::Null => 0,
        Value::Bool(_) => 1,
        Value::Number(_) => 2,
        Value::String(_) => 3,
        Value::Array(_) => 4,
        Value::Object(_) => 5,
    }
}
