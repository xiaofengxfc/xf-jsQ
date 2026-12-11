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
import com.xiaofengxfc.xfaccelerator.GameLibrary
import com.xiaofengxfc.xfaccelerator.MihomoVpnService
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
    val region: String,
)

data class LogRow(val time: String, val level: String, val line: String)

data class StatusSnapshot(
    val version: String,
    val connected: Boolean,
    val connecting: Boolean,
    val recovering: Boolean,
    /// 正在按新模式重建连接（全局 ↔ 规则 ↔ 单游戏）：这期间 connected 已经变 false。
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
    val autoSelect: Boolean,
    val interval: Int,
    val testUrl: String,
    /// 上次给「正在加速的那款游戏」选的区服 id；空串表示还没选过。
    val gameRegion: String,
    val mixedPort: Int,
    val download: Long,
    val upload: Long,
    val coreVersion: String,
    val logs: List<LogRow>,
) {
    val scopeGlobal: Boolean get() = scope != "game"
    val scopeLabel: String get() = if (scopeGlobal) "全局代理" else "游戏代理"
}

data class GameItem(
    val id: String,
    val name: String,
    val category: String,
    val short: String,
    val installed: Boolean,
    val packages: List<String>,
    val icon: String?,
    val regions: List<GameRegion>,
)

data class GameRegion(val id: String, val name: String, val target: String)

data class SubItem(
    val id: Int,
    val url: String,
    val name: String,
    val count: Int,
    val format: String,
    val importedAt: String,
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
                region = item.optString("region"),
            ),
        )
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
        autoSelect = settings?.optBoolean("autoSelect", true) ?: true,
        interval = settings?.optInt("autoInterval", 60) ?: 60,
        testUrl = settings?.optString("testUrl").orEmpty(),
        gameRegion = settings?.optString("gameRegion").orEmpty(),
        mixedPort = settings?.optInt("mixedPort", 7890) ?: 7890,
        download = status.optJSONObject("stats")?.optLong("download", 0L) ?: 0L,
        upload = status.optJSONObject("stats")?.optLong("upload", 0L) ?: 0L,
        coreVersion = core?.optString("version").orEmpty(),
        logs = parseLogs(status.optJSONArray("logs")),
    )
}

fun readGames(): List<GameItem> {
    val array = GameLibrary.toJson(AppController.context())
    val out = ArrayList<GameItem>(array.length())
    for (index in 0 until array.length()) {
        val item = array.optJSONObject(index) ?: continue
        val packages = ArrayList<String>()
        item.optJSONArray("packages")?.let { list ->
            for (position in 0 until list.length()) {
                val value = list.optString(position)
                if (value.isNotEmpty()) packages.add(value)
            }
        }
        val regions = ArrayList<GameRegion>()
        item.optJSONArray("regions")?.let { list ->
            for (position in 0 until list.length()) {
                val region = list.optJSONObject(position) ?: continue
                regions.add(
                    GameRegion(
                        id = region.optString("id"),
                        name = region.optString("name"),
                        target = region.optString("target"),
                    ),
                )
            }
        }
        out.add(
            GameItem(
                id = item.optString("id"),
                name = subscriptionName(item.optString("name"), item.optString("url"), item.optInt("id")),
                category = item.optString("category"),
                short = item.optString("short"),
                installed = item.optBoolean("installed"),
                packages = packages,
                icon = item.optString("icon").ifEmpty { null },
                regions = regions,
            ),
        )
    }
    return out
}

