package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** 自动更新订阅：到期判定与节点变化判定。 */
class SubscriptionScheduleTest {
    private val imported = "2025-12-17T19:33:20.123Z"
    private val importedMs = parseSubscriptionImportedAt(imported)!!

    @Test
    fun importedTimeParsesUtcMillis() {
        assertTrue(importedMs > 0)
        assertTrue(subscriptionUpdateDue(imported, importedMs + 30 * 60_000L, 60).not())
    }

    @Test
    fun dueOnlyAfterInterval() {
        assertFalse(subscriptionUpdateDue(imported, importedMs + 59 * 60_000L, 60))
        assertTrue(subscriptionUpdateDue(imported, importedMs + 60 * 60_000L, 60))
        assertTrue(subscriptionUpdateDue(imported, importedMs + 25 * 60 * 60_000L, 24 * 60))
    }

    @Test
    fun missingOrBrokenTimeCountsAsDueButFutureTimeDoesNot() {
        assertTrue(subscriptionUpdateDue("", importedMs, 60))
        assertTrue(subscriptionUpdateDue("not a date", importedMs, 60))
        assertFalse(subscriptionUpdateDue(imported, importedMs - 60_000L, 60))
    }

    @Test
    fun intervalHasALowerBound() {
        assertFalse(subscriptionUpdateDue(imported, importedMs + 60_000L, 0))
        assertTrue(subscriptionUpdateDue(imported, importedMs + 5 * 60_000L, 0))
    }

    @Test
    fun nodeComparisonIgnoresImportMetadata() {
        val left = listOf(
            ProxyNode("n1", "香港 01", "trojan", "1.1.1.1", 443, mapOf("name" to "香港 01", "port" to 443)),
        )
        val same = listOf(
            ProxyNode("n2", "香港 01", "trojan", "1.1.1.1", 443, mapOf("name" to "香港 01", "port" to 443)),
        )
        val moved = listOf(
            ProxyNode("n1", "香港 01", "trojan", "1.1.1.2", 443, mapOf("name" to "香港 01", "port" to 443)),
        )
        assertTrue(sameSubscriptionNodes(left, same))
        assertFalse(sameSubscriptionNodes(left, moved))
        assertFalse(sameSubscriptionNodes(left, emptyList()))
    }
}
