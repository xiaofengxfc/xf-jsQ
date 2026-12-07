package com.xiaofengxfc.xfaccelerator

import android.os.Bundle
import android.content.Intent
import android.net.VpnService
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Button
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Compose 界面（迁移中）：验证"渲染 + 读本机数据 + 调 Rust"三件事都通。
 *
 * 现状是两页：**状态**（订阅节点与区域判定）和**游戏库**（内置手游清单 + Rust 算出的区服数）。
 * 等这两页验证稳定，再把 [MainActivity] 的 WebView 整体替换掉。
 */
class ComposeActivity : ComponentActivity() {
    companion object {
        /** 磁贴点按打开 App 时带这个 extra：界面直接进加速页并开始连接。 */
        const val EXTRA_CONNECT = "vpn_connect"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // 加速页和节点列表都依赖 AppController 的初始化状态。
        AppController.ensureInit(applicationContext)
        // 磁贴点按时会带着这个 extra 打开 App：期望直接开始连接。
        val connectOnOpen = intent?.getBooleanExtra(EXTRA_CONNECT, false) ?: false
        UpdateManager.attach(this)
        // 只有更新服务发出的 action 才交给更新器：普通启动的 MAIN intent 也在
        // `intent.action` 里，误判会让应用一启动就弹「下载失败」。
        handleUpdateIntent(intent)
        setContent {
            MaterialTheme {
                MigrationScreen(this, connectOnOpen)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleUpdateIntent(intent)
    }

    /** 下载完成 / 失败的通知点进来时，统一在这里分发。 */
    private fun handleUpdateIntent(intent: Intent?) {
        when (intent?.action) {
            UpdateManager.ACTION_DONE -> UpdateManager.onDownloaded(this, intent)
            UpdateManager.ACTION_ERROR -> UpdateManager.onDownloadFailed(this, intent)
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        // 用户从「未知来源」授权页返回：继续安装已下载的包。
        if (requestCode == UpdateManager.REQUEST_UNKNOWN_SOURCES &&
            resultCode == android.app.Activity.RESULT_OK
        ) {
            UpdateManager.retryPendingInstall(this)
        }
    }
}

@Composable
fun MigrationScreen(activity: ComponentActivity, connectOnOpen: Boolean = false) {
    var tab by remember { mutableStateOf(if (connectOnOpen) 1 else 0) }
    Column(modifier = Modifier.fillMaxSize().statusBarsPadding()) {
        TabRow(selectedTabIndex = tab) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("状态") })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("加速") })
            Tab(selected = tab == 2, onClick = { tab = 2 }, text = { Text("游戏库") })
            Tab(selected = tab == 3, onClick = { tab = 3 }, text = { Text("设置") })
        }
        when (tab) {
            0 -> StatusPage(activity)
            1 -> AcceleratePage(activity, connectOnOpen)
            2 -> LibraryPage(activity)
            else -> SettingsPage()
        }
    }
}

@Composable
private fun StatusPage(activity: ComponentActivity) {
    val version = XfCore.version()
    var url by remember { mutableStateOf("") }
    var message by remember { mutableStateOf("") }
    var revision by remember { mutableStateOf(0) }
    val scope = rememberCoroutineScope()
    // 真实的订阅节点：走 NodeStore 读本机缓存，和 WebView 界面同一份数据源。
    val nodes = remember(revision) {
        NodeStore.loadSubscriptions(activity)
            .flatMap { it.nodes }
            .map { node -> node.name to XfCore.regionOf(node.name) }
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        item {
            Text("XF Accelerator", style = MaterialTheme.typography.headlineSmall)
            Text("Rust 核心 $version", style = MaterialTheme.typography.bodyMedium)
            Text("节点 ${nodes.size} 个", style = MaterialTheme.typography.bodyMedium)
        }
        item {
            OutlinedTextField(
                value = url,
                onValueChange = { url = it },
                label = { Text("订阅链接") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = {
                        val target = url.trim()
                        if (target.isEmpty()) {
                            message = "请先填订阅链接"
                            return@Button
                        }
                        message = "导入中…"
                        scope.launch {
                            message = withContext(Dispatchers.IO) {
                                try {
                                    // HTTP 走 Kotlin，解析走 Rust（两端同一套协议规则）。
                                    val result = SubscriptionParser.fetch(target)
                                    NodeStore.save(
                                        activity,
                                        result.nodes,
                                        SubscriptionMeta(
                                            url = target,
                                            importedAt = result.importedAt,
                                            format = result.format,
                                            count = result.nodes.size,
                                        ),
                                    )
                                    revision += 1
                                    "导入成功：${result.nodes.size} 个节点"
                                } catch (error: Throwable) {
                                    "导入失败：" + (error.message ?: error.toString())
                                }
                            }
                        }
                    },
                ) { Text("导入订阅") }
            }
            if (message.isNotEmpty()) {
                Text(message, style = MaterialTheme.typography.bodySmall)
            }
        }
        items(nodes.size) { index ->
            val (name, region) = nodes[index]
            Row(modifier = Modifier.fillMaxWidth()) {
                Text(
                    if (region.isEmpty()) "?" else region,
                    modifier = Modifier.padding(end = 12.dp),
                )
                Text(name)
            }
        }
    }
}

/**
 * 加速页：连接/断开。VPN 授权与 VpnService 生命周期仍是平台代码，
 * 这里只做界面；节点选择、测速、自愈仍由现有 [AppController] 负责。
 */
