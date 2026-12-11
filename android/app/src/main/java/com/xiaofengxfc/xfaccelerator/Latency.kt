package com.xiaofengxfc.xfaccelerator

import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * 一条线路的测速记录。
 *
 * 除了平均延迟还要留着抖动与丢包：只按平均值排序会偏爱"偶尔很快、经常抽"的线路，
 * 用户感受到的就是延迟忽高忽低。`score` 是三者合成的结果，选路一律按它排。
 */
data class NodeLatency(
    val avg: Int,
    val entryMs: Int? = null,
    val jitter: Int = 0,
    val loss: Double = 0.0,
    val score: Double = avg.toDouble(),
    val samples: Int = 1,
    /** 上一个原始样本：抖动按相邻样本差算，不拿它跟均值比。 */
    val last: Int = avg,
) {
    companion object {
        /** 一次探测的原始结果：没有历史可比，抖动与丢包都按 0 算。 */
        fun sample(delay: Int, entryMs: Int? = null): NodeLatency {
            val value = delay.coerceAtLeast(1)
            return NodeLatency(value, entryMs, 0, 0.0, value.toDouble(), 1, value)
        }
    }
}

/** 后台一轮测速测哪些节点。 */
data class BatchPlan(val names: List<String>, val cursor: Int, val full: Boolean)

object Latency {
    /** 新样本在历史里的权重：既跟得上变化，又不会被单次抖动带跑。 */
    const val ALPHA = 0.4

    /** 综合分：延迟 + 抖动 + 丢包。测速统计与单次探测都走这里，免得两处各算一套。 */
    fun scoreOf(avg: Int, jitter: Int, loss: Double): Double = avg + jitter * 1.5 + loss * 800.0

    /** 连续这么多轮都没测通才判线路不可用：一次超时说明不了什么。 */
    const val FAIL_CONFIRM_ROUNDS = 2

    /**
     * 一轮没测通之后的结算：null 表示照实标成不可用，否则返回"延迟留着、分数作废"的记录。
     *
     * 界面上不可用是靠记录不存在表达的，所以还没到确认轮数时必须把记录留着（延迟照常显示）；
     * 但分数是选路的唯一依据，留着旧分数会让自动选路把连接切到一条刚才根本走不通的线路
     * 上——那正是"线路自己乱跳"的来源。
     */
    fun settleFailure(prior: NodeLatency?, streak: Int): NodeLatency? = when {
        prior == null -> null
        streak >= FAIL_CONFIRM_ROUNDS -> null
        else -> prior.copy(score = Double.POSITIVE_INFINITY)
    }

    /**
     * 把一次成功探测并进已有统计（心跳、影子采样都走这里）。
     *
     * 以前是整条覆盖：一次探测就把上一轮的抖动、丢包惩罚抹成单点值，于是"刚被探过"的
     * 线路在排序时总显得比真实水平更好，换线判断跟着抖。偏离历史三倍以上时不加权：
     * 那不是抖动，是线路换了状态，旧均值已经不代表现在。
     */
    fun merge(previous: NodeLatency?, delay: Int, entryMs: Int? = null): NodeLatency {
        val value = delay.coerceAtLeast(1)
        if (previous == null) return NodeLatency.sample(value, entryMs)
        val prior = previous.avg.coerceAtLeast(1)
        val ratio = value.toDouble() / prior
        if (ratio >= 3.0 || ratio <= 1.0 / 3.0) return NodeLatency.sample(value, entryMs)
        val avg = (previous.avg * (1 - ALPHA) + value * ALPHA).roundToInt()
        val deviation = abs(value - previous.last)
        val jitter = (previous.jitter * (1 - ALPHA) + deviation * ALPHA).roundToInt()
        // 成功一次不代表一直稳：历史丢包按同一系数衰减，而不是直接清零。
        val loss = (previous.loss * (1 - ALPHA) * 100).roundToInt() / 100.0
        return NodeLatency(
            avg = avg,
            entryMs = entryMs ?: previous.entryMs,
            jitter = jitter,
            loss = loss,
            score = scoreOf(avg, jitter, loss),
            samples = minOf(50, previous.samples + 1),
            last = value,
        )
    }

    /**
     * 后台一轮测速测哪些节点。
     *
     * 以前每轮把全部节点扫一遍，绝大多数探测只是把"已经知道很慢"的线路再确认一次。
     * 这里按价值排序取一批：当前线路 → 没测过的 → 历史最优的一批 → 游标轮转的其余节点。
     * 没被选中的下一轮会轮到，全表仍然能被覆盖，但每轮开销只剩一小部分。
     */
    fun planBatch(
        names: List<String>,
        latencies: Map<String, NodeLatency>,
        tested: Set<String>,
        current: String?,
        limit: Int,
        cursor: Int,
    ): BatchPlan {
        val unique = names.filter { it.isNotBlank() }.distinct()
        val pool = unique.toHashSet()
        val cap = limit.coerceAtLeast(1)
        if (cap >= unique.size) return BatchPlan(unique, 0, true)
        val out = ArrayList<String>(cap)
        val seen = HashSet<String>()
        fun push(name: String?) {
            if (name == null || name !in pool || name in seen || out.size >= cap) return
            seen.add(name)
            out.add(name)
        }
        // 当前线路每轮都测：换不换线首先看它此刻怎么样。
        push(current)
        // 没测过的节点优先：不知道好不好，比刷新一条已知很慢的旧数据更值。
        for (name in unique) if (name !in tested) push(name)
        // 历史最优的一批：自动选路真正会比较的候选。
        val ranked = unique
            .filter { latencies[it] != null }
            .sortedBy { latencies[it]?.score ?: Double.MAX_VALUE }
        val bestQuota = maxOf(2, (cap + 1) / 2)
        var pickedBest = 0
        for (name in ranked) {
            if (pickedBest >= bestQuota) break
            if (name in seen) continue
            push(name)
            pickedBest += 1
        }
        // 其余的按游标轮转：测不通的、很久没测的线路都靠这里被重新发现。
        val rest = unique.filter { it !in seen }
        var next = cursor.coerceAtLeast(0)
        if (rest.isNotEmpty()) {
            val take = (cap - out.size).coerceAtLeast(0)
            val start = next % rest.size
            for (index in 0 until minOf(take, rest.size)) push(rest[(start + index) % rest.size])
            next = (start + take) % rest.size
        }
        return BatchPlan(out, next, false)
    }
}
