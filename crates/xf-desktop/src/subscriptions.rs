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
        .map_err(|error| format!("刷新失败: {error}"))?;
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
    let existing_name = entries
        .iter()
        .find(|entry| entry.url == url)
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
