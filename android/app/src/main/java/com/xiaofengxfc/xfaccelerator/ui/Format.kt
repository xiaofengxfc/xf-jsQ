package com.xiaofengxfc.xfaccelerator.ui

import com.xiaofengxfc.xfaccelerator.parseSubscriptionImportedAt
import java.util.Locale

/// 00:12:34 形式的已加速时长。
fun formatDuration(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    val hours = total / 3600
    val minutes = (total % 3600) / 60
    val seconds = total % 60
    return String.format(Locale.US, "%02d:%02d:%02d", hours, minutes, seconds)
}

/// 「2 小时 32 分钟」形式的累计时长。
fun formatTotalDuration(ms: Long): String {
    val minutes = (ms / 60000).coerceAtLeast(0)
    if (minutes <= 0) return "0 分钟"
    val hours = minutes / 60
    val rest = minutes % 60
    return if (hours > 0) "$hours 小时 $rest 分钟" else "$rest 分钟"
}

fun formatRate(bytesPerSecond: Long): String {
    val kb = 1024.0
    val mb = kb * 1024
    val value = bytesPerSecond.toDouble()
    return when {
        value >= mb -> String.format(Locale.US, "%.1f MB/s", value / mb)
        value >= kb -> String.format(Locale.US, "%.0f KB/s", value / kb)
        else -> String.format(Locale.US, "%.0f B/s", value)
    }
}

fun formatLatency(value: Int?): String = if (value == null || value <= 0) "--" else "$value ms"

fun formatBytes(value: Long): String {
    val kb = 1024.0
    val mb = kb * 1024
    return when {
        value >= mb -> String.format(Locale.US, "%.1f MB", value / mb)
        value >= kb -> String.format(Locale.US, "%.0f KB", value / kb)
        else -> "$value B"
    }
}

/// 日志时间只显示钟点：原生侧给的是「yyyy-MM-dd HH:mm:ss」（本地时区），
/// 窄屏上一行放不下整条日期，日期本身对"刚才发生了什么"也没用。
fun logClock(time: String): String {
    val space = time.lastIndexOf(' ')
    return if (space >= 0 && space < time.length - 1) time.substring(space + 1) else time
}

/// 网络类型的中文名：statusJson 给的是英文枚举，界面不该直接显示 cellular。
fun networkLabel(type: String): String = when (type.lowercase()) {
    "wifi", "wi-fi" -> "Wi-Fi"
    "cellular", "mobile" -> "移动网络"
    "ethernet", "wired" -> "有线网络"
    "bluetooth" -> "蓝牙网络"
    "vpn" -> "VPN"
    "none", "offline" -> "离线"
    "unknown", "" -> "未知网络"
    else -> type
}

/// 订阅导入/刷新时间（UTC ISO）显示成本地月-日 时:分；解析不了就不显示。
fun formatSubscriptionUpdateTime(text: String): String {
    val ms = parseSubscriptionImportedAt(text) ?: return ""
    val format = java.text.SimpleDateFormat("MM-dd HH:mm", Locale.getDefault())
    return format.format(java.util.Date(ms))
}

/// 订阅名：旧数据没有 name 字段时用域名代替「订阅 1」。
fun subscriptionName(name: String, url: String, id: Int): String {
    if (name.isNotEmpty()) return name
    val host = url.substringAfter("://", url)
        .substringBefore('/')
        .substringBefore('?')
        .substringBefore(':')
        .removePrefix("www.")
    return if (host.contains('.')) host else "订阅 $id"
}