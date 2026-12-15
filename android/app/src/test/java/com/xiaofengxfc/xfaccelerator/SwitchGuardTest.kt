package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 自动换线的稳定策略：领先门槛、按探测轮次确认、换线冷却、回头门槛、救援换线。
 *
 * 规则与电脑端 xf-core 的 SwitchGuard 同源。
 */
class SwitchGuardTest {
    private val minute = 60_000L

    @Test
    fun aClearlyFasterLineNeedsASecondRound() {
        val guard = SwitchGuard()
        // 第一轮测速发现快得多：先记下来，不换（一轮的输赢常常只是抖动）。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 200, "B", 60, minute, 1)
        )
        // 同一轮测速里的多批选路仍是同一个轮次，不算第二轮。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 200, "B", 60, minute + 1, 1)
        )
        // 换一个探测轮次确认：这才允许换，不用等固定的时间间隔。
        assertNull(guard.decide("A", 200, "B", 60, minute + 8_000, 2))
    }

    @Test
    fun aSmallLeadIsNotWorthASwitch() {
        val guard = SwitchGuard()
        // 100ms → 85ms：快 15ms，不值得让新连接换出口。
        assertEquals(
            SwitchGuard.Hold.NOT_WORTH,
            guard.decide("A", 100, "B", 85, minute, 1)
        )
        // 快 20% 但只快 15ms 同样不换（低延迟线路上 15ms 的抖动很常见）。
        assertEquals(
            SwitchGuard.Hold.NOT_WORTH,
            guard.decide("A", 80, "B", 65, minute, 1)
        )
    }

    @Test
    fun theConfirmationSurvivesTheFastestLineChangingItsName() {
        // 两条候选只差几毫秒、每隔一轮轮流当第一（同机场的节点非常常见）：
        // 确认的是"当前线路被明显更快的线路压过"，不能因为候选改名就从头再数。
        val guard = SwitchGuard()
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 200, "B", 62, minute, 1)
        )
        assertNull(
            "最快的那条换了个名字，但当前线路确实一直输，该换就换",
            guard.decide("A", 200, "C", 60, minute + 8_000, 2)
        )
    }

    @Test
    fun aSwitchStartsACooldown() {
        val guard = SwitchGuard()
        val start = minute
        assertEquals(SwitchGuard.Hold.UNCONFIRMED, guard.decide("A", 200, "B", 60, start, 1))
        val confirmAt = start + 8_000
        assertNull(guard.decide("A", 200, "B", 60, confirmAt, 2))
        guard.recordSwitch("A", confirmAt)

        // 刚换到 B，又出现一条明显更快的 C：先要重新确认。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("B", 200, "C", 60, confirmAt + 1_000, 3)
        )
        assertEquals(
            SwitchGuard.Hold.COOLING_DOWN,
            guard.decide("B", 200, "C", 60, confirmAt + 2_000, 4)
        )
        // 冷却结束后才允许再换。
        assertNull(
            guard.decide(
                "B",
                200,
                "C",
                60,
                confirmAt + SwitchGuard.COOLDOWN_MS,
                5
            )
        )
    }

    @Test
    fun bouncingBackToALineWeJustLeftNeedsABiggerGain() {
        val guard = SwitchGuard()
        guard.recordSwitch("B", minute)
        // 当前 100ms、候选 B 75ms：平时（快 25ms、快 25%）够门槛。
        assertEquals(
            "刚被换走的线路十分钟内回头要 1.5 倍门槛",
            SwitchGuard.Hold.NOT_WORTH,
            guard.decide("A", 100, "B", 75, minute + 1000, 1)
        )
        // 十分钟后记录淡出，普通门槛重新生效（这里则轮到"还要再确认一轮"）。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 100, "B", 75, minute + SwitchGuard.BACKOFF_MS + 1, 1)
        )
    }

    @Test
    fun aDeadCurrentLineIsRescuedWithoutWaitingForTheCooldown() {
        val guard = SwitchGuard()
        guard.recordSwitch("A", minute)
        // 刚换到的线路没有测出延迟：这是"救"，冷却不该把人困在死线路上。
        assertNull(guard.decide("B", null, "C", 80, minute + 1000, 1))
        // 连当前线路是谁都不知道时同样直接采用实测最快的。
        assertNull(guard.decide(null, null, "C", 80, minute + 1000, 1))
    }

    @Test
    fun aNewConnectionForgetsThePreviousCooldown() {
        val guard = SwitchGuard()
        guard.recordSwitch("A", minute)
        guard.reset()
        assertEquals(
            "新连接只有确认计数，没有冷却",
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 200, "B", 60, minute + 1000, 1)
        )
        assertNull(guard.decide("A", 200, "B", 60, minute + 9_000, 2))
    }

    @Test
    fun aManualChoiceClearsBothTheCandidateAndTheBackoff() {
        val guard = SwitchGuard()
        guard.recordSwitch("B", minute)
        guard.noteSelected("B", minute + 1000)
        // 用户自己回头选了 B：它不再算"刚换走、要加门槛"的线路。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 100, "B", 75, minute + 2000, 1)
        )
    }

    @Test
    fun aDecisiveLeadAsksForAnEarlyConfirmationProbe() {
        // 200 → 60ms：快 140ms、快 70%，值得马上补一次确认探测。
        assertTrue(SwitchGuard.isDecisiveLead(200, 60))
        // 100 → 75ms：快 25ms、快 25%，够换线门槛但还不够"明显"，按正常轮次确认。
        assertFalse(SwitchGuard.isDecisiveLead(100, 75))
        // 没有当前线路时不抢跑。
        assertFalse(SwitchGuard.isDecisiveLead(null, 60))
    }
}
