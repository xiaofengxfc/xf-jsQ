package com.xiaofengxfc.xfaccelerator

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.xiaofengxfc.xfaccelerator.ui.Border
import com.xiaofengxfc.xfaccelerator.ui.BottomNav
import com.xiaofengxfc.xfaccelerator.ui.NavEntry
import com.xiaofengxfc.xfaccelerator.ui.HomeScreen
import com.xiaofengxfc.xfaccelerator.ui.NodesScreen
import com.xiaofengxfc.xfaccelerator.ui.SettingsScreen
import com.xiaofengxfc.xfaccelerator.ui.SurfaceSoft
import com.xiaofengxfc.xfaccelerator.ui.TextFaint
import com.xiaofengxfc.xfaccelerator.ui.TextMain
import com.xiaofengxfc.xfaccelerator.ui.XfTheme
import com.xiaofengxfc.xfaccelerator.ui.XfUiState
import kotlinx.coroutines.delay

/**
 * 应用入口：加速、节点、设置三页，外加全局的提示条。
 *
 * 界面只读 [AppController] 的状态、只调它导出的动作；VPN 授权与
 * 前台服务的生命周期仍由平台代码负责。
 */
class ComposeActivity : ComponentActivity() {
    companion object {
        /** 磁贴点按打开 App 时带这个 extra：界面直接进加速页并开始连接。 */
        const val EXTRA_CONNECT = "vpn_connect"
    }

    /**
     * 磁贴经通知/onNewIntent 拉起的连接请求计数：界面首帧与已在运行的界面
     * 都要消费它，否则 App 在后台时点磁贴走 onNewIntent 会什么都不发生。
     */
    private val connectRequests = mutableStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // 加速页和节点列表都依赖 AppController 的初始化状态。
        AppController.ensureInit(applicationContext)
        UpdateManager.attach(this)
        consumeIntentIntent(intent, coldStart = true)
        setContent {
            XfTheme {
                AppShell(this, connectRequests)
            }
        }
        // 更新完成后首次打开要看到这一版的更新日志；上次下载了没装完的包要能继续安装。
        window.decorView.post {
            UpdateManager.showWhatsNewIfNeeded(this)
            UpdateManager.hasDownloadedFile(this)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        consumeIntentIntent(intent, coldStart = false)
    }

    private fun consumeIntentIntent(intent: Intent?, coldStart: Boolean) {
        if (intent?.getBooleanExtra(EXTRA_CONNECT, false) == true) {
            connectRequests.value += 1
            intent.removeExtra(EXTRA_CONNECT)
        }
        // 只有更新服务发出的 action 才交给更新器：普通启动的 MAIN intent 也在
        // `intent.action` 里，误判会让应用一启动就弹「下载失败」。
        handleUpdateIntent(intent)
        if (intent?.getBooleanExtra(UpdateManager.EXTRA_OPEN_UPDATE, false) == true) {
            intent.removeExtra(UpdateManager.EXTRA_OPEN_UPDATE)
            // 已经在运行界面时点「下载完成」通知：接着走安装流程。
            if (!coldStart) UpdateManager.hasDownloadedFile(this)
        }
    }

    /**
     * 界面进前台：恢复周期测速并补测一次。
     *
     * 这两个回调以前没人调，`AppController.appVisible` 永远是 false——
     * 结果未连接时前台也不测速（节点页一直是 --），后台断开后测速循环被停掉就再也起不来。
     */
    override fun onStart() {
        super.onStart()
        AppController.ensureInit(applicationContext)
        AppController.onAppForeground()
    }

    /** 界面进后台：已连接时循环继续跑（切到后台后仍要选路），未连接才停，省电。 */
    override fun onStop() {
        AppController.onAppBackground()
        super.onStop()
    }

    /** 界面销毁时把更新广播的接收器一起摘掉，别留一个指向已死 Activity 的注册。 */
    override fun onDestroy() {
        UpdateManager.detach()
        super.onDestroy()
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

private val navEntries = listOf(
    NavEntry("home", "代理"),
    NavEntry("nodes", "节点"),
    NavEntry("settings", "设置"),
)

@Composable
private fun AppShell(activity: ComponentActivity, connectRequests: MutableState<Int>) {
    val scope = rememberCoroutineScope()
    val state = remember { XfUiState(activity, scope) }
    var tab by remember { mutableStateOf("home") }
    val connectRequest by connectRequests

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) { result ->
        if (result.resultCode == android.app.Activity.RESULT_OK) {
            state.onPermissionGranted()
        } else {
            state.showMessage("未授权 VPN，无法开启代理")
        }
    }
    state.onNeedPermission = { intent -> permissionLauncher.launch(intent) }
    // Android 13 起前台服务的通知也要通知权限：没有它，连上了通知栏什么也没有。
    val notificationLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { state.onNotificationPermissionResult() }
    state.onNeedNotificationPermission = {
        notificationLauncher.launch(android.Manifest.permission.POST_NOTIFICATIONS)
    }

    LaunchedEffect(Unit) {
        state.poll()
        state.refreshSubscriptions()
    }

    // 磁贴点按进来的情况：按磁贴默认的规则代理开始连接；首次未授权时由
    // state.connect 拉起 VPN 授权页，授权成功后接着连，不再只显示一句提示。
    LaunchedEffect(connectRequest) {
        if (connectRequest > 0) {
            tab = "home"
            state.connect("rule")
        }
    }

    // 提示 3 秒后自动消失，不用手动关。
    LaunchedEffect(state.message) {
        val current = state.message ?: return@LaunchedEffect
        delay(3000)
        if (state.message == current) state.clearMessage()
    }

    Scaffold(
        containerColor = com.xiaofengxfc.xfaccelerator.ui.Bg,
        bottomBar = {
            BottomNav(entries = navEntries, selected = tab, onSelect = { tab = it })
        },
    ) { padding ->
        Box(
            Modifier
                .fillMaxSize()
                .padding(padding)
                .imePadding(),
        ) {
            Column(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f)) {
                    when (tab) {
                        "nodes" -> NodesScreen(state)
                        "settings" -> SettingsScreen(state)
                        else -> HomeScreen(state)
                    }
                }
                state.busyLabel?.let { label ->
                    Surface(
                        color = SurfaceSoft,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(
                            label,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                            style = MaterialTheme.typography.labelMedium,
                            color = TextFaint,
                        )
                    }
                }
                state.message?.let { text ->
                    Surface(
                        color = com.xiaofengxfc.xfaccelerator.ui.TextMain,
                        shape = RoundedCornerShape(12.dp),
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 8.dp),
                    ) {
                        Text(
                            text,
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                            style = MaterialTheme.typography.bodySmall,
                            color = androidx.compose.ui.graphics.Color.White,
                        )
                    }
                }
            }
        }
    }
}
