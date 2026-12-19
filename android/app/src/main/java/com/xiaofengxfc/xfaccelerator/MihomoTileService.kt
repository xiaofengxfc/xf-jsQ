package com.xiaofengxfc.xfaccelerator

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.drawable.Icon
import android.net.VpnService
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.util.Log
import android.widget.Toast
import androidx.core.content.ContextCompat

/**
 * 控制中心（快捷设置）磁贴：不打开 App 也能开 / 关加速。
 *
 * 状态来源和界面完全一致：[MihomoVpnService] 每次连接状态变化都会发 ACTION_STATE 广播，
 * 磁贴只在控制中心展开期间（onStartListening ~ onStopListening）注册这个广播，收起后自动注销。
 */
class MihomoTileService : TileService() {
    companion object {
        private const val TAG = "XFTile"
        private const val LABEL = "XF 代理"
        private const val PENDING_TIMEOUT_MS = 3000L

        // 磁贴状态完全来自本进程内的 AppController / MihomoManager，不需要额外持久化：
        // VPN 服务、内核和磁贴跑在同一个进程里，进程被回收时连接本来也已经断开。
    }

    private var receiving = false

    /** 点下去之后、服务广播回来之前先按用户意图显示，避免出现“点了没反应”的一帧。 */
    private var pending: String? = null

    /** 每次操作递增，用来丢弃上一次操作遗留的超时回调。 */
    private var attempt = 0

    /**
     * 最近一次由磁贴发起的操作（connect / stop）。
     * pending 只用来显示转圈，3 秒即清；结果广播可能几十秒后才到，
     * 所以是否提示结果要看这个字段，不看 pending。
     */
    private var lastAction: String? = null

    private val handler = Handler(Looper.getMainLooper())