fun readSubscriptions(): List<SubItem> {
    val array = AppController.subscriptionsJson()
    val out = ArrayList<SubItem>(array.length())
    for (index in 0 until array.length()) {
        val item = array.optJSONObject(index) ?: continue
        out.add(
            SubItem(
                id = item.optInt("id"),
                url = item.optString("url"),
                name = subscriptionName(item.optString("name"), item.optString("url"), item.optInt("id")),
                count = item.optInt("count"),
                format = item.optString("format"),
                importedAt = item.optString("importedAt"),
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
    var games by mutableStateOf<List<GameItem>>(emptyList())
        private set
    var gamesLoading by mutableStateOf(true)
        private set
    var subscriptions by mutableStateOf<List<SubItem>>(emptyList())
        private set
    var message by mutableStateOf<String?>(null)
        private set
    var busyLabel by mutableStateOf<String?>(null)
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

    fun refreshGames(force: Boolean = false) {
        if (force) gamesLoading = true
        scope.launch {
            runCatching { withContext(Dispatchers.IO) { readGames() } }
                .onSuccess { games = it }
                .onFailure { message = "读取游戏列表失败：${it.message}" }
            gamesLoading = false
        }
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

    fun connect(scopeName: String, gameId: String? = null, regionId: String? = null) {
        pendingScope = scopeName
        val busy = snapshot?.busy
        if (busy != null) {
            message = "正在处理：$busy，请稍后"
            return
        }
        if (scopeName == "game" && gameId == null) {
            message = "先在游戏页选一款游戏"
            return
        }
        val current = snapshot
        if (current?.connected == true && current.scope == scopeName) {
            message = if (scopeName == "rule") "已经是规则代理" else "已经是全局代理"
            return
        }
        // 换模式由服务端处理：它收到不同范围会先停旧连接再重建，界面不用自己停机等待。
        proceedConnect(scopeName, gameId, regionId)
    }
    private fun proceedConnect(scopeName: String, gameId: String?, regionId: String?) {
        scope.launch {
            if (scopeName == "game") {
                busyLabel = "正在准备游戏分流…"
                val patch = JSONObject()
                    .put("gamePackages", JSONArray().put(gameId))
                    .put("gameRegion", regionId ?: "")
                runCatching { withContext(Dispatchers.IO) { AppController.updateSettings(patch) } }
                    .onFailure {
                        message = "准备分流失败：${it.message}"
                        busyLabel = null
                        return@launch
                    }
            }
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
            MihomoVpnService.cancelPreNotification(activity)
            message = "无法启动代理服务：${it.message}"
        }
    }

    fun disconnect() {
        scope.launch {
            busyLabel = "正在断开…"
            runCatching {
                withContext(Dispatchers.IO) {
                    activity.startService(
                        Intent(activity, MihomoVpnService::class.java)
                            .setAction(MihomoVpnService.ACTION_STOP),
                    )
                }
            }.onFailure { message = "断开失败：${it.message}" }
            // 服务没起来时可能只留了一条占位通知：断开顺手清掉。
            MihomoVpnService.cancelPreNotification(activity)
            busyLabel = null
            message = "已停止代理"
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

    // ------------------------------------------------------------ 订阅

    fun importSubscription(url: String) {
        val target = url.trim()
        if (target.isEmpty()) {
            message = "请先填写订阅链接"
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
                .onSuccess { message = "订阅已导入" }
            refreshSubscriptions()
            refreshSnapshot()
        }
    }

    fun refreshSubscription(id: Int) {
        scope.launch {
            busyLabel = "正在刷新订阅…"
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.refreshSubscription(id) }
            }
            busyLabel = null
            result
                .onFailure { message = "刷新失败：${it.message}" }
                .onSuccess { message = "订阅已刷新" }
            refreshSubscriptions()
            refreshSnapshot()
        }
    }

    fun removeSubscription(id: Int) {
        scope.launch {
            val result = runCatching {
                withContext(Dispatchers.IO) { AppController.removeSubscription(id) }
            }
            result
                .onFailure { message = "删除失败：${it.message}" }
                .onSuccess { message = "订阅已删除" }
            refreshSubscriptions()
            refreshSnapshot()
        }
    }

    // ------------------------------------------------------------ 设置

    fun saveSettings(autoSelect: Boolean, interval: Int, testUrl: String) {
        scope.launch {
            val patch = JSONObject()
                .put("autoSelect", autoSelect)
                .put("autoInterval", interval)
                .put("testUrl", testUrl.trim())
            runCatching { withContext(Dispatchers.IO) { AppController.updateSettings(patch) } }
                .onFailure { message = "保存失败：${it.message}" }
                .onSuccess { message = "设置已保存" }
            refreshSnapshot()
        }
    }

    // ------------------------------------------------------------ 启动游戏

    fun launchGame(id: String) {
        val pkg = runCatching { GameLibrary.packageFor(activity, id) }.getOrNull()
        if (pkg.isNullOrEmpty()) {
            message = "找不到这款游戏的启动入口"
            return
        }
        val intent = activity.packageManager.getLaunchIntentForPackage(pkg)
        if (intent == null) {
            message = "找不到这款游戏的启动入口"
            return
        }
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { activity.startActivity(intent) }
            .onFailure { message = "启动失败：${it.message}" }
    }

    fun regionName(code: String): String = XfCore.regionLabel(code)

    fun openUrl(url: String) {
        runCatching {
            activity.startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url)))
        }.onFailure { message = "没有可用的浏览器" }
    }
}
