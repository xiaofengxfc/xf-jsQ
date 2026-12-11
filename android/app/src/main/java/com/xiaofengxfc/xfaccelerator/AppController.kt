package com.xiaofengxfc.xfaccelerator

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.net.InetSocketAddress
import java.net.Socket
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import kotlin.math.roundToInt

data class LogEntry(val time: String, val level: String, val line: String)

object AppController {
    private lateinit var appContext: Context

    /** 一个进程只初始化一次：磁贴和界面都会调用 ensureInit，谁先起来谁负责加载。 */
    @Volatile
    private var initialized = false
    lateinit var prefs: AppPrefs
        private set

    var nodes: MutableList<ProxyNode> = mutableListOf()
        private set
    var subscription: SubscriptionMeta = SubscriptionMeta()
        private set
    val latencies = ConcurrentHashMap<String, NodeLatency>()

    /** 节点名 → 连续几轮没测通。一次失败不算不可用，连续两轮才翻成不可用。 */
    private val failStreaks = ConcurrentHashMap<String, Int>()

    /**
     * 后台一轮测速的规模。只测这么多条（当前线路 + 没测过的 + 历史最优 + 轮转补足），
     * 而不是把 178 个节点全扫一遍：绝大多数探测只是在重新确认"这条已知很慢"。
     */
    private const val TEST_BATCH_SIZE = 40

    /**
     * 游戏正在跑时一轮只测这么多条：够自动选路刷新"当前线路 + 几条最优候选"，
     * 又不占游戏带宽（探测本身是几十字节的 204，走的是别的节点，不碰游戏那条连接）。
     */
    private const val GAME_BATCH_SIZE = 8

    /** 游戏流量采样窗口：两次 /connections 相减算速率。 */
    private const val GAME_TRAFFIC_WINDOW_MS = 700L

    /** 流量画像缓存：一次决策里"判定 + 写日志 + 待换线复查"会连着读几次。 */
    private const val GAME_TRAFFIC_CACHE_MS = 3_000L

    /** 对局中被暂缓的换线：隔这么久复查一次流量窗口。 */
    private const val PENDING_CHECK_MS = 15_000L

    /**
     * 当前线路连续探测失败多少轮才整体重建。
     *
     * 心跳每 10 秒一轮，3 轮（以前的值）意味着只要节点抖 30 秒就重建一次内核，
     * 而机场限流、手机网络切换都会让探测在一分钟内失败几次——结果就是用户什么都没做，
     * 连接却被反复拆掉。内核和隧道都还活着时放宽到 6 轮（约 1 分钟）。
     */
    private const val PROBE_STRIKES = 6

    /** 自动恢复的重建次数与两次之间的等待：第一次失败常常只是端口/隧道还没释放干净。 */
    private const val RECOVER_ATTEMPTS = 2
    private const val RECOVER_RETRY_DELAY_MS = 8_000L

    /**
     * 每测完这么多条节点就自动选一次线（等于测速线程池大小，也就是「一批」）。
     * 多节点订阅整轮要几十秒，自动选择要是等整轮跑完，用户看到的就是"点了没反应"。
     */
    private const val TEST_CHUNK = 16

    /** 选线互斥：测速线程谁先空出来谁选，同一时刻只能有一个在切线路。 */
    private val selectLock = Any()

    /** 测速互斥：静默轮与手动轮不能同时跑（两套线程池会互相覆盖延迟与进度）。 */
    private val testStartLock = Any()

    /**
     * 主目标之外的备选测速目标：同一个节点对不同域名可达性差别很大
     * （有的机场出口只放行部分域名），只认一个目标会把能用的节点误判成不可用。
     */
    private val fallbackTestUrls = listOf(
        "https://cp.cloudflare.com/generate_204",
        "http://www.gstatic.com/generate_204"
    )

    /** 测速目标顺序：用户设置的主目标在前，备选目标去重后跟上。 */
    private fun testTargets(): List<String> {
        val primary = prefs.testUrl.trim()
        // 缺协议或非 http(s) 的目标内核一定测不通，直接用备选目标，别让一次笔误把节点全测成不可用。
        val usable = primary.startsWith("http://") || primary.startsWith("https://")
        return (if (usable) listOf(primary) else emptyList()) + fallbackTestUrls.filter { it != primary }
    }

    /** 探测单个节点：主目标不通就换备选目标，别把一个域名不可达当成节点挂了。 */
    private fun probeDelay(name: String, timeoutMs: Int = 5000): Int {
        var lastError: Exception? = null
        for (url in testTargets()) {
            try {
                return MihomoManager.proxyDelay(name, url, timeoutMs)
            } catch (error: Exception) {
                lastError = error
            }
        }
        throw lastError ?: IllegalStateException("探测失败")
    }

    /** 本次连接的范围：global 表示整机加速，game 表示只加速 gamePackages 里的应用。 */
    @Volatile var activeScope: String = "global"
        private set

    /** 本次连接的游戏（仅 game 范围）与区服：区服决定候选节点，区外节点不自动选。 */
    @Volatile var activeGameId: String? = null
        private set
    @Volatile var activeRegion: ServerRegions.Region? = null
        private set
    @Volatile private var activeRegionMode: String = ""
    @Volatile private var activeRegionNodes: List<String> = emptyList()

    @Volatile var connected: Boolean = false
        private set
    /** 连接成功那一刻；界面「已加速」按它算，网页重开/进程重建都不该把计时清零。 */
    @Volatile var connectedAt: Long = 0L
        private set
    @Volatile var connecting: Boolean = false
        private set

    /** 是否正在按新模式重启连接：这期间隧道短暂消失，健康检查不该报错。 */
    @Volatile var restarting: Boolean = false
    @Volatile var selected: String? = null
        private set
    @Volatile var busy: String? = null
        private set
    @Volatile var lastError: String? = null
        private set
    @Volatile var coreVersion: String? = null
        private set

    @Volatile var lastTestAt: Long = 0L
        private set
    @Volatile private var testing = false
    @Volatile private var lastFullTestAt = 0L
    /** 后台批量测速的轮转游标：每轮从上次停下的位置继续，保证全表会被慢慢覆盖。 */
    @Volatile private var testBatchCursor = 0
    private val testedNodes: MutableSet<String> = java.util.Collections.synchronizedSet(HashSet<String>())
    @Volatile private var testProgress: TestProgress? = null
    private data class TestProgress(val running: Boolean, val tested: Int, val total: Int, val alive: Int, val startedAt: Long)
    @Volatile private var latencyProbeRunning = false
    private var lastLatencyProbeAt = 0L
    @Volatile private var appVisible = false
    private var autoLoop: Thread? = null

    /** 当前测速循环实际使用的间隔：设置里改间隔后要据此判断是否需要重建循环。 */
    private var autoLoopSeconds = 0

    /** 自动换线的稳定策略：连续确认、冷却、回头门槛（见 [SwitchGuard]）。 */
    private val switchGuard = SwitchGuard()

    /** 上一次「暂缓换线」的日志内容：同一原因只记一次，别每轮刷一行。 */
    @Volatile private var lastSwitchHold: String? = null

    /** 对局中被暂缓的换线：等流量落到大厅/空闲窗口再落地（见 [tryPendingSwitch]）。 */
    @Volatile private var pendingSwitch: String? = null

    /** 游戏流量画像缓存（采样时刻 → 画像）：一次决策里要读好几遍。 */
    @Volatile private var gameTrafficCache: Pair<Long, GameTraffic>? = null

    /** 心跳自愈：连接后每 10 秒校验一次内核与当前线路。 */
    private var healthLoop: Thread? = null
    @Volatile private var healthFailures = 0
    @Volatile private var nodeFailures = 0
    @Volatile private var recovering = false
    @Volatile private var recoverCount = 0
    private var lastRecoverAt = 0L
    /**
     * 连接代际：每次连接/断开都 +1。
     * 自愈线程是后台线程，跑完要几十秒，期间用户可能已经断开甚至重新连上；
     * 线程靠这个计数判断自己是否还有效，过期就什么都不做地退出。
     */
    @Volatile private var connectGeneration = 0
    /** 网络变化回调：换 Wi-Fi / 移动网络时重建隧道。 */
    private var networkCallback: android.net.ConnectivityManager.NetworkCallback? = null

    private val logs = ArrayList<LogEntry>()
    // 178 个节点、4 个线程时一轮要一两分钟，界面长时间只有一小部分节点有延迟；
    // 16 个线程能把整轮压到十几秒，失败节点再补测一次。
    private val executor = Executors.newFixedThreadPool(16)
    private var tunnelPid = 0
    /** 本次连接的 TUN fd：自愈时用它重建内核与 tun2socks，不用重新申请 VPN。 */
    private var vpnTunFd = 0
    private var lastTrafficAt = 0L
    private var downloadTotal = 0L
    private var uploadTotal = 0L

