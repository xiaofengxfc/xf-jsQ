package com.xiaofengxfc.xfaccelerator

/**
 * 自动换线的稳定策略：领先门槛、连续确认、换线冷却、回头门槛。
 *
 * 自动换线会把之后新建的连接切到新线路（内核换组不拆已建立的连接），
 * 所以判定要比"谁更快"严格：领先幅度够 20ms 且 20% 才值得考虑，
 * 还要连续两轮确认（同一次测速里的多批选路不算两轮），
 * 换过线之后有 90 秒冷却，刚换走的线路十分钟内回头要 1.5 倍门槛，避免 A→B→A 来回跳。
 *
 * 规则与电脑端 xf-core 的 `SwitchGuard` 同源。
 */
class SwitchGuard(
    /**
     * 同一个候选两次确认之间的最小间隔。
     *
     * 默认 45 秒是为 60 秒测速间隔定的：一轮里分批选路（每 16 条一次）不能被当成两轮。
     * 但手机端间隔可以调到 30 秒，比这个门槛还短——那时两轮永远凑不满确认，
     * 候选再好也换不过去。所以它跟着实际测速间隔缩放（见 [setConfirmGap]）。
     */
    private var confirmGapMs: Long = CONFIRM_GAP_MS,
) {
    /** 自动换线被暂缓的原因。写进日志，用户才知道不是没测、是故意没换。 */
    enum class Hold(val reason: String) {
        /** 领先幅度不够：换线只会把连接重置一遍。 */
        NOT_WORTH("新线路领先幅度不够"),

        /** 刚换过线路，冷却中。 */
        COOLING_DOWN("刚换过线路，冷却中"),

        /** 同一个候选还没被连续确认。 */
        UNCONFIRMED("候选线路还需要再确认一轮"),
    }

    private class Candidate(var name: String, var rounds: Int, var lastAt: Long)

    private var lastSwitchAt = 0L

    /** 最近被换走的线路（名字 → 时刻）。 */
    private val left = HashMap<String, Long>()
    private var candidate: Candidate? = null

    /**
     * 按当前测速间隔调整确认门槛：取间隔的 3/4，最多 45 秒、最少 15 秒。
     * 30 秒间隔 → 22 秒（两轮能确认），60 秒间隔 → 45 秒（和以前一致）。
     */
    @Synchronized
    fun setConfirmGap(intervalMs: Long) {
        confirmGapMs = (intervalMs * 3 / 4).coerceIn(15_000L, CONFIRM_GAP_MS)
    }

    /** 新连接/断开：冷却与候选都清零。 */
    @Synchronized
    fun reset() {
        lastSwitchAt = 0L
        left.clear()
        candidate = null
    }

    /** 用户手动选了线路（或建连时确定了线路）：不算自动换线，不进入冷却。 */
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
     * 值不值得从当前线路换到候选线路。返回 null 表示可以换，否则是被暂缓的原因。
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
        if (confirmRounds(bestName, now) < CONFIRM_ROUNDS) return Hold.UNCONFIRMED
        if (lastSwitchAt > 0 && now - lastSwitchAt < COOLDOWN_MS) return Hold.COOLING_DOWN
        return null
    }

    /**
     * 记一轮"当前线路被明显更快的线路压过"，返回已经连续确认了多少轮。
     *
     * 确认的是"当前线路确实该换"，不是"某一个节点名连续赢两轮"。两条只差几毫秒的
     * 候选每隔一轮轮流当第一时，按名字清零等于永远凑不满两轮——用户看到的是
     * 「明明有快一倍的节点，自动选路一次也没换过去」。换线目标始终是当轮最快的那条，
     * 所以候选改名不影响这条证据；防止来回横跳仍然靠冷却与回头门槛。
     */
    private fun confirmRounds(name: String, now: Long): Int {
        val current = candidate
        if (current != null) {
            // 同一次测速里的多次选路（每批一次、轮次结束一次）不算两轮。
            if (now - current.lastAt >= confirmGapMs) {
                current.rounds += 1
                current.lastAt = now
            }
            current.name = name
            return current.rounds
        }
        candidate = Candidate(name, 1, now)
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

        /** 两次自动换线之间的最小间隔。 */
        const val COOLDOWN_MS = 90_000L

        /** 同一个候选两次确认之间至少隔这么久。 */
        const val CONFIRM_GAP_MS = 45_000L

        /** "当前线路被明显更快的线路压过"要确认的轮数。 */
        const val CONFIRM_ROUNDS = 2

        /** 刚被换走的线路在这段时间内回头要更难。 */
        const val BACKOFF_MS = 600_000L

        /** 回头门槛的放大倍数（领先幅度与领先比例一起放大）。 */
        const val BACKOFF_FACTOR = 1.5
    }
}
