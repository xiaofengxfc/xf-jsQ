package com.xiaofengxfc.xfaccelerator

import android.content.Context
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.net.DatagramSocket
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.URL
import java.net.URLEncoder
import java.util.UUID

object MihomoManager {
    private const val DEFAULT_CONTROL_PORT = 9090
    private const val DEFAULT_MIXED_PORT = 7890
    private const val DEFAULT_DNS_PORT = 1053
    private val MIXED_PORT_CANDIDATES = intArrayOf(7890, 27890, 27891, 7891, 7892)
    private val CONTROL_PORT_CANDIDATES = intArrayOf(9090, 29090, 29091, 9091, 9092)
    private val DNS_PORT_CANDIDATES = intArrayOf(1053, 1054, 11053, 21053)

    /** 一次运行使用的本地端口；热重载/自愈沿用同一组端口。 */
    data class CorePorts(val mixedPort: Int, val controlPort: Int, val dnsPort: Int)

    private lateinit var appContext: Context
    private var dataDir: File? = null
    private var logFile: File? = null
    @Volatile
    private var pid: Int = 0
    @Volatile
    private var secret: String = ""
    @Volatile
    private var activeMixedPort: Int = DEFAULT_MIXED_PORT
    @Volatile
    private var activeControlPort: Int = DEFAULT_CONTROL_PORT
    @Volatile
    private var activeDnsPort: Int = DEFAULT_DNS_PORT

    @Volatile
    var running: Boolean = false
        private set

    @Volatile
    var startedAt: Long = 0L
        private set

    @Volatile
    var mode: String = "test"
        private set

    fun init(context: Context) {
        appContext = context.applicationContext
        dataDir = File(appContext.filesDir, "mihomo").apply { mkdirs() }
        logFile = File(appContext.filesDir, "core.log")
        // 内置 GeoIP / GeoSite 库先进数据目录（8MB + 4MB 上下，别占主线程）；建连前 build() 还会再兜一次。
        val dir = dataDirPath()
        val app = appContext
        Thread {
            runCatching { GeoIpBundle.ensureInstalled(app, dir) }
            runCatching { GeositeBundle.ensureInstalled(app, dir) }
        }
            .apply { isDaemon = true }
            .start()
    }

    /** 数据目录里那份 GeoIP 库能用吗：没有就从 APK 内置的那份复制过去。 */
    fun ensureGeoIp(): Boolean =
        GeoIpBundle.ensureInstalled(appContext, dataDirPath())

    /** 数据目录里那份 GeoSite 库能用吗：没有就从 APK 内置的那份复制过去。 */
    fun ensureGeosite(): Boolean =
        GeositeBundle.ensureInstalled(appContext, dataDirPath())

    fun newSecret(): String = UUID.randomUUID().toString().replace("-", "")

    /** 当前内核连接的接口密钥：重建配置时要沿用，否则重载后控制接口会全部 401。 */
    fun secret(): String = secret

    fun activePorts(): CorePorts = CorePorts(activeMixedPort, activeControlPort, activeDnsPort)

    /**
     * 选一组当前空闲的本地端口。默认端口被其它代理软件或残留内核占用时换备选，
     * 避免连接直接卡在内核启动超时。
     */
    fun choosePorts(): CorePorts {
        val used = HashSet<Int>()
        val mixed = pickTcpPort(MIXED_PORT_CANDIDATES, used)
            ?: throw IllegalStateException("没有可用的本地代理端口")
        val control = pickTcpPort(CONTROL_PORT_CANDIDATES, used)
            ?: throw IllegalStateException("没有可用的控制端口")
        val dns = pickUdpPort(DNS_PORT_CANDIDATES, used)
            ?: throw IllegalStateException("没有可用的 DNS 端口")
        return CorePorts(mixed, control, dns)
    }

    private fun pickTcpPort(candidates: IntArray, used: MutableSet<Int>): Int? {
        for (port in candidates) {
            if (port in used) continue
            try {
                ServerSocket().use { socket ->
                    socket.bind(InetSocketAddress("127.0.0.1", port))
                }
                used.add(port)
                return port
            } catch (_: Exception) {
            }
        }
        return null
    }