    fun init(context: Context) {
        appContext = context.applicationContext
        prefs = AppPrefs(appContext)
        MihomoManager.init(appContext)
        // 区服表（assets/www/regions.json）在这里读一次：之后判定节点区域、解析区服都用它。
        ServerRegions.ensure(appContext)
        subscriptions = NodeStore.loadSubscriptions(appContext).toMutableList()
        rebuildNodes()
        subscription = SubscriptionMeta(
            url = subscriptions.map { it.url }.joinToString("\n"),
            importedAt = subscriptions.map { it.importedAt }.maxOrNull() ?: "",
            format = subscriptions.map { it.format }.filter { it.isNotBlank() }.distinct().joinToString("+"),
            count = nodes.size
        )
        selected = prefs.selectedNode.takeIf { name -> name.isNotBlank() && nodes.any { it.name == name } }
        log("客户端已启动 v" + BuildConfig.VERSION_NAME)
        if (nodes.isNotEmpty()) log("已加载 " + nodes.size + " 个节点")
        initialized = true
    }

    /** 磁贴可能在界面之前被系统拉起，重复调用时只做第一次初始化。 */
    fun ensureInit(context: Context) {
        if (initialized) return
        synchronized(this) {
            if (initialized) return
            init(context)
        }
    }

    var subscriptions: MutableList<SubscriptionEntry> = mutableListOf()
        private set

    /** 把多条订阅的节点合并成一个列表，重名节点加后缀，避免互相覆盖。 */
    fun rebuildNodes() {
        // 节点列表换了，节点区域缓存也就过期了（同名节点可能换了机房）。
        ServerRegions.clearCache()
        val seen = HashMap<String, Int>()
        val merged = ArrayList<ProxyNode>()
        for (entry in subscriptions) {
            for (node in entry.nodes) {
                // 机场的信息条目（剩余流量 / 套餐到期）不是线路：不进列表、不参与测速与选路。
                if (isInfoEntry(node.name)) continue
                val base = node.name.ifBlank { "未命名节点" }
                val seenCount = seen[base] ?: 0
                seen[base] = seenCount + 1
                val name = if (seenCount == 0) base else base + " #" + (seenCount + 1)
                merged.add(node.copy(name = name, proxy = node.proxy + ("name" to name)))
            }
        }
        nodes = merged
        subscription = SubscriptionMeta(
            url = subscriptions.joinToString("\n") { it.url },
            importedAt = subscriptions.map { it.importedAt }.maxOrNull() ?: "",
            format = subscriptions.map { it.format }.filter { it.isNotBlank() }.distinct().joinToString("+"),
            count = merged.size
        )
    }

    fun subscriptionsJson(): JSONArray {
        val array = JSONArray()
        // 请求线程每 2 秒会调到这里，界面线程同时可能增删订阅：
        // 直接遍历普通 ArrayList 会抛 ConcurrentModificationException（接口变成 HTTP 400，
        // 界面又把这个错误吞掉，表现为状态静默少更新一轮）。先拍个快照再遍历。
        val snapshot = synchronized(subscriptions) { ArrayList(subscriptions) }
        for (entry in snapshot) {
            array.put(
                JSONObject()
                    .put("id", entry.id)
                    .put("url", entry.url)
                    .put("name", entry.name)
                    .put("count", entry.nodes.count { !isInfoEntry(it.name) })
                    .put("format", entry.format)
                    .put("importedAt", entry.importedAt)
            )
        }
        return array
    }

    fun context(): Context = appContext

