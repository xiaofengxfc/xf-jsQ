//! 界面要显示的数字与文案的纯函数。
//!
//! 两端（桌面 egui、Android Compose）显示同一批数值，格式化只在这里做一次：
//! 各自写一份会让"同一份测速数据在两台设备上显示成不同的样子"。

use crate::subscription::SubscriptionQuota;

/// 流量字节数：`968.02 GB` / `12.5 MB` / `0 B`。
pub fn format_traffic(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let value = bytes as f64;
    if value >= TB {
        format!("{:.2} TB", value / TB)
    } else if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 订阅配额在列表里的展示行（两端共用同一份文案）。
///
/// 流量优先用响应头里的用量/总量；没有就用信息条目原文里的「流量」行兜底。
/// 到期时间优先用响应头里的 Unix 秒（按本地时区显示），否则用信息条目原文。
pub fn quota_lines(quota: &SubscriptionQuota) -> Vec<String> {
    let mut lines = Vec::new();
    if quota.total > 0 {
        lines.push(format!(
            "已用 {} / 总量 {}（剩余 {}）",
            format_traffic(quota.used()),
            format_traffic(quota.total),
            format_traffic(quota.remaining().unwrap_or(0))
        ));
    } else if quota.used() > 0 {
        lines.push(format!("已用 {}", format_traffic(quota.used())));
    } else if let Some(text) = quota.info.iter().find(|line| line.contains("流量")) {
        lines.push(text.clone());
    }
    if quota.expire_at > 0 {
        if let Some(stamp) =
            chrono::DateTime::<chrono::Utc>::from_timestamp(quota.expire_at as i64, 0)
        {
            lines.push(format!(
                "到期 {}",
                stamp.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
            ));
        }
    } else if let Some(text) = quota
        .info
        .iter()
        .find(|line| line.contains("到期") || line.contains("expire") || line.contains("重置"))
    {
        lines.push(text.clone());
    }
    lines
}

/// 订阅导入时间：存储用的是 UTC ISO（如 `2026-12-15T05:57:41.024Z`），
/// 界面按本地时间显示到分钟；解析不了就原样返回，不能把时间吞掉。
pub fn format_import_time(iso: &str) -> String {
    let text = iso.trim();
    if text.is_empty() {
        return String::new();
    }
    chrono::DateTime::parse_from_rfc3339(text)
        .map(|stamp| {
            stamp
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| text.to_string())
}

/// 延迟：`63 ms`。没有样本时是 `--`。
pub fn format_latency(value: Option<f64>) -> String {
    match value {
        Some(number) if number.is_finite() => format!("{} ms", number.round() as i64),
        _ => "--".to_string(),
    }
}

/// 丢包率：0.02 → "2%"。
pub fn format_loss(value: Option<f64>) -> String {
    match value {
        Some(number) if number.is_finite() => format!("{}%", (number * 100.0).round() as i64),
        _ => "--".to_string(),
    }
}

/// 本次连接时长：毫秒 → 00:00:23。
pub fn format_duration(ms: i64) -> String {
    let total = (ms.max(0)) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// 累计时长：口语化的「X 小时 Y 分钟」。累计量按秒跳没有意义，所以和单次计时分开。
pub fn format_total_duration(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    if minutes <= 0 {
        return "0 分钟".to_string();
    }
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours == 0 {
        return format!("{rest} 分钟");
    }
    if rest == 0 {
        format!("{hours} 小时")
    } else {
        format!("{hours} 小时 {rest} 分钟")
    }
}

/// 已连接时长：以连接成功那一刻为准，断开归零，重连重新计时。
pub fn accel_uptime(connected: bool, connected_since: i64, now: i64) -> i64 {
    if !connected || connected_since <= 0 {
        return 0;
    }
    (now - connected_since).max(0)
}

/// 累计时长 = 已结算总量 + 本次连接已持续的时间。界面每秒调用，所以这里只做加法。
pub fn total_accel_ms(settled_ms: i64, connected: bool, connected_since: i64, now: i64) -> i64 {
    if !connected || connected_since <= 0 || now <= connected_since {
        return settled_ms.max(0);
    }
    settled_ms.max(0) + (now - connected_since)
}

/// 网络类型 → 界面文案。只认真实类型：
/// 浏览器的 `effectiveType`（"4g"）是网络质量，不是网络类型，不能拿来当类型显示。
pub fn network_label(kind: Option<&str>, subtype: Option<&str>) -> String {
    let Some(kind) = kind.map(str::trim).filter(|item| !item.is_empty()) else {
        return String::new();
    };
    let label = match kind.to_lowercase().as_str() {
        "wifi" => "Wi-Fi",
        "cellular" | "mobile" => "移动网络",
        "ethernet" | "wired" => "有线网络",
        "bluetooth" => "蓝牙网络",
        "wimax" => "WiMAX",
        "none" | "offline" => "离线",
        "vpn" => "VPN",
        _ => return String::new(),
    };
    let subtype = subtype.map(str::trim).unwrap_or("").to_uppercase();
    let cellular = matches!(kind.to_lowercase().as_str(), "cellular" | "mobile");
    if cellular && !subtype.is_empty() {
        format!("{label} · {subtype}")
    } else {
        label.to_string()
    }
}

pub fn network_text(kind: Option<&str>, subtype: Option<&str>) -> String {
    let label = network_label(kind, subtype);
    if label.is_empty() {
        "未知网络".to_string()
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_use_clock_and_colloquial_forms() {
        assert_eq!(format_duration(23_000), "00:00:23");
        assert_eq!(format_duration(-5), "00:00:00");
        assert_eq!(format_total_duration(0), "0 分钟");
        assert_eq!(format_total_duration(5 * 60_000), "5 分钟");
        assert_eq!(format_total_duration(60 * 60_000), "1 小时");
        assert_eq!(format_total_duration(125 * 60_000), "2 小时 5 分钟");
    }

    #[test]
    fn uptime_counts_only_while_connected() {
        assert_eq!(accel_uptime(false, 1_000, 9_000), 0);
        assert_eq!(accel_uptime(true, 1_000, 9_000), 8_000);
        assert_eq!(total_accel_ms(50_000, false, 1_000, 9_000), 50_000);
        assert_eq!(total_accel_ms(50_000, true, 1_000, 9_000), 58_000);
    }

    #[test]
    fn traffic_units_and_quota_lines_cover_header_and_fallback() {
        assert_eq!(format_traffic(0), "0 B");
        assert_eq!(format_traffic(1536), "2 KB");
        assert_eq!(format_traffic(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_traffic(1024 * 1024 * 1024), "1.00 GB");

        let quota = SubscriptionQuota {
            upload: 100,
            download: 300,
            total: 1000,
            expire_at: 0,
            info: vec![],
        };
        assert_eq!(
            quota_lines(&quota),
            vec!["已用 400 B / 总量 1000 B（剩余 600 B）"]
        );

        let fallback = SubscriptionQuota {
            info: vec![
                "剩余流量：968.02 GB".to_string(),
                "套餐到期：长期有效".to_string(),
            ],
            ..SubscriptionQuota::default()
        };
        let lines = quota_lines(&fallback);
        assert_eq!(lines, vec!["剩余流量：968.02 GB", "套餐到期：长期有效"]);

        let dated = SubscriptionQuota {
            expire_at: 1_800_000_000,
            ..SubscriptionQuota::default()
        };
        let lines = quota_lines(&dated);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("到期 20"), "{:?}", lines);
    }

    #[test]
    fn imported_time_is_shown_in_local_wall_clock() {
        let formatted = format_import_time("2026-12-15T05:57:41.024Z");
        assert_eq!(formatted.len(), "2026-12-15 13:57".len(), "{formatted}");
        assert!(formatted.starts_with("2026-12-15 "), "{formatted}");
        assert!(!formatted.contains('T') && !formatted.ends_with('Z'));
        assert_eq!(format_import_time(""), "");
        assert_eq!(format_import_time("昨天"), "昨天");
    }

    #[test]
    fn latency_and_network_labels_cover_the_empty_cases() {
        assert_eq!(format_latency(Some(62.6)), "63 ms");
        assert_eq!(format_latency(None), "--");
        assert_eq!(format_latency(Some(f64::INFINITY)), "--");
        assert_eq!(format_loss(Some(0.02)), "2%");
        assert_eq!(format_loss(None), "--");
        assert_eq!(network_label(Some("wifi"), None), "Wi-Fi");
        assert_eq!(network_label(Some("cellular"), Some("5g")), "移动网络 · 5G");
        assert_eq!(network_label(Some("4g"), None), "");
        assert_eq!(network_text(None, None), "未知网络");
    }
}
