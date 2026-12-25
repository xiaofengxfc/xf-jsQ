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
    /** 后台批量测速间隔（秒）：不再提供设置项，固定 5 分钟一轮。 */
    private const val FULL_TEST_INTERVAL_SECONDS = 300
    /**
     * 代理上正在传输的速率达到这个值就算"用户在用"（下载 / 视频）：
     * 这一轮不探测当前线路、也不自动换线，免得把正在跑的内容掐断。
     */
    private const val BUSY_BYTES_PER_SECOND = 300L * 1024L
    /** 数据面故障窗口：窗口内走 GAME 的出站失败达到这么多条就判当前节点不可用。 */
    private const val DATA_ERROR_WINDOW_MS = 15_000L
    private const val DATA_ERROR_LIMIT = 8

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

    /** 探测互斥：后台轻量轮与提前确认探测不能同时跑，别互相覆盖同一批延迟。 */
    private val probeLock = Any()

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

    /**
     * 采样代理上的实际流量速率（两次 /connections 的累计值相减）。
     *
     * 心跳每 10 秒调一次：正在下载 / 看视频的链路上，5 秒的延迟探测排在流量后面很容易
     * 超时，被当成「当前线路探测失败」就会标死换线甚至重建——用户手里的内容直接断掉。
     */
    private fun sampleTrafficRate() {
        val now = System.currentTimeMillis()
        val payload = try {
            JSONObject(MihomoManager.request("/connections", timeoutMs = 900))
        } catch (_: Exception) {
            return
        }
        val down = payload.optLong("downloadTotal", 0L)
        val up = payload.optLong("uploadTotal", 0L)
        val elapsed = now - rateAt
        if (rateAt > 0 && elapsed > 0) {
            val delta = (down - rateDown).coerceAtLeast(0L) + (up - rateUp).coerceAtLeast(0L)
            trafficBps = delta * 1000L / elapsed
        }
        rateAt = now
        rateDown = down
        rateUp = up
    }

    /** 代理上是否正跑着明显流量（下载 / 视频）：跑着就先别探测、别自动换线。 */
    private fun trafficBusy(): Boolean = trafficBps >= BUSY_BYTES_PER_SECOND

    /** 连接/断开时清掉上一次的速率采样，别把旧速率带进新连接。 */
    private fun resetTrafficRate() {
        trafficBps = 0L
        rateAt = 0L
        rateDown = 0L
        rateUp = 0L
    }

    /** 探测单个节点：主目标不通就换备选目标，别把一个域名不可达当成节点挂了。 */
    private fun probeDelay(name: String, timeoutMs: Int = 5000, cancel: () -> Boolean = { false }): Int {
        var lastError: Exception? = null
        for (url in testTargets()) {
            if (cancel()) throw IllegalStateException("测速已取消")
            try {
                return MihomoManager.proxyDelay(name, url, timeoutMs)
            } catch (error: Exception) {
                lastError = error
            }
        }
        throw lastError ?: IllegalStateException("探测失败")
    }

    /** 本次连接的范围：global = 全局代理，rule = 规则代理（国内域名直连）。整机都走 VPN，不按应用限定。 */
    @Volatile var activeScope: String = "global"
        private set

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
    /**
     * 测速轮次代号：连接/断开一开始就 +1，正在跑的测速据此尽快收手，
     * 不再往新内核上写延迟，也不在连接建好后抢着选线或把内核换回临时测速配置。
     */
    private val testEpoch = java.util.concurrent.atomic.AtomicLong(0)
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
    /** 自动更新订阅的调度线程：独立于测速循环，测速被作废时它也不受影响。 */
    private var subscriptionLoop: Thread? = null
    @Volatile private var lastSubscriptionAutoAttemptAt = 0L
    @Volatile private var lastSubscriptionAutoFailed = false
    private const val SUBSCRIPTION_RETRY_DELAY_MS = 5 * 60_000L

    /** 当前测速循环实际使用的间隔：设置里改间隔后要据此判断是否需要重建循环。 */
    private var autoLoopSeconds = 0

    /** 自动换线的稳定策略：连续确认、冷却、回头门槛（见 [SwitchGuard]）。 */
    private val switchGuard = SwitchGuard()

    /** 当前探测轮次：同一轮测速里的多次选路共用一个编号，不能互相当成确认。 */
    private val selectionRound = java.util.concurrent.atomic.AtomicLong(0)

    /** 明显更快的候选第一次出现后，隔这么久补一次确认探测。 */
    private val quickConfirmToken = java.util.concurrent.atomic.AtomicLong(0)
    @Volatile private var quickConfirmPending = false
    private const val QUICK_CONFIRM_DELAY_MS = 8_000L

    /** 上一次「暂缓换线」的日志内容：同一原因只记一次，别每轮刷一行。 */
    @Volatile private var lastSwitchHold: String? = null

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
    private val connectGeneration = java.util.concurrent.atomic.AtomicInteger(0)
    /** 网络变化回调：换 Wi-Fi / 移动网络时重建隧道。 */
    private var networkCallback: android.net.ConnectivityManager.NetworkCallback? = null

    private val logs = ArrayList<LogEntry>()
    /** 内核日志读取游标：只分析连接后新产生的行，别把旧错误反复算一遍。 */
    private var coreLogOffset = 0L
    /** 最近一次内核数据面错误原文，写进日志时一起带上，用户才知道是哪种失败。 */
    @Volatile private var lastCoreDataError: String = ""
    /** 15 秒窗口内走 GAME 的出站失败时刻：达到阈值就判当前节点数据面不可用。 */
    private val coreDataErrorTimes = ArrayList<Long>()
    /** 判定为数据面不可用的节点（含同服务器别名），到期前自动选路避开。 */
    private val badUntil = ConcurrentHashMap<String, Long>()
    // 178 个节点、4 个线程时一轮要一两分钟，界面长时间只有一小部分节点有延迟；
    // 16 个线程能把整轮压到十几秒，失败节点再补测一次。
    private val executor = Executors.newFixedThreadPool(16)
    private var tunnelPid = 0
    /** 本次连接的 TUN fd：自愈时用它重建内核与 tun2socks，不用重新申请 VPN。 */
    private var vpnTunFd = 0
    private var lastTrafficAt = 0L
    private var downloadTotal = 0L
    private var uploadTotal = 0L
    private var connectionCount = 0
    /** 代理上的实时速率（字节/秒）：心跳每 10 秒采样一次 /connections 的累计值求差。 */
    @Volatile private var trafficBps = 0L
    private var rateAt = 0L
    private var rateDown = 0L
    private var rateUp = 0L

    fun init(context: Context) {
        appContext = context.applicationContext
        prefs = AppPrefs(appContext)
        MihomoManager.init(appContext)
        subscriptions = NodeStore.loadSubscriptions(appContext).toMutableList()
        rebuildNodes()
        subscription = SubscriptionMeta(
            url = subscriptions.map { it.url }.joinToString("\n"),
            importedAt = subscriptions.map { it.importedAt }.maxOrNull() ?: "",
            format = subscriptions.map { it.format }.filter { it.isNotBlank() }.distinct().joinToString("+"),
            count = nodes.size
        )
        selected = prefs.selectedNode.takeIf { name -> name.isNotBlank() && nodes.any { it.name == name } }
        if (selected == null && (prefs.selectedNode.isNotBlank() || prefs.pinnedNode)) {
            // 记住的节点已不在订阅里：解除锁定，别让自动选路永远被拦着。
            prefs.selectedNode = ""
            prefs.pinnedNode = false
        }
        log("客户端已启动 v" + BuildConfig.VERSION_NAME)
        if (nodes.isNotEmpty()) log("已加载 " + nodes.size + " 个节点")
        initialized = true
        startSubscriptionUpdateLoop()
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

    /** 合并后的节点名 → 所属订阅 ID：重名节点会被改名，按最终节点名记录。 */
    @Volatile
    private var nodeSubscriptionIds: Map<String, Int> = emptyMap()

    /** 把多条订阅的节点合并成一个列表，重名节点加后缀，避免互相覆盖。 */
    fun rebuildNodes() {
        // 与电脑端/配置生成同一套保留名：节点叫 AUTO/GAME 会撞上内核分组，配置里被改成
        // “AUTO #2”，界面若还拿原名去选路，选中的就是分组而不是那条线路。
        val used = HashSet<String>()
        used.add("AUTO")
        used.add("GAME")
        val merged = ArrayList<ProxyNode>()
        val owners = HashMap<String, Int>()
        for (entry in subscriptions) {
            for (node in entry.nodes) {
                // 机场的信息条目（剩余流量 / 套餐到期）不是线路：不进列表、不参与测速与选路。
                if (isInfoEntry(node.name)) continue
                val base = node.name.trim().ifBlank { "未命名节点" }
                val name = reserveNodeName(base, used)
                owners[name] = entry.id
                merged.add(node.copy(name = name, proxy = node.proxy + ("name" to name)))
            }
        }
        nodes = merged
        nodeSubscriptionIds = owners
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
                    .put(
                        "quota",
                        JSONObject()
                            .put("upload", entry.quota.upload)
                            .put("download", entry.quota.download)
                            .put("total", entry.quota.total)
                            .put("expireAt", entry.quota.expireAt)
                            .put("info", JSONArray(entry.quota.info))
                    )
            )
        }
        return array
    }

    fun context(): Context = appContext

    fun log(line: String, level: String = "info") {
        synchronized(logs) {
            logs.add(
                LogEntry(
                    // 本地钟点（带毫秒）：界面上的日志要和用户自己的手表对得上，
                    // 同一秒里的「点击 → 建连 → 选线」也要排得出先后。
                    SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.US).format(Date()),
                    level,
                    line
                )
            )
            if (logs.size > 400) logs.subList(0, logs.size - 400).clear()
        }
    }

    fun logTail(limit: Int = 120): List<LogEntry> = synchronized(logs) { logs.takeLast(limit).toList() }

    /** 一次日志导出的结果：给人看/查找的路径，以及可分享给其它应用的 content uri。 */
    data class LogExport(val path: String, val uri: android.net.Uri, val inDownloads: Boolean)

    /** 拼出诊断日志正文：环境信息 + 程序日志 + 内核日志 + tun2socks 日志。 */
    private fun buildLogText(): String {
        val builder = StringBuilder()
        builder.appendLine("XF Accelerator 诊断日志")
        builder.appendLine("导出时间: " + SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.US).format(Date()))
        builder.appendLine("程序版本: " + BuildConfig.VERSION_NAME)
        builder.appendLine("Android: " + android.os.Build.VERSION.RELEASE + " (API " + android.os.Build.VERSION.SDK_INT + ")")
        builder.appendLine("机型: " + android.os.Build.MANUFACTURER + " " + android.os.Build.MODEL)
        builder.appendLine("连接状态: " + if (connected) "已连接" else "未连接")
        builder.appendLine("代理模式: " + if (activeScope == "rule") "规则代理" else "全局代理")
        builder.appendLine("当前线路: " + (selected ?: "自动选择"))
        builder.appendLine("内核版本: " + (coreVersion ?: "未知"))
        builder.appendLine("内核运行: " + MihomoManager.running)
        builder.appendLine("本地端口: 代理 " + MihomoManager.mixedPort() + "，控制 " + MihomoManager.controlPort())
        builder.appendLine("节点数量: " + nodes.size)
        builder.appendLine("最近错误: " + (lastError ?: "无"))
        builder.appendLine()
        builder.appendLine("===== 程序日志 =====")
        logTail(400).forEach { row -> builder.appendLine("[${row.time}] [${row.level}] ${row.line}") }
        builder.appendLine()
        builder.appendLine("===== 内核日志（最近 400 行） =====")
        runCatching { MihomoManager.readLogTail(400) }.getOrDefault(emptyList())
            .forEach { builder.appendLine(it) }
        builder.appendLine()
        builder.appendLine("===== tun2socks 日志（最近 100 行） =====")
        runCatching {
            java.io.File(appContext.filesDir, "tun2socks.log").readLines(Charsets.UTF_8).takeLast(100)
        }.getOrDefault(emptyList()).forEach { builder.appendLine(it) }
        return builder.toString()
    }

    /**
     * 导出诊断日志。
     *
     * `toDownloads = true`（界面上的「下载日志」）：存到系统「下载」目录
     * （Android 10+ 走 MediaStore，不需要存储权限），返回用户能在文件管理器里
     * 直接找到的路径，不拉起分享弹窗。旧系统/写入失败时退回应用私有目录。
     * `toDownloads = false`（「分享日志」）：写到应用文件目录并通过 FileProvider 分享。
     */
    fun exportLogs(toDownloads: Boolean = true): LogExport {
        val stamp = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.US).format(Date())
        val name = "xf-accelerator-logs-$stamp.txt"
        val text = buildLogText()
        if (toDownloads && android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.Q) {
            try {
                val resolver = appContext.contentResolver
                val values = android.content.ContentValues().apply {
                    put(android.provider.MediaStore.MediaColumns.DISPLAY_NAME, name)
                    put(android.provider.MediaStore.MediaColumns.MIME_TYPE, "text/plain")
                    put(
                        android.provider.MediaStore.MediaColumns.RELATIVE_PATH,
                        android.os.Environment.DIRECTORY_DOWNLOADS + "/"
                    )
                }
                val uri = resolver.insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                if (uri != null) {
                    resolver.openOutputStream(uri)?.use { stream ->
                        stream.write(text.toByteArray(Charsets.UTF_8))
                    }
                    val path = android.os.Environment.getExternalStorageDirectory().absolutePath +
                        "/" + android.os.Environment.DIRECTORY_DOWNLOADS + "/" + name
                    return LogExport(path, uri, true)
                }
            } catch (_: Exception) {
            }
        }
        val dir = java.io.File(appContext.filesDir, "logs").apply { mkdirs() }
        val file = java.io.File(dir, name)
        file.writeText(text, Charsets.UTF_8)
        val uri = androidx.core.content.FileProvider.getUriForFile(
            appContext,
            appContext.packageName + ".fileprovider",
            file
        )
        return LogExport(file.absolutePath, uri, false)
    }

    private fun setBusy(value: String?) { busy = value }

    fun statusJson(): JSONObject {
        // 先补测当前节点的延迟，让界面能显示出口节点的实时数值。
        ensureSelectedLatency()
        val nodeArray = JSONArray()
        val owners = nodeSubscriptionIds
        val subscriptionNames = synchronized(subscriptions) {
            subscriptions.associate { it.id to it.name }
        }
        for (node in nodes) {
            val subscriptionId = owners[node.name] ?: 0
            val item = JSONObject()
                .put("id", node.id)
                .put("name", node.name)
                .put("type", node.type)
                .put("server", node.server)
                .put("port", node.port)
                .put("subscriptionId", subscriptionId)
                .put("subscriptionName", subscriptionNames[subscriptionId].orEmpty())
            val latency = latencies[node.name]
            if (latency != null) {
                item.put("latency", JSONObject().put("avg", latency.avg).put("entryMs", latency.entryMs ?: JSONObject.NULL))
            }
            // 区分"还没测"和"测了但不可用"：界面把后者显示成「不可用」而不是一列 "--"。
            item.put("tested", testedNodes.contains(node.name))
            nodeArray.put(item)
        }
        val progress = testProgress

        if (connected && System.currentTimeMillis() - lastTrafficAt > 1500) {
            lastTrafficAt = System.currentTimeMillis()
            try {
                val payload = JSONObject(MihomoManager.request("/connections", timeoutMs = 900))
                downloadTotal = payload.optLong("downloadTotal", downloadTotal)
                uploadTotal = payload.optLong("uploadTotal", uploadTotal)
                connectionCount = payload.optJSONArray("connections")?.length() ?: 0
            } catch (_: Exception) {}
        }

        val logArray = JSONArray()
        for (entry in logTail(80)) {
            logArray.put(JSONObject().put("time", entry.time).put("level", entry.level).put("line", entry.line))
        }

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
            // scope 是本次连接的运行时状态（global/rule），放在顶层给界面判断用。
            .put("scope", if (connected) activeScope else "global")
            .put("selected", selected ?: JSONObject.NULL)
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
            .put("favorites", JSONArray(prefs.favoriteNodes))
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
                    .put("autoUpdateSubscription", prefs.autoUpdateSubscription)
                    .put("subscriptionUpdateInterval", prefs.subscriptionUpdateInterval)
                    .put("autoInterval", prefs.autoInterval)
                    // 设置页的测速地址输入框靠这一项回填；以前漏了它，输入框永远是空的，
                    // 用户一点保存就把自己填过的地址清成了空串。
                    .put("testUrl", prefs.testUrl)
                    .put("pinned", prefs.pinnedNode)
                    .put("customRules", prefs.customRules)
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
                    .put("connections", if (connected) connectionCount else 0)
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
        if (connecting || recovering || restarting || testing) return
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
            .filter { !isBadNode(it.name) }
            .mapNotNull { node ->
                latencies[node.name]?.takeIf { it.avg > 0 && it.score.isFinite() }
                    ?.let { node.name to it.score }
            }
            .minByOrNull { it.second }
            ?.first
    }

    /** 数据面故障节点在有效期内不参与自动选路（手动选择仍然允许）。 */
    private fun isBadNode(name: String): Boolean {
        val until = badUntil[name] ?: return false
        if (System.currentTimeMillis() > until) {
            badUntil.remove(name)
            return false
        }
        return true
    }

    /**
     * 标记节点数据面不可用，并连带同服务器同端口的别名。
     * 订阅里同一台机器常有多个名字（如「新加坡1/2 | 高速专线-hy2」），
     * 只标一个的话自动选路马上跳到它的别名，再次撞上同一台机器的流上限。
     */
    private fun markNodeBad(name: String) {
        val now = System.currentTimeMillis()
        val until = now + 600_000L
        badUntil[name] = until
        val node = nodes.firstOrNull { it.name == name } ?: return
        nodes.filter { it.server == node.server && it.port == node.port }
            .forEach { badUntil[it.name] = until }
    }

    /** 内核日志里这一行是不是走 GAME 的流量出不去。与电脑端同一份判定口径。 */
    private fun isDataPlaneErrorLine(line: String): Boolean {
        val lower = line.lowercase(Locale.US)
        if (!lower.contains("dial game")) return false
        return listOf(
            "too many open streams",
            "too many streams",
            "stream limit",
            "context deadline exceeded",
            "i/o timeout",
            "connect error",
            "connection reset",
            "broken pipe",
            "read: connection refused"
        ).any { lower.contains(it) }
    }

    /**
     * 盯住内核新产生的日志：连续出现 GAME 出站失败就判当前节点数据面不可用。
     *
     * 延迟探测只开一条流，测不出「服务端流上限 / 并发连接全失败」；真实流量失败
     * 只写在内核日志里，不盯住它用户看到的就是「自动切换了节点但打不开网页」。
     * 返回 true 表示已经处理（换线或重建），本轮健康检查可以直接结束。
     */
    private fun checkCoreDataErrors(): Boolean {
        val now = System.currentTimeMillis()
        val (text, offset) = MihomoManager.readLogSince(coreLogOffset)
        coreLogOffset = offset
        if (text.isNotBlank()) {
            for (line in text.lineSequence()) {
                if (isDataPlaneErrorLine(line)) {
                    coreDataErrorTimes.add(now)
                    lastCoreDataError = line.trim()
                }
            }
        }
        coreDataErrorTimes.removeAll { now - it > DATA_ERROR_WINDOW_MS }
        if (coreDataErrorTimes.size < DATA_ERROR_LIMIT) return false
        val count = coreDataErrorTimes.size
        coreDataErrorTimes.clear()
        val name = selected ?: return false
        log(
            "节点 " + name + " 数据面异常: " + count + " 条连接失败（" +
                (DATA_ERROR_WINDOW_MS / 1000) + " 秒内），最近错误: " +
                lastCoreDataError.take(160) + "；正在自动换线",
            "error"
        )
        markNodeBad(name)
        if (switchToHealthyNode()) return true
        log("没有可替换的备选线路，正在重建连接", "warn")
        recover("节点数据面异常")
        return true
    }

    /**
     * 开始一次订阅变更（导入/刷新/删除/自动更新）：
     * 先占住 busy 并作废正在跑的测速，等它退出后再改订阅。
     *
     * 以前刷新遇到测速直接抛「正在测速，请稍后」，后台每 60 秒一轮测速时用户
     * 经常点不动刷新；现在让刷新打断测速，改完订阅后再按新节点重新测。
     */
    private fun beginSubscriptionChange() {
        synchronized(testStartLock) {
            val current = busy
            if (current != null && current != "test") {
                throw IllegalStateException("有任务正在进行，请稍后")
            }
            if (connecting || restarting || recovering) {
                throw IllegalStateException("正在连接，请稍后")
            }
            setBusy("subscription")
            testEpoch.incrementAndGet()
            cancelQuickConfirm()
        }
        val deadline = System.currentTimeMillis() + 20_000L
        while (testing && System.currentTimeMillis() < deadline) {
            Thread.sleep(50L)
        }
        if (testing) {
            if (busy == "subscription") setBusy(null)
            throw IllegalStateException("测速停止超时，请稍后重试")
        }
    }

    private fun endSubscriptionChange() {
        if (busy == "subscription") setBusy(null)
    }

    private fun subscriptionSnapshot(): List<SubscriptionEntry> =
        synchronized(subscriptions) { ArrayList(subscriptions) }

    /** 替换订阅列表并落盘、重建节点；旧延迟全部作废，下一轮按新节点重新测。 */
    private fun installSubscriptions(next: List<SubscriptionEntry>) {
        synchronized(subscriptions) {
            subscriptions.clear()
            subscriptions.addAll(next)
        }
        NodeStore.saveSubscriptions(appContext, subscriptions)
        rebuildNodes()
        latencies.clear()
        // 「没测过的节点优先」靠这个集合判断：不清的话，换订阅后所有同名节点都算测过，
        // 新订阅里那些从没测过的线路永远排在批次末尾。
        testedNodes.clear()
        testBatchCursor = 0
        // 新订阅的节点一条延迟都没有：下一拍直接开新一轮测速（而不是等满 5 分钟间隔）。
        lastFullTestAt = 0L
    }

    fun importSubscription(url: String): JSONObject {
        beginSubscriptionChange()
        lastError = null
        var schedule = false
        try {
            val proxyPort = if (MihomoManager.running) MihomoManager.mixedPort() else null
            val result = SubscriptionParser.fetch(url, proxyPort)
            val clean = url.trim()
            // 同一个链接重复导入时覆盖原来那条，不堆出重复节点。
            val before = subscriptionSnapshot()
            val index = before.indexOfFirst { it.url == clean }
            val id = if (index >= 0) before[index].id else ((before.maxOfOrNull { it.id } ?: 0) + 1)
            val entry = SubscriptionEntry(
                id = id,
                url = clean,
                name = if (index >= 0) before[index].name else "订阅 " + id,
                nodes = result.nodes,
                format = result.format,
                importedAt = result.importedAt,
                quota = result.quota
            )
            val next = ArrayList(before)
            if (index >= 0) next[index] = entry else next.add(entry)
            // 已连接时不能只清空选中：内核还在跑旧配置、旧线路，
            // 界面却显示「自动选择」，之后自动选路与手动选节点都会对不上而静默失败。
            // 先把连接断开，让用户重连到新节点列表。
            val wasConnected = connected
            installSubscriptions(next)
            selected = null
            prefs.selectedNode = ""
            prefs.pinnedNode = false
            prefs.subscriptionUrl = clean
            if (wasConnected) {
                // 必须走服务的停止路径：只调 disconnect() 会留下一个没有出口的 TUN（全机断网），
                // 而且服务的 started 仍为 true，用户之后点连接会被当成"重复启动"直接忽略。
                stopCurrentSession()
                lastError = "订阅已更新，请重新连接"
                log("订阅已更新，当前连接已断开，请重新连接", "info")
            } else {
                // 未连接时也可能还留着按旧节点拉起的测速内核：不停掉的话新节点的测速会打到旧配置上。
                stopTestCoreWhenIdle()
                schedule = true
            }
            startAutoLoop()
            log("订阅导入成功: " + result.nodes.size + " 个节点 (" + result.format + ")，当前共 " + subscriptions.size + " 个订阅 / " + nodes.size + " 个节点" + if (result.errors.isNotEmpty()) "，" + result.errors.size + " 条解析失败" else "")
            return statusJson()
        } catch (error: Exception) {
            lastError = error.message ?: error.toString()
            log("订阅导入失败: " + lastError, "error")
            // 测速已经被本操作作废：只改了一半失败时也要把它补回来。
            schedule = true
            throw error
        } finally {
            endSubscriptionChange()
            if (schedule && nodes.isNotEmpty()) requestScheduledRound(400)
        }
    }

    /** 自定义订阅名称：只改显示名，不动节点、连接和内核配置。 */
    fun renameSubscription(id: Int, name: String): JSONObject {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) throw IllegalArgumentException("订阅名称不能为空")
        val updated = synchronized(subscriptions) {
            val index = subscriptions.indexOfFirst { it.id == id }
            if (index < 0) throw IllegalArgumentException("订阅不存在")
            subscriptions[index] = subscriptions[index].copy(name = trimmed)
            subscriptions[index]
        }
        val saved = synchronized(subscriptions) { ArrayList(subscriptions) }
        NodeStore.saveSubscriptions(appContext, saved)
        log("已重命名订阅: " + updated.name)
        return statusJson()
    }

    fun removeSubscription(id: Int): JSONObject {
        val target = subscriptionSnapshot().firstOrNull { it.id == id }
            ?: throw IllegalArgumentException("订阅不存在")
        beginSubscriptionChange()
        lastError = null
        var schedule = false
        try {
            // 连接中删订阅：内核还跑着旧配置，界面却已经是新列表，之后选路会对着
            // 内核里不存在的节点名发指令并静默失败（显示 A 线、实际走 B 线）。断开让用户重连。
            val wasConnected = connected
            val next = subscriptionSnapshot().filterNot { it.id == id }
            installSubscriptions(next)
            selected = null
            prefs.selectedNode = ""
            prefs.pinnedNode = false
            if (wasConnected) {
                stopCurrentSession()
                lastError = "订阅已删除，当前连接已断开，请重新连接"
                log("订阅已删除，当前连接已断开，请重新连接", "warn")
            } else {
                stopTestCoreWhenIdle()
                schedule = nodes.isNotEmpty()
            }
            log("已删除订阅: " + target.name + "，剩余 " + subscriptions.size + " 个订阅 / " + nodes.size + " 个节点")
            return statusJson()
        } catch (error: Exception) {
            lastError = error.message ?: error.toString()
            log("删除订阅失败: " + lastError, "error")
            schedule = true
            throw error
        } finally {
            endSubscriptionChange()
            if (schedule && nodes.isNotEmpty()) requestScheduledRound(400)
        }
    }

    fun refreshSubscription(id: Int): JSONObject {
        val target = subscriptionSnapshot().firstOrNull { it.id == id }
            ?: throw IllegalArgumentException("订阅不存在")
        // 刷新就是按原链接重新导入：新节点覆盖旧节点，并作废旧延迟后重新测速。
        return importSubscription(target.url)
    }

    /**
     * 自动更新订阅循环：启动后每 30 秒看一次是否有到期的订阅。
     * 真正的到期判断用订阅里记录的 importedAt，手动导入/刷新也会重新计时。
     */
    private fun startSubscriptionUpdateLoop() {
        if (subscriptionLoop?.isAlive == true) return
        subscriptionLoop = Thread {
            try {
                Thread.sleep(8_000L)
                while (!Thread.currentThread().isInterrupted) {
                    runCatching { maybeAutoUpdateSubscriptions() }
                    Thread.sleep(30_000L)
                }
            } catch (_: InterruptedException) {
            }
        }.apply { isDaemon = true; name = "xf-subscription-auto" }
        subscriptionLoop?.start()
    }

    private fun maybeAutoUpdateSubscriptions() {
        if (!prefs.autoUpdateSubscription) return
        // 未连接且退到后台时不联网刷新，省电。
        if (!appVisible && !connected) return
        val current = busy
        if (current != null && current != "test") return
        if (connecting || restarting || recovering) return
        val now = System.currentTimeMillis()
        if (lastSubscriptionAutoFailed && now - lastSubscriptionAutoAttemptAt < SUBSCRIPTION_RETRY_DELAY_MS) return
        val snapshot = subscriptionSnapshot()
        if (snapshot.isEmpty()) return
        val interval = prefs.subscriptionUpdateInterval
        val due = snapshot.filter { it.url.isNotBlank() && subscriptionUpdateDue(it.importedAt, now, interval) }
        if (due.isEmpty()) return
        autoUpdateSubscriptions(snapshot, due)
    }

    private fun autoUpdateSubscriptions(all: List<SubscriptionEntry>, due: List<SubscriptionEntry>) {
        try {
            beginSubscriptionChange()
        } catch (_: Exception) {
            return
        }
        var schedule = false
        try {
            lastSubscriptionAutoAttemptAt = System.currentTimeMillis()
            val proxyPort = if (MihomoManager.running) MihomoManager.mixedPort() else null
            val next = ArrayList(all)
            var updated = 0
            var unchanged = 0
            var anyChanged = false
            val failures = ArrayList<String>()
            for (entry in due) {
                try {
                    val result = SubscriptionParser.fetch(entry.url, proxyPort)
                    val replacement = entry.copy(
                        nodes = result.nodes,
                        format = result.format,
                        importedAt = result.importedAt,
                        quota = result.quota,
                    )
                    val index = next.indexOfFirst { it.id == entry.id }
                    if (index < 0) continue
                    if (sameSubscriptionNodes(entry.nodes, replacement.nodes)) {
                        unchanged++
                    } else {
                        anyChanged = true
                    }
                    next[index] = replacement
                    updated++
                } catch (error: Exception) {
                    failures.add(
                        entry.name.ifBlank { "订阅 " + entry.id } +
                            "（" + (error.message ?: error.toString()) + "）",
                    )
                }
            }
            if (updated > 0) {
                if (anyChanged) {
                    applyAutoSubscriptionReplacement(next)
                    log(
                        "订阅已自动更新: " + updated + " 条" +
                            (if (unchanged > 0) "（其中 " + unchanged + " 条节点未变化）" else "") +
                            (if (failures.isNotEmpty()) "，" + failures.size + " 条失败" else "") +
                            "，当前 " + nodes.size + " 个节点",
                    )
                } else {
                    // 只有流量/到期信息变了：不碰节点、延迟、连接与测速，只更新列表和落盘。
                    synchronized(subscriptions) {
                        subscriptions.clear()
                        subscriptions.addAll(next)
                    }
                    NodeStore.saveSubscriptions(appContext, subscriptions)
                    rebuildNodes()
                    log("自动更新订阅: " + updated + " 条已检查，节点未变化，已更新流量/到期信息")
                }
                schedule = true
            }
            if (failures.isNotEmpty()) {
                lastSubscriptionAutoFailed = true
                log("自动更新订阅失败: " + failures.joinToString("、"), "warn")
            } else {
                lastSubscriptionAutoFailed = false
            }
        } catch (error: Exception) {
            lastSubscriptionAutoFailed = true
            log("自动更新订阅异常: " + (error.message ?: error.toString()), "warn")
        } finally {
            endSubscriptionChange()
            if ((schedule || lastSubscriptionAutoFailed) && nodes.isNotEmpty()) requestScheduledRound(400)
        }
    }

    /**
     * 自动更新拿到新节点后应用：未连接只换列表；已连接优先热重载内核保持隧道不断，
     * 热重载失败才退回停止连接并提示用户重连。
     */
    private fun applyAutoSubscriptionReplacement(next: List<SubscriptionEntry>) {
        val wasConnected = connected
        val previousSelected = selected
        val previousPinned = prefs.pinnedNode
        installSubscriptions(next)
        val keepSelected = previousSelected?.takeIf { name -> nodes.any { it.name == name } }
        if (!wasConnected) {
            selected = keepSelected
            if (keepSelected == null) {
                prefs.selectedNode = ""
                prefs.pinnedNode = false
            } else {
                prefs.selectedNode = keepSelected
            }
            stopTestCoreWhenIdle()
            log(
                "订阅已自动更新（未连接）: " + nodes.size + " 个节点" +
                    (if (keepSelected != null) "，保留线路 " + keepSelected else ""),
            )
            return
        }
        val fallback = bestNode() ?: nodes.firstOrNull()?.name
        val newSelected = keepSelected ?: fallback
        val config = try {
            MihomoConfig.build(
                nodes,
                0,
                MihomoManager.secret(),
                ruleMode = activeScope == "rule",
                customRules = customRulesList(),
                ports = MihomoManager.activePorts(),
            )
        } catch (error: Exception) {
            log("自动更新订阅后生成配置失败: " + (error.message ?: error.toString()), "warn")
            null
        }
        if (config != null && MihomoManager.reloadConfig(config)) {
            selected = newSelected
            prefs.selectedNode = newSelected ?: ""
            if (previousPinned && keepSelected == null) prefs.pinnedNode = false
            switchGuard.reset()
            selectionRound.incrementAndGet()
            cancelQuickConfirm()
            lastSwitchHold = null
            if (newSelected != null) {
                runCatching { MihomoManager.select("GAME", newSelected) }
                    .onFailure { log("自动更新订阅后选线失败: " + (it.message ?: it.toString()), "error") }
            }
            syncNotificationNode()
            log("订阅已自动更新，连接保持: " + nodes.size + " 个节点，当前线路 " + (newSelected ?: "自动选择"))
            return
        }
        // 热重载失败：退回整条断开，提示用户重连，避免界面与内核配置错位。
        selected = null
        prefs.selectedNode = ""
        prefs.pinnedNode = false
        stopCurrentSession()
        lastError = "订阅已自动更新，请重新连接"
        log("订阅已自动更新，但热重载失败，当前连接已断开，请重新连接", "warn")
    }

    /**
     * 连接请求已发出（VPN 接口可能还在建立）：先占上「连接中」并作废正在跑的测速。
     *
     * 启动预热测速会拉起临时内核，连接也会拉起内核；两边各起一个就会抢同一组端口、
     * 互相杀掉对方的进程，表现就是「内核启动超时」或连上后探测一直失败、测速跑不动。
     */
    fun beginConnect() {
        connecting = true
        testEpoch.incrementAndGet()
        cancelQuickConfirm()
    }

    /** 连接在建起来之前被取消或失败：撤掉「连接中」，让后续测速/预热可以继续。 */
    fun cancelConnecting() {
        if (!connected) connecting = false
    }

    /** VPN 建不起来（未授权、接口创建失败）：写一条可见错误，别让连接提示静静消失。 */
    fun failConnect(message: String) {
        if (connected) return
        connecting = false
        restarting = false
        lastError = message
        log("连接失败: $message", "error")
    }

    @Synchronized
    private fun ensureTestCore() {
        // 与 connectVpn/disconnect 同锁：等锁期间若已经连上，这里绝不能再起临时内核
        // 把连接内核的配置顶掉。
        if (connected) throw IllegalStateException("已连接，无需测速内核")
        if (connecting || restarting || recovering) throw IllegalStateException("正在连接，请稍后")
        if (busy != null && busy != "test") throw IllegalStateException("有任务正在进行，请稍后")
        if (nodes.isEmpty()) throw IllegalStateException("请先导入订阅")
        if (MihomoManager.running) {
            if (MihomoManager.isAlive()) return
            // 临时测速内核被系统杀掉时 running 标志还是 true，不重启的话之后每次探测都失败。
            runCatching { MihomoManager.stop() }
        }
        val epoch = testEpoch.get()
        val cancelled = { connected || testEpoch.get() != epoch || connecting || restarting || recovering }
        val secret = MihomoManager.newSecret()
        try {
            val ports = MihomoManager.choosePorts()
            val config = MihomoConfig.build(nodes, 0, secret, ports = ports)
            MihomoManager.start(config, 0, cancelled, ports)
        } catch (error: Exception) {
            if (connected || testEpoch.get() != epoch) runCatching { MihomoManager.stop() }
            throw error
        }
        coreVersion = MihomoManager.version()
        log("测速内核已启动")
    }

    fun testNodes(quiet: Boolean = false, names: List<String> = emptyList()): JSONObject {
        if (!quiet && busy != null) throw IllegalStateException("有任务正在进行，请稍后")
        if (!quiet && (connecting || restarting || recovering)) {
            throw IllegalStateException("正在连接，请稍后")
        }
        if (quiet && (connecting || restarting || recovering)) return statusJson()
        // 静默轮与手动轮不能同时跑：两套线程池会互相覆盖延迟与进度，还各自选一次线。
        // 订阅变更期间（busy=subscription）也不许开新测速：否则会对着旧节点白测一轮。
        val started = synchronized(testStartLock) {
            if (testing || busy == "subscription") {
                false
            } else {
                testing = true
                if (!quiet) setBusy("test")
                true
            }
        }
        if (!started) {
            if (quiet) return statusJson()
            if (busy == "subscription") throw IllegalStateException("订阅正在更新，请稍后")
            throw IllegalStateException("测速正在进行，请稍后")
        }
        // 在拉起测试内核之前记下轮次：连接一旦开始就会把代号 +1，这一轮必须立刻作废。
        val epoch = testEpoch.get()
        // 新一轮测速开始：上一轮挂起的快速确认由这几拍探测取代。
        cancelQuickConfirm()
        selectionRound.incrementAndGet()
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
            if (epoch != testEpoch.get() || connecting || restarting || recovering) {
                throw IllegalStateException("测速已取消")
            }
            val finished = java.util.concurrent.atomic.AtomicInteger(0)
            val alive = java.util.concurrent.atomic.AtomicInteger(0)
            // 这一轮测不通的节点：等整批跑完再结算是否真的不可用。
            val failedNames = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
            val cancelled = { epoch != testEpoch.get() }
            // 按「上次最快的在前」提交，全部任务一次铺满线程池：测速速度不变，
            // 每测完一批就选一次线——多节点订阅不必等整轮几十秒跑完才自动选择。
            val tasks = orderForTest(targets).map { node ->
                executor.submit {
                    if (cancelled()) return@submit
                    try {
                        // 延迟只采信内核的真实往返：同一机场多个节点常共用接入 IP，
                        // TCP 握手对所有节点几乎一样，拿它当延迟会选出走不通的线路。
                        // probeDelay 在同一个并发位里就会换备选目标补测：
                        // 以前是整批跑完再排队补测一遍，坏节点多时总耗时要翻倍。
                        val delay = probeDelay(node.name, 5000, cancel = cancelled)
                        if (cancelled()) return@submit
                        val entry = tcpPing(node.server, node.port)
                        if (cancelled()) return@submit
                        latencies[node.name] = Latency.merge(latencies[node.name], delay, entry)
                        failStreaks.remove(node.name)
                        alive.incrementAndGet()
                    } catch (_: Exception) {
                        // 先不动旧结果：一次没测通不等于不可用，等这一轮结束再结算。
                        if (!cancelled()) failedNames.add(node.name)
                    } finally {
                        if (!cancelled()) {
                            testedNodes.add(node.name)
                            testProgress = TestProgress(true, finished.incrementAndGet(), total, alive.get(), startedAt)
                            // 一批测完就先选一次线：同一时刻只让一个线程选，避免抢着切线路。
                            if (finished.get() % TEST_CHUNK == 0) {
                                synchronized(selectLock) { applyAutoSelection() }
                            }
                        }
                    }
                }
            }
            tasks.forEach { it.get() }
            if (cancelled() || connecting || restarting || recovering) {
                throw IllegalStateException("测速已取消")
            }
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
            if (epoch != testEpoch.get() || connecting || restarting || recovering) {
                testProgress = testProgress?.copy(running = false)
                if (!quiet) throw IllegalStateException("连接已开始，测速已取消")
                return statusJson()
            }
            lastError = error.message ?: error.toString()
            testProgress = testProgress?.copy(running = false)
            if (!quiet) throw error
            return statusJson()
        } finally {
            // 退到后台且未连接：这一轮测完就把临时测速内核停掉，别让它在后台常驻耗电。
            // 先停内核再放开 testing：期间不会有新的测速/连接线程同时拉起内核。
            if (!appVisible) stopTestCoreIfBackground(ignoreTesting = true)
            testing = false
            if (!quiet && busy == "test") setBusy(null)
        }
    }

    /** 自动选路：未手动锁定节点时，切到当前可用的最低延迟节点。 */
    private fun applyAutoSelection() {
        if (!prefs.autoSelect || prefs.pinnedNode) return
        val best = bestNode() ?: return
        if (best == selected) return
        if (connected && trafficBusy()) {
            // 正在下载 / 看视频：先不换线。换线后新建的连接（播放器、浏览器的后续请求）
            // 会落到另一条出口上，当前内容就断在这里——等流量停下来下一轮再换。
            val key = "busy:" + best
            if (lastSwitchHold != key) {
                lastSwitchHold = key
                log("暂不自动换线（正在传输数据，等流量停了再换）：候选 " + best)
            }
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
        val hold = switchGuard.decide(
            selected,
            currentScore,
            best,
            bestScore,
            System.currentTimeMillis(),
            selectionRound.get(),
        )
        if (hold != null) {
            // 明显更快却还差一轮确认：不等下一次后台测速，几秒后马上补一次对照探测。
            if (hold == SwitchGuard.Hold.UNCONFIRMED &&
                connected &&
                SwitchGuard.isDecisiveLead(currentScore, bestScore)
            ) {
                scheduleQuickConfirm()
            }
            logSwitchHold(hold, best, bestLatency.avg)
            return
        }
        switchTo(best, bestLatency.avg)
    }

    /** 「暂缓换线」只记一次同类日志：每轮测速刷一行会把真正有用的日志挤掉。 */
    private fun logSwitchHold(hold: SwitchGuard.Hold, best: String, bestAvg: Int) {
        val key = hold.reason + ":" + best
        if (lastSwitchHold == key) return
        lastSwitchHold = key
        log("暂不自动换线（" + hold.reason + "）：候选 " + best + " 为 " + bestAvg + "ms")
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
        note: String = "自动选路",
        from: String? = selected,
    ): Boolean {
        val center = selected
        if (connected) {
            // 切换失败就不能改状态：否则界面显示走新线路、内核其实还在旧线路上，
            // 而且下一轮 applyAutoSelection 会因为 best == selected 直接放弃。
            try {
                MihomoManager.select("GAME", name)
            } catch (error: Exception) {
                log("切换线路失败: " + (error.message ?: error.toString()), "error")
                return false
            }
        }
        selected = name
        prefs.selectedNode = name
        // 换过线就进入冷却：刚换完立刻又换，等于连着换两次出口。
        // 用切换前那条线路记冷却（手动点自动选择时状态已被清空，不能拿它当"来源"）。
        switchGuard.recordSwitch(center ?: from, System.currentTimeMillis())
        cancelQuickConfirm()
        lastSwitchHold = null
        val previous = from ?: "初始"
        val detail = if (previous == name) "继续用 $name" else "$previous → $name"
        log("$note: $detail ($avg ms)", "switch")
        syncNotificationNode()
        return true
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

    private fun cancelQuickConfirm() {
        quickConfirmToken.incrementAndGet()
        quickConfirmPending = false
    }

    /**
     * 明显更快的候选出现后，几秒后补一次「当前线路 + 候选」的对照探测。
     * 只探两三条线路，不提高后台全表测速频率；期间若在测速/连接就等它结束。
     */
    private fun scheduleQuickConfirm() {
        synchronized(selectLock) {
            if (quickConfirmPending) return
            quickConfirmPending = true
            val token = quickConfirmToken.incrementAndGet()
            Thread {
                try {
                    Thread.sleep(QUICK_CONFIRM_DELAY_MS)
                    var waited = 0L
                    while (token == quickConfirmToken.get() && connected &&
                        (testing || busy != null) && waited < 60_000L
                    ) {
                        Thread.sleep(1_000L)
                        waited += 1_000L
                    }
                    if (token != quickConfirmToken.get() || !connected || testing || busy != null) {
                        return@Thread
                    }
                    var ready = false
                    synchronized(selectLock) {
                        if (token == quickConfirmToken.get() && connected && !testing && busy == null) {
                            // 先清 pending 再探测：这次探测里若又出现新的明显候选，还能再挂下一次。
                            quickConfirmPending = false
                            ready = true
                        }
                    }
                    if (ready) probeCurrentNode(fromQuick = true, token = token)
                } catch (_: InterruptedException) {
                } finally {
                    synchronized(selectLock) {
                        if (token == quickConfirmToken.get()) quickConfirmPending = false
                    }
                }
            }.apply { isDaemon = true; name = "xf-quick-confirm" }.start()
        }
    }

    /**
     * 轻量轮：当前线路 + 两条最优候选，同一批并发探测。
     *
     * 以前先探当前线路、成功后再串行探候选：一拍里要串两个超时，候选拿到的还是几秒后的
     * 延迟，"当前 vs 候选"根本不在同一时刻。三条一起提交，耗时等于最慢的那一条，
     * 结果落在同一个时间点上。当前线路连续探测失败的重建交给心跳。
     */
    private fun probeCurrentNode(fromQuick: Boolean = false, token: Long? = null) {
        if (!fromQuick) cancelQuickConfirm()
        synchronized(probeLock) {
            if (connecting || restarting || recovering) return
            if (connected && trafficBusy()) return
            if (fromQuick && (token == null || token != quickConfirmToken.get() || !connected)) {
                return
            }
            val candidates = nodes
            val name = selected?.takeIf { current -> candidates.any { it.name == current } }
                ?: bestNode(candidates)
                ?: candidates.firstOrNull()?.name
                ?: return
            // 这一拍是一个新的探测轮次：确认按轮次计数，不受后台测速间隔限制。
            selectionRound.incrementAndGet()
            val epoch = testEpoch.get()
            val cancelled = { epoch != testEpoch.get() || connecting || restarting || recovering }
            // 未连接时轻量探测同样需要内核：断开后临时测速内核已停，
            // 不补拉起的话每次探测都直接失败，节点页一直保持旧值。
            if (!connected) {
                try {
                    ensureTestCore()
                } catch (_: Exception) {
                    return
                }
            }
            val results = probeNodes((listOf(name) + candidateNames(2)).distinct(), cancel = cancelled)
            if (cancelled()) return
            val delay = results[name]
            if (delay == null) {
                // 探测失败不改旧数据，下一轮再试。
                return
            }
            latencies[name] = Latency.merge(latencies[name], delay)
            testedNodes.add(name)
            lastTestAt = System.currentTimeMillis()
            // 这一轮探通了就说明线路可用：把两路失败计数一起清零，
            // 否则前面心跳留下的 1 次失败会被下一次偶发抖动凑成"连续两次"而换线。
            nodeFailures = 0
            healthFailures = 0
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
            synchronized(selectLock) { applyAutoSelection() }
        }
    }

    /**
     * 分数最低的几条候选，给轻量轮做同一时刻的对照。
     *
     * 分数作废的线路排在最后但不当场丢掉：轻量轮顺手再探一次，正是它们重新回到候选的
     * 路径（否则要等下一轮批次测速的游标轮转才轮得到）。
     */
    private fun candidateNames(limit: Int = 2): List<String> {
        if (limit <= 0) return emptyList()
        val nodeNames = nodes.map { it.name }.toHashSet()
        return latencies.entries
            .filter { it.key != selected && it.key in nodeNames && !isBadNode(it.key) }
            .sortedBy { it.value.score }
            .take(limit)
            .map { it.key }
    }

    /** 一批节点并发探测：返回 名字 → 延迟（没测通的记 null）。 */
    private fun probeNodes(names: List<String>, timeoutMs: Int = 5000, cancel: () -> Boolean = { false }): Map<String, Int?> {
        val tasks = names.map { name ->
            name to executor.submit(
                java.util.concurrent.Callable {
                    if (cancel()) return@Callable null
                    runCatching { probeDelay(name, timeoutMs, cancel) }.getOrNull()
                }
            )
        }
        return tasks.associate { (name, task) -> name to runCatching { task.get() }.getOrNull() }
    }

    /**
     * 到点就测一批候选，否则只探当前线路。
     * 自动循环和回到前台补测都走这里：两处各写一套判定很容易走偏。
     */
    private fun runScheduledRound() {
        val fullInterval = FULL_TEST_INTERVAL_SECONDS
        val due = System.currentTimeMillis() - lastFullTestAt >= fullInterval * 1000L
        if (!due) {
            probeCurrentNode()
            return
        }
        // 启动预热/刚导入订阅时一条延迟都没有：全表测一遍。只测 40 条的话，
        // 排在后面的更优线路要等好几轮（十几分钟）才会被发现。
        if (latencies.isEmpty() && testedNodes.isEmpty()) {
            testNodes(quiet = true)
            return
        }
        testBatch(quiet = true)
    }

    /** 订阅变更后停掉旧配置的临时测速内核；期间若已经连上/正在连接则绝不碰连接内核。 */
    @Synchronized
    private fun stopTestCoreWhenIdle() {
        if (connected || connecting || restarting || recovering) return
        runCatching { MihomoManager.stop() }
    }

    /**
     * 退到后台且未连接时，把临时测速内核（若当前没在用）停掉。
     * 与 connectVpn/disconnect 同锁串行：不会在连接刚拉起新内核时把它停掉；
     * 可能阻塞到内核退出，调用方必须放在后台线程。
     */
    @Synchronized
    private fun stopTestCoreIfBackground(ignoreTesting: Boolean = false) {
        if (appVisible) return
        if (connected || connecting || restarting || recovering) return
        if (busy != null && busy != "test") return
        if (testing && !ignoreTesting) return
        runCatching { MihomoManager.stop() }
    }

    /**
     * 稍后补一次调度测速。进前台、导入/删除订阅后调用：等点击触发的
     * busy/连接状态收尾后再开测，别把内核配置抢成两份。
     */
    private fun requestScheduledRound(delayMs: Long = 600) {
        Thread {
            try {
                Thread.sleep(delayMs)
                var waited = 0L
                while (waited < 5000L && (busy != null || connecting || restarting || recovering)) {
                    Thread.sleep(200L)
                    waited += 200L
                }
                if (testing || busy != null || connecting || restarting || recovering) return@Thread
                if (!connected && !appVisible) return@Thread
                if (nodes.isEmpty()) return@Thread
                runScheduledRound()
            } catch (_: Exception) {
            }
        }.apply { isDaemon = true; name = "xf-scheduled-round" }.start()
    }

    /**
     * 测一批候选：当前线路 + 没测过的 + 历史最优 + 游标轮转的那部分。
     * 不再每个间隔都全量测 178 个节点：绝大多数探测只是在重新确认"这条已知很慢"。
     */
    private fun testBatch(quiet: Boolean) {
        val plan = Latency.planBatch(
            names = nodes.map { it.name },
            latencies = latencies,
            tested = testedNodes,
            current = selected,
            limit = TEST_BATCH_SIZE,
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
        autoLoop = Thread {
            try {
                while (!Thread.currentThread().isInterrupted) {
                    Thread.sleep(seconds * 1000L)
                    if (testing || busy != null || connecting || restarting || recovering || nodes.isEmpty()) continue
                    // 已连接时后台也要刷新延迟；未连接时只在界面前台才测，避免空转耗电。
                    if (!connected && !appVisible) continue
                    try {
                        runScheduledRound()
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
        startSubscriptionUpdateLoop()
        // 回到前台先补一次测速，避免看到上次退出时的旧延迟。
        // 连接/切节点正在进行时不要插进来：那会把内核配置抢成两份，测出来的延迟对不上线路。
        requestScheduledRound(600)
    }

    fun onAppBackground() {
        appVisible = false
        // 已连接时不能停：用户切到后台后仍在加速，后台也要按间隔测速并自动切节点（G2）。
        // 未连接时后台本来就不测速（见 startAutoLoop 里的判断），停掉循环省电。
        if (!connected) {
            stopAutoLoop()
            // 临时测速内核不会自己退出：退到后台时没有测速在跑就顺手停掉（后台线程，别卡主线程）。
            Thread {
                if (!appVisible) stopTestCoreIfBackground()
            }.apply { isDaemon = true; name = "xf-idle-core" }.start()
        }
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

    @Synchronized
    fun connectVpn(tunFd: Int, scope: String = "global", cancelled: () -> Boolean = { false }) {
        // 服务在调用前已经停止/切模式：别再拉起内核，也别改任何状态。
        if (cancelled()) return
        setBusy("connect")
        // 新连接开始：之前在跑的自愈线程一律作废。
        val generation = connectGeneration.incrementAndGet()
        // 连接要独占内核：正在跑的测速（可能是临时测速内核）立刻作废，别和连接抢端口。
        testEpoch.incrementAndGet()
        cancelQuickConfirm()
        // 建连期间可能被停止/切模式打断（断开线程会再 +1）：每一步长操作之后都要核对，
        // 过期的这次不能再改状态，否则会出现"界面显示已加速、内核和 TUN 其实已经没了"。
        val stale = { generation != connectGeneration.get() || cancelled() }
        fun cleanupStale() {
            stopTunnel()
            // 内核可能已经拉起来了：不停掉会留下一个占着端口的野内核。
            runCatching { MihomoManager.stop() }
            vpnTunFd = 0
            connected = false
            connectedAt = 0L
            connecting = false
        }
        connecting = true
        activeScope = if (scope == "rule") "rule" else "global"
        lastError = null
        val connectStartedAt = System.currentTimeMillis()
        log(
            "开始建连: " + (if (activeScope == "rule") "规则代理" else "全局代理") +
                "，节点 " + nodes.size + " 个"
        )
        // 新连接从零开始采样：上一条连接留下的速率不能用来判断"现在忙不忙"。
        resetTrafficRate()
        try {
            if (nodes.isEmpty()) throw IllegalStateException("还没有导入节点订阅")
            // 没测速时 bestNode() 是空的，直接退回第一条，连接不该依赖测速结果。
            // 没被手动锁定时先按已知延迟挑最快：记住的那条可能早就不是最快的一条，
            // 用户看到的是"开了代理还落在一条慢线路上"。
            val remembered = selected?.takeIf { current -> nodes.any { it.name == current } }
            selected = if (prefs.pinnedNode) {
                remembered ?: bestNode() ?: nodes.firstOrNull()?.name
            } else {
                bestNode() ?: remembered ?: nodes.firstOrNull()?.name
            }
            if (selected.isNullOrBlank()) throw IllegalStateException("没有可用节点，请先导入订阅")
            // 规则代理的分流口径写进日志：域名清单总是生效，IP 级兜底看内置库在不在
            // （库随 APK 内置，正常情况下一直是"有"）。
            // 用户拿日志对「为什么这条流量走了节点」时，这句话能省一轮排查。
            if (activeScope == "rule") {
                val layers = buildList {
                    add("国内域名清单")
                    if (MihomoConfig.geositeReady()) add("GeoSite")
                    if (MihomoConfig.geoipReady()) add("GeoIP")
                }
                log("规则代理: " + layers.joinToString(" + ") + " 直连")
            }
            if (stale()) {
                connecting = false
                return
            }
            // mihomo 只负责本地 SOCKS/HTTP 代理；TUN 转发交给 tun2socks。
            val ports = MihomoManager.choosePorts()
            val config = MihomoConfig.build(
                nodes,
                0,
                MihomoManager.newSecret(),
                ruleMode = activeScope == "rule",
                customRules = customRulesList(),
                ports = ports,
            )
            if (stale()) {
                connecting = false
                return
            }
            MihomoManager.start(config, 0, { stale() }, ports)
            if (stale()) {
                cleanupStale()
                return
            }
            // 新内核的 core.log 从空开始：游标与数据面错误窗口都重置。
            coreLogOffset = 0L
            coreDataErrorTimes.clear()
            lastCoreDataError = ""
            coreVersion = MihomoManager.version()
            vpnTunFd = tunFd
            startTunnel(tunFd, ports.mixedPort)
            if (stale()) {
                cleanupStale()
                return
            }
            connectedAt = System.currentTimeMillis()
            connected = true
            connecting = false
            // 新连接从头算起：上一条连接的换线冷却、候选确认都不该带过来。
            switchGuard.reset()
            selectionRound.set(0)
            cancelQuickConfirm()
            lastSwitchHold = null
            prefs.selectedNode = selected ?: ""
            if (selected != null) {
                runCatching { MihomoManager.select("GAME", selected!!) }
                    .onFailure { log("初始选线失败: " + (it.message ?: it.toString()), "error") }
            }
            log(
                (if (activeScope == "rule") "规则代理已连接: " else "全局代理已连接: ") + (selected ?: "自动选择") +
                    "（用时 " + (System.currentTimeMillis() - connectStartedAt) + "ms，内核 " +
                    (coreVersion ?: "未知") + "）"
            )
            healthFailures = 0
            nodeFailures = 0
            recoverCount = 0
            lastRecoverAt = 0L
            // 入口可能来自磁贴或通知拉起，没有界面也要开始周期测速与自动选路（G2）。
            startAutoLoop()
            // 连上后立刻补测一批，不必等满一个 autoInterval：首批测完就自动选线，
            // 不然用户要等"间隔 + 整轮 178 个节点"才看到自己的线路。
            Thread {
                runCatching {
                    Thread.sleep(1500)
                    // 建连前那轮被作废的测速可能刚收尾，等它退出 testing 再起新一轮。
                    var waited = 0L
                    while (connected && testing && waited < 20_000L) {
                        Thread.sleep(250L)
                        waited += 250L
                    }
                    if (connected && !testing && busy == null && !connecting) testBatch(quiet = true)
                }
            }.apply { isDaemon = true }.start()
            // 连上以后要有人盯着：内核被杀、线路失效、切网络都要能自愈。
            startHealthLoop()
            watchNetwork()
        } catch (error: Exception) {
            // 不管是否过期，这次可能拉起的隧道/内核都要收掉，失败了也不能留野进程。
            cleanupStale()
            // 已经过期（期间用户断开/切模式/重新连接）：状态归新的那一次，不报错误。
            if (stale()) return
            lastError = error.message ?: error.toString()
            log("连接失败: " + lastError, "error")
            throw error
        } finally {
            if (busy == "connect") setBusy(null)
            // 切模式期间连接代际已经被新连接/停止刷新：restarting 要留给新流程去清。
            if (generation == connectGeneration.get()) restarting = false
        }
    }

    private fun startTunnel(tunFd: Int, socksPort: Int) {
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
                "--proxy", "socks5://127.0.0.1:" + socksPort,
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
    fun generation(): Int = connectGeneration.get()

    /** 立刻作废当前这一代连接（停止/切模式时先调用，正在连接或自愈的线程据此收手）。 */
    fun nextGeneration(): Int = connectGeneration.incrementAndGet()

    /**
     * 只在自己这一代还有效时断开。
     *
     * stopVpn 的收尾跑在后台线程，最坏要几秒；这期间用户可能已经重新连上。那种情况下
     * disconnect() 会把新内核和新隧道一起杀回去（tunnelPid 与 MihomoManager 的 pid 都是
     * 共享字段），界面于是显示"已断开"而连接其实刚建好，或者反过来。
     */
    @Synchronized
    fun disconnectIfCurrent(expected: Int) {
        if (expected != connectGeneration.get()) return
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
            connectGeneration.incrementAndGet()
            testEpoch.incrementAndGet()
            resetTrafficRate()
            connected = false
            connectedAt = 0L
            connecting = false
            activeScope = "global"
            recovering = false
            healthFailures = 0
            nodeFailures = 0
            recoverCount = 0
            lastRecoverAt = 0L
            switchGuard.reset()
            selectionRound.set(0)
            cancelQuickConfirm()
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
        // 先采样一次速率（顺便续上两次采样的基线）。正在下载 / 看视频时这一轮不探测：
        // 探测排在流量后面超时会被算成「当前线路探测失败」，接着标死换线甚至重建连接——
        // 用户正在看的内容、正在跑的下载就断在这一下。等流量停下来下一拍再探。
        sampleTrafficRate()
        if (checkCoreDataErrors()) return
        if (testing || busy != null) return
        if (trafficBusy()) return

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
        } catch (error: Exception) {
            // 5 秒的探测期间后台测速可能刚好启动（或用户开始下载/看视频）：
            // 探测排在测试/流量后面超时不是节点故障，不能记失败、更不能触发换线或重建。
            if (testing || busy != null || restarting || recovering || connecting) return
            sampleTrafficRate()
            if (trafficBusy()) return
            nodeFailures += 1
            // 当前线路连不上：先换一条能用的，换不了再整体重建。
            if (nodeFailures >= 2) {
                nodeFailures = 0
                if (switchToHealthyNode()) return
            }
            healthFailures += 1
            // 单次探不通大多只是节点抖动或机场限流（内核和隧道都还活着），
            // 这时候把整条连接拆掉重建才是真正的"报错"：先留着，多观察几轮。
            val detail = error.message ?: error.toString()
            log(
                "当前线路探测失败 " + healthFailures + "/" + PROBE_STRIKES +
                    "（内核与隧道仍在）: " + detail.take(160),
                "warn"
            )
            if (healthFailures >= PROBE_STRIKES) {
                healthFailures = 0
                recover("当前线路连续探测失败: " + detail.take(120))
            }
        }
    }

    /** 切到实测延迟最低的另一条可用线路。 */
    private fun switchToHealthyNode(): Boolean {
        val next = latencies.entries
            // 分数作废（无穷大）的线路刚没测通，不能拿它当救援目标；名字还在节点表里才行。
            .filter { it.key != selected && it.value.avg > 0 && it.value.score.isFinite() }
            .filter { entry -> nodes.any { it.name == entry.key } }
            .filter { !isBadNode(it.key) }
            .minByOrNull { it.value.score } ?: return false
        return try {
            MihomoManager.select("GAME", next.key)
            val from = selected
            selected = next.key
            prefs.selectedNode = next.key
            // 救援换线同样是"换线"：冷却与回头门槛从这里重新算，别马上又跳回去。
            switchGuard.recordSwitch(from, System.currentTimeMillis())
            cancelQuickConfirm()
            lastSwitchHold = null
            log("当前线路不可用，已切换到 " + next.key + "（" + next.value.avg + "ms）", "switch")
            syncNotificationNode()
            true
        } catch (error: Exception) {
            log("切换线路 " + next.key + " 失败: " + (error.message ?: error.toString()), "error")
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
            val generation = connectGeneration.get()
            val stale = { generation != connectGeneration.get() }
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
    @Synchronized
    private fun rebuildTunnel(stale: () -> Boolean) {
        val fd = vpnTunFd
        if (fd <= 0) throw IllegalStateException("VPN 接口已失效")
        stopTunnel()
        if (stale()) return
        runCatching { MihomoManager.stop() }
        val ports = MihomoManager.choosePorts()
        val config = MihomoConfig.build(
            nodes,
            0,
            MihomoManager.newSecret(),
            ruleMode = activeScope == "rule",
            customRules = customRulesList(),
            ports = ports,
        )
        MihomoManager.start(config, 0, { stale() }, ports)
        if (stale()) {
            runCatching { MihomoManager.stop() }
            return
        }
        coreLogOffset = 0L
        coreDataErrorTimes.clear()
        lastCoreDataError = ""
        coreVersion = MihomoManager.version()
        if (selected != null) runCatching { MihomoManager.select("GAME", selected!!) }
        // 建隧道前最后确认一次：这一步之后就不该再被上一轮的断开覆盖。
        if (stale()) {
            runCatching { MihomoManager.stop() }
            return
        }
        startTunnel(fd, ports.mixedPort)
        if (stale()) {
            stopTunnel()
            runCatching { MihomoManager.stop() }
            return
        }
        connected = true
        connectedAt = System.currentTimeMillis()
        healthFailures = 0
        nodeFailures = 0
        lastError = null
        resetTrafficRate()
        // 单节点订阅没有备选：重建后出口还是之前那条线路，不能报「自动恢复成功」了事，
        // 否则用户看到「已连接」但网页依旧打不开，也看不出问题在线路本身。
        if (nodes.size <= 1) {
            log("已按原节点重建连接（只有一条线路，未更换出口）；若仍打不开请换用其它订阅", "warn")
        } else {
            log("自动恢复成功")
        }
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
            val best = bestNode()
            val bestAvg = best?.let { latencies[it]?.avg }
            // 用户手动动作：自动选路的候选从这里重新算。
            switchGuard.noteSelected(null, System.currentTimeMillis())
            cancelQuickConfirm()
            lastSwitchHold = null
            if (best != null && bestAvg != null) {
                // switchTo 先切内核、成功后才写 selected：失败时界面不会和内核错位，
                // 也不能把锁定状态清掉（用户点了自动选择但没切成功，仍应留在原线路）。
                if (switchTo(best, bestAvg, note = "已切换为自动选择", from = previous)) {
                    prefs.selectedNode = best
                    prefs.pinnedNode = false
                } else {
                    throw IllegalStateException("切换线路失败")
                }
            } else {
                selected = null
                prefs.selectedNode = ""
                prefs.pinnedNode = false
                // 一条实测数据都没有：马上起一轮测速，首批测完就会选线，
                // 不必等用户去设置页点「全部测速」。
                log("已切换为自动选择（还没有测速数据，正在测一轮）", "switch")
                Thread { runCatching { if (!testing) testNodes(quiet = true) } }
                    .apply { isDaemon = true }
                    .start()
            }
        } else {
            val node = nodes.firstOrNull { it.name == name } ?: throw IllegalArgumentException("节点不存在")
            // 手动选过就是用户明确要用它：清掉数据面故障标记，允许再次尝试。
            badUntil.remove(node.name)
            // 已连接时先让内核切过去：切换失败就保持原样，不能先改界面状态。
            if (connected) MihomoManager.select("GAME", node.name)
            selected = node.name
            prefs.selectedNode = node.name
            // 手动选过就锁定，自动选路不再把用户的选择抢走；点「自动」才解锁。
            prefs.pinnedNode = true
            // 用户自己挑的线路：自动选路的冷却与候选都从这里重新算。
            switchGuard.noteSelected(node.name, System.currentTimeMillis())
            cancelQuickConfirm()
            lastSwitchHold = null
            log("已选择线路: " + node.name)
        }
        syncNotificationNode()
        return statusJson()
    }

    /** 通知栏与磁贴上的「当前节点」要跟着变化（G3）。 */
    private fun syncNotificationNode() {
        try { MihomoVpnService.updateNode(selected) } catch (_: Exception) {}
    }

    fun updateSettings(body: JSONObject): JSONObject {
        val previousRules = prefs.customRules
        if (body.has("autoSelect")) prefs.autoSelect = body.optBoolean("autoSelect", prefs.autoSelect)
        if (body.has("autoUpdateSubscription")) {
            prefs.autoUpdateSubscription = body.optBoolean("autoUpdateSubscription", prefs.autoUpdateSubscription)
            log("自动更新订阅: " + if (prefs.autoUpdateSubscription) "已开启" else "已关闭")
        }
        if (body.has("subscriptionUpdateInterval")) {
            prefs.subscriptionUpdateInterval = body.optInt("subscriptionUpdateInterval", prefs.subscriptionUpdateInterval)
            log("订阅自动更新间隔: " + prefs.subscriptionUpdateInterval + " 分钟")
        }
        if (body.has("subscriptionUrl")) prefs.subscriptionUrl = body.optString("subscriptionUrl", prefs.subscriptionUrl)
        if (body.has("githubToken")) prefs.githubToken = body.optString("githubToken", prefs.githubToken)
        if (body.has("testUrl")) prefs.testUrl = body.optString("testUrl", prefs.testUrl)
        if (body.has("customRules")) prefs.customRules = body.optString("customRules", prefs.customRules)
        val rulesChanged = previousRules != prefs.customRules
        // 已连接时原地热重载规则：自定义规则只影响规则与 DNS，不需要断开连接，
        // 改完设置代理也应保持连接。
        if (connected && !connecting && !restarting && !recovering) {
            if (rulesChanged) {
                reloadRulesForSettings()
            }
        }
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

    /** 按当前设置重建规则并热重载内核；失败时保持现有连接，不影响代理。 */
    private fun reloadRulesForSettings() {
        val config = try {
            MihomoConfig.build(
                nodes,
                0,
                MihomoManager.secret(),
                ruleMode = activeScope == "rule",
                customRules = customRulesList(),
                ports = MihomoManager.activePorts(),
            )
        } catch (error: Exception) {
            log("应用新设置失败: " + (error.message ?: error.toString()), "error")
            return
        }
        if (!MihomoManager.reloadConfig(config)) {
            log("规则热更新失败，当前连接保持不变", "warn")
            return
        }
        if (selected != null) runCatching { MihomoManager.select("GAME", selected!!) }
        log(
            if (activeScope == "rule") "规则代理设置已生效（连接保持）"
            else "全局代理设置已生效（连接保持）"
        )
    }

    /**
     * 已连接时原地切换全局/规则代理：只换规则与 DNS，保留内核、TUN、tun2socks 与连接计时。
     * 返回 false 表示无法热切（未连接、正在自愈或内核拒绝），由服务回退到断开重建。
     */
    @Synchronized
    fun hotSwitchScope(scope: String): Boolean {
        val target = if (scope == "rule") "rule" else "global"
        if (!connected || recovering || restarting) return false
        if (activeScope == target) {
            connecting = false
            return true
        }
        val ports = MihomoManager.activePorts()
        val config = try {
            MihomoConfig.build(
                nodes,
                0,
                MihomoManager.secret(),
                ruleMode = target == "rule",
                customRules = customRulesList(),
                ports = ports,
            )
        } catch (error: Exception) {
            log("热切换代理模式失败，准备重建连接: " + (error.message ?: error.toString()), "warn")
            return false
        }
        if (!MihomoManager.reloadConfig(config)) {
            log("热切换代理模式失败，准备重建连接", "warn")
            return false
        }
        val previous = activeScope
        activeScope = target
        selected?.let { runCatching { MihomoManager.select("GAME", it) } }
        connecting = false
        log("已切换代理模式: " + scopeLabel(previous) + " → " + scopeLabel(target) + "（连接保持）")
        return true
    }

    private fun scopeLabel(scope: String): String =
        if (scope == "rule") "规则代理" else "全局代理"

    fun toggleFavorite(name: String): JSONObject {
        val target = name.trim()
        if (target.isNotEmpty()) {
            val current = prefs.favoriteNodes.toMutableList()
            if (!current.remove(target)) current.add(target)
            prefs.favoriteNodes = current
        }
        return statusJson()
    }

    fun githubToken(): String = prefs.githubToken

    /** 自定义规则按行拆分；空行与 `#` 注释交给核心统一跳过。 */
    private fun customRulesList(): List<String> =
        prefs.customRules.lines().map { it.trim() }.filter { it.isNotEmpty() }
}
