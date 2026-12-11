package com.xiaofengxfc.xfaccelerator

import android.content.Intent
import android.os.Bundle
import android.net.VpnService
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import com.xiaofengxfc.xfaccelerator.ui.GamesScreen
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
 * 应用入口：代理、游戏、节点、设置四页，外加全局的提示条。
 *
 * 界面只读 [AppController] 的状态、只调它导出的动作；VPN 授权与
 * 前台服务的生命周期仍由平台代码负责。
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
        val connectOnOpen = intent?.getBooleanExtra(EXTRA_CONNECT, false) ?: false
        UpdateManager.attach(this)
        // 只有更新服务发出的 action 才交给更新器：普通启动的 MAIN intent 也在
        // `intent.action` 里，误判会让应用一启动就弹「下载失败」。
        handleUpdateIntent(intent)
        setContent {
            XfTheme {
                AppShell(this, connectOnOpen)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleUpdateIntent(intent)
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

    /** 界面进后台：已连接时循环继续跑（切到游戏后仍要选路），未连接才停，省电。 */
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
    NavEntry("games", "游戏"),
    NavEntry("nodes", "节点"),
    NavEntry("settings", "设置"),
)

@Composable
private fun AppShell(activity: ComponentActivity, connectOnOpen: Boolean) {
    val scope = rememberCoroutineScope()
    val state = remember { XfUiState(activity, scope) }
    var tab by remember { mutableStateOf("home") }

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
        state.refreshGames()
        state.refreshSubscriptions()
        // 磁贴点按进来的情况：直接开始连接，不用用户再点一次。
        if (connectOnOpen) {
            if (VpnService.prepare(activity) == null) {
                state.connect("global")
            } else {
                state.showMessage("首次使用需要先授权 VPN")
            }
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
                .statusBarsPadding(),
        ) {
            Column(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f)) {
                    when (tab) {
                        "games" -> GamesScreen(state)
                        "nodes" -> NodesScreen(state)
                        "settings" -> SettingsScreen(state)
                        else -> HomeScreen(state, onGoGames = { tab = "games" })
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
                            .padding(horizontal = 16.dp, vertical = 8.dp)
                            .navigationBarsPadding(),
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
