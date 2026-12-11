//! 迁移校验工具：用真实的 settings.json + nodes.json 生成内核配置。
//!
//! 用法：
//!   check_config <settings.json> <nodes.json> <secret>

use serde_json::Value;
use xf_core::config::{build_config, render_yaml, ConfigSettings, TunnelMode};
use xf_core::protocols::proxy_from_clash;
use xf_core::settings::Settings;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("用法: check_config <settings.json> <nodes.json> <secret>");
        std::process::exit(2);
    }
    let settings_text = std::fs::read_to_string(&args[0]).expect("读不到 settings.json");
    let nodes_text = std::fs::read_to_string(&args[1]).expect("读不到 nodes.json");
    let secret = args[2].clone();

    let settings = Settings::parse(&settings_text);
    let document: Value = serde_json::from_str(&nodes_text).expect("nodes.json 不是合法 JSON");
    let mut nodes = Vec::new();
    let subscriptions = document
        .get("subscriptions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for subscription in &subscriptions {
        let entries = subscription
            .get("nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for entry in &entries {
            let Some(Value::Object(proxy)) = entry.get("proxy").cloned() else {
                continue;
            };
            nodes.push(proxy_from_clash(&proxy, nodes.len()));
        }
    }

    let mut config_settings = ConfigSettings::from_settings(&settings);
    config_settings.secret = secret;

    let tunnel = TunnelMode::parse(&settings.mode);
    match build_config(&nodes, tunnel, &config_settings) {
        Ok(built) => {
            for item in &built.rejected {
                eprintln!("丢弃节点 {}: {}", item.name, item.message);
            }
            match render_yaml(&built.config) {
                Ok(text) => print!("{text}"),
                Err(error) => eprintln!("序列化失败: {error}"),
            }
        }
        Err(error) => eprintln!("生成失败: {error}"),
    }
}
