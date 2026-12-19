package com.xiaofengxfc.xfaccelerator.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.VpnService
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import com.xiaofengxfc.xfaccelerator.AppController
import com.xiaofengxfc.xfaccelerator.MihomoVpnService
import com.xiaofengxfc.xfaccelerator.SubscriptionQuota
import com.xiaofengxfc.xfaccelerator.XfCore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

data class NodeItem(
    val name: String,
    val type: String,
    val server: String,
    val latency: Int?,
    val tested: Boolean,
    val subscriptionId: Int,
    val subscriptionName: String,
)

data class LogRow(val time: String, val level: String, val line: String)

data class StatusSnapshot(
    val version: String,
    val connected: Boolean,
    val connecting: Boolean,
    val recovering: Boolean,
    /// 正在按新模式重建连接（全局 ↔ 规则）：这期间 connected 已经变 false。
    val restarting: Boolean,
    val scope: String,
    val selected: String?,
    val network: String,
    val connectedSince: Long,
    val busy: String?,
    val lastError: String?,
    val nodes: List<NodeItem>,
    val testRunning: Boolean,
    val tested: Int,
    val total: Int,
    val alive: Int,
    val subscriptionCount: Int,
    val mixedPort: Int,
    val download: Long,
    val upload: Long,
    val connections: Int,
    val favorites: List<String>,
    val coreVersion: String,
    val logs: List<LogRow>,
    val autoUpdateSubscription: Boolean,
    val subscriptionUpdateInterval: Int,
)

data class SubItem(
    val id: Int,
    val url: String,
    val name: String,
    val count: Int,
    val format: String,
    val importedAt: String,
    val quotaLines: List<String>,
)

private fun JSONObject.textOrNull(key: String): String? {
    if (isNull(key)) return null
    val value = optString(key).trim()
    return if (value.isEmpty() || value == "null") null else value
}

private fun parseNodes(array: JSONArray?): List<NodeItem> {
    if (array == null) return emptyList()
    val out = ArrayList<NodeItem>(array.length())
    for (index in 0 until array.length()) {
        val item = array.optJSONObject(index) ?: continue
        val name = item.optString("name").trim()
        if (name.isEmpty()) continue
        val latencyObject = item.optJSONObject("latency")
        val latency = if (latencyObject == null) null else latencyObject.optInt("avg", 0).takeIf { it > 0 }
        out.add(
            NodeItem(
                name = name,
                type = item.optString("type"),
                server = item.optString("server"),
                latency = latency,
                tested = item.optBoolean("tested", false),
                subscriptionId = item.optInt("subscriptionId", 0),
                subscriptionName = item.optString("subscriptionName"),
            ),
        )
    }
    return out
}

private fun parseFavorites(array: JSONArray?): List<String> {
    if (array == null) return emptyList()
    val out = ArrayList<String>(array.length())
    for (index in 0 until array.length()) {
        val name = array.optString(index).trim()
        if (name.isNotEmpty() && !out.contains(name)) out.add(name)
    }
    return out
}

private fun parseLogs(array: JSONArray?): List<LogRow> {
    if (array == null) return emptyList()
    val out = ArrayList<LogRow>(array.length())
    for (index in 0 until array.length()) {
        val item = array.optJSONObject(index) ?: continue
        out.add(
            LogRow(
                time = item.optString("time"),
                level = item.optString("level"),
                line = item.optString("line"),
            ),
        )
    }
    return out
}

