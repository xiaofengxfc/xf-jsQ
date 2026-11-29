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

data class NodeLatency(val avg: Int, val entryMs: Int? = null)
data class LogEntry(val time: String, val level: String, val line: String)

object AppController {
    private lateinit var appContext: Context
    lateinit var prefs: AppPrefs
        private set

    var nodes: MutableList<ProxyNode> = mutableListOf()
        private set
    var subscription: SubscriptionMeta = SubscriptionMeta()
        private set
    val latencies = ConcurrentHashMap<String, NodeLatency>()

    @Volatile var connected: Boolean = false
        private set
    @Volatile var connecting: Boolean = false
        private set
    @Volatile var selected: String? = null
        private set
    @Volatile var busy: String? = null
        private set
    @Volatile var lastError: String? = null
        private set
    @Volatile var coreVersion: String? = null
        private set

    private val logs = ArrayList<LogEntry>()
    private val executor = Executors.newFixedThreadPool(4)
    private var tunnelPid = 0
    private var lastTrafficAt = 0L
    private var downloadTotal = 0L
    private var uploadTotal = 0L

    fun init(context: Context) {
        appContext = context.applicationContext
        prefs = AppPrefs(appContext)
        MihomoManager.init(appContext)
        val (loadedNodes, meta) = NodeStore.load(appContext)
        nodes = loadedNodes.toMutableList()
        subscription = meta.copy(count = if (meta.count > 0) meta.count else loadedNodes.size)
        selected = prefs.selectedNode.takeIf { name -> name.isNotBlank() && nodes.any { it.name == name } }
        log("客户端已启动 v" + BuildConfig.VERSION_NAME)
        if (nodes.isNotEmpty()) log("已加载 " + nodes.size + " 个节点")
    }

    fun context(): Context = appContext