    private fun pickUdpPort(candidates: IntArray, used: MutableSet<Int>): Int? {
        for (port in candidates) {
            if (port in used) continue
            try {
                DatagramSocket(null).use { socket ->
                    socket.bind(InetSocketAddress("127.0.0.1", port))
                }
                used.add(port)
                return port
            } catch (_: Exception) {
            }
        }
        return null
    }

    fun binaryPath(): File = File(appContext.applicationInfo.nativeLibraryDir, "libmihomo.so")

    /** 内核的数据目录：配置、core.log 与 geoip.metadb 都放在这里。 */
    fun dataDirPath(): File = dataDir ?: File(appContext.filesDir, "mihomo").apply { mkdirs() }

    /**
     * 启动内核。加锁：测速临时内核、连接内核、切断收尾可能来自不同线程，
     * 同时进 stop/spawn 会互相杀进程、撞端口，最后留下一个和配置对不上的野内核。
     */
    @Synchronized
    fun start(
        config: String,
        tunFd: Int,
        cancelled: () -> Boolean = { false },
        ports: CorePorts = activePorts(),
    ): Boolean {
        if (cancelled()) throw IllegalStateException("连接已取消")
        if (!::appContext.isInitialized) throw IllegalStateException("MihomoManager 未初始化")
        stop()
        killOrphanCores()
        val binary = binaryPath()
        if (!binary.exists()) throw IllegalStateException("未找到 mihomo 内核：" + binary.absolutePath)
        val dir = dataDir ?: throw IllegalStateException("数据目录未初始化")
        dir.mkdirs()
        val configFile = File(dir, "config.yaml")
        configFile.writeText(config, Charsets.UTF_8)
        activeMixedPort = ports.mixedPort
        activeControlPort = ports.controlPort
        activeDnsPort = ports.dnsPort
        val secretMatch = Regex("secret:\\s*([A-Za-z0-9]+)").find(config)
        secret = secretMatch?.groupValues?.get(1) ?: ""
        val log = logFile ?: File(appContext.filesDir, "core.log")
        try { log.writeText("") } catch (_: Exception) {}
        val childPid = NativeProcess.spawn(
            binary.absolutePath,
            arrayOf("-d", dir.absolutePath, "-f", configFile.absolutePath),
            tunFd,
            log.absolutePath
        )
        if (childPid <= 0) throw IllegalStateException("mihomo 启动失败（spawn=" + childPid + "）")
        pid = childPid
        running = true
        startedAt = System.currentTimeMillis()
        mode = if (tunFd > 0) "vpn" else "test"
        if (!waitReady(25000, cancelled)) {
            val tail = readLogTail(6).joinToString(" | ")
            stop()
            // 用户中途停止/切模式：不要把它报成“内核启动超时”，这是正常取消。
            if (cancelled()) throw IllegalStateException("连接已取消")
            throw IllegalStateException("内核启动超时" + if (tail.isNotBlank()) "（" + tail + "）" else "")
        }
        return true
    }