/// 把 `AppController.statusJson()` 解析成不可变快照。
///
/// 必须整份解析：`statusJson()` 内部对象会被别的线程改，直接拿 JSONObject 进 Compose
/// 会出现「读了一半」的状态。
fun readStatus(): StatusSnapshot {
    val status = AppController.statusJson()
    val settings = status.optJSONObject("settings")
    val test = status.optJSONObject("test")
    val core = status.optJSONObject("core")
    val subscription = status.optJSONObject("subscription")
    val nodes = parseNodes(status.optJSONArray("nodes"))
    return StatusSnapshot(
        version = status.optString("version"),
        connected = status.optBoolean("connected"),
        connecting = status.optBoolean("connecting"),
        recovering = status.optBoolean("recovering"),
        restarting = status.optBoolean("restarting"),
        scope = status.optString("scope", "global"),
        selected = status.textOrNull("selected"),
        network = status.optJSONObject("network")?.optString("type").orEmpty(),
        connectedSince = status.optLong("connectedSince", 0L),
        busy = status.textOrNull("busy"),
        lastError = status.textOrNull("lastError"),
        nodes = nodes,
        testRunning = test?.optBoolean("running", false) ?: false,
        tested = test?.optInt("tested", 0) ?: 0,
        total = test?.optInt("total", 0) ?: 0,
        alive = test?.optInt("alive", 0) ?: 0,
        subscriptionCount = status.optJSONArray("subscriptions")?.length()
            ?: if (subscription == null) 0 else 1,
        mixedPort = settings?.optInt("mixedPort", 7890) ?: 7890,
        download = status.optJSONObject("stats")?.optLong("download", 0L) ?: 0L,
        upload = status.optJSONObject("stats")?.optLong("upload", 0L) ?: 0L,
        connections = status.optJSONObject("stats")?.optInt("connections", 0) ?: 0,
        favorites = parseFavorites(status.optJSONArray("favorites")),
        // JSONObject.NULL 用 optString 会变成字面量 "null"，这里要当成未连接。
        coreVersion = core?.textOrNull("version").orEmpty(),
        logs = parseLogs(status.optJSONArray("logs")),
        autoUpdateSubscription = settings?.optBoolean("autoUpdateSubscription", true) ?: true,
        subscriptionUpdateInterval = settings?.optInt("subscriptionUpdateInterval", 1440) ?: 1440,
    )
}

fun readSubscriptions(): List<SubItem> {
    val array = AppController.subscriptionsJson()
    val out = ArrayList<SubItem>(array.length())
    for (index in 0 until array.length()) {
        val item = array.optJSONObject(index) ?: continue
        val quotaObject = item.optJSONObject("quota")
        val infoArray = quotaObject?.optJSONArray("info")
        val info = ArrayList<String>()
        if (infoArray != null) {
            for (infoIndex in 0 until infoArray.length()) {
                val line = infoArray.optString(infoIndex).trim()
                if (line.isNotEmpty()) info.add(line)
            }
        }
        val quota = SubscriptionQuota(
            upload = quotaObject?.optLong("upload", 0L) ?: 0L,
            download = quotaObject?.optLong("download", 0L) ?: 0L,
            total = quotaObject?.optLong("total", 0L) ?: 0L,
            expireAt = quotaObject?.optLong("expireAt", 0L) ?: 0L,
            info = info,
        )
        out.add(
            SubItem(
                id = item.optInt("id"),
                url = item.optString("url"),
                name = subscriptionName(item.optString("name"), item.optString("url"), item.optInt("id")),
                count = item.optInt("count"),
                format = item.optString("format"),
                importedAt = item.optString("importedAt"),
                quotaLines = XfCore.quotaLines(quota),
            ),
        )
    }
    return out
}

