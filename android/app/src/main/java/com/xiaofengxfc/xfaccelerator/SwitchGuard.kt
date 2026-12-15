package com.xiaofengxfc.xfaccelerator

/**
 * 自动换线的稳定策略：领先门槛、连续确认、换线冷却、回头门槛。
 *
 * 自动换线只把之后新建的连接切到新线路（内核换组不拆已建立的连接），
 * 所以判定要比"谁更快"严格：领先幅度够 20ms 且 20% 才值得考虑，
 * 还要两轮确认；换过线之后有 30 秒冷却，刚换走的线路十分钟内回头要 1.5 倍门槛。
 *
 * 确认按“探测轮次”计数，而不是按时间间隔猜：同一轮测速里的多次选路只算一轮，
 * 明显更快的候选由调用方提前补一次确认探测，不用等下一轮后台测速。
 *
 * 规则与电脑端 xf-core 的 `SwitchGuard` 同源。
 */
class SwitchGuard {
    /** 自动换线被暂缓的原因。写进日志，用户才知道不是没测、是故意没换。 */
    enum class Hold(val reason: String) {
        /** 领先幅度不够：不值得让新连接换出口。 */
        NOT_WORTH("新线路领先幅度不够"),

        /** 刚换过线路，冷却中。 */
        COOLING_DOWN("刚换过线路，冷却中"),

        /** 同一个候选还没被连续确认。 */
        UNCONFIRMED("候选线路还需要再确认一轮"),
    }

    private class Candidate(var name: String, var rounds: Int, var lastRound: Long)

    private var lastSwitchAt = 0L

    /** 最近被换走的线路（名字 → 时刻）。 */
    private val left = HashMap<String, Long>()
    private var candidate: Candidate? = null

    /** 新连接/断开：冷却与候选都清零。 */
    @Synchronized
    fun reset() {
        lastSwitchAt = 0L
        left.clear()
        candidate = null
    }

    /** 用户手动选了线路（或建连时确定了线路）：不算一次自动换线，不进入冷却。 */
    @Synchronized
    fun noteSelected(name: String?, now: Long) {
        candidate = null
        // 用户自己回头选的那条线路不该被当成"刚换走、要加门槛"。
        if (name != null) left.remove(name)
        prune(now)
    }

    /** 自动换线成功：开始冷却，并记住换走的线路。 */
    @Synchronized
    fun recordSwitch(from: String?, now: Long) {
        lastSwitchAt = now
        candidate = null
        if (!from.isNullOrBlank()) left[from] = now
        prune(now)
    }

    /**
     * 值不值得从当前线路换到候选线路；`round` 是这一次探测的轮次编号。
     * 返回 null 表示可以换，否则是被暂缓的原因。
     *
     * 当前线路没有可用延迟（没测过/探测失败）时属于"救"而不是"优化"，
     * 不受冷却与确认限制——否则会把用户困在一条死线路上。
     */
    @Synchronized
    fun decide(
        currentName: String?,
        currentAvg: Int?,
        bestName: String,
        bestAvg: Int,
        now: Long,
        round: Long,
    ): Hold? {
        if (currentName == null) {
            candidate = null
            return null
        }
        if (currentName == bestName) {
            candidate = null
            return Hold.NOT_WORTH
        }
        if (currentAvg == null) {
            candidate = null
            return null
        }
        val factor = if (recentlyLeft(bestName, now)) BACKOFF_FACTOR else 1.0
        val gain = currentAvg - bestAvg
        if (gain < MIN_GAIN_MS * factor || gain < currentAvg * MIN_GAIN_RATIO * factor) {
            candidate = null
            return Hold.NOT_WORTH
        }
        if (confirmRounds(bestName, round) < CONFIRM_ROUNDS) return Hold.UNCONFIRMED
        if (lastSwitchAt > 0 && now - lastSwitchAt < COOLDOWN_MS) return Hold.COOLING_DOWN
        return null
    }

    /**
     * 记一轮"当前线路被明显更快的线路压过"，返回已经确认了多少轮。
     *
     * 确认的是"当前线路确实该换"，不是"某一个节点名连续赢两轮"：两条只差几毫秒的
     * 候选每隔一轮轮流当第一时，按名字清零等于永远凑不满两轮。换线目标始终是当轮
     * 最快的那条，所以候选改名不影响这条证据；防止来回横跳仍然靠冷却与回头门槛。
     *
     * 同一轮里的多次判定传入同一个 `round`，不会重复计数。
     */
    private fun confirmRounds(name: String, round: Long): Int {
        val current = candidate
        if (current != null) {
            if (current.lastRound != round) {
                current.rounds += 1
                current.lastRound = round
            }
            current.name = name
            return current.rounds
        }
        candidate = Candidate(name, 1, round)
        return 1
    }

    private fun recentlyLeft(name: String, now: Long): Boolean {
        val at = left[name] ?: return false
        return now - at <= BACKOFF_MS
    }

    private fun prune(now: Long) {
        left.entries.removeAll { now - it.value > BACKOFF_MS }
    }

    companion object {
        /** 换线门槛：至少快 20ms 且快 20%。 */
        const val MIN_GAIN_MS = 20
        const val MIN_GAIN_RATIO = 0.2

        /** 明显领先的门槛：超过它马上补一次确认探测，但仍要两轮确认才换。 */
        const val DECISIVE_GAIN_MS = 50
        const val DECISIVE_GAIN_RATIO = 0.45

        /** 两次自动换线之间的最小间隔。 */
        const val COOLDOWN_MS = 30_000L

        /** "当前线路被明显更快的线路压过"要确认的轮数。 */
        const val CONFIRM_ROUNDS = 2

        /** 刚被换走的线路在这段时间内回头要更难。 */
        const val BACKOFF_MS = 600_000L

        /** 回头门槛的放大倍数（领先幅度与领先比例一起放大）。 */
        const val BACKOFF_FACTOR = 1.5

        /** 明显快过当前线路：调用方应马上补一次确认探测。 */
        fun isDecisiveLead(currentAvg: Int?, bestAvg: Int): Boolean {
            if (currentAvg == null) return false
            val gain = currentAvg - bestAvg
            return gain >= DECISIVE_GAIN_MS && gain >= currentAvg * DECISIVE_GAIN_RATIO
        }
    }
}
