package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * 区服选择里唯一留在 Kotlin 侧的逻辑：记住的区服还在不在列表里。
 *
 * 以前游戏页固定用 `regions.firstOrNull()`，用户上次选的亚服永远读不回来，
 * 点「只加速这款」还会把第一个区服（常常是国服）重新写回去。
 */
class ServerRegionsTest {
    private val regions = listOf(
        ServerRegions.Region("cn", "国服", "cn"),
        ServerRegions.Region("asia", "国际服 · 亚服", "asia"),
        ServerRegions.Region("us", "国际服 · 美服", "us"),
    )

    @Test
    fun rememberedRegionWinsOverTheFirstOne() {
        assertEquals("asia", ServerRegions.pickRegion(regions, "asia")?.id)
    }

    @Test
    fun unknownOrEmptyMemoryFallsBackToTheFirstRegion() {
        assertEquals("cn", ServerRegions.pickRegion(regions, "eu")?.id)
        assertEquals("cn", ServerRegions.pickRegion(regions, "")?.id)
        assertEquals("cn", ServerRegions.pickRegion(regions, null)?.id)
    }

    @Test
    fun gameWithoutRegionsPicksNothing() {
        assertNull(ServerRegions.pickRegion(emptyList(), "asia"))
    }
}