@Composable
private fun AcceleratePage(activity: ComponentActivity, autoConnect: Boolean = false) {
    var connected by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf("") }
    val nodeCount = remember { AppController.nodes.size }
    val launcher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) { result ->
        if (result.resultCode == android.app.Activity.RESULT_OK) {
            startVpnService(activity)
            connected = true
            message = "已发起连接"
        } else {
            message = "未授权 VPN，无法加速"
        }
    }

    fun connectNow() {
        if (nodeCount == 0) {
            message = "没有节点，先导入订阅"
            return
        }
        val prepare = VpnService.prepare(activity)
        if (prepare != null) {
            launcher.launch(prepare)
        } else {
            startVpnService(activity)
            connected = true
            message = "已发起连接"
        }
    }

    // 磁贴点按进来的情况：直接开始连接，不用用户再点一次。
    LaunchedEffect(autoConnect) {
        if (autoConnect && !connected) connectNow()
    }

    Column(modifier = Modifier.fillMaxSize().padding(16.dp)) {
        Text("加速", style = MaterialTheme.typography.headlineSmall)
        Text(if (connected) "已连接" else "未连接", style = MaterialTheme.typography.titleMedium)
        Text("可用节点 $nodeCount 个", style = MaterialTheme.typography.bodyMedium)
        if (nodeCount == 0) {
            Text("请先在「状态」页导入订阅", style = MaterialTheme.typography.bodySmall)
        }
        Button(
            onClick = {
                if (connected) {
                    activity.startService(
                        Intent(activity, MihomoVpnService::class.java)
                            .setAction(MihomoVpnService.ACTION_STOP),
                    )
                    connected = false
                    message = "已断开"
                } else {
                    connectNow()
                }
            },
            modifier = Modifier.padding(vertical = 12.dp),
        ) { Text(if (connected) "断开加速" else "开始加速") }
        if (message.isNotEmpty()) {
            Text(message, style = MaterialTheme.typography.bodySmall)
        }
    }
}

private fun startVpnService(activity: ComponentActivity) {
    ContextCompat.startForegroundService(
        activity,
        Intent(activity, MihomoVpnService::class.java)
            .setAction(MihomoVpnService.ACTION_START)
            .putExtra(MihomoVpnService.EXTRA_SCOPE, "global"),
    )
}

/** 设置页：当前生效的值可读，常用的两项可直接改。 */
@Composable
private fun SettingsPage() {
    val prefs = AppController.prefs
    var autoSelect by remember { mutableStateOf(prefs.autoSelect) }
    var interval by remember { mutableStateOf(prefs.autoInterval.toString()) }
    var saved by remember { mutableStateOf("") }

    LazyColumn(
        modifier = Modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item { Text("设置", style = MaterialTheme.typography.headlineSmall) }
        item {
            Row(modifier = Modifier.fillMaxWidth()) {
                Text("当前线路", modifier = Modifier.padding(end = 16.dp))
                Text(prefs.selectedNode.ifEmpty { "自动" })
            }
        }
        item {
            Row(modifier = Modifier.fillMaxWidth()) {
                Text("自动选路", modifier = Modifier.padding(end = 16.dp))
                Switch(
                    checked = autoSelect,
                    onCheckedChange = {
                        autoSelect = it
                        prefs.autoSelect = it
                        saved = if (it) "已开启自动选路" else "已关闭自动选路"
                    },
                )
            }
        }
        item {
            OutlinedTextField(
                value = interval,
                onValueChange = { interval = it.filter { char -> char.isDigit() }.take(4) },
                label = { Text("测速间隔（秒）") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        item {
            Button(
                onClick = {
                    val value = interval.toIntOrNull()
                    if (value == null || value < 10) {
                        saved = "测速间隔至少 10 秒"
                    } else {
                        prefs.autoInterval = value
                        saved = "已保存：测速间隔 $value 秒"
                    }
                },
            ) { Text("保存") }
        }
        if (saved.isNotEmpty()) {
            item { Text(saved, style = MaterialTheme.typography.bodySmall) }
        }
        item {
            Text("测速目标：${prefs.testUrl.ifEmpty { "默认" }}", style = MaterialTheme.typography.bodySmall)
            Text(
                "固定节点：${if (prefs.pinnedNode) "开" else "关"}",
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

/** 内置手游清单：`assets/www/catalog.json` 的 `android` 数组（38 款）。 */private fun loadCatalog(activity: ComponentActivity): List<Triple<String, String, String>> {
    val text = activity.assets.open("www/catalog.json")
        .bufferedReader(Charsets.UTF_8)
        .use { it.readText() }
    val array = org.json.JSONObject(text).optJSONArray("android") ?: return emptyList()
    val out = ArrayList<Triple<String, String, String>>(array.length())
    for (index in 0 until array.length()) {
        val item = array.optJSONObject(index) ?: continue
        val id = item.optString("id").trim()
        if (id.isEmpty()) continue
        out.add(Triple(id, item.optString("name").trim(), item.optString("category").trim()))
    }
    return out
}

@Composable
private fun LibraryPage(activity: ComponentActivity) {
    val games = remember { loadCatalog(activity) }
    LazyColumn(
        modifier = Modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        item { Text("游戏库 ${games.size} 款", style = MaterialTheme.typography.titleMedium) }
        items(games.size) { index ->
            val (id, name, category) = games[index]
            // 区服数是 Rust 算的：无区服的游戏这里会是 0，界面就不显示区服选择。
            val regions = XfCore.regionsOf(id).size
            Row(modifier = Modifier.fillMaxWidth()) {
                Text(name, modifier = Modifier.padding(end = 8.dp))
                Text(category, style = MaterialTheme.typography.bodySmall)
                if (regions > 0) {
                    Text("  $regions 个区服", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