    fun log(line: String, level: String = "info") {
        synchronized(logs) {
            logs.add(
                LogEntry(
                    SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'", Locale.US).apply {
                        timeZone = java.util.TimeZone.getTimeZone("UTC")
                    }.format(Date()),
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
            nodeArray.put(item)
        }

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

        return JSONObject()
            .put("version", BuildConfig.VERSION_NAME)
            .put("connected", connected)
            .put("connecting", connecting)
            .put("selected", selected ?: JSONObject.NULL)
            .put("busy", busy ?: JSONObject.NULL)
            .put("lastError", lastError ?: JSONObject.NULL)
            .put("nodes", nodeArray)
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

    fun bestNode(): String? {
        return nodes
            .mapNotNull { node -> latencies[node.name]?.avg?.takeIf { it > 0 }?.let { node.name to it } }
            .minByOrNull { it.second }
            ?.first
    }

    fun importSubscription(url: String): JSONObject {
        if (busy != null) throw IllegalStateException("有任务正在进行，请稍后")
        setBusy("subscription")
        lastError = null
        try {
            val proxyPort = if (MihomoManager.running) MihomoManager.mixedPort() else null
            val result = SubscriptionParser.fetch(url, proxyPort)
            nodes = result.nodes.toMutableList()
            subscription = SubscriptionMeta(result.source, result.importedAt, result.format, result.nodes.size)
            latencies.clear()
            selected = null
            prefs.selectedNode = ""
            prefs.subscriptionUrl = url
            NodeStore.save(appContext, nodes, subscription)
            log("订阅导入成功: " + result.nodes.size + " 个节点 (" + result.format + ")" + if (result.errors.isNotEmpty()) "，" + result.errors.size + " 条解析失败" else "")
            return statusJson()
        } catch (error: Exception) {
            lastError = error.message ?: error.toString()
            log("订阅导入失败: " + lastError, "error")
            throw error
        } finally {
            setBusy(null)
        }
    }

    private fun ensureTestCore() {
        if (MihomoManager.running && !connected) return
        if (nodes.isEmpty()) throw IllegalStateException("请先导入订阅")
        val secret = MihomoManager.newSecret()
        MihomoManager.start(MihomoConfig.build(nodes, prefs, 0, secret, prefs.testUrl), 0)
        coreVersion = MihomoManager.version()
        log("测速内核已启动")
    }

    fun testNodes(quiet: Boolean = false): JSONObject {
        if (!quiet) {
            if (busy != null) throw IllegalStateException("有任务正在进行，请稍后")
            setBusy("test")
        }
        lastError = null
        try {
            if (nodes.isEmpty()) throw IllegalStateException("请先导入订阅")
            if (!connected) ensureTestCore()
            val tasks = nodes.map { node ->
                executor.submit {
                    try {
                        val delay = MihomoManager.proxyDelay(node.name, prefs.testUrl, 5000)
                        latencies[node.name] = NodeLatency(delay, tcpPing(node.server, node.port))
                    } catch (_: Exception) {
                        // 某些节点无法通过内核测延迟时，退回 TCP 握手延迟，至少给出一个可比较的值。
                        val ping = tcpPing(node.server, node.port)
                        if (ping != null) latencies[node.name] = NodeLatency(ping, ping) else latencies.remove(node.name)
                    }
                }
            }
            tasks.forEach { it.get() }
            if (prefs.autoSelect && !connected) {
                val best = bestNode()
                if (best != null && best != selected) {
                    selected = best
                    prefs.selectedNode = best
                    runCatching { MihomoManager.select("GAME", best) }
                    log("自动选择节点: " + best + " (" + (latencies[best]?.avg ?: 0) + "ms)", "switch")
                }
            }
            log("测速完成: " + latencies.size + "/" + nodes.size + " 个节点可用")
            return statusJson()
        } catch (error: Exception) {
            lastError = error.message ?: error.toString()
            if (!quiet) throw error
            return statusJson()
        } finally {
            if (!quiet) setBusy(null)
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
            } catch (_: Exception) {}
        }.start()
    }

    fun connectVpn(tunFd: Int) {
        setBusy("connect")
        connecting = true
        lastError = null
        try {
            if (nodes.isEmpty()) throw IllegalStateException("还没有导入节点订阅")
            if (selected.isNullOrBlank()) selected = bestNode() ?: nodes.first().name
            // mihomo 只负责本地 SOCKS/HTTP 代理；TUN 转发交给 tun2socks。
            val config = MihomoConfig.build(nodes, prefs, 0, MihomoManager.newSecret(), prefs.testUrl)
            MihomoManager.start(config, 0)
            coreVersion = MihomoManager.version()
            startTunnel(tunFd)
            connected = true
            connecting = false
            prefs.selectedNode = selected ?: ""
            if (selected != null) runCatching { MihomoManager.select("GAME", selected!!) }
            log("全局加速已连接: " + (selected ?: "自动选择"))
        } catch (error: Exception) {
            stopTunnel()
            connected = false
            connecting = false
            lastError = error.message ?: error.toString()
            log("连接失败: " + lastError, "error")
            throw error
        } finally {
            setBusy(null)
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

    fun disconnect() {
        try {
            stopTunnel()
            MihomoManager.stop()
        } finally {
            connected = false
            connecting = false
            log("全局加速已断开")
        }
    }

    fun selectNode(name: String): JSONObject {
        if (name.isBlank()) {
            selected = null
            prefs.selectedNode = ""
            if (connected) runCatching { MihomoManager.select("GAME", "AUTO") }
            log("已切换为自动选择")
        } else {
            val node = nodes.firstOrNull { it.name == name } ?: throw IllegalArgumentException("节点不存在")
            selected = node.name
            prefs.selectedNode = node.name
            if (connected) MihomoManager.select("GAME", node.name)
            log("已选择节点: " + node.name)
        }
        return statusJson()
    }

    fun updateSettings(body: JSONObject): JSONObject {
        if (body.has("autoSelect")) prefs.autoSelect = body.optBoolean("autoSelect", prefs.autoSelect)
        if (body.has("subscriptionUrl")) prefs.subscriptionUrl = body.optString("subscriptionUrl", prefs.subscriptionUrl)
        if (body.has("githubToken")) prefs.githubToken = body.optString("githubToken", prefs.githubToken)
        if (body.has("testUrl")) prefs.testUrl = body.optString("testUrl", prefs.testUrl)
        return statusJson()
    }

    fun githubToken(): String = prefs.githubToken
}
