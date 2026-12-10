package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 测速统计与后台批次：把"每次探测整条覆盖"改成"并入统计"，把"每轮全表扫"改成"测一批"。
 *
 * 两条都是为了少测、测得更准：单次探测只是又一个样本，不该抹掉上一轮的抖动与丢包；
 * 一轮只测当前线路、没测过的和历史最优的，其余靠游标轮转覆盖。
 */
class LatencyTest {
    @Test
    fun aFirstSampleHasNoHistoryToBlend() {
        val record = Latency.merge(null, 100)
        assertEquals(100, record.avg)
        assertEquals(100.0, record.score, 0.001)
        assertEquals(0, record.jitter)
        assertEquals(1, record.samples)
    }

    @Test
    fun asecondProbeIsBlendedInsteadOfOverwriting() {
        val first = Latency.merge(null, 100)
        val second = Latency.merge(first, 200)
        // 新样本权重 0.4：100*0.6 + 200*0.4。
        assertEquals(140, second.avg)
        assertTrue("两次差 100ms，抖动要留下来", second.jitter > 0)
        assertTrue("抖动要计入综合分", second.score > second.avg)
        assertEquals(2, second.samples)
    }

    @Test
    fun alossPenaltyIsNotWipedByOneGoodSample() {
        val flaky = NodeLatency(avg = 100, loss = 0.5, score = 500.0, samples = 2)
        val after = Latency.merge(flaky, 100)
        assertEquals(0.3, after.loss, 0.001)
        assertTrue("一次成功不代表一直稳", after.loss > 0)
    }

    @Test
    fun aThreeFoldJumpRestartsTheStats() {
        // 300 → 50 是线路换了状态，不是抖动：还按 0.4 加权要好几轮才追得上。
        val stale = NodeLatency(avg = 300, samples = 3, last = 300)
        val fresh = Latency.merge(stale, 50)
        assertEquals(50, fresh.avg)
        assertEquals(50.0, fresh.score, 0.001)
        assertEquals(0, fresh.jitter)
    }

    @Test
    fun jitterUsesConsecutiveSamplesAndConverges() {
        var record = Latency.merge(null, 200)
        record = Latency.merge(record, 100)
        val jumped = record.jitter
        assertTrue("200 → 100 这一次要记成抖动", jumped > 0)
        record = Latency.merge(record, 100)
        val settled = record.jitter
        record = Latency.merge(record, 100)
        assertTrue("样本稳定后抖动要收敛", settled < jumped && record.jitter < settled)
        assertTrue("均值朝新水平逼近，不是一步到位", record.avg in 101..159)
    }

    @Test
    fun abatchOnlyTestsAUsefulSubset() {
        val names = (0 until 100).map { "n$it" }
        val latencies = names.take(90).mapIndexed { index, name -> name to NodeLatency(60 + index) }.toMap()
        val tested = names.take(90).toSet()
        val plan = Latency.planBatch(names, latencies, tested, "n50", 20, 0)
        assertEquals(20, plan.names.size)
        assertEquals("当前线路最先测", "n50", plan.names.first())
        assertTrue("没测过的节点优先", plan.names.containsAll(names.drop(90)))
        assertFalse(plan.full)
    }

    @Test
    fun aSmallSubscriptionIsStillTestedWhole() {
        val names = listOf("a", "b", "c")
        val plan = Latency.planBatch(names, emptyMap(), emptySet(), "a", 40, 0)
        assertTrue(plan.full)
        assertEquals(names, plan.names)
    }

    @Test
    fun rotationEventuallyCoversTheWholeTable() {
        val names = (0 until 100).map { "n$it" }
        val latencies = names.mapIndexed { index, name -> name to NodeLatency(60 + index) }.toMap()
        val tested = names.toSet()
        val seen = HashSet<String>()
        var cursor = 0
        repeat(40) {
            val plan = Latency.planBatch(names, latencies, tested, "n0", 10, cursor)
            cursor = plan.cursor
            seen.addAll(plan.names)
        }
        assertEquals("轮转要把整张表都覆盖到", 100, seen.size)
    }

    /** 一轮没测通不能当线路死了：延迟留着给界面，但分数作废，选路不能再挑它。 */
    @Test
    fun aSingleFailedRoundKeepsTheLatencyButVoidsTheScore() {
        val measured = Latency.merge(null, 80)
        val settled = Latency.settleFailure(measured, 1)!!
        assertEquals("延迟要留着，界面照常显示", 80, settled.avg)
        assertFalse("分数作废，不能再被自动选路挑中", settled.score.isFinite())
        assertTrue(settled.score > settled.avg)
    }

    /** 连续两轮都没通才照实标成不可用；从没测通过的节点第一次失败就直接结算掉。 */
    @Test
    fun onlyTheSecondConsecutiveFailureMarksTheLineUnusable() {
        val measured = Latency.merge(null, 80)
        assertEquals(null, Latency.settleFailure(measured, Latency.FAIL_CONFIRM_ROUNDS))
        assertEquals("没有旧数据可留时照实标不可用", null, Latency.settleFailure(null, 1))
    }

    /** 分数作废以后又测通了：统计照常合并，分数回到有限值，重新回到候选里。 */
    @Test
    fun aVoidedLineComesBackAfterOneGoodProbe() {
        val voided = Latency.settleFailure(Latency.merge(null, 80), 1)!!
        val recovered = Latency.merge(voided, 70)
        assertTrue(recovered.score.isFinite())
        assertTrue("复位后要按新样本重新排", recovered.avg in 71..80)
    }
}
