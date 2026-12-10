package com.xiaofengxfc.xfaccelerator

/**
 * 此刻能不能安全换线。
 *
 * 实测（mihomo 1.19.34，长连接中途 `PUT /proxies/GAME`）：换组不会拆掉已经建立的连接，
 * 旧连接继续走老线路，只有新连接走新线路。所以游戏里的风险不是"换线拆了正在跑的对局"，
 * 而是"游戏新开的会话换了出口 IP，服务端认不出这是同一个人"。
 * 判定因此看 GAME 分组上此刻有没有对局流量，而不是"游戏进程在不在"。
 *
 * 与电脑端 xf-core 的 `GameWindow` 同源。
 */
enum class GameWindow(val label: String) {
    /** 没有游戏流量：换线不影响任何在跑的会话。 */
    IDLE("游戏空闲"),

    /** 有游戏连接，但只有心跳级流量（大厅/排队/加载）：换线风险低。 */
    LIGHT("游戏低流量"),

    /** 对局流量正在跑：换线会让新会话换出口 IP，游戏可能判掉线。 */
    ACTIVE("对局进行中");

    val isActive: Boolean get() = this == ACTIVE

    companion object {
        /**
         * 走 GAME 分组的流量达到这个速率，就按"对局中"处理。
         *
         * 门槛刻意压得极低，只用来区分"在对局里交换数据"和"完全没有交换"：
         * 在线对局是"小包高频"，位置同步加语音也就几 KB/s；而高延迟线路上单条 TCP
         * 在 700ms 采样窗口里也就能挪几百字节（实测 3.6 秒 RTT 满速下载只到 1～3KB/s）。
         * 大厅/加载页要么完全没包（IDLE），要么是 CDN 大包的突发（会判成 ACTIVE，宁可保守）。
         */
        const val ACTIVE_BYTES_PER_SEC = 512L

        /** 读不到流量数据（内核接口失败）按最保守的算：宁可这轮不换，也不赌一次掉线。 */
        fun fromTraffic(traffic: GameTraffic?): GameWindow = when {
            traffic == null -> ACTIVE
            traffic.connections == 0 -> IDLE
            traffic.bytesPerSec >= ACTIVE_BYTES_PER_SEC -> ACTIVE
            else -> LIGHT
        }
    }
}

/** GAME 分组上的游戏流量画像：连接数 + 收发速率。 */
data class GameTraffic(val connections: Int, val bytesPerSec: Long)

/**
 * 自动换线的稳定策略：领先门槛、连续确认、换线冷却、回头门槛。
 *
 * 自动换线拆掉的是一条正在跑的对局——游戏里就是一次掉线，所以判定要比"谁更快"严格：
 * 领先幅度够 20ms 且 20% 才值得考虑，还要连续两轮确认（同一次测速里的多批选路不算两轮），
 * 换过线之后有 90 秒冷却，刚换走的线路十分钟内回头要 1.5 倍门槛，避免 A→B→A 来回跳。
 *
 * 游戏期间不再"一律不动"：手机端拿不到前台游戏的进程状态，但 GAME 分组上有没有对局流量
 * 是内核直接给的（见 [GameWindow]）。大厅/排队/对局结束这些窗口照常换线，
 * 只有对局流量正在跑时才保持，等下一个窗口。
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

        /** 对局流量正在跑，当前线路还能用：等一个没有对局流量的窗口再换。 */
        GAME_ACTIVE("对局进行中，保持当前线路"),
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
     *
     * `window` 是此刻的游戏流量窗口：对局流量正在跑时不为速度换线，
     * 除非当前线路已经烂到不能玩（不换也是掉线）。
     */
    @Synchronized
    fun decide(
        currentName: String?,
        currentAvg: Int?,
        bestName: String,
        bestAvg: Int,
        window: GameWindow,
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
        if (window.isActive && !lineUnusable(currentAvg, bestAvg)) return Hold.GAME_ACTIVE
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

    /** 游戏里当前线路是不是已经烂到"不换也是掉线"：只有这时才值得在对局中换线。 */
    private fun lineUnusable(currentAvg: Int, bestAvg: Int): Boolean =
        currentAvg > GAME_HOLD_SLOW_MS && currentAvg >= bestAvg * GAME_HOLD_SLOW_FACTOR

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

        /** 游戏里当前线路慢到这个绝对值以上…… */
        const val GAME_HOLD_SLOW_MS = 300

        /** ……并且比候选慢这么多倍，才算"确实不能玩了"。 */
        const val GAME_HOLD_SLOW_FACTOR = 3
    }
}
