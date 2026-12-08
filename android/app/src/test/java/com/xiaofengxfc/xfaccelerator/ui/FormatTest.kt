package com.xiaofengxfc.xfaccelerator.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * 界面上的格式化函数。这些值会每秒刷新，出错的表现是"时长跳格/速度显示成 0"。
 */
class FormatTest {
    @Test
    fun durationFloorsToWholeSeconds() {
        assertEquals("00:00:00", formatDuration(0))
        assertEquals("00:00:00", formatDuration(999))
        assertEquals("00:00:01", formatDuration(1_000))
        assertEquals("01:02:03", formatDuration(3_723_000))
    }

    @Test
    fun negativeDurationShowsZeroInsteadOfGarbage() {
        // 时钟回拨、断开后归零的瞬间都可能传进来负数。
        assertEquals("00:00:00", formatDuration(-5_000))
        assertEquals("0 分钟", formatTotalDuration(-5_000))
    }

    @Test
    fun totalDurationStaysInHoursPastADay() {
        assertEquals("1 小时 0 分钟", formatTotalDuration(3_600_000))
        assertEquals("27 小时 5 分钟", formatTotalDuration((27 * 60 + 5) * 60_000L))
    }

    @Test
    fun totalDurationBelowOneMinuteIsZeroMinutes() {
        assertEquals("0 分钟", formatTotalDuration(0))
        assertEquals("0 分钟", formatTotalDuration(59_999))
        assertEquals("1 分钟", formatTotalDuration(60_000))
    }

    @Test
    fun ratePicksTheRightUnit() {
        assertEquals("0 B/s", formatRate(0))
        assertEquals("512 B/s", formatRate(512))
        assertEquals("2 KB/s", formatRate(2048))
        assertEquals("1.5 MB/s", formatRate(1_572_864))
    }

    @Test
    fun latencyShowsDashesUntilMeasured() {
        assertEquals("--", formatLatency(null))
        assertEquals("--", formatLatency(0))
        assertEquals("--", formatLatency(-1))
        assertEquals("42 ms", formatLatency(42))
    }

    @Test
    fun networkLabelsAreChinese() {
        assertEquals("Wi-Fi", networkLabel("wifi"))
        assertEquals("Wi-Fi", networkLabel("Wi-Fi"))
        assertEquals("移动网络", networkLabel("cellular"))
        assertEquals("移动网络", networkLabel("MOBILE"))
        assertEquals("有线网络", networkLabel("ethernet"))
        assertEquals("未知网络", networkLabel(""))
        // 认不出来的（vpn / 5g 之类）原样显示，别写成"未知"把人搞糊涂。
        assertEquals("5g", networkLabel("5g"))
    }

    @Test
    fun subscriptionNameFallsBackToHostThenIndex() {
        assertEquals("我的机场", subscriptionName("我的机场", "https://sub.example.com/x", 1))
        assertEquals("sub.example.com", subscriptionName("", "https://sub.example.com/x", 1))
        // 带 query 的链接不能把 token 当域名显示出来。
        assertEquals("sub.example.com", subscriptionName("", "https://sub.example.com?token=abc", 2))
        // 自建/本地订阅：主机名带点就照实显示（电脑端同样是这样），只有拿不到主机名才用序号。
        assertEquals("127.0.0.1", subscriptionName("", "https://127.0.0.1:8080/sub", 3))
        assertEquals("订阅 4", subscriptionName("", "https://localhost/sub", 4))
    }
}
