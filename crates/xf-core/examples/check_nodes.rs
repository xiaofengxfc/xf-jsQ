//! 迁移校验工具：把 nodes.json 里已缓存的代理条目重新过一遍 Rust 侧清洗。
//!
//! 用途是在替换实现时对照旧版结果——输出的 `名称|类型|端口` 应当与旧版解析结果逐行一致。

use serde_json::Value;

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("用法: check_nodes <path/to/nodes.json>");
    let text = std::fs::read_to_string(&path).expect("读不到文件");
    let document: Value = serde_json::from_str(&text).expect("不是合法 JSON");
    let mut kept = 0_usize;
    let subscriptions = document
        .get("subscriptions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for subscription in subscriptions {
        let proxies: Vec<Value> = subscription
            .get("nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|node| node.get("proxy").cloned().unwrap_or(Value::Null))
            .collect();
        let (nodes, errors) = xf_core::protocols::filter_clash_proxies(&proxies, 0);
        for node in &nodes {
            println!("{}|{}|{}", node.name, node.kind, node.port);
            kept += 1;
        }
        for error in &errors {
            eprintln!("DROPPED {}: {}", error.name, error.message);
        }
    }
    eprintln!("kept {kept}");
}
