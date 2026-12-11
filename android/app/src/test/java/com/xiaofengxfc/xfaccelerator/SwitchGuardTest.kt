package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * 自动换线的稳定策略：领先门槛、连续确认、换线冷却、回头门槛、救援换线。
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
            guard.decide("A", 200, "B", 60, minute)
        )
        // 同一轮测速里的多批选路不算两轮。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 200, "B", 60, minute + SwitchGuard.CONFIRM_GAP_MS - 1)
        )
        // 隔开一轮再确认：这才允许换。
        assertNull(guard.decide("A", 200, "B", 60, minute + SwitchGuard.CONFIRM_GAP_MS))
    }

    @Test
    fun aSmallLeadIsNotWorthASwitch() {
        val guard = SwitchGuard()
        // 100ms → 85ms：快 15ms，不值得把连接重置一遍。
        assertEquals(
            SwitchGuard.Hold.NOT_WORTH,
            guard.decide("A", 100, "B", 85, minute)
        )
        // 快 20% 但只快 15ms 同样不换（低延迟线路上 15ms 的抖动很常见）。
        assertEquals(
            SwitchGuard.Hold.NOT_WORTH,
            guard.decide("A", 80, "B", 65, minute)
        )
    }

    @Test
    fun theConfirmationSurvivesTheFastestLineChangingItsName() {
        // 两条候选只差几毫秒、每隔一轮轮流当第一（同机场的节点非常常见）：
        // 确认的是"当前线路被明显更快的线路压过"，不能因为候选改名就从头再数，
        // 否则永远凑不满两轮，自动选路一次也不会换到更快的线路上。
        val guard = SwitchGuard()
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 200, "B", 62, minute)
        )
        assertNull(
            "最快的那条换了个名字，但当前线路确实一直输，该换就换",
            guard.decide("A", 200, "C", 60, minute + SwitchGuard.CONFIRM_GAP_MS)
        )
    }

    @Test
    fun aSwitchStartsACooldown() {
        val guard = SwitchGuard()
        var now = minute
        assertEquals(SwitchGuard.Hold.UNCONFIRMED, guard.decide("A", 200, "B", 60, now))
        now += SwitchGuard.CONFIRM_GAP_MS
        assertNull(guard.decide("A", 200, "B", 60, now))
        guard.recordSwitch("A", now)

        // 刚换到 B，又出现一条明显更快的 C：先要重新确认。
        now += 10_000
        assertEquals(SwitchGuard.Hold.UNCONFIRMED, guard.decide("B", 200, "C", 60, now))
        now += SwitchGuard.CONFIRM_GAP_MS
        assertEquals(SwitchGuard.Hold.COOLING_DOWN, guard.decide("B", 200, "C", 60, now))
        // 冷却结束后才允许再换。
        assertNull(guard.decide("B", 200, "C", 60, now + SwitchGuard.COOLDOWN_MS))
    }

    @Test
    fun bouncingBackToALineWeJustLeftNeedsABiggerGain() {
        val guard = SwitchGuard()
        guard.recordSwitch("B", minute)
        // 当前 100ms、候选 B 75ms：平时（快 25ms、快 25%）够门槛。
        assertEquals(
            "刚被换走的线路十分钟内回头要 1.5 倍门槛",
            SwitchGuard.Hold.NOT_WORTH,
            guard.decide("A", 100, "B", 75, minute + 1000)
        )
        // 十分钟后记录淡出，普通门槛重新生效（这里则轮到"还要再确认一轮"）。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 100, "B", 75, minute + SwitchGuard.BACKOFF_MS + 1)
        )
    }

    @Test
    fun aDeadCurrentLineIsRescuedWithoutWaitingForTheCooldown() {
        val guard = SwitchGuard()
        guard.recordSwitch("A", minute)
        // 刚换到的线路没有测出延迟：这是"救"，冷却不该把人困在死线路上。
        assertNull(guard.decide("B", null, "C", 80, minute + 1000))
        // 连当前线路是谁都不知道时同样直接采用实测最快的。
        assertNull(guard.decide(null, null, "C", 80, minute + 1000))
    }

    @Test
    fun aNewConnectionForgetsThePreviousCooldown() {
        val guard = SwitchGuard()
        guard.recordSwitch("A", minute)
        guard.reset()
        assertEquals(
            "新连接只有确认计数，没有冷却",
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 200, "B", 60, minute + 1000)
        )
    }

    @Test
    fun aManualChoiceClearsBothTheCandidateAndTheBackoff() {
        val guard = SwitchGuard()
        guard.recordSwitch("B", minute)
        guard.noteSelected("B", minute + 1000)
        // 用户自己回头选了 B：它不再算"刚换走、要加门槛"的线路。
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            guard.decide("A", 100, "B", 75, minute + 2000)
        )
    }

    @Test
    fun theConfirmGapFollowsTheProbeInterval() {
        val base = 1_000_000L
        // 默认（60 秒间隔）：30 秒时的第二次提及还不算"第二轮"。
        val slow = SwitchGuard()
        assertEquals(SwitchGuard.Hold.UNCONFIRMED, slow.decide("A", 200, "B", 60, base))
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            slow.decide("A", 200, "B", 60, base + 30_000)
        )

        // 间隔调到 30 秒：门槛降到 22 秒，两轮凑得上，候选才能真的换过去。
        val fast = SwitchGuard()
        fast.setConfirmGap(30_000)
        assertEquals(SwitchGuard.Hold.UNCONFIRMED, fast.decide("A", 200, "B", 60, base))
        assertEquals(
            SwitchGuard.Hold.UNCONFIRMED,
            fast.decide("A", 200, "B", 60, base + 10_000)
        )
        assertNull(fast.decide("A", 200, "B", 60, base + 30_000))
    }
}