    private val stateReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            when (intent?.action) {
                // 自动/手动换了节点：只刷新副标题，不动进行中的点按状态（G3）。
                MihomoVpnService.ACTION_NODE -> render()
                MihomoVpnService.ACTION_STATE -> {
                    val state = intent.getStringExtra(MihomoVpnService.EXTRA_STATE)
                    val message = intent.getStringExtra(MihomoVpnService.EXTRA_MESSAGE)
                    // 磁贴自己发起的操作才提示结果；后台/界面发起的广播不该刷屏。
                    // 用 lastAction 而不是 pending：慢连接的结果要在转圈停掉之后才到。
                    val action = lastAction
                    lastAction = null
                    pending = null
                    attempt++
                    render()
                    when (state) {
                        "connected" -> if (action == "connect") toast("代理已开启")
                        "disconnected" -> if (action == "stop") toast("已停止代理")
                        "error" -> if (action == "connect") {
                            toast("连接失败：" + (message ?: "未知原因").replace('\n', ' ').take(30))
                        }
                    }
                }
            }
        }
    }

    override fun onTileAdded() {
        super.onTileAdded()
        AppController.ensureInit(applicationContext)
        render()
    }

    override fun onStartListening() {
        super.onStartListening()
        // 冷启动时磁贴先于界面存在，这里补一次初始化，否则读不到订阅节点。
        AppController.ensureInit(applicationContext)
        if (!receiving) {
            try {
                ContextCompat.registerReceiver(
                    this,
                    stateReceiver,
                    IntentFilter().apply {
                        addAction(MihomoVpnService.ACTION_STATE)
                        addAction(MihomoVpnService.ACTION_NODE)
                    },
                    ContextCompat.RECEIVER_NOT_EXPORTED
                )
                receiving = true
            } catch (error: Exception) {
                Log.w(TAG, "注册状态广播失败", error)
            }
        }
        render()
    }

    override fun onStopListening() {
        if (receiving) {
            try {
                unregisterReceiver(stateReceiver)
            } catch (_: Exception) {
            }
            receiving = false
        }
        super.onStopListening()
    }

    override fun onClick() {
        super.onClick()
        // 进程被系统回收后点磁贴：系统可能直接回调 onClick 而不先走 onStartListening，
        // 这里必须自己补一次初始化，否则 nodes / prefs 还是空的（会误报「还没有订阅」，
        // 或者在建连时撞上未初始化的 lateinit）。
        AppController.ensureInit(applicationContext)
        // 锁屏时点磁贴必须先解锁，否则后面的授权页会被系统挡住。
        // unlockAndRun 是 Android 14 才加的 API，低版本直接执行（minSdk 28）。
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            unlockAndRun { toggle() }
        } else {
            toggle()
        }
    }

    private fun toggle() {
        // 解锁后 / 从后台冷启动时再兜一次：初始化只做一次，重复调用无副作用。
        AppController.ensureInit(applicationContext)
        if (AppController.nodes.isEmpty()) {
            // 没有订阅连不上，直接把 App 打开让用户导入，磁贴副标题同时给出原因。
            toast("还没有节点订阅，正在打开应用")
            openApp(connectOnOpen = false)
            return
        }
        val kernelUp = MihomoManager.running
        if (AppController.connected && kernelUp) {
            toast("正在停止代理服务…")
            beginPending("stop")
            stopVpnService()
            return
        }
        if (AppController.connected) {
            // 内核已经不在了但状态没清干净：先断开，下一次点击就是干净的重连。
            toast("正在停止代理服务…")
            beginPending("stop")
            stopVpnService()
            return
        }
        if (AppController.connecting) {
            // 上一次点击还在连接中：给个提示，别让用户以为没反应又点一次。
            toast("正在连接，请稍候…")
            return
        }
        if (VpnService.prepare(this) != null) {
            // 还没授权 VPN：Service 里拿不到授权结果，交给 App 的授权流程接着连接。
            toast("需要授权 VPN，正在打开应用")
            openApp(connectOnOpen = true)
            return
        }
        // 启动内核要几秒，先立刻告诉用户"正在启动服务"，
        // 不然点完磁贴只有副标题变化，看起来像没响应。
        toast("正在启动代理服务…")
        beginPending("connect")
        if (!startVpnService()) {
            pending = null
            toast("正在打开应用完成连接…")
            openApp(connectOnOpen = true)
        }
    }

    /** 磁贴上的即时提示：点击后立刻给反馈，不用等广播回来。 */
    private fun toast(message: String) {
        try {
            // 留一条日志：真机上没法从截图稳定抓到 Toast，排障时靠它确认提示确实弹出过。
            Log.i(TAG, "提示: " + message)
            handler.post {
                Toast.makeText(applicationContext, message, Toast.LENGTH_SHORT).show()
            }
        } catch (error: Exception) {
            Log.w(TAG, "显示提示失败: " + message, error)
        }
    }

    private fun beginPending(kind: String) {
        pending = kind
        // 记下「这次操作是磁贴发起的」：pending 只负责磁贴上的转圈状态，
        // 3 秒后会为了不一直转圈而清掉；但内核慢的时候连接要几十秒，
        // 结果广播到达时 pending 早已为 null，失败提示就被吞掉了。
        lastAction = kind
        attempt++
        val mine = attempt
        render()
        handler.postDelayed({
            if (mine == attempt) {
                pending = null
                render()
            }
        }, PENDING_TIMEOUT_MS)
    }

    private fun startVpnService(): Boolean {
        return try {
            // 先占上连接状态：服务拉起前的空窗里，启动预热的测速线程不能再拉起临时内核。
            AppController.beginConnect()
            // 先占位一条「正在连接…」的通知：点击到 startForeground 之间还隔着服务启动，
            // 磁贴又是从后台拉起前台服务，空窗更明显。
            MihomoVpnService.postConnecting(applicationContext)
            ContextCompat.startForegroundService(
                this,
                Intent(this, MihomoVpnService::class.java)
                    .setAction(MihomoVpnService.ACTION_START)
                    // 磁贴默认按规则代理启动。
                    .putExtra(MihomoVpnService.EXTRA_SCOPE, "rule")
            )
            true
        } catch (error: Exception) {
            // Android 12+ 限制从后台拉起前台服务。磁贴点击正常算用户操作，
            // 万一被拦下来就退回打开 App，保证用户仍然能连上。
            Log.w(TAG, "startForegroundService 被拒绝，改为打开 App", error)
            AppController.cancelConnecting()
            MihomoVpnService.cancelPreNotification(applicationContext)
            false
        }
    }

    private fun stopVpnService() {
        val intent = Intent(this, MihomoVpnService::class.java).setAction(MihomoVpnService.ACTION_STOP)
        try {
            // 服务已经在跑，给运行中的服务发指令不受后台启动限制。
            startService(intent)
        } catch (error: Exception) {
            Log.w(TAG, "发送断开指令失败，直接停服务", error)
            try {
                stopService(Intent(this, MihomoVpnService::class.java))
            } catch (_: Exception) {
            }
        }
    }

    /** 拉起 App；connectOnOpen 为 true 时，App 打开后会自动走 VPN 授权并连接。 */
    private fun openApp(connectOnOpen: Boolean) {
        val intent = Intent(this, ComposeActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            if (connectOnOpen) putExtra(ComposeActivity.EXTRA_CONNECT, true)
        }
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                val pendingIntent = PendingIntent.getActivity(
                    this, 0, intent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
                )
                startActivityAndCollapse(pendingIntent)
            } else {
                @Suppress("DEPRECATION")
                startActivityAndCollapse(intent)
            }
        } catch (error: Exception) {
            Log.w(TAG, "从磁贴打开 App 失败", error)
            try {
                // intent 已经带 NEW_TASK，Service 里也能直接拉起界面。
                startActivity(intent)
            } catch (_: Exception) {
            }
        }
    }

    private fun render() {
        val tile = qsTile ?: return
        val kernelUp = MihomoManager.running
        val connected = AppController.connected && kernelUp
        val interrupted = AppController.connected && !kernelUp
        val noNodes = AppController.nodes.isEmpty()
        val error = AppController.lastError

        val state: Int
        val subtitle: String
        when {
            pending == "stop" -> {
                state = Tile.STATE_INACTIVE
                subtitle = "正在断开…"
            }
            pending == "connect" || AppController.connecting -> {
                state = Tile.STATE_INACTIVE
                subtitle = "连接中…"
            }
            connected -> {
                state = Tile.STATE_ACTIVE
                subtitle = "代理中 · " + (AppController.selected ?: "自动选择")
            }
            interrupted -> {
                state = Tile.STATE_INACTIVE
                subtitle = "连接已中断，点按重连"
            }
            noNodes -> {
                state = Tile.STATE_INACTIVE
                subtitle = "还没有节点订阅"
            }
            error != null -> {
                state = Tile.STATE_INACTIVE
                subtitle = "上次失败：" + error.replace('\n', ' ').take(28)
            }
            else -> {
                state = Tile.STATE_INACTIVE
                subtitle = "未代理"
            }
        }

        tile.label = LABEL
        // 副标题是 Android 10 才有的，更老的系统只靠图标状态区分。
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) tile.subtitle = subtitle
        tile.state = state
        tile.icon = Icon.createWithResource(this, R.drawable.ic_tile_xf)
        tile.updateTile()
    }
}