/// 界面状态与动作。所有会读磁盘/发请求的调用都放在 IO 线程上。
class XfUiState(
    private val activity: ComponentActivity,
    private val scope: CoroutineScope,
) {
    var snapshot by mutableStateOf<StatusSnapshot?>(null)
        private set
    var subscriptions by mutableStateOf<List<SubItem>>(emptyList())
        private set
    var message by mutableStateOf<String?>(null)
        private set
    var busyLabel by mutableStateOf<String?>(null)
        private set
    /** 每成功导入一次订阅 +1：设置页据此清空输入框，失败时保留用户贴的链接。 */
    var importDone by mutableStateOf(0)
        private set

    /// 上下行速率（字节/秒）：用两次轮询的累计字节差算，和电脑端首页同一个口径。
    var downRate by mutableStateOf(0L)
        private set
    var upRate by mutableStateOf(0L)
        private set
    private var lastSampleAt = 0L
    private var lastDownload = 0L
    private var lastUpload = 0L

    private var pendingScope: String = "global"

    fun clearMessage() {
        message = null
    }

    fun showMessage(text: String) {
        message = text
    }

    fun poll() {
        scope.launch {
            while (isActive) {
                runCatching { withContext(Dispatchers.IO) { readStatus() } }
                    .onSuccess {
                        snapshot = it
                        sampleRates(it)
                    }
                delay(1500)
            }
        }
    }

    /// 累计字节数两次采样相减就是当前速率；断开时清零，别停在断网前的数字上。
    private fun sampleRates(status: StatusSnapshot) {
        val now = System.currentTimeMillis()
        if (!status.connected) {
            downRate = 0L
            upRate = 0L
            lastSampleAt = 0L
            return
        }
        val previousAt = lastSampleAt
        if (previousAt > 0 && now > previousAt) {
            val seconds = (now - previousAt).toFloat() / 1000f
            downRate = ((status.download - lastDownload).coerceAtLeast(0L) / seconds).toLong()
            upRate = ((status.upload - lastUpload).coerceAtLeast(0L) / seconds).toLong()
        }
        lastSampleAt = now
        lastDownload = status.download
        lastUpload = status.upload
    }

    fun refreshSubscriptions() {
        scope.launch {
            runCatching { withContext(Dispatchers.IO) { readSubscriptions() } }
                .onSuccess { subscriptions = it }
        }
    }

    fun refreshSnapshot() {
        scope.launch {
            runCatching { withContext(Dispatchers.IO) { readStatus() } }.onSuccess { snapshot = it }
        }
    }

    // ------------------------------------------------------------ 连接

    fun connect(scopeName: String) {
        pendingScope = scopeName
        val current = snapshot
        if (current?.connecting == true) {
            message = "正在连接，请稍候…"
            return
        }
        val busy = current?.busy
        // 测速中（busy="test"）用户点加速是明确动作：直接开始连接，由 beginConnect 作废那一轮，
        // 不能拦成「正在处理：test，请稍后」——启动预热那十几秒里点代理看起来就像没反应。
        if (busy != null && busy != "test") {
            message = "正在处理：$busy，请稍后"
            return
        }
        if (current?.connected == true && current.scope == scopeName) {
            message = if (scopeName == "rule") "已经是规则代理" else "已经是全局代理"
            return
        }
        // 换模式由服务端处理：它收到不同范围会先停旧连接再重建，界面不用自己停机等待。
        proceedConnect(scopeName)
    }
    private fun proceedConnect(scopeName: String) {
        scope.launch {
            val prepare = VpnService.prepare(activity)
            busyLabel = null
            if (prepare != null) {
                onNeedPermission?.invoke(prepare)
                return@launch
            }
            startVpn(scopeName)
        }
    }

    var onNeedPermission: ((Intent) -> Unit)? = null

    fun onPermissionGranted() {
        startVpn(pendingScope)
    }

    /**
     * 开始连接。Android 13 起没有通知权限时前台服务的通知不会显示，
     * 用户看到的是"连上了但通知栏什么都没有"——先要一次权限，给不给都继续连。
     */
    private fun startVpn(scopeName: String) {
        if (needsNotificationPermission()) {
            pendingNotifyScope = scopeName
            onNeedNotificationPermission?.invoke()
            return
        }
        launchService(scopeName)
    }

    /** 系统弹完通知权限后接着连：拒绝也要连，只是通知栏看不到状态。 */
    fun onNotificationPermissionResult() {
        launchService(pendingNotifyScope)
    }

    var onNeedNotificationPermission: (() -> Unit)? = null
    private var pendingNotifyScope: String = "global"

    private fun needsNotificationPermission(): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED

    private fun launchService(scopeName: String) {
        // 先占上连接状态：服务拉起前的空窗里，启动预热的测速线程不能再拉起临时内核。
        AppController.beginConnect()
        // 先把通知占位发出去：点下按钮到 onStartCommand 之间还隔着一次服务启动，
        // 冷启动或主线程忙时那点空窗肉眼可见。
        runCatching { MihomoVpnService.postConnecting(activity) }
        runCatching {
            ContextCompat.startForegroundService(
                activity,
                Intent(activity, MihomoVpnService::class.java)
                    .setAction(MihomoVpnService.ACTION_START)
                    .putExtra(MihomoVpnService.EXTRA_SCOPE, scopeName),
            )
            message = "正在连接…"
        }.onFailure {
            AppController.cancelConnecting()
            MihomoVpnService.cancelPreNotification(activity)
            message = "无法启动代理服务：${it.message}"
        }
    }

    fun disconnect() {
        scope.launch {
            busyLabel = "正在断开…"
            val started = runCatching {
                withContext(Dispatchers.IO) {
                    activity.startService(
                        Intent(activity, MihomoVpnService::class.java)
                            .setAction(MihomoVpnService.ACTION_STOP),
                    )
                }
            }
            if (started.isFailure) {
                busyLabel = null
                message = "断开失败：${started.exceptionOrNull()?.message}"
                return@launch
            }
            // 服务在后台线程收尾，等状态真正断开再收起提示；否则界面一边显示「代理中」一边说已停止。
            var stopped = false
            val deadline = System.currentTimeMillis() + 4000
            while (System.currentTimeMillis() < deadline) {
                val latest = runCatching { withContext(Dispatchers.IO) { readStatus() } }.getOrNull()
                if (latest != null) {
                    snapshot = latest
                    if (!latest.connected && !latest.connecting && !latest.restarting) {
                        stopped = true
                        break
                    }
                }
                delay(150)
            }
            // 服务没起来时可能只留了一条占位通知：断开顺手清掉。
            MihomoVpnService.cancelPreNotification(activity)
            busyLabel = null
            message = if (stopped || snapshot?.connected != true) "已停止代理" else "正在停止代理，请稍候…"
        }
    }

    // ------------------------------------------------------------ 节点

    fun testNodes() {
        val busy = snapshot?.busy
        if (busy != null) {
            message = "正在处理：$busy，请稍后"
            return
        }
        scope.launch {
            busyLabel = "正在测速…"
            val result = runCatching { withContext(Dispatchers.IO) { AppController.testNodes() } }
            busyLabel = null
            result
                .onFailure { message = "测速失败：${it.message}" }
                .onSuccess { message = "测速完成" }
            refreshSnapshot()
        }
    }

    fun toggleFavorite(name: String) {
        scope.launch {
            runCatching {
                withContext(Dispatchers.IO) { AppController.toggleFavorite(name) }
            }.onFailure { message = "收藏失败：${it.message}" }
            refreshSnapshot()
        }
    }

    fun selectNode(name: String) {
        scope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    if (name.isEmpty()) AppController.selectNode("") else AppController.selectNode(name)
                }
            }
                .onFailure { message = "切换节点失败：${it.message}" }
                .onSuccess { message = if (name.isEmpty()) "已回到自动选择" else "已切到 $name" }
            refreshSnapshot()
        }
    }

    /** 最近一次「下载日志」保存到的路径：显示在日志上方供用户去文件管理器查找。 */
    var exportedLogPath by mutableStateOf<String?>(null)
        private set

    /** 下载日志：存到系统下载目录，不弹分享；把实际保存路径显示出来。 */
    fun downloadLogs() {
        scope.launch {
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.exportLogs(toDownloads = true) }
            }
            result
                .onSuccess { export ->
                    exportedLogPath = if (export.inDownloads) export.path else "${export.path}（系统下载目录不可用，已存到应用目录）"
                    message = "日志已下载：${export.path}"
                }
                .onFailure { message = "下载日志失败：${it.message}" }
        }
    }

    /** 分享日志：导出后拉起系统分享，供用户发给排障的人。 */
    fun shareLogs() {
        scope.launch {
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.exportLogs(toDownloads = false) }
            }
            result
                .onFailure { message = "分享日志失败：${it.message}" }
                .onSuccess { export ->
                    message = "正在分享日志：${export.path}"
                    runCatching {
                        val intent = Intent(Intent.ACTION_SEND).apply {
                            type = "text/plain"
                            putExtra(Intent.EXTRA_STREAM, export.uri)
                            putExtra(Intent.EXTRA_SUBJECT, "XF Accelerator 诊断日志")
                            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        }
                        activity.startActivity(Intent.createChooser(intent, "分享诊断日志"))
                    }.onFailure { message = "分享不可用：${it.message}（日志已保存在 ${export.path}）" }
                }
        }
    }

    // ------------------------------------------------------------ 订阅

    fun importSubscription(url: String) {
        val target = url.trim()
        if (target.isEmpty()) {
            message = "请先填写订阅链接"
            return
        }
        if (busyLabel != null) {
            message = "正在处理，请稍后"
            return
        }
        scope.launch {
            busyLabel = "正在导入订阅…"
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.importSubscription(target) }
            }
            busyLabel = null
            result
                .onFailure { message = "导入失败：${it.message}" }
                .onSuccess {
                    message = "订阅已导入"
                    importDone += 1
                }
            refreshSubscriptions()
            refreshSnapshot()
        }
    }

    fun refreshSubscription(id: Int) {
        if (busyLabel != null) {
            message = "正在处理，请稍后"
            return
        }
        val busy = snapshot?.busy
        if (busy != null && busy != "test") {
            message = "正在处理：$busy，请稍后"
            return
        }
        scope.launch {
            busyLabel = "正在刷新订阅…"
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.refreshSubscription(id) }
            }
            busyLabel = null
            result
                .onFailure { message = "刷新失败：${it.message}" }
                .onSuccess { message = "订阅已刷新，正在重新测速" }
            refreshSubscriptions()
            refreshSnapshot()
        }
    }

    /** 自动更新订阅开关与间隔：只改偏好并落盘，不影响当前连接。 */
    fun setSubscriptionAutoUpdate(enabled: Boolean) {
        scope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    AppController.updateSettings(org.json.JSONObject().put("autoUpdateSubscription", enabled))
                }
            }.onFailure { message = "保存失败：${it.message}" }
            refreshSnapshot()
        }
    }

    fun setSubscriptionUpdateInterval(minutes: Int) {
        scope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    AppController.updateSettings(org.json.JSONObject().put("subscriptionUpdateInterval", minutes))
                }
            }.onFailure { message = "保存失败：${it.message}" }
            refreshSnapshot()
        }
    }

    fun renameSubscription(id: Int, name: String) {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) {
            message = "订阅名称不能为空"
            return
        }
        if (busyLabel != null) {
            message = "正在处理，请稍后"
            return
        }
        scope.launch {
            busyLabel = "正在保存订阅名称…"
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.renameSubscription(id, trimmed) }
            }
            busyLabel = null
            result
                .onFailure { message = "改名失败：${it.message}" }
                .onSuccess { message = "订阅名称已保存" }
            refreshSubscriptions()
            refreshSnapshot()
        }
    }

    fun removeSubscription(id: Int) {
        if (busyLabel != null) {
            message = "正在处理，请稍后"
            return
        }
        scope.launch {
            busyLabel = "正在删除订阅…"
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.removeSubscription(id) }
            }
            busyLabel = null
            result
                .onFailure { message = "删除失败：${it.message}" }
                .onSuccess { message = "订阅已删除" }
            refreshSubscriptions()
            refreshSnapshot()
        }
    }

    // ------------------------------------------------------------ 设置

    fun openUrl(url: String) {
        runCatching {
            activity.startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url)))
        }.onFailure { message = "没有可用的浏览器" }
    }
}
