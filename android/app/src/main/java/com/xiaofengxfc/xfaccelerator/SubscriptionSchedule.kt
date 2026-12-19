package com.xiaofengxfc.xfaccelerator

import java.text.SimpleDateFormat
import java.util.Locale
import java.util.TimeZone

/** 自动更新订阅的默认间隔（分钟）：一天一次。 */
const val DEFAULT_SUBSCRIPTION_UPDATE_INTERVAL_MINUTES = 1440
const val MIN_SUBSCRIPTION_UPDATE_INTERVAL_MINUTES = 5
const val MAX_SUBSCRIPTION_UPDATE_INTERVAL_MINUTES = 7 * 24 * 60

/** 订阅里记录的导入时间是 UTC ISO 字符串（毫秒精度）。解析不了返回 null。 */
fun parseSubscriptionImportedAt(text: String): Long? {
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return null
    for (pattern in listOf("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'", "yyyy-MM-dd'T'HH:mm:ss'Z'")) {
        val parsed = runCatching {
            SimpleDateFormat(pattern, Locale.US).apply {
                timeZone = TimeZone.getTimeZone("UTC")
                isLenient = false
            }.parse(trimmed)?.time
        }.getOrNull()
        if (parsed != null) return parsed
    }
    return null
}

/**
 * 这条订阅是否到了自动更新时间。
 *
 * 导入时间缺失/损坏按到期处理（旧数据至少刷新一次）；时间在未来说明系统时钟回拨，
 * 不算到期，避免刚导入就反复刷新。
 */
fun subscriptionUpdateDue(importedAt: String, nowMs: Long, intervalMinutes: Int): Boolean {
    val minutes = intervalMinutes.coerceAtLeast(MIN_SUBSCRIPTION_UPDATE_INTERVAL_MINUTES)
    val intervalMs = minutes.toLong() * 60_000L
    val last = parseSubscriptionImportedAt(importedAt) ?: return true
    if (last <= 0L) return true
    return nowMs - last >= intervalMs
}

/** 节点集合是否完全一致：自动更新没换节点时不该打断当前连接和测速。 */
fun sameSubscriptionNodes(before: List<ProxyNode>, after: List<ProxyNode>): Boolean {
    if (before.size != after.size) return false
    return before.zip(after).all { (left, right) ->
        left.name == right.name &&
            left.type == right.type &&
            left.server == right.server &&
            left.port == right.port &&
            left.proxy == right.proxy
    }
}
