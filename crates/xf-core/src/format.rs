//! 界面要显示的数字与文案的纯函数。
//!
//! 两端（桌面 egui、Android Compose）显示同一批数值，格式化只在这里做一次：
//! 各自写一份会让"同一份测速数据在两台设备上显示成不同的样子"。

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
