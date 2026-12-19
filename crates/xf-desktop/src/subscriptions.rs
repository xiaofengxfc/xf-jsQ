//! 订阅管理：拉取、解析、落盘、刷新、删除。
//!
//! 解析交给 `xf_core::subscription`、下载交给 `xf_net::subscription`——两边都和手机端
//! 是同一份实现；这一层只负责把结果合进 `nodes.json` 并整理成界面要用的结构。

use crate::store::{DataStore, SubscriptionEntry};
use std::time::Duration;
use xf_core::subscription::SubscriptionError;

/// 30 秒：机场后台统计慢的时候 10 秒容易假失败。
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

pub struct ImportReport {
    pub entry: SubscriptionEntry,
    /// 是同一链接重新导入（覆盖），而不是新增。
    pub replaced: bool,
    pub errors: Vec<SubscriptionError>,
    /// 节点集合有没有变化：自动更新时只变了流量/到期信息就不用重连与重测。
    pub nodes_changed: bool,
}

/// 一次自动更新里单条订阅的结果：失败只影响这一条，不拖住其它订阅。
pub struct RefreshOutcome {
    pub name: String,
    pub result: Result<ImportReport, String>,
}

/// 刷新到期的订阅（自动更新用）：逐条下载、落盘，返回每条的结果。
pub async fn refresh_due(
    store: &DataStore,
    now_ms: i64,
    interval_minutes: u64,
) -> Vec<RefreshOutcome> {
    let entries = store.load_subscriptions();
    let mut outcomes = Vec::new();
    for entry in entries {
        if entry.url.trim().is_empty() {
            continue;
        }
        if !xf_core::subscription::update_due(&entry.imported_at, now_ms, interval_minutes) {
            continue;
        }
        let result = refresh(store, entry.id).await;
        outcomes.push(RefreshOutcome {
            name: entry.name,
            result,
        });
    }
    outcomes
}

/// 按链接导入：链接已存在时覆盖那一份，节点跟着换新。
pub async fn import(store: &DataStore, url: &str) -> Result<ImportReport, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("请先填写订阅链接".to_string());
    }
    let subscription = xf_net::subscription::fetch(url, FETCH_TIMEOUT)
        .await
        .map_err(|error| format!("下载订阅失败: {error}"))?;
    persist(store, url, subscription)
}

/// 按 id 刷新：沿用原来的链接与 id，界面上就是「这一条更新了」。
pub async fn refresh(store: &DataStore, id: u32) -> Result<ImportReport, String> {
    let entries = store.load_subscriptions();
    let Some(target) = entries.iter().find(|entry| entry.id == id) else {
        return Err("这条订阅已经不在了".to_string());
    };
    let url = target.url.clone();
    if url.trim().is_empty() {
        return Err("这条订阅没有链接，无法刷新".to_string());
    }
    let subscription = xf_net::subscription::fetch(&url, FETCH_TIMEOUT)
        .await
        .map_err(|error| error.to_string())?;
    let mut report = persist(store, &url, subscription)?;
    // persist 按链接找已有的那条，id 天然保持不变；这里只是把结果钉在请求的那个 id 上。
    report.entry.id = id;
    Ok(report)
}

pub fn remove(store: &DataStore, id: u32) -> Result<(), String> {
    let mut entries = store.load_subscriptions();
    let before = entries.len();
    entries.retain(|entry| entry.id != id);
    if entries.len() == before {
        return Err("这条订阅已经不在了".to_string());
    }
    store
        .save_subscriptions(&entries)
        .map_err(|error| format!("保存订阅失败: {error}"))
}

/// 自定义订阅名称：只改 nodes.json 里的显示名，不动节点与连接。
pub fn rename(store: &DataStore, id: u32, name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("订阅名称不能为空".to_string());
    }
    let mut entries = store.load_subscriptions();
    let Some(target) = entries.iter_mut().find(|entry| entry.id == id) else {
        return Err("这条订阅已经不在了".to_string());
    };
    target.name = trimmed.to_string();
    store
        .save_subscriptions(&entries)
        .map_err(|error| format!("保存订阅失败: {error}"))
}

