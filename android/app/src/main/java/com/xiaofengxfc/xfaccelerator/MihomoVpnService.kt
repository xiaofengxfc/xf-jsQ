package com.xiaofengxfc.xfaccelerator

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import android.util.Log
import androidx.core.content.ContextCompat

class MihomoVpnService : VpnService() {
    companion object {
        const val ACTION_START = "com.xiaofengxfc.xfaccelerator.action.START"
        const val ACTION_STOP = "com.xiaofengxfc.xfaccelerator.action.STOP"
        const val ACTION_STATE = "com.xiaofengxfc.xfaccelerator.action.STATE"
        const val EXTRA_STATE = "state"
        const val EXTRA_MESSAGE = "message"

        /** 节点变化（自动选路或手动切换）时发一次，磁贴展开期间据此重绘副标题（G3）。 */
        const val ACTION_NODE = "com.xiaofengxfc.xfaccelerator.action.NODE"

        /** 本次连接范围：global = 整机加速，game = 只加速选中的应用。 */
        const val EXTRA_SCOPE = "scope"
        const val NOTIFICATION_ID = 1001
        private const val CHANNEL_ID = "xf_vpn"
        private const val TAG = "XFVpnService"

        /** 运行中的服务实例：节点变了由 AppController 通过它刷新通知栏（G3）。 */
        @Volatile
        private var instance: MihomoVpnService? = null

        /** 通知栏显示实际在用的线路，不能停在连接那一刻的节点名。 */
        fun updateNode(node: String?) {
            instance?.refreshNode(node)
        }

        /**
         * 自愈失败、订阅变更时由 AppController 调用：把 VPN 彻底停掉，别让界面显示"已加速"却没网。
         *
         * 返回 false 表示此刻没有运行中的服务实例，调用方要自己走 [AppController.disconnect]。
         * 只停内核和 tun2socks 而不关 VpnService，会留下一个没有出口的 TUN：所有流量继续被
         * 塞进没人读的 fd，整机断网，而且服务的 started 仍为 true，同范围重连会被直接忽略。
         */
        fun requestStop(): Boolean {
            val current = instance ?: return false
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                runCatching { current.stopVpn(silent = true) }
            }
            return true
        }
    }

    private var vpnInterface: ParcelFileDescriptor? = null
    private var started = false
    /**
     * 已经有人在收尾了。
     *
     * establish 跑在后台线程，用户完全可能在接口还没建好时就按了停止：那时 stopVpn 读到的
     * vpnInterface 还是 null，谁都不会去关那个 fd。建立线程必须自己看这个标记再决定丢弃。
     */
    @Volatile
    private var stopping = false
    /**
     * 本实例进入停止流程时记下的连接代际，-1 表示还没走过 stopVpn。
     *
     * 留着它是为了 onDestroy：stopSelf() 之后、onDestroy 送达之前，完全可能又收到一次
     * ACTION_START 并在**同一个实例**上建起新连接（代际已经 +1）。那时 onDestroy 若拿
     * 当前代际去断言"还该断开"，就会把刚连上的新隧道拆掉——所以要用停止当时的那一代。
     */
    @Volatile
    private var stopGeneration = -1
    /** 当前这一轮连接的范围（global / rule / game），用于判断是否要按新模式重建。 */
    private var activeScope = ""
    /** 本次连接的范围文案（全局加速 / 仅加速 N 个游戏），和节点名一起拼成通知文本。 */
    private var scopeText = ""
    private var lastNotificationText = ""

    override fun onCreate() {
        super.onCreate()
        instance = this
        createChannel()
    }

    private fun createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val manager = getSystemService(NotificationManager::class.java)
            if (manager.getNotificationChannel(CHANNEL_ID) == null) {
                manager.createNotificationChannel(
                    NotificationChannel(CHANNEL_ID, getString(R.string.vpn_notification_channel), NotificationManager.IMPORTANCE_LOW).apply {
                        description = "显示代理连接状态"
                        setShowBadge(false)
                    }
                )
            }
        }
    }

    private fun buildNotification(text: String): Notification {
        val intent = Intent(this, ComposeActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val pending = PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setContentTitle("XF Accelerator")
            .setContentText(text)
            .setSmallIcon(R.drawable.ic_stat_xf)
            .setContentIntent(pending)
            .setOngoing(true)
            .build()
    }

    private fun notifyState(state: String, message: String) {
        sendBroadcast(Intent(ACTION_STATE).setPackage(packageName).putExtra(EXTRA_STATE, state).putExtra(EXTRA_MESSAGE, message))
        lastNotificationText = message
        val manager = getSystemService(NotificationManager::class.java)
        manager.notify(NOTIFICATION_ID, buildNotification(message))
    }

    private fun notificationText(node: String?): String {
        return (scopeText.ifBlank { "代理中" }) + " · " + (node ?: "自动选择")
    }

    private fun scopeLabel(scope: String): String {
        val region = AppController.activeRegion
        if (scope == "rule") return "规则代理"
        if (scope != "game") return "全局代理"
        val base = "仅加速 " + GameScanner.selected(this, AppController.prefs).size + " 个游戏"
        // 通知栏写上区服：从控制中心就能看出现在加速的是亚服还是美服。
        return if (region != null) base + " · " + region.name else base
    }

    /** 节点变化后刷新通知栏；文本没变就不打扰系统通知栏。 */
    fun refreshNode(node: String?) {
        if (!started || !AppController.connected) return
        val text = notificationText(node)
        if (text == lastNotificationText) return
        lastNotificationText = text
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, buildNotification(text))
        sendBroadcast(Intent(ACTION_NODE).setPackage(packageName))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action ?: ACTION_START
        // 范围跟着这次启动走：代理页/磁贴传 global，游戏页传 game，不再读设置项。
        val scope = when (intent?.getStringExtra(EXTRA_SCOPE)) {
            "game" -> "game"
            "rule" -> "rule"
            else -> "global"
        }
        Log.i(TAG, "onStartCommand action=" + action + " scope=" + scope)
        if (action == ACTION_STOP) {
            stopVpn()
            return START_NOT_STICKY
        }
        if (started) {
            // 同范围重复启动直接忽略；换范围（全局 ↔ 规则 ↔ 单游戏）就先停掉再按新范围重建。
            if (scope == activeScope) return START_NOT_STICKY
            AppController.log("切换代理模式: " + scopeLabel(activeScope) + " → " + scopeLabel(scope))
            // 隧道会短暂消失：告诉健康检查别把这当成掉线。
            AppController.restarting = true
            stopVpn(silent = true)
            Thread {
                // 等旧内核退出、端口与 TUN 释放，否则新内核会撞端口或启动超时。
                try {
                    Thread.sleep(1800)
                } catch (_: InterruptedException) {
                    return@Thread
                }
                runCatching {
                    ContextCompat.startForegroundService(
                        this,
                        Intent(this, MihomoVpnService::class.java)
                            .setAction(ACTION_START)
                            .putExtra(EXTRA_SCOPE, scope),
                    )
                }
            }.apply { isDaemon = true; name = "xf-restart-vpn" }.start()
            return START_NOT_STICKY
        }
        started = true
        activeScope = scope
        // 新一轮启动：把上一轮可能残留的"正在停止"标记清掉，否则下面 establish 之后
        // 会把刚建好的 TUN 当成过期连接关掉。代际也一起清：这一轮如果没走 stopVpn
        // 就被系统销毁，onDestroy 要按当前代际收尾，不能被上一轮的数字挡住。
        stopping = false
        stopGeneration = -1
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(NOTIFICATION_ID, buildNotification("正在连接…"), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTIFICATION_ID, buildNotification("正在连接…"))
        }
        Thread {
            try {
                val builder = Builder()
                    .setSession("XF Accelerator")
                    .setMtu(1500)
                    .addAddress("198.18.0.1", 30)
                    .addRoute("0.0.0.0", 0)
                    .addDnsServer("1.1.1.1")
                    .setBlocking(false)
                // 「仅加速游戏」可能因为没有可选包而退化成全局：返回实际生效的范围，
                // 状态、通知与磁贴都按它显示，别再写"仅加速 N 个游戏"。
                val effectiveScope = applyScope(builder, scope)
                activeScope = effectiveScope
                val iface = builder.establish()
                    ?: throw IllegalStateException("VPN 建立失败，请检查是否允许了 VPN 权限")
                // 建接口期间用户可能已经按了停止：此时 stopVpn 拿到的 vpnInterface 还是 null，
                // 没人会关这个 fd。继续往下走会留下一条没有人读的 TUN（整机断网），必须自己关掉。
                if (stopping || !started) {
                    runCatching { iface.close() }
                    return@Thread
                }
                // detachFd 把 TUN fd 的所有权直接交给 mihomo，避免 ParcelFileDescriptor 生命周期干扰。
                val tunFd = iface.detachFd()
                vpnInterface = ParcelFileDescriptor.adoptFd(tunFd)
                notifyState("connecting", "正在启动代理内核…")
                AppController.connectVpn(tunFd, effectiveScope)
                scopeText = scopeLabel(effectiveScope)
                notifyState("connected", notificationText(AppController.selected))
            } catch (error: Exception) {
                Log.e(TAG, "vpn start failed", error)
                AppController.log("VPN 启动失败: " + (error.message ?: error.toString()), "error")
                notifyState("error", error.message ?: error.toString())
                stopVpn(silent = true)
            }
        }.start()
        return START_NOT_STICKY
    }

    /**
     * 按本次连接的范围决定谁进 VPN：
     * global = 全局加速，除本应用外所有流量进 VPN；
     * game   = 只把勾选的游戏放进 VPN，其他应用保持直连。
     * 范围由入口决定（代理页/磁贴 = global，游戏页 = game），不是用户设置项。
     *
     * 返回**实际生效**的范围：勾选的游戏一个都装不进去时只能退化成 global，
     * 调用方必须按返回值更新状态与通知，否则界面会写"仅加速 N 个游戏"而实际是全局。
     *
     * 注意 allowed 与 disallowed 不能混用：先 addDisallowedApplication 再
     * addAllowedApplication 会抛 "addDisallowedApplication already called"，
     * 之前"仅加速游戏"就是这样静默退化成全局的。
     */
    private fun applyScope(builder: Builder, scope: String): String {
        if (scope != "game") {
            AppController.log("代理范围: " + if (scope == "rule") "规则" else "全局")
            excludeSelf(builder)
            return scope
        }
        val selectedIds = GameScanner.selected(this, AppController.prefs)
        // 勾选存的是游戏库 id，这里换算成本机实际安装的包名。
        val games = selectedIds.mapNotNull { id -> GameLibrary.packageFor(this, id) }
        if (games.isEmpty()) {
            // 没勾选或勾选的游戏都没装时，退化成全局加速，而不是让连接直接失败。
            AppController.log("没有可加速的游戏，本次按全局代理连接", "info")
            excludeSelf(builder)
            return "global"
        }
        AppController.log("代理范围: 仅选中的游戏（" + games.size + " 个）")
        var added = 0
        for (pkg in games) {
            try {
                builder.addAllowedApplication(pkg)
                added++
            } catch (error: Exception) {
                AppController.log("跳过无法加入的包: " + pkg + " (" + (error.message ?: "") + ")", "error")
            }
        }
        if (added == 0) {
            // 一个都没加进去时 VPN 会变成"全部应用"，和用户预期相反，必须留痕。
            AppController.log("所有游戏包都没能加入 VPN，本次按全局代理连接", "error")
            return "global"
        }
        return "game"
    }

    /** 全局加速时把本应用排除在外，避免内核和更新请求自己绕进 VPN。 */
    private fun excludeSelf(builder: Builder) {
        try {
            builder.addDisallowedApplication(packageName)
        } catch (error: Exception) {
            AppController.log("排除本应用失败: " + (error.message ?: ""), "error")
        }
    }

    fun stopVpn(silent: Boolean = false) {
        // AppController.disconnect() 要等 tun2socks 与内核退出，最坏会同步阻塞约 3.7 秒。
        // onStartCommand / onDestroy 都跑在主线程（也就是 WebView 的 UI 线程），
        // 直接在这里等会让整个界面卡住、还可能 ANR：先把收尾丢到后台线程。
        // 记下发起停止时的连接代际：收尾线程跑完时用它判断这期间用户有没有已经重新连上。
        val generation = AppController.generation()
        stopGeneration = generation
        stopping = true
        val closing = vpnInterface
        vpnInterface = null
        started = false
        activeScope = ""
        lastNotificationText = ""
        if (instance === this) instance = null
        if (!silent) notifyState("disconnected", "已停止代理")
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
        Thread {
            try { AppController.disconnectIfCurrent(generation) } catch (_: Exception) {}
            try { closing?.close() } catch (_: Exception) {}
        }.apply { isDaemon = true; name = "xf-stop-vpn" }.start()
    }

    override fun onRevoke() {
        stopVpn(silent = true)
        super.onRevoke()
    }

    override fun onDestroy() {
        // 同样是主线程：把「等子进程退出」的部分丢到后台，本方法立即返回。
        // 代际用停止当时记下的那一个（没走过 stopVpn 就用当前值）：期间可能已经有人在
        // 这个实例上重新连上了，拿当前代际会误判成"还该断开"，把新隧道拆掉。
        // 注意只管 disconnect 这一侧：这里的 close() 关的是父进程这份句柄，
        // tun2socks 拿着的是 fork 前 dup 出来的那一份，隧道不会因此断。
        val recorded = stopGeneration
        val generation = if (recorded >= 0) recorded else AppController.generation()
        stopping = true
        val closing = vpnInterface
        vpnInterface = null
        started = false
        lastNotificationText = ""
        if (instance === this) instance = null
        try { closing?.close() } catch (_: Exception) {}
        Thread {
            try { AppController.disconnectIfCurrent(generation) } catch (_: Exception) {}
        }.apply { isDaemon = true; name = "xf-destroy-vpn" }.start()
        super.onDestroy()
    }
}