    private fun waitReady(timeoutMs: Long, cancelled: () -> Boolean = { false }): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        var missingSince = 0L
        while (System.currentTimeMillis() < deadline) {
            if (cancelled()) return false
            if (!isProcessAlive(pid)) {
                // posix_spawn 返回后的一小段时间内 /proc/<pid> 可能还不可见，
                // 不能立刻判定进程已退出，否则会秒报“内核启动超时”。
                if (missingSince == 0L) missingSince = System.currentTimeMillis()
                if (System.currentTimeMillis() - missingSince > 1500) return false
            } else {
                missingSince = 0L
            }
            try {
                request("/version", timeoutMs = 1500)
                return true
            } catch (_: Exception) {
                Thread.sleep(300)
            }
        }
        return false
    }

    private fun isProcessAlive(target: Int): Boolean {
        if (target <= 0) return false
        return try {
            val stat = File("/proc/" + target + "/stat").readText()
            !stat.contains(") Z ")
        } catch (_: Exception) {
            // 正式包在部分系统上读不到 /proc/<pid>/stat（SELinux 限制）。
            // 以前这里直接返回 false：刚拉起的内核会被判成「已退出」，waitReady 1.5 秒后
            // 就把新内核停掉并报「内核启动超时」——启动代理时好时坏就出在这里。
            // 退回 waitpid(WNOHANG)：返回 0 表示仍在运行。
            try {
                NativeProcess.reap(target) == 0
            } catch (_: Exception) {
                false
            }
        }
    }

    private fun killOrphanCores() {
        val self = android.os.Process.myPid()
        val entries = File("/proc").listFiles() ?: return
        val killed = ArrayList<Int>()
        for (entry in entries) {
            val name = entry.name
            if (name.isEmpty() || name.any { !it.isDigit() }) continue
            val target = name.toIntOrNull() ?: continue
            if (target == self) continue
            try {
                val cmdline = File(entry, "cmdline").readText().replace('\u0000', ' ').trim()
                if (cmdline.contains("libmihomo.so")) {
                    android.util.Log.i("XFMihomo", "kill orphan core pid=" + target)
                    Os.kill(target, OsConstants.SIGTERM)
                    killed.add(target)
                }
            } catch (_: Exception) {
            }
        }
        Thread.sleep(250)
        // 杀掉之后必须回收：本进程拉的子进程若已经退出而没人 waitpid，会一直留着僵尸。
        // 非本进程的子进程 waitpid 返回 -1（ECHILD），只是白调一次，没有副作用。
        for (target in killed) {
            try { NativeProcess.reap(target) } catch (_: Exception) {}
        }
    }

    @Synchronized
    fun stop() {
        val target = pid
        if (target > 0) {
            try { Os.kill(target, OsConstants.SIGTERM) } catch (_: Exception) {}
            val deadline = System.currentTimeMillis() + 2500
            while (System.currentTimeMillis() < deadline && isProcessAlive(target)) {
                Thread.sleep(80)
            }
            var forceKilled = false
            if (isProcessAlive(target)) {
                try { Os.kill(target, OsConstants.SIGKILL) } catch (_: Exception) {}
                forceKilled = true
            }
            // posix_spawn 创建的子进程要由父进程回收，否则会留下僵尸进程。
            // 强杀之后必须再多等一轮：SIGKILL 到进程真正退出有间隔，
            // 只调一次 reap（WNOHANG）会返回 0 然后放弃，僵尸就留下了。
            try { NativeProcess.reap(target) } catch (_: Exception) {}
            if (forceKilled) {
                val hardDeadline = System.currentTimeMillis() + 800
                while (System.currentTimeMillis() < hardDeadline) {
                    if (!File("/proc/" + target).exists()) break
                    try { NativeProcess.reap(target) } catch (_: Exception) {}
                    Thread.sleep(60)
                }
                try { NativeProcess.reap(target) } catch (_: Exception) {}
            }
        }
        pid = 0
        running = false
        startedAt = 0L
    }

    /**
     * 原地重载规则配置：同一内核、同一组端口，不断开 TUN 与现有连接。
     * 失败只记日志并返回 false，调用方保留当前连接。
     */
    @Synchronized
    fun reloadConfig(config: String): Boolean {
        if (!running) return false
        val dir = dataDir ?: return false
        return try {
            val configFile = File(dir, "config.yaml")
            configFile.writeText(config, Charsets.UTF_8)
            val body = org.json.JSONObject().put("path", configFile.absolutePath).toString()
            request("/configs?force=true", "PUT", body, 15000)
            true
        } catch (error: Exception) {
            android.util.Log.w("XFMihomo", "热重载配置失败", error)
            false
        }
    }

    fun request(path: String, method: String = "GET", body: String? = null, timeoutMs: Int = 6000): String {
        val connection = URL("http://127.0.0.1:" + activeControlPort + path).openConnection() as HttpURLConnection
        connection.requestMethod = method
        connection.connectTimeout = timeoutMs
        connection.readTimeout = timeoutMs
        connection.setRequestProperty("Authorization", "Bearer " + secret)
        connection.setRequestProperty("Content-Type", "application/json")
        if (body != null) {
            connection.doOutput = true
            connection.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
        }
        val code = connection.responseCode
        val text = (if (code in 200..299) connection.inputStream else connection.errorStream)
            ?.use { it.readBytes().toString(Charsets.UTF_8) } ?: ""
        connection.disconnect()
        if (code !in 200..299) {
            throw IllegalStateException("内核接口 HTTP " + code + (if (text.isNotBlank()) "：" + text.take(160) else ""))
        }
        return text
    }

    fun version(): String? {
        return try {
            val body = request("/version", timeoutMs = 2500)
            Regex("\"version\"\\s*:\\s*\"([^\"]+)\"").find(body)?.groupValues?.get(1)?.removePrefix("v")
        } catch (_: Exception) {
            null
        }
    }

    fun proxiesJson(): String = request("/proxies")

    fun proxyDelay(name: String, url: String, timeoutMs: Int = 5000): Int {
        val encoded = URLEncoder.encode(name, "UTF-8").replace("+", "%20")
        val path = "/proxies/" + encoded + "/delay?url=" + URLEncoder.encode(url, "UTF-8") + "&timeout=" + timeoutMs
        val body = request(path, timeoutMs = timeoutMs + 4000)
        val match = Regex("\"delay\"\\s*:\\s*(\\d+)").find(body)
        val delay = match?.groupValues?.get(1)?.toIntOrNull() ?: -1
        if (delay <= 0) throw IllegalStateException("无效延迟")
        return delay
    }

    fun select(group: String, name: String) {
        val encoded = URLEncoder.encode(group, "UTF-8").replace("+", "%20")
        val body = org.json.JSONObject().put("name", name).toString()
        request("/proxies/" + encoded, "PUT", body, 5000)
        // 换线只改变之后新建连接走的出口：旧连接仍挂在原节点上，浏览器继续用它们时
        // 看起来就是「切了节点还是打不开」。切完立刻关掉已有连接，让应用重新建连走新节点。
        try {
            request("/connections", "DELETE", timeoutMs = 3000)
        } catch (_: Exception) {
        }
    }

    fun readLogTail(maxLines: Int = 120): List<String> {
        return try {
            val file = logFile ?: return emptyList()
            if (!file.exists()) return emptyList()
            file.readLines(Charsets.UTF_8).takeLast(maxLines)
        } catch (_: Exception) {
            emptyList()
        }
    }

    /**
     * 从上次位置读内核日志的新增部分，返回（文本, 新游标）。
     * 单次最多读 256KB：日志暴涨时不会一口气把内存吃光，下一拍接着读即可。
     */
    fun readLogSince(offset: Long): Pair<String, Long> {
        return try {
            val file = logFile ?: return "" to offset
            if (!file.exists()) return "" to 0L
            val length = file.length()
            val start = if (offset < 0 || offset > length) 0L else offset
            val want = (length - start).coerceAtMost(256L * 1024L).toInt()
            if (want <= 0) return "" to start
            java.io.RandomAccessFile(file, "r").use { raf ->
                raf.seek(start)
                val bytes = ByteArray(want)
                val read = raf.read(bytes)
                if (read <= 0) "" to start else String(bytes, 0, read, Charsets.UTF_8) to (start + read)
            }
        } catch (_: Exception) {
            "" to offset
        }
    }

    /** 内核真的还活着吗：running 只是启动时置的标志，进程被杀不会自己变。 */
    fun isAlive(): Boolean = running && isProcessAlive(pid)

    fun controlPort(): Int = activeControlPort
    fun mixedPort(): Int = activeMixedPort
    fun dnsPort(): Int = activeDnsPort
}
