package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 机场写在节点列表里的「剩余流量 / 套餐到期」不是线路：它们能测通、还可能比真线路快，
 * 留着会被自动选路挑中。规则与电脑端 xf-core 的 `is_info_entry` 同源。
 */
class InfoEntryTest {
    @Test
    fun providerInfoEntriesAreNotLines() {
        // 真实订阅里出现过的写法。
        for (name in listOf(
            "剩余流量：968.02 GB",
            "套餐到期：长期有效",
            "剩余流量 100GB",
            "到期时间：2026-01-01",
            "距离下次重置：3 天",
            "下次重置 12-01",
            "套餐到期时间: 2026-06-01",
            "官网：example.com",
            "Traffic: 100GB",
            "Expire Date: 2026-01-01",
        )) {
            assertTrue("应判成信息条目: $name", isInfoEntry(name))
        }
    }

    @Test
    fun normalNodeNamesAreKept() {
        // 正常节点名里带「流量」「官网」不能误伤，含真实订阅里的名字。
        for (name in listOf(
            "🇯🇵 HY2-shlii-日本大流量落地",
            "🇯🇵 VLESS-优选-shlii-日本大流量落地",
            "官网加速",
            "🇸🇬新加坡01-0.1倍 | 电信联通推荐",
            "🇭🇰 VLESS-优选-独角鲸云-HK香港落地机-th",
            "剩余流量节点-香港",
            "",
        )) {
            assertFalse("不该判成信息条目: $name", isInfoEntry(name))
        }
    }
}