    fun log(line: String, level: String = "info") {
        synchronized(logs) {
            logs.add(
                LogEntry(
                    // 本地钟点：界面上的日志要和用户自己的手表对得上（以前写的是 UTC，
                    // 比本地慢 8 小时，出了问题按时间对不上现场）。
                    SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US).format(Date()),
                    level,
                    line
                )
            )
            if (logs.size > 400) logs.subList(0, logs.size - 400).clear()
        }
    }

    fun logTail(limit: Int = 120): List<LogEntry> = synchronized(logs) { logs.takeLast(limit).toList() }

    private fun setBusy(value: String?) { busy = value }

    fun statusJson(): JSONObject {
        // 先补测当前节点的延迟，让界面能显示出口节点的实时数值。
        ensureSelectedLatency()
        val nodeArray = JSONArray()
        for (node in nodes) {
            val item = JSONObject()
                .put("id", node.id)
                .put("name", node.name)
                .put("type", node.type)
                .put("server", node.server)
                .put("port", node.port)
            val latency = latencies[node.name]
            if (latency != null) {
                item.put("latency", JSONObject().put("avg", latency.avg).put("entryMs", latency.entryMs ?: JSONObject.NULL))
            }
            // 区分"还没测"和"测了但不可用"：界面把后者显示成「不可用」而不是一列 "--"。
            item.put("tested", testedNodes.contains(node.name))
            // 节点出口区域：节点抽屉按区服标注「非本区」，也不会把区外线路当成同区线路。
            item.put("region", ServerRegions.nodeRegion(node.name))
            nodeArray.put(item)
        }
        val progress = testProgress

        if (connected && System.currentTimeMillis() - lastTrafficAt > 1500) {
            lastTrafficAt = System.currentTimeMillis()
            try {
                val payload = JSONObject(MihomoManager.request("/connections", timeoutMs = 900))
                downloadTotal = payload.optLong("downloadTotal", downloadTotal)
                uploadTotal = payload.optLong("uploadTotal", uploadTotal)
            } catch (_: Exception) {}
        }

        val logArray = JSONArray()
        for (entry in logTail(80)) {
            logArray.put(JSONObject().put("time", entry.time).put("level", entry.level).put("line", entry.line))
        }
        // 界面上的区服胶囊要靠「这款游戏上次选的区服」来预选，未连接时也能读。
        val pickedGames = GameScanner.selected(appContext, prefs)
        val regionGameId = activeGameId ?: pickedGames.firstOrNull().orEmpty()
        val savedRegion = if (regionGameId.isBlank()) "" else prefs.regionFor(regionGameId)

        return JSONObject()
            .put("version", BuildConfig.VERSION_NAME)
            .put("connected", connected)
            // 自愈中：界面据此显示「正在自动恢复」，不用把瞬时故障报成错误。
            .put("recovering", recovering)
            // 正在按新模式重建：界面据此显示「正在切换代理模式…」，
            // 那两秒里 connected 已经是 false，不写这一项就会闪一下「未代理」。
            .put("restarting", restarting)
            // 绝对时间戳，页面每秒自己重算；不是「已加速多少毫秒」，免得轮询间隔把计时卡住。
            .put("connectedSince", if (connected) connectedAt else 0L)
            .put("network", NetworkState.detect(appContext))
            .put("connecting", connecting)
            // scope 是本次连接的运行时状态（global/game），放在顶层给界面判断用。
            .put("scope", if (connected) activeScope else "global")
            .put("selected", selected ?: JSONObject.NULL)
            // 区服与正在加速的游戏：加速页显示「亚服 · 3 条区内线路」，节点抽屉标「非本区」。
            .put("region", regionJson())
            .put("activeGame", activeGameJson())
            .put("busy", busy ?: JSONObject.NULL)
            .put("lastError", lastError ?: JSONObject.NULL)
            .put("nodes", nodeArray)
            .put(
                "test",
                JSONObject()
                    .put("running", progress?.running ?: false)
                    .put("tested", progress?.tested ?: 0)
                    .put("total", progress?.total ?: nodes.size)
                    .put("alive", progress?.alive ?: latencies.size)
                    .put("startedAt", progress?.startedAt ?: 0L)
            )
            .put("subscriptions", subscriptionsJson())
            .put(
                "subscription",
                JSONObject()
                    .put("url", subscription.url.ifBlank { prefs.subscriptionUrl })
                    .put("count", nodes.size)
                    .put("importedAt", subscription.importedAt)
                    .put("format", subscription.format)
            )
            .put(
                "settings",
                JSONObject()
                    .put("autoSelect", prefs.autoSelect)
                    .put("autoInterval", prefs.autoInterval)
                    // 设置页的测速地址输入框靠这一项回填；以前漏了它，输入框永远是空的，
                    // 用户一点保存就把自己填过的地址清成了空串。
                    .put("testUrl", prefs.testUrl)
                    .put("gamePackages", org.json.JSONArray(pickedGames))
                    .put("gameRegion", savedRegion)
                    .put("pinned", prefs.pinnedNode)
                    .put("lastTestAt", lastTestAt)
                    .put("mixedPort", MihomoManager.mixedPort())
                    .put("controlPort", MihomoManager.controlPort())
                    .put("githubToken", if (prefs.githubToken.isBlank()) "" else "***")
            )
            .put(
                "stats",
                JSONObject()
                    .put("download", downloadTotal)
                    .put("upload", uploadTotal)
            )
            .put(
                "core",
                JSONObject()
                    .put("running", MihomoManager.running)
                    .put("version", coreVersion ?: JSONObject.NULL)
                    .put("mode", MihomoManager.mode)
            )
            .put("logs", logArray)
    }

    /**
     * 当前节点还没测过延迟时补测一次（后台进行）。
     * 否则界面右上角/全屏页的"当前延迟"会一直是 "--"。
     */
    private fun ensureSelectedLatency() {
        val name = selected ?: return
        if (!connected || latencies.containsKey(name)) return
        if (latencyProbeRunning) return
        val busyNow = System.currentTimeMillis()
        if (busyNow - lastLatencyProbeAt < 5000) return
        lastLatencyProbeAt = busyNow
        latencyProbeRunning = true
        Thread {
            try {
                val delay = probeDelay(name, 5000)
                latencies[name] = Latency.merge(latencies[name], delay)
            } catch (_: Exception) {
            } finally {
                latencyProbeRunning = false
            }
        }.apply { isDaemon = true }.start()
    }

    fun bestNode(pool: List<ProxyNode> = nodes): String? {
        return pool
            // 分数作废（无穷大）的线路不算可用：那是这一轮没测通、只留着上一轮延迟给界面看的，
            // 选它等于把连接切到一条刚才根本走不通的线路上。
            .mapNotNull { node ->
                latencies[node.name]?.takeIf { it.avg > 0 && it.score.isFinite() }
                    ?.let { node.name to it.score }
            }
            .minByOrNull { it.second }
            ?.first
    }

    /** 本次连接的区服（没连接、或全局连接时为 JSON 空值）。 */
    private fun regionJson(): Any {
        val region = activeRegion ?: return JSONObject.NULL
        return JSONObject()
            .put("id", region.id)
            .put("name", region.name)
            .put("target", region.target)
            .put("mode", activeRegionMode)
            .put("nodes", activeRegionNodes.size)
    }

    private fun activeGameJson(): Any {
        val id = activeGameId ?: return JSONObject.NULL
        val name = GameLibrary.entries(appContext).firstOrNull { it.id == id }?.name ?: id
        return JSONObject()
            .put("id", id)
            .put("name", name)
            .put("regionId", activeRegion?.id ?: JSONObject.NULL)
            .put("regionName", activeRegion?.name ?: JSONObject.NULL)
    }

    /** 当前区服的候选节点名；没有区服约束（或区内没节点）时返回 null，表示全表可选。 */
    private fun regionPool(): Set<String>? {
        if (activeRegionMode != "node" || activeRegionNodes.isEmpty()) return null
        return HashSet(activeRegionNodes)
    }

    /** 可参与自动选路的节点：按区服加速时只有区内节点，区外再快也不切。 */
    private fun poolNodes(): List<ProxyNode> {
        val pool = regionPool() ?: return nodes
        return nodes.filter { pool.contains(it.name) }
    }

    fun importSubscription(url: String): JSONObject {
        if (busy != null) throw IllegalStateException("有任务正在进行，请稍后")
        // 测速进行中换订阅会把内核配置换掉，在飞的探测全部失败、进度也会被搅乱。
        if (testing) throw IllegalStateException("正在测速，请稍后")
        setBusy("subscription")
        lastError = null
        try {
            val proxyPort = if (MihomoManager.running) MihomoManager.mixedPort() else null
            val result = SubscriptionParser.fetch(url, proxyPort)
            val clean = url.trim()
            // 同一个链接重复导入时覆盖原来那条，不堆出重复节点。
            val index = subscriptions.indexOfFirst { it.url == clean }
            val id = if (index >= 0) subscriptions[index].id else ((subscriptions.maxOfOrNull { it.id } ?: 0) + 1)
            val entry = SubscriptionEntry(
                id = id,
                url = clean,
                name = if (index >= 0) subscriptions[index].name else "订阅 " + id,
                nodes = result.nodes,
                format = result.format,
                importedAt = result.importedAt
            )
            // 与 subscriptionsJson 的快照互斥，避免请求线程读到半更新的列表。
            synchronized(subscriptions) {
                if (index >= 0) subscriptions[index] = entry else subscriptions.add(entry)
            }
            rebuildNodes()
            latencies.clear()
            // 「没测过的节点优先」靠这个集合判断：不清的话，换订阅后所有同名节点都算测过，
            // 新订阅里那些从没测过的线路永远排在批次末尾。
            testedNodes.clear()
            testBatchCursor = 0
            // 已连接时不能只清空选中：内核还在跑旧配置、旧线路，
            // 界面却显示「自动选择」，之后自动选路与手动选节点都会对不上而静默失败。
            // 先把连接断开，让用户重连到新节点列表。
            val wasConnected = connected
            selected = null
            prefs.selectedNode = ""
            prefs.subscriptionUrl = clean
            NodeStore.saveSubscriptions(appContext, subscriptions)
            if (wasConnected) {
                // 必须走服务的停止路径：只调 disconnect() 会留下一个没有出口的 TUN（全机断网），
                // 而且服务的 started 仍为 true，用户之后点连接会被当成"重复启动"直接忽略。
                stopCurrentSession()
                lastError = "订阅已更新，请重新连接"
                log("订阅已更新，当前连接已断开，请重新连接", "info")
            }
            startAutoLoop()
            log("订阅导入成功: " + result.nodes.size + " 个节点 (" + result.format + ")，当前共 " + subscriptions.size + " 个订阅 / " + nodes.size + " 个节点" + if (result.errors.isNotEmpty()) "，" + result.errors.size + " 条解析失败" else "")
            return statusJson()
        } catch (error: Exception) {
            lastError = error.message ?: error.toString()
            log("订阅导入失败: " + lastError, "error")
            throw error
        } finally {
            setBusy(null)
        }
    }

    fun removeSubscription(id: Int): JSONObject {
        if (busy != null) throw IllegalStateException("有任务正在进行，请稍后")
        if (testing) throw IllegalStateException("正在测速，请稍后")
        val target = subscriptions.firstOrNull { it.id == id } ?: throw IllegalArgumentException("订阅不存在")
        // 连接中删订阅：内核还跑着旧配置，界面却已经是新列表，之后选路会对着
        // 内核里不存在的节点名发指令并静默失败（显示 A 线、实际走 B 线）。断开让用户重连。
        val wasConnected = connected
        synchronized(subscriptions) { subscriptions.remove(target) }
        rebuildNodes()
        latencies.clear()
        testedNodes.clear()
        selected = null
        prefs.selectedNode = ""
        NodeStore.saveSubscriptions(appContext, subscriptions)
        if (wasConnected) {
            stopCurrentSession()
            lastError = "订阅已删除，当前连接已断开，请重新连接"
        }
        log("已删除订阅: " + target.name + "，剩余 " + subscriptions.size + " 个订阅 / " + nodes.size + " 个节点")
        return statusJson()
    }

    fun refreshSubscription(id: Int): JSONObject {
        val target = subscriptions.firstOrNull { it.id == id } ?: throw IllegalArgumentException("订阅不存在")
        return importSubscription(target.url)
    }

    private fun ensureTestCore() {
        if (MihomoManager.running && !connected) return
        if (nodes.isEmpty()) throw IllegalStateException("请先导入订阅")
        val secret = MihomoManager.newSecret()
        MihomoManager.start(MihomoConfig.build(nodes, 0, secret), 0)
        coreVersion = MihomoManager.version()
        log("测速内核已启动")
    }

    fun testNodes(quiet: Boolean = false, names: List<String> = emptyList()): JSONObject {
        if (!quiet && busy != null) throw IllegalStateException("有任务正在进行，请稍后")
        // 静默轮与手动轮不能同时跑：两套线程池会互相覆盖延迟与进度，还各自选一次线。
        val started = synchronized(testStartLock) {
            if (testing) {
                false
            } else {
                testing = true
                true
            }
        }
        if (!started) {
            if (quiet) return statusJson()
            throw IllegalStateException("测速正在进行，请稍后")
        }
        if (!quiet) setBusy("test")
        lastError = null
        val startedAt = System.currentTimeMillis()
        // names 为空表示全表测速（手动点「测速」）；后台轮传的是这一批的候选。
        val targets = if (names.isEmpty()) {
            nodes.toList()
        } else {
            val wanted = names.toHashSet()
            nodes.filter { it.name in wanted }
        }
        val total = targets.size
        testProgress = TestProgress(true, 0, total, 0, startedAt)
        try {
            if (nodes.isEmpty()) throw IllegalStateException("请先导入订阅")
            if (targets.isEmpty()) throw IllegalStateException("没有匹配的节点")
            if (!connected) ensureTestCore()
            val finished = java.util.concurrent.atomic.AtomicInteger(0)
            val alive = java.util.concurrent.atomic.AtomicInteger(0)
            // 这一轮测不通的节点：等整批跑完再结算是否真的不可用。
            val failedNames = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
            // 按「上次最快的在前」提交，全部任务一次铺满线程池：测速速度不变，
            // 每测完一批就选一次线——多节点订阅不必等整轮几十秒跑完才自动选择。
            val tasks = orderForTest(targets).map { node ->
                executor.submit {
                    try {
                        // 延迟只采信内核的真实往返：同一机场多个节点常共用接入 IP，
                        // TCP 握手对所有节点几乎一样，拿它当延迟会选出走不通的线路。
                        // probeDelay 在同一个并发位里就会换备选目标补测：
                        // 以前是整批跑完再排队补测一遍，坏节点多时总耗时要翻倍。
                        val delay = probeDelay(node.name, 5000)
                        latencies[node.name] = Latency.merge(latencies[node.name], delay, tcpPing(node.server, node.port))
                        failStreaks.remove(node.name)
                        alive.incrementAndGet()
                    } catch (_: Exception) {
                        // 先不动旧结果：一次没测通不等于不可用，等这一轮结束再结算。
                        failedNames.add(node.name)
                    } finally {
                        testedNodes.add(node.name)
                        testProgress = TestProgress(true, finished.incrementAndGet(), total, alive.get(), startedAt)
                        // 一批测完就先选一次线：同一时刻只让一个线程选，避免抢着切线路。
                        if (finished.get() % TEST_CHUNK == 0) {
                            synchronized(selectLock) { applyAutoSelection() }
                        }
                    }
                }
            }
            tasks.forEach { it.get() }
            // 一轮里所有节点都没测通：问题在测速这一侧（目标不可达/刚重建内核/断网），
            // 不是这些节点全坏了，保留上一轮结果，不能刷成一屏「不可用」。
            if (total > 1 && alive.get() == 0) {
                log("本轮 " + total + " 个节点全部没测通，按测速目标不可达处理，保留上一轮结果", "error")
            } else {
                for (name in failedNames) {
                    // 一次没测通不算不可用：延迟留着给界面显示，只把分数作废——分数是选路的
                    // 唯一依据，留着旧分数会让自动选路把连接切到一条刚才根本走不通的线路上。
                    val streak = (failStreaks[name] ?: 0) + 1
                    failStreaks[name] = streak
                    val settled = Latency.settleFailure(latencies[name], streak)
                    if (settled == null) latencies.remove(name) else latencies[name] = settled
                }
            }
            applyAutoSelection()
            lastTestAt = System.currentTimeMillis()
            lastFullTestAt = lastTestAt
            log(
                "测速完成: " + latencies.size + "/" + nodes.size + " 个节点可用" +
                    if (names.isEmpty()) "" else "（本轮 " + total + " 条）"
            )
            testProgress = TestProgress(false, total, total, latencies.size, startedAt)
            return statusJson()
        } catch (error: Exception) {
            lastError = error.message ?: error.toString()
            testProgress = testProgress?.copy(running = false)
            if (!quiet) throw error
            return statusJson()
        } finally {
            testing = false
            if (!quiet) setBusy(null)
        }
    }

    /** 自动选路：未手动锁定节点时，切到当前可用的最低延迟节点（按区服加速时只在区内切）。 */
    private fun applyAutoSelection() {
        if (!prefs.autoSelect || prefs.pinnedNode) return
        val best = bestNode(poolNodes()) ?: return
        if (best == selected) {
            pendingSwitch = null
            return
        }
        val bestLatency = latencies[best] ?: return
        // 稳定策略按综合分比（抖动与丢包也算进去）；日志里仍然显示真实延迟。
        val bestScore = bestLatency.score.roundToInt()
        // 当前线路上一轮没测通时分数会被作废（它不再当候选），但延迟还在：比较用还原出来的
        // 分数，别让无穷大把"没测通一轮"算成"这条线路已经烂透了"，那等于一次抖动就换线。
        val currentScore = selected?.let { latencies[it] }?.let { record ->
            (if (record.score.isFinite()) record.score else Latency.scoreOf(record.avg, record.jitter, record.loss))
                .roundToInt()
        }
        // 未连接时也走同一套稳定策略：影子采样每轮都会刷新候选，只比幅度的话
        // 几条相差不多的线路会一分钟换一个偏好（日志里就是来回跳）。
        val window = gameWindow()
        val hold = switchGuard.decide(selected, currentScore, best, bestScore, window, System.currentTimeMillis())
        if (hold != null) {
            // 对局流量正热：把候选记下来，等流量落到大厅/空闲窗口立刻落地，
            // 不必等下一个测速间隔（对局可能刚好在这时候结束）。
            if (hold == SwitchGuard.Hold.GAME_ACTIVE) pendingSwitch = best
            logSwitchHold(hold, best, bestLatency.avg, window)
            return
        }
        pendingSwitch = null
        switchTo(best, bestLatency.avg, window)
    }

    /**
     * 此刻能不能安全换线。
     *
     * 只有"游戏"范围下 GAME 分组上跑的就是这款游戏的流量，才能按它判断；
     * 全局/规则范围里那组连接混着浏览器与下载，拿它当"对局流量"会永远不敢换线。
     */
    private fun gameWindow(): GameWindow {
        if (!connected || activeScope != "game") return GameWindow.IDLE
        return GameWindow.fromTraffic(gameTraffic())
    }

    /**
     * GAME 分组上的游戏流量画像（连接数 + 收发速率）。
     *
     * 换线影响的就是这一批连接：内核换组不拆已建立的连接，只有新连接走新线路，
     * 所以"此刻有没有对局流量"等价于"这组连接有没有在收发"。
     *
     * 速率按**连接 id 逐条求增量**：游戏/下载会不断新建和关闭连接，拿两次采样的
     * 总量相减会把"旧连接关掉、新连接刚开"算成 0 增量，正在跑的对局会被判成没流量
     * （实测：4 条并行下载在 700ms 里换了连接，总量反而变小，窗口被误判成"低流量"）。
     *
     * 两个采样窗口取较大值：高延迟线路上单条 TCP 是一阵一阵到的（2 秒 RTT 时每两秒
     * 才来一批），一个 700ms 窗口可能正好落在空档里，那会把正在跑的对局判成空闲。
     */
    private fun gameTraffic(): GameTraffic? {
        val now = System.currentTimeMillis()
        val cached = gameTrafficCache
        if (cached != null && now - cached.first < GAME_TRAFFIC_CACHE_MS) return cached.second
        var previous = sampleGameTraffic() ?: return null
        // 一条都没有：换线碰不到任何在跑的会话，不用再等一个采样窗口。
        if (previous.isEmpty()) {
            val idle = GameTraffic(0, 0)
            gameTrafficCache = now to idle
            return idle
        }
        var connections = previous.size
        var best = 0L
        for (round in 0 until 2) {
            try {
                Thread.sleep(GAME_TRAFFIC_WINDOW_MS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
                return null
            }
            val current = sampleGameTraffic() ?: return null
            connections = maxOf(connections, current.size)
            var delta = 0L
            for ((id, bytes) in current) {
                // 第一次采样里没有的 id 是这 700ms 里新建的连接：它带来的字节全算增量。
                delta += (bytes - (previous[id] ?: 0L)).coerceAtLeast(0)
            }
            best = maxOf(best, delta * 1000 / GAME_TRAFFIC_WINDOW_MS)
            previous = current
            // 已经判得出"在对局里交换数据"就不用再等第二个窗口了。
            if (best >= GameWindow.ACTIVE_BYTES_PER_SEC) break
        }
        val value = GameTraffic(connections = connections, bytesPerSec = best)
        gameTrafficCache = System.currentTimeMillis() to value
        return value
    }

    /** 一次采样：GAME 分组上每条连接自建立以来的累计收发字节（连接 id → 字节）。 */
    private fun sampleGameTraffic(): Map<String, Long>? = try {
        val payload = JSONObject(MihomoManager.connectionsJson())
        val list = payload.optJSONArray("connections") ?: JSONArray()
        val out = HashMap<String, Long>()
        for (index in 0 until list.length()) {
            val item = list.optJSONObject(index) ?: continue
            val chains = item.optJSONArray("chains") ?: continue
            var inGroup = false
            for (chain in 0 until chains.length()) {
                if (chains.optString(chain) == "GAME") {
                    inGroup = true
                    break
                }
            }
            if (!inGroup) continue
            out[item.optString("id")] = item.optLong("download", 0) + item.optLong("upload", 0)
        }
        out
    } catch (_: Exception) {
        // 读不到就交给调用方按"对局中"处理：宁可这轮不换，也不赌一次掉线。
        null
    }

    /** 「暂缓换线」只记一次同类日志：每轮测速刷一行会把真正有用的日志挤掉。 */
    private fun logSwitchHold(hold: SwitchGuard.Hold, best: String, bestAvg: Int, window: GameWindow) {
        val key = hold.reason + ":" + best
        if (lastSwitchHold == key) return
        lastSwitchHold = key
        val detail = if (hold == SwitchGuard.Hold.GAME_ACTIVE) "（" + window.label + "）" else ""
        log("暂不自动换线（" + hold.reason + detail + "）：候选 " + best + " 为 " + bestAvg + "ms")
    }

    /**
     * 立刻切到这条线路（该不该切由调用方判断）。
     *
     * `note` 是这次切换的来由：手动点「自动选择」与后台自己换线要能区分开，
     * 否则用户点完看着日志会以为程序自己动了手。`from` 是切换前的线路，
     * 由调用方在清空状态之前记下，日志里的「从哪条切到哪条」才对得上。
     */
    private fun switchTo(
        name: String,
        avg: Int,
        window: GameWindow = GameWindow.IDLE,
        note: String = "自动选路",
        from: String? = selected,
    ) {
        val center = selected
        if (connected) {
            // 切换失败就不能改状态：否则界面显示走新线路、内核其实还在旧线路上，
            // 而且下一轮 applyAutoSelection 会因为 best == selected 直接放弃。
            try {
                MihomoManager.select("GAME", name)
            } catch (error: Exception) {
                log("切换线路失败: " + (error.message ?: error.toString()), "error")
                return
            }
        }
        selected = name
        prefs.selectedNode = name
        // 换过线就进入冷却：刚换完立刻又换，等于把连接连着重置两次。
        // 用切换前那条线路记冷却（手动点自动选择时状态已被清空，不能拿它当"来源"）。
        switchGuard.recordSwitch(center ?: from, System.currentTimeMillis())
        // 线路已经换成这条了：排队等窗口的候选与流量画像一起作废。
        pendingSwitch = null
        gameTrafficCache = null
        lastSwitchHold = null
        val suffix = if (activeScope == "game") "（" + window.label + "窗口）" else ""
        val previous = from ?: "初始"
        val detail = if (previous == name) "继续用 $name" else "$previous → $name"
        log("$note: $detail ($avg ms)$suffix", "switch")
        syncNotificationNode()
    }

    /**
     * 对局中被暂缓的换线：回到自动循环时只重判一次，不再探测。
     *
     * 探测留给正常间隔——对局里每 15 秒发一轮真实探测既占带宽，
     * 又会让"两次抖动"凑成换线理由。
     */
    private fun tryPendingSwitch() {
        val pending = pendingSwitch ?: return
        if (!connected) {
            pendingSwitch = null
            return
        }
        if (latencies[pending] == null) {
            // 候选已经没测出延迟（订阅刷新/节点失效）：不用再等了。
            pendingSwitch = null
            return
        }
        applyAutoSelection()
    }

    /**
     * 测速顺序：上次测出延迟的节点按延迟升序排在前面。
     *
     * 测速按批推进、每批测完就选一次线，所以第一批里得是大概率最快的那几条，
     * 用户不必等全部节点测完才看到"已选择线路"。
     */
    internal fun orderForTest(list: List<ProxyNode>): List<ProxyNode> {
        val knownFirst = Comparator<ProxyNode> { left, right ->
            val a = latencies[left.name]?.score
            val b = latencies[right.name]?.score
            when {
                a != null && b != null -> a.compareTo(b)
                a != null -> -1
                b != null -> 1
                else -> 0
            }
        }
        return list.sortedWith(knownFirst)
    }

    /**
     * 轻量轮：当前线路 + 两条最优候选，同一批并发探测。
     *
     * 以前先探当前线路、成功后再串行探候选：一拍里要串两个超时，候选拿到的还是几秒后的
     * 延迟，"当前 vs 候选"根本不在同一时刻。三条一起提交，耗时等于最慢的那一条，
     * 结果落在同一个时间点上。当前线路连续探测失败的重建交给心跳。
     */
    private fun probeCurrentNode() {
        val candidates = poolNodes()
        val name = selected?.takeIf { current -> candidates.any { it.name == current } }
            ?: bestNode(candidates)
            ?: candidates.firstOrNull()?.name
            ?: return
        val results = probeNodes((listOf(name) + candidateNames(2)).distinct())
        val delay = results[name]
        if (delay == null) {
            // 探测失败不改旧数据，下一轮再试。
            return
        }
        latencies[name] = Latency.merge(latencies[name], delay)
        testedNodes.add(name)
        lastTestAt = System.currentTimeMillis()
        for ((other, value) in results) {
            if (other == name) continue
            if (value == null) {
                // 候选一次没测通不改旧数据：连续确认交给整轮测速里的 failStreak 结算。
                failStreaks[other] = (failStreaks[other] ?: 0) + 1
            } else {
                latencies[other] = Latency.merge(latencies[other], value)
                testedNodes.add(other)
            }
        }
        applyAutoSelection()
    }

    /**
     * 区内（没有区服约束时是全表）分数最低的几条候选，给轻量轮做同一时刻的对照。
     *
     * 分数作废的线路排在最后但不当场丢掉：轻量轮顺手再探一次，正是它们重新回到候选的
     * 路径（否则要等下一轮批次测速的游标轮转才轮得到）。
     */
    private fun candidateNames(limit: Int = 2): List<String> {
        if (limit <= 0) return emptyList()
        val poolNames = poolNodes().map { it.name }.toHashSet()
        return latencies.entries
            .filter { it.key != selected && it.key in poolNames }
            .sortedBy { it.value.score }
            .take(limit)
            .map { it.key }
    }

    /** 一批节点并发探测：返回 名字 → 延迟（没测通的记 null）。 */
    private fun probeNodes(names: List<String>, timeoutMs: Int = 5000): Map<String, Int?> {
        val tasks = names.map { name ->
            name to executor.submit(
                java.util.concurrent.Callable { runCatching { probeDelay(name, timeoutMs) }.getOrNull() }
            )
        }
        return tasks.associate { (name, task) -> name to runCatching { task.get() }.getOrNull() }
    }

    /**
     * 到点就测一批候选，否则只探当前线路。
     * 自动循环和回到前台补测都走这里：两处各写一套判定很容易走偏。
     */
    private fun runScheduledRound() {
        val fullInterval = maxOf(60, prefs.fullTestInterval)
        val due = System.currentTimeMillis() - lastFullTestAt >= fullInterval * 1000L
        if (!due) {
            probeCurrentNode()
            return
        }
        testBatch(quiet = true)
    }

    /**
     * 测一批候选：当前线路 + 没测过的 + 历史最优 + 游标轮转的那部分。
     * 不再每个间隔都全量测 178 个节点：绝大多数探测只是在重新确认"这条已知很慢"。
     *
     * 游戏范围下再缩到 [GAME_BATCH_SIZE]：游戏里不做全量，但也不能一直不测——
     * 否则自动选路手里全是几十分钟前的数据，"游戏期间也能自动选择"等于没做。
     */
    private fun testBatch(quiet: Boolean) {
        val plan = Latency.planBatch(
            names = nodes.map { it.name },
            latencies = latencies,
            tested = testedNodes,
            current = selected,
            limit = if (connected && activeScope == "game") GAME_BATCH_SIZE else TEST_BATCH_SIZE,
            cursor = testBatchCursor,
        )
        testBatchCursor = plan.cursor
        testNodes(quiet = quiet, names = plan.names)
    }

    /**
     * 定时测速：打开应用后每隔 autoInterval 秒重测一次并刷新延迟，同时自动选路。
     * 之前只在启动时测一次，界面上的延迟会一直停在打开应用那一刻。
     */
    fun startAutoLoop() {
        if (nodes.isEmpty()) return
        val seconds = maxOf(15, prefs.autoInterval)
        // 已经在跑就不重复开线程；但间隔改了要按新间隔重建，
        // 否则改完设置要等开关一次自动选择（或切后台再回来）才生效。
        if (autoLoop?.isAlive == true && autoLoopSeconds == seconds) return
        stopAutoLoop()
        autoLoopSeconds = seconds
        // 确认门槛跟着间隔走：间隔调到 30 秒时，还要求隔 45 秒才算两轮就永远凑不满。
        switchGuard.setConfirmGap(seconds * 1000L)
        autoLoop = Thread {
            try {
                while (!Thread.currentThread().isInterrupted) {
                    // 对局中被暂缓的换线：只隔一小会儿复查流量窗口，不再整轮探测。
                    val pending = pendingSwitch
                    Thread.sleep(if (pending != null) PENDING_CHECK_MS else seconds * 1000L)
                    if (testing || busy != null || nodes.isEmpty()) continue
                    // 已连接时后台也要刷新延迟；未连接时只在界面前台才测，避免空转耗电。
                    if (!connected && !appVisible) continue
                    try {
                        if (pendingSwitch != null && connected) {
                            tryPendingSwitch()
                        } else {
                            runScheduledRound()
                        }
                    } catch (_: Exception) {
                    }
                }
            } catch (_: InterruptedException) {
            }
        }.apply { isDaemon = true; name = "xf-auto-loop" }
        autoLoop?.start()
    }

    fun stopAutoLoop() {
        autoLoop?.interrupt()
        autoLoop = null
        autoLoopSeconds = 0
    }

    fun onAppForeground() {
        appVisible = true
        startAutoLoop()
        // 回到前台先补一次测速，避免看到上次退出时的旧延迟。
        // 连接/切节点正在进行时不要插进来：那会把内核配置抢成两份，测出来的延迟对不上线路。
        Thread {
            runCatching {
                Thread.sleep(600)
                if (testing || busy != null) return@runCatching
                runScheduledRound()
            }
        }.apply { isDaemon = true }.start()
    }

    fun onAppBackground() {
        appVisible = false
        // 已连接时不能停：用户切到游戏后仍在加速，后台也要按间隔测速并自动切节点（G2）。
        // 未连接时后台本来就不测速（见 startAutoLoop 里的判断），停掉循环省电。
        if (!connected) stopAutoLoop()
    }

    private fun tcpPing(host: String, port: Int): Int? {
        val started = System.currentTimeMillis()
        return try {
            Socket().use { socket ->
                socket.connect(InetSocketAddress(host, port), 1800)
            }
            (System.currentTimeMillis() - started).toInt()
        } catch (_: Exception) {
            null
        }
    }

    fun warmup() {
        Thread {
            try {
                Thread.sleep(1200)
                if (nodes.isNotEmpty() && !connected) testNodes(quiet = true)
                startAutoLoop()
            } catch (_: Exception) {}
        }.apply { isDaemon = true }.start()
    }

    fun connectVpn(tunFd: Int, scope: String = "global") {
        setBusy("connect")
        // 新连接开始：之前在跑的自愈线程一律作废。
        connectGeneration += 1
        // 建连期间可能被停止/切模式打断（断开线程会再 +1）：每一步长操作之后都要核对，
        // 过期的这次不能再改状态，否则会出现"界面显示已加速、内核和 TUN 其实已经没了"。
        val generation = connectGeneration
        connecting = true
        activeScope = when (scope) {
            "game" -> "game"
            "rule" -> "rule"
            else -> "global"
        }
        lastError = null
        try {
            if (nodes.isEmpty()) throw IllegalStateException("还没有导入节点订阅")
            // 范围是"游戏"时，区服由这款游戏决定：既决定候选节点，也决定要不要直连。
            val gameId = if (activeScope == "game") GameScanner.selected(appContext, prefs).firstOrNull() else null
            val regions = if (gameId != null) ServerRegions.regionsFor(appContext, gameId) else emptyList()
            val region = ServerRegions.pickRegion(regions, if (gameId != null) prefs.regionFor(gameId) else "")
            val plan = ServerRegions.plan(region, nodes)
            // 国内区服 + 订阅里没有国内节点 = 直连最快：把国服流量绕去境外节点才是梯子行为。
            if (plan.mode == "direct") {
                throw IllegalStateException("国服游戏直连最快：订阅里没有国内节点，无需加速")
            }
            activeGameId = gameId
            activeRegion = region
            activeRegionMode = plan.mode
            activeRegionNodes = plan.candidates
            // 区内有节点就只在区内选：记住的旧节点若在区外，不能沿用。
            val pool = poolNodes()
            val remembered = selected?.takeIf { current -> pool.any { it.name == current } }
            // 没测速时 bestNode() 是空的，直接退回候选里的第一条，连接不该依赖测速结果。
            // 没被手动锁定时先按已知延迟挑最快：记住的那条可能早就不是最快的一条，
            // 用户看到的是"开了加速还落在一条慢线路上"。
            selected = if (prefs.pinnedNode) {
                remembered ?: bestNode(pool) ?: pool.firstOrNull()?.name
            } else {
                bestNode(pool) ?: remembered ?: pool.firstOrNull()?.name
            }
            if (selected.isNullOrBlank()) throw IllegalStateException("没有可用节点，请先导入订阅")
            // 规则代理的分流口径写进日志：域名清单总是生效，IP 级兜底要看有没有数据库。
            // 用户拿日志对「为什么这条流量走了节点」时，这句话能省一轮排查。
            if (activeScope == "rule") {
                log(
                    if (MihomoConfig.geoipAvailable()) {
                        "规则代理: 国内域名清单 + GeoIP 库直连"
                    } else {
                        "规则代理: 国内域名清单直连（没有可用的 GeoIP 数据库）"
                    }
                )
            }
            // mihomo 只负责本地 SOCKS/HTTP 代理；TUN 转发交给 tun2socks。
            val config = MihomoConfig.build(
                nodes,
                0,
                MihomoManager.newSecret(),
                ruleMode = activeScope == "rule",
            )
            MihomoManager.start(config, 0)
            if (generation != connectGeneration) return
            coreVersion = MihomoManager.version()
            vpnTunFd = tunFd
            startTunnel(tunFd)
            if (generation != connectGeneration) return
            connectedAt = System.currentTimeMillis()
            connected = true
            connecting = false
            // 新连接从头算起：上一条连接的换线冷却、候选确认都不该带过来。
            switchGuard.reset()
            // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
            pendingSwitch = null
            gameTrafficCache = null
            lastSwitchHold = null
            prefs.selectedNode = selected ?: ""
            if (selected != null) {
                runCatching { MihomoManager.select("GAME", selected!!) }
                    .onFailure { log("初始选线失败: " + (it.message ?: it.toString()), "error") }
            }
            if (gameId != null && region != null) {
                prefs.setRegionFor(gameId, region.id)
                log(
                    if (activeRegionMode == "fallback") {
                        "区服「" + region.name + "」订阅里没有匹配节点，暂用 " + (selected ?: "") + "（不是本区线路）"
                    } else {
                        "区服「" + region.name + "」，区内节点 " + activeRegionNodes.size + " 条，当前 " + (selected ?: "")
                    },
                    "switch"
                )
            }
            log(
                (when (activeScope) {
                    "game" -> "游戏加速已连接: "
                    "rule" -> "规则代理已连接: "
                    else -> "全局代理已连接: "
                }) + (selected ?: "自动选择")
            )
            healthFailures = 0
            nodeFailures = 0
            // 入口可能来自磁贴或通知拉起，没有界面也要开始周期测速与自动选路（G2）。
            startAutoLoop()
            // 连上后立刻补测一批，不必等满一个 autoInterval：首批测完就自动选线，
            // 不然用户要等"间隔 + 整轮 178 个节点"才看到自己的线路。
            Thread {
                runCatching {
                    Thread.sleep(1500)
                    if (connected && !testing && busy == null) testBatch(quiet = true)
                }
            }.apply { isDaemon = true }.start()
            // 连上以后要有人盯着：内核被杀、线路失效、切网络都要能自愈。
            startHealthLoop()
            watchNetwork()
        } catch (error: Exception) {
            // 已经过期（期间用户断开或重新连接）：状态归新的那一次，这里什么都不碰。
            if (generation != connectGeneration) return
            stopTunnel()
            // 内核可能已经拉起来了（失败发生在建隧道这一步）：不停掉会留下一个
            // 占着端口的野内核，下次连接直接撞端口。
            runCatching { MihomoManager.stop() }
            connected = false
            connectedAt = 0L
            connecting = false
            // 没连上就不能留下"正在按某区服加速"的状态，界面会照着它显示。
            activeGameId = null
            activeRegion = null
            activeRegionMode = ""
            activeRegionNodes = emptyList()
            lastError = error.message ?: error.toString()
            log("连接失败: " + lastError, "error")
            throw error
        } finally {
            setBusy(null)
            restarting = false
        }
    }

    private fun startTunnel(tunFd: Int) {
        stopTunnel()
        val binary = java.io.File(appContext.applicationInfo.nativeLibraryDir, "libtun2socks.so")
        if (!binary.exists()) throw IllegalStateException("未找到 tun2socks：" + binary.absolutePath)
        val logFile = java.io.File(appContext.filesDir, "tun2socks.log")
        try { logFile.writeText("") } catch (_: Exception) {}
        // tun2socks 2.x 的 -mtu / -loglevel 只有长参数形式，写成 -mtu 会被当成未知短参数直接退出。
        val pid = NativeProcess.spawn(
            binary.absolutePath,
            arrayOf(
                "--device", "fd://3",
                "--proxy", "socks5://127.0.0.1:7890",
                "--mtu", "1500",
                "--loglevel", "info"
            ),
            tunFd,
            logFile.absolutePath
        )
        if (pid <= 0) throw IllegalStateException("tun2socks 启动失败（spawn=" + pid + "）")
        tunnelPid = pid
        // 参数错误或 TUN fd 不可用时，tun2socks 会立即退出。不检查存活就会把
        // “进程已死”当成“加速成功”，表现为 VPN 显示已连接但完全无法上网。
        if (!waitTunnelReady(pid)) {
            val tail = tunnelLogTail()
            stopTunnel()
            throw IllegalStateException("tun2socks 启动失败" + if (tail.isNotBlank()) "：" + tail else "")
        }
        log("tun2socks 已启动 pid=" + pid)
    }

    private fun waitTunnelReady(pid: Int): Boolean {
        val deadline = System.currentTimeMillis() + 800
        while (System.currentTimeMillis() < deadline) {
            if (!isProcessAlive(pid)) return false
            Thread.sleep(100)
        }
        return isProcessAlive(pid)
    }

    private fun isProcessAlive(pid: Int): Boolean {
        if (pid <= 0) return false
        return try {
            // waitpid(WNOHANG) 返回 0 表示子进程仍在运行；返回 pid 或 -1 表示已退出。
            // 不用 /proc/<pid>/stat：非 debuggable 的正式包在部分系统上读不到该文件。
            NativeProcess.reap(pid) == 0
        } catch (_: Exception) {
            false
        }
    }

    private fun tunnelLogTail(): String {
        return try {
            java.io.File(appContext.filesDir, "tun2socks.log").readLines(Charsets.UTF_8)
                .map { it.trim() }
                .filter { it.isNotEmpty() }
                .takeLast(3)
                .joinToString(" | ")
                .take(300)
        } catch (_: Exception) {
            ""
        }
    }

    private fun stopTunnel() {
        val pid = tunnelPid
        if (pid > 0) {
            try { android.system.Os.kill(pid, android.system.OsConstants.SIGTERM) } catch (_: Exception) {}
            val deadline = System.currentTimeMillis() + 1200
            while (System.currentTimeMillis() < deadline && isProcessAlive(pid)) {
                Thread.sleep(50)
            }
            if (isProcessAlive(pid)) {
                try { android.system.Os.kill(pid, android.system.OsConstants.SIGKILL) } catch (_: Exception) {}
            }
            // posix_spawn 创建的子进程必须由父进程回收，否则会留下僵尸进程。
            try { NativeProcess.reap(pid) } catch (_: Exception) {}
            tunnelPid = 0
        }
    }

    /**
     * 停掉当前这一条连接，优先走 VpnService 的停止路径。
     *
     * 内核、tun2socks 和 TUN 是三件东西：只停前两个而把 VpnService 留着，系统里那条
     * 0.0.0.0/0 的路由还在，流量继续涌进没人读的 fd——表现是整机断网；而且服务的
     * started 仍为 true，用户点连接会被当成"重复启动"直接忽略，只能切模式才恢复。
     */
    private fun stopCurrentSession() {
        if (MihomoVpnService.requestStop()) return
        runCatching { disconnect() }
    }

    /** 连接代际的只读快照：服务层在发起停止前记下它，收尾时据此判断这次停止是否已经过期。 */
    fun generation(): Int = connectGeneration

    /**
     * 只在自己这一代还有效时断开。
     *
     * stopVpn 的收尾跑在后台线程，最坏要几秒；这期间用户可能已经重新连上。那种情况下
     * disconnect() 会把新内核和新隧道一起杀回去（tunnelPid 与 MihomoManager 的 pid 都是
     * 共享字段），界面于是显示"已断开"而连接其实刚建好，或者反过来。
     */
    @Synchronized
    fun disconnectIfCurrent(expected: Int) {
        if (expected != connectGeneration) return
        disconnect()
    }

    /**
     * 断开连接。加同步：现在是后台线程在收尾（stopVpn 与 onDestroy 各起一条），
     * 两条线程同时进来会重复 kill/reap 同一个子进程，这里让它们串行。
     */
    @Synchronized
    fun disconnect() {
        try {
            stopTunnel()
            MihomoManager.stop()
        } finally {
            // VPN 侧已经 close() 掉这条 fd，这里必须归零：
            // 关闭后的 fd 号仍然 > 0，自愈若拿它当有效 fd 重建隧道，
            // 轻则 tun2socks 起不来，重则读到系统复用给别的文件的 fd。
            vpnTunFd = 0
            // 让还在跑的自愈线程知道自己已经过期，别在断开后又把隧道建回来。
            connectGeneration += 1
            connected = false
            connectedAt = 0L
            connecting = false
            activeScope = "global"
            activeGameId = null
            activeRegion = null
            activeRegionMode = ""
            activeRegionNodes = emptyList()
            recovering = false
            healthFailures = 0
            nodeFailures = 0
            switchGuard.reset()
            // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
            pendingSwitch = null
            gameTrafficCache = null
            lastSwitchHold = null
            stopHealthLoop()
            unwatchNetwork()
            // 断开后不再需要后台测速；界面在前台时保留循环继续刷新延迟。
            if (!appVisible) stopAutoLoop()
            log("代理已停止")
        }
    }


    /** 连接后每 10 秒校验一次：内核在不在、隧道在不在、当前线路通不通。 */
    private fun startHealthLoop() {
        stopHealthLoop()
        if (!connected) return
        healthLoop = Thread {
            var lastTick = System.currentTimeMillis()
            try {
                while (!Thread.currentThread().isInterrupted) {
                    Thread.sleep(10_000)
                    if (!connected) break
                    val now = System.currentTimeMillis()
                    // 定时器一跳就是几十秒，基本是系统休眠/唤醒：唤醒后旧链路大多已失效。
                    if (now - lastTick > 60_000) {
                        log("检测到系统休眠/挂起 " + (now - lastTick) / 1000 + " 秒，正在校验连接")
                    }
                    lastTick = now
                    runCatching { healthCheck() }
                }
            } catch (_: InterruptedException) {
            }
        }.apply { isDaemon = true; name = "xf-health" }
        healthLoop?.start()
    }

    private fun stopHealthLoop() {
        healthLoop?.interrupt()
        healthLoop = null
    }

    private fun healthCheck() {
        if (!connected || recovering || connecting || restarting) return
        if (testing || busy != null) return

        if (!MihomoManager.isAlive() || MihomoManager.version() == null) {
            healthFailures += 1
            log("连接检查失败 " + healthFailures + "/3: 内核无响应", "error")
            if (healthFailures >= 3) {
                healthFailures = 0
                recover("内核无响应")
            }
            return
        }
        if (tunnelPid <= 0 || !isProcessAlive(tunnelPid)) {
            healthFailures += 1
            log("连接检查失败 " + healthFailures + "/3: 隧道已退出", "error")
            if (healthFailures >= 3) {
                healthFailures = 0
                recover("隧道已退出")
            }
            return
        }

        val name = selected ?: return
        try {
            val delay = probeDelay(name, 5000)
            latencies[name] = Latency.merge(latencies[name], delay)
            testedNodes.add(name)
            lastTestAt = System.currentTimeMillis()
            healthFailures = 0
            nodeFailures = 0
        } catch (_: Exception) {
            nodeFailures += 1
            // 当前线路连不上：先换一条能用的，换不了再整体重建。
            if (nodeFailures >= 2) {
                nodeFailures = 0
                if (switchToHealthyNode()) return
            }
            healthFailures += 1
            // 单次探不通大多只是节点抖动或机场限流（内核和隧道都还活着），
            // 这时候把整条连接拆掉重建才是真正的"报错"：先留着，多观察几轮。
            log("当前线路探测失败 " + healthFailures + "/" + PROBE_STRIKES + "（内核与隧道仍在）", "warn")
            if (healthFailures >= PROBE_STRIKES) {
                healthFailures = 0
                recover("当前线路连续探测失败")
            }
        }
    }

    /** 切到实测延迟最低的另一条可用线路（按区服加速时只在区内换线）。 */
    private fun switchToHealthyNode(): Boolean {
        val pool = regionPool()
        val next = latencies.entries
            .filter { it.key != selected && it.value.avg > 0 }
            .filter { pool == null || pool.contains(it.key) }
            .minByOrNull { it.value.score } ?: return false
        return try {
            MihomoManager.select("GAME", next.key)
            val from = selected
            selected = next.key
            prefs.selectedNode = next.key
            // 救援换线同样是"换线"：冷却与回头门槛从这里重新算，别马上又跳回去。
            switchGuard.recordSwitch(from, System.currentTimeMillis())
            // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
            pendingSwitch = null
            gameTrafficCache = null
            lastSwitchHold = null
            log("当前线路不可用，已切换到 " + next.key + "（" + next.value.avg + "ms）", "switch")
            syncNotificationNode()
            true
        } catch (_: Exception) {
            false
        }
    }

    /**
     * 自动恢复：用同一个 TUN fd 重启内核与 tun2socks。
     * VPN 接口本身还在，重建这两层就够了；接口都没了就只能停掉服务，让用户重连。
     *
     * 重建失败常见于内核刚被杀、端口/隧道还没释放干净。以前第一次失败就直接
     * 把连接判死刑（清状态 + 停 VPN，界面留下一条「上次错误」——用户看到的就是
     * 切到后台后突然报错、测速也停了）。现在隔 8 秒用同一份参数再试一次，
     * 两次都不成才放弃。
     */
    private fun recover(reason: String) {
        if (recovering || !connected) return
        val now = System.currentTimeMillis()
        if (now - lastRecoverAt > 600_000) recoverCount = 0
        if (recoverCount >= 5) {
            log("自动恢复次数过多，停止重试: " + reason, "error")
            lastError = "连接多次自动恢复失败，请手动重连"
            connected = false
            connectedAt = 0L
            stopHealthLoop()
            unwatchNetwork()
            MihomoVpnService.requestStop()
            return
        }
        recoverCount += 1
        lastRecoverAt = now
        recovering = true
        log("连接异常，开始自动恢复: " + reason, "switch")
        Thread {
            // 记下发起恢复时的连接代际：重建要几十秒，期间用户可能已经断开或重新连接，
            // 那个线程必须自己放弃，否则会把新连接的隧道杀掉并把加速计时清零。
            val generation = connectGeneration
            val stale = { generation != connectGeneration }
            var failure = ""
            try {
                for (attempt in 1..RECOVER_ATTEMPTS) {
                    if (attempt > 1) {
                        // 给旧内核/隧道留出退出时间，否则新内核会撞端口或启动超时。
                        Thread.sleep(RECOVER_RETRY_DELAY_MS)
                        if (stale()) return@Thread
                    }
                    try {
                        rebuildTunnel(stale)
                        failure = ""
                        break
                    } catch (error: Exception) {
                        if (stale()) return@Thread
                        failure = error.message ?: error.toString()
                        log("自动恢复第 " + attempt + " 次失败: " + failure, "error")
                    }
                }
            } catch (_: InterruptedException) {
                return@Thread
            } finally {
                recovering = false
            }
            if (failure.isEmpty()) return@Thread
            if (stale()) return@Thread
            lastError = "自动恢复失败: " + failure
            log("自动恢复失败，已停止代理: " + lastError, "error")
            connected = false
            connectedAt = 0L
            stopHealthLoop()
            unwatchNetwork()
            MihomoVpnService.requestStop()
        }.apply { isDaemon = true; name = "xf-recover" }.start()
    }

    /** 重建内核与隧道；成功就恢复连接状态并清掉错误提示。 */
    private fun rebuildTunnel(stale: () -> Boolean) {
        val fd = vpnTunFd
        if (fd <= 0) throw IllegalStateException("VPN 接口已失效")
        stopTunnel()
        if (stale()) return
        runCatching { MihomoManager.stop() }
        val config = MihomoConfig.build(
            nodes,
            0,
            MihomoManager.newSecret(),
            ruleMode = activeScope == "rule",
        )
        MihomoManager.start(config, 0)
        if (stale()) return
        coreVersion = MihomoManager.version()
        if (selected != null) runCatching { MihomoManager.select("GAME", selected!!) }
        // 建隧道前最后确认一次：这一步之后就不该再被上一轮的断开覆盖。
        if (stale()) return
        startTunnel(fd)
        connected = true
        connectedAt = System.currentTimeMillis()
        healthFailures = 0
        nodeFailures = 0
        lastError = null
        log("自动恢复成功")
    }

    /** 监听默认网络变化：换 Wi-Fi / 切移动网络时立即校验一次，失效就自愈。 */
    private fun watchNetwork() {
        if (networkCallback != null) return
        if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.N) return
        val manager = appContext.getSystemService(android.net.ConnectivityManager::class.java) ?: return
        val callback = object : android.net.ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: android.net.Network) { onNetworkChanged() }
            override fun onLost(network: android.net.Network) { onNetworkChanged() }
        }
        val registered = runCatching { manager.registerDefaultNetworkCallback(callback) }.isSuccess
        if (registered) networkCallback = callback
    }

    private fun unwatchNetwork() {
        val callback = networkCallback ?: return
        networkCallback = null
        runCatching {
            appContext.getSystemService(android.net.ConnectivityManager::class.java)
                ?.unregisterNetworkCallback(callback)
        }
    }

    private fun onNetworkChanged() {
        if (!connected) return
        // 系统在刚切换时会连着回调好几次，等网络稳定一点再检查。
        Thread {
            try { Thread.sleep(1500) } catch (_: InterruptedException) { return@Thread }
            if (!connected || recovering) return@Thread
            log("网络已切换，正在校验连接")
            runCatching { healthCheck() }
        }.apply { isDaemon = true }.start()
    }

    fun selectNode(name: String): JSONObject {
        if (name.isBlank()) {
            // 切换前的线路要在清空状态之前记下：日志里的「从哪条切到哪条」才对得上。
            val previous = selected
            selected = null
            prefs.selectedNode = ""
            prefs.pinnedNode = false
            // 解锁后立刻按已有延迟选一条并把内核切过去。以前这里把内核指向 AUTO 分组：
            // 界面显示"自动选择"，实际还走着上一条锁定线路，要等下一轮测速才动。
            val best = bestNode(poolNodes())
            val bestAvg = best?.let { latencies[it]?.avg }
            // 用户手动动作：自动选路的候选从这里重新算。
            switchGuard.noteSelected(null, System.currentTimeMillis())
            // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
            pendingSwitch = null
            gameTrafficCache = null
            lastSwitchHold = null
            if (best != null && bestAvg != null) {
                switchTo(best, bestAvg, note = "已切换为自动选择", from = previous)
            } else {
                // 一条实测数据都没有：马上起一轮测速，首批测完就会选线，
                // 不必等用户去设置页点「全部测速」。
                log("已切换为自动选择（还没有测速数据，正在测一轮）", "switch")
                Thread { runCatching { if (!testing) testNodes(quiet = true) } }
                    .apply { isDaemon = true }
                    .start()
            }
        } else {
            val node = nodes.firstOrNull { it.name == name } ?: throw IllegalArgumentException("节点不存在")
            selected = node.name
            prefs.selectedNode = node.name
            // 手动选过就锁定，自动选路不再把用户的选择抢走；点「自动」才解锁。
            prefs.pinnedNode = true
            if (connected) MihomoManager.select("GAME", node.name)
            // 用户自己挑的线路：自动选路的冷却与候选都从这里重新算。
            switchGuard.noteSelected(node.name, System.currentTimeMillis())
            // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
            pendingSwitch = null
            gameTrafficCache = null
            lastSwitchHold = null
            log("已选择线路: " + node.name)
            // 手动选到区外节点不拦着用户，但要说清代价：这条线路不经过本区服机房。
            val pool = regionPool()
            val region = activeRegion
            if (connected && pool != null && region != null && !pool.contains(node.name)) {
                log("注意：" + node.name + " 不属于当前区服「" + region.name + "」，可能绕路", "switch")
            }
        }
        syncNotificationNode()
        return statusJson()
    }

    /** 通知栏与磁贴上的「当前节点」要跟着变化（G3）。 */
    private fun syncNotificationNode() {
        try { MihomoVpnService.updateNode(selected) } catch (_: Exception) {}
    }

    /** 内置游戏库（含是否已安装），供游戏页直接展示。 */
    fun gameLibrary(): JSONObject {
        val array = GameLibrary.toJson(appContext)
        val installed = (0 until array.length()).count { array.getJSONObject(it).optBoolean("installed") }
        log("游戏库: 共 " + array.length() + " 款，本机已安装 " + installed + " 款")
        return JSONObject()
            .put("games", array)
            .put("selected", org.json.JSONArray(GameScanner.selected(appContext, prefs)))
            .put("installed", installed)
    }

    fun updateSettings(body: JSONObject): JSONObject {
        // 加速范围不再是设置项：范围由连接入口决定，这里只保存“要加速哪些游戏”。
        var incomingGames: List<String>? = null
        if (body.has("gamePackages")) {
            // 兼容传数组或单个字符串两种情况，避免误判成"没勾选"。
            val raw = body.opt("gamePackages")
            val array = when (raw) {
                is org.json.JSONArray -> raw
                null -> org.json.JSONArray()
                else -> org.json.JSONArray().put(raw.toString())
            }
            val list = ArrayList<String>()
            for (i in 0 until array.length()) {
                val value = array.optString(i).trim()
                if (value.isBlank()) continue
                // 统一存游戏库 id：界面按 id 比对勾选状态，勾选后重启也不会丢。
                // 清单外的本机游戏用 pkg:<包名> 当 id。
                list.add(GameLibrary.canonicalId(appContext, value))
            }
            incomingGames = list
        }
        if (incomingGames != null) {
            GameScanner.saveSelection(prefs, incomingGames)
            log("已选 " + incomingGames.size + " 个游戏:" + incomingGames.joinToString(","))
        }
        if (body.has("gameRegion")) {
            // 界面把「这款游戏用哪个区服」和 gamePackages 一起提交；按第一个游戏存，
            // 下次再点这个游戏的加速就不用重新选。
            val regionId = body.optString("gameRegion").trim()
            val gameId = incomingGames?.firstOrNull() ?: GameScanner.selected(appContext, prefs).firstOrNull()
            if (!gameId.isNullOrBlank()) {
                prefs.setRegionFor(gameId, regionId)
                log("区服已选择: " + gameId + " → " + regionId.ifBlank { "默认" })
            }
        }
        if (body.has("autoSelect")) prefs.autoSelect = body.optBoolean("autoSelect", prefs.autoSelect)
        if (body.has("subscriptionUrl")) prefs.subscriptionUrl = body.optString("subscriptionUrl", prefs.subscriptionUrl)
        if (body.has("githubToken")) prefs.githubToken = body.optString("githubToken", prefs.githubToken)
        if (body.has("testUrl")) prefs.testUrl = body.optString("testUrl", prefs.testUrl)
        if (body.has("autoInterval")) {
            prefs.autoInterval = maxOf(15, body.optInt("autoInterval", prefs.autoInterval))
            // 间隔改了就按新间隔重建循环（同一个值不会重复开线程）。
            startAutoLoop()
        }
        if (body.has("autoSelect")) {
            if (prefs.autoSelect) startAutoLoop() else stopAutoLoop()
        }
        return statusJson()
    }

    fun githubToken(): String = prefs.githubToken
}