fn persist(
    store: &DataStore,
    url: &str,
    subscription: xf_core::subscription::Subscription,
) -> Result<ImportReport, String> {
    if subscription.nodes.is_empty() {
        return Err("订阅里没有解析出任何节点".to_string());
    }
    let mut entries = store.load_subscriptions();
    let existing = entries
        .iter()
        .find(|entry| entry.url == url)
        .map(|entry| entry.id);
    let existing_entry = entries.iter().find(|entry| entry.url == url).cloned();
    let existing_name = existing_entry
        .as_ref()
        .map(|entry| entry.name.clone())
        .filter(|name| !name.trim().is_empty());
    let id = existing.unwrap_or_else(|| {
        entries
            .iter()
            .map(|entry| entry.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    });
    let nodes_changed = match existing_entry.as_ref() {
        Some(previous) => !same_nodes(&previous.nodes, &subscription.nodes),
        None => true,
    };
    let entry = SubscriptionEntry {
        id,
        url: url.to_string(),
        name: existing_name.unwrap_or_else(|| host_name(url)),
        format: subscription.format.as_str().to_string(),
        imported_at: subscription.imported_at.clone(),
        nodes: subscription.nodes,
        quota: subscription.quota,
    };
    match entries.iter_mut().find(|slot| slot.id == id) {
        Some(slot) => *slot = entry.clone(),
        None => entries.push(entry.clone()),
    }
    store
        .save_subscriptions(&entries)
        .map_err(|error| format!("保存订阅失败: {error}"))?;
    Ok(ImportReport {
        entry,
        replaced: existing.is_some(),
        errors: subscription.errors,
        nodes_changed,
    })
}

/// 节点集合是否完全一致：名称、协议、地址、端口与代理参数都比。
/// 只用来决定自动更新要不要重载节点；节点没变就不该打断正在跑的连接和测速。
fn same_nodes(
    before: &[xf_core::protocols::ProxyNode],
    after: &[xf_core::protocols::ProxyNode],
) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|(left, right)| {
            left.name == right.name
                && left.kind == right.kind
                && left.server == right.server
                && left.port == right.port
                && left.proxy == right.proxy
        })
}

/// 订阅名默认取域名：比「订阅 3」有意义，用户在列表里一眼能认出来源。
fn host_name(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url);
    let host = host.split('/').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let host = host.trim_start_matches("www.");
    if host.is_empty() {
        "订阅".to_string()
    } else {
        host.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::same_nodes;
    use xf_core::subscription::parse_subscription;

    fn nodes(text: &str) -> Vec<xf_core::protocols::ProxyNode> {
        parse_subscription(text, "", 1_766_000_000_000)
            .expect("应解析成功")
            .nodes
    }

    #[test]
    fn identical_subscriptions_compare_equal() {
        let yaml = "proxies:\n  - name: A\n    type: trojan\n    server: 1.1.1.1\n    port: 443\n    password: p\n";
        assert!(same_nodes(&nodes(yaml), &nodes(yaml)));
    }

    #[test]
    fn renamed_or_changed_nodes_are_detected() {
        let before = "proxies:\n  - name: A\n    type: trojan\n    server: 1.1.1.1\n    port: 443\n    password: p\n";
        let renamed = "proxies:\n  - name: B\n    type: trojan\n    server: 1.1.1.1\n    port: 443\n    password: p\n";
        let moved = "proxies:\n  - name: A\n    type: trojan\n    server: 1.1.1.2\n    port: 443\n    password: p\n";
        assert!(!same_nodes(&nodes(before), &nodes(renamed)));
        assert!(!same_nodes(&nodes(before), &nodes(moved)));
    }
}
