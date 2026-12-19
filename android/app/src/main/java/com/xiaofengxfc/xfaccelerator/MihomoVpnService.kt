package com.xiaofengxfc.xfaccelerator

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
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

        /** 本次连接范围：global = 全局代理，rule = 规则代理。整机都走 VPN，不按应用限定。 */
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
         * 点下「开始代理」就立刻把"正在连接…"发出来，别等内核起来。
         *
         * 从点击到 startForeground 之间还隔着一次服务启动与 onStartCommand 派发，
         * 冷启动或主线程忙的时候这段空窗肉眼可见。这里先用同一个通知 ID 占位，
         * 服务起来后 startForeground 会直接接管它，用户不会看到第二条通知。
         */
        fun postConnecting(context: Context, text: String = "正在连接…") {
            runCatching {
                val manager = context.getSystemService(NotificationManager::class.java) ?: return
                ensureChannel(context, manager)
                manager.notify(NOTIFICATION_ID, buildNotification(context, text))
            }
        }

        /**
         * 连接没能启动（服务被拦下 / 用户没授权）时撤掉占位通知。
         *
         * 服务已经在跑时不能撤：那条是前台服务通知，撤掉会让 VPN 变成"没有通知的
         * 前台服务"，系统会直接把服务杀掉。
         */
        fun cancelPreNotification(context: Context) {
            if (instance != null) return
            runCatching {
                context.getSystemService(NotificationManager::class.java)
                    ?.cancel(NOTIFICATION_ID)
            }
        }

        private fun ensureChannel(context: Context, manager: NotificationManager) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
            if (manager.getNotificationChannel(CHANNEL_ID) != null) return
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ID,
                    context.getString(R.string.vpn_notification_channel),
                    NotificationManager.IMPORTANCE_LOW,
                ).apply {
                    description = "显示代理连接状态"
                    setShowBadge(false)
                }
            )
        }

        private fun buildNotification(context: Context, text: String): Notification {
            val intent = Intent(context, ComposeActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            val pending = PendingIntent.getActivity(
                context,
                0,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                Notification.Builder(context, CHANNEL_ID)
            } else {
                @Suppress("DEPRECATION")
                Notification.Builder(context)
            }
            builder
                .setContentTitle("XF Accelerator")
                .setContentText(text)
                .setSmallIcon(R.drawable.ic_stat_xf)
                .setContentIntent(pending)
                .setOngoing(true)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                // Android 12 起，从后台拉起的前台服务通知默认最多延迟 10 秒才显示
                //（点磁贴开代理、或 App 在后台时点开始，都命中这条）。
                // IMMEDIATE 让它立刻出现——这就是"通知栏要过一会儿才冒出来"的根因。
                builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
            }
            return builder.build()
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
    /**
     * 每次停止/换模式都 +1。
     *
     * 换模式是"先停会话、等 1.8 秒再建下滑"，这段等待里用户完全可能按了停止：
     * 线程醒来必须靠这个计数判断自己是不是已经过期，否则会在一个正在退出的服务上
     * 重新拉起内核，留下一条没人管的隧道。
     */
    @Volatile
    private var scopeEpoch = 0
    /** 正在「停旧会话 → 起新会话」的换模式窗口里。这期间新的启动请求只记下来，不并行起内核。 */
    @Volatile
    private var switching = false
    /** 换模式窗口里又收到的一次启动请求（用户连点不同模式）：以最后一次为准。 */
    @Volatile
    private var pendingScopeRequest: String? = null
    /** 当前这一轮连接的范围（global / rule），用于判断是否要按新模式重建。 */
    private var activeScope = ""
    /** 本次连接的范围文案（全局代理 / 规则代理），和节点名一起拼成通知文本。 */
    private var scopeText = ""
    private var lastNotificationText = ""

    override fun onCreate() {
        super.onCreate()
        // 服务可能由磁贴/系统在进程刚被拉起时直接启动（没有界面、也不一定走过
        // TileService.onStartListening）：先确保 AppController 与内核路径已初始化，
        // 否则 connectVpn 读 prefs / nodes 会撞上未初始化，启动直接失败。
        AppController.ensureInit(applicationContext)
        instance = this
        ensureChannel(this, getSystemService(NotificationManager::class.java))
    }

    private fun buildNotification(text: String): Notification = buildNotification(this, text)

    private fun refreshForeground(text: String) {
        if (text == lastNotificationText) return
        lastNotificationText = text
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, buildNotification(text))
    }

    /** 进入前台：通知必须在任何"等内核起来"的动作之前就发出去。 */
    private fun enterForeground(text: String) {
        val notification = buildNotification(text)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        lastNotificationText = text
    }

    private fun notifyState(state: String, message: String) {
        sendBroadcast(Intent(ACTION_STATE).setPackage(packageName).putExtra(EXTRA_STATE, state).putExtra(EXTRA_MESSAGE, message))
        lastNotificationText = message
        getSystemService(NotificationManager::class.java)
            .notify(NOTIFICATION_ID, buildNotification(message))
    }

    private fun notificationText(node: String?): String {
        return (scopeText.ifBlank { "代理中" }) + " · " + (node ?: "自动选择")
    }

    private fun scopeLabel(scope: String): String = if (scope == "rule") "规则代理" else "全局代理"

    /** 节点变化后刷新通知栏；文本没变就不打扰系统通知栏。 */
    fun refreshNode(node: String?) {
        if (!started || !AppController.connected) return
        val text = notificationText(node)
        if (text == lastNotificationText) return
        refreshForeground(text)
        sendBroadcast(Intent(ACTION_NODE).setPackage(packageName))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action ?: ACTION_START
        // 范围跟着这次启动走：代理页传 global 或 rule，不再读设置项。
        val scope = if (intent?.getStringExtra(EXTRA_SCOPE) == "rule") "rule" else "global"
        Log.i(TAG, "onStartCommand action=" + action + " scope=" + scope)
        if (action == ACTION_STOP) {
            stopVpn()
            return START_NOT_STICKY
        }
        if (switching) {
            // 上一轮换模式（热切换或重建）还在进行：这次请求记下来，由那个线程接着处理，
            // 两边同时改配置/拉起内核会撞端口，旧会话也可能被新的连接代际当成过期。
            pendingScopeRequest = scope
            return START_NOT_STICKY
        }
        if (started) {
            // 同范围重复启动直接忽略；换范围（全局 ↔ 规则）优先热重载规则。
            if (scope == activeScope) return START_NOT_STICKY
            switchScope(scope)
            return START_NOT_STICKY
        }
        startRound(scope)
        return START_NOT_STICKY
    }

    /**
     * 换范围（全局 ↔ 规则）：优先原地热重载规则与 DNS，保留内核、TUN、tun2socks、
     * 已有连接与计时；只有热重载失败才退回“停旧会话 → 等端口释放 → 重建”。
     */
    private fun switchScope(scope: String) {
        AppController.log("切换代理模式: " + scopeLabel(activeScope) + " → " + scopeLabel(scope))
        refreshForeground("正在切换代理模式…")
        scopeEpoch += 1
        val epoch = scopeEpoch
        switching = true
        pendingScopeRequest = null
        Thread {
            // 先尝试热切换：不断连接、不重建 VPN。
            val hot = try {
                AppController.hotSwitchScope(scope)
            } catch (_: Exception) {
                false
            }
            if (epoch != scopeEpoch || !switching || instance !== this) return@Thread
            if (hot) {
                activeScope = if (scope == "rule") "rule" else "global"
                scopeText = scopeLabel(scope)
                AppController.restarting = false
                switching = false
                notifyState("connected", notificationText(AppController.selected))
                val pending = pendingScopeRequest
                pendingScopeRequest = null
                if (pending != null && pending != activeScope && !stopping && started) {
                    switchScope(pending)
                }
                return@Thread
            }
            // 热重载失败：回退到原来的整条重建流程。
            AppController.log("热切换不可用，改为重建连接")
            // 隧道会短暂消失：告诉健康检查别把这当成掉线。
            AppController.restarting = true
            refreshForeground("正在切换代理模式…")
            // 先作废旧连接的代际：正在连接/自愈中的线程立刻收手，不会和切模式后的新连接抢资源。
            val generation = AppController.nextGeneration()
            stopGeneration = generation
            stopping = true
            val closing = vpnInterface
            vpnInterface = null
            started = false
            activeScope = ""
            scopeText = ""
            try { AppController.disconnectIfCurrent(generation) } catch (_: Exception) {}
            try { closing?.close() } catch (_: Exception) {}
            try {
                Thread.sleep(1200)
            } catch (_: InterruptedException) {
                return@Thread
            }
            // 这段等待里用户可能按了停止，或又点了另一个模式：前者作废，后者以最后一次为准。
            if (epoch != scopeEpoch || !switching || instance !== this) return@Thread
            // disconnect() 会清掉 connected/connecting；切模式期间 restarting 必须保持，
            // 否则界面会在这一秒闪成“未代理”并重新放开两个模式按钮。
            AppController.restarting = true
            val next = pendingScopeRequest ?: scope
            pendingScopeRequest = null
            startRound(next)
        }.apply { isDaemon = true; name = "xf-restart-vpn" }.start()
    }

    private fun startRound(scope: String) {
        // 在建立 VPN 接口之前就占上「连接中」：这期间启动预热的测速线程不能再拉起临时内核。
        AppController.beginConnect()
        started = true
        activeScope = scope
        // 新一轮启动：把上一轮可能残留的"正在停止"标记清掉，否则下面 establish 之后
        // 会把刚建好的 TUN 当成过期连接关掉。代际也一起清：这一轮如果没走 stopVpn
        // 就被系统销毁，onDestroy 要按当前代际收尾，不能被上一轮的数字挡住。
        stopping = false
        switching = false
        pendingScopeRequest = null
        stopGeneration = -1
        val roundEpoch = scopeEpoch
        val stale = {
            stopping || !started || scopeEpoch != roundEpoch || instance !== this
        }
        enterForeground("正在连接…")
        Thread {
            try {
                val builder = Builder()
                    .setSession("XF Accelerator")
                    .setMtu(1500)
                    .addAddress("198.18.0.1", 30)
                    .addRoute("0.0.0.0", 0)
                    .addDnsServer("1.1.1.1")
                    .setBlocking(false)
                // 整机走 VPN：除了本应用，所有应用都进隧道。
                AppController.log("代理范围: " + if (scope == "rule") "规则" else "全局")
                excludeSelf(builder)
                val iface = builder.establish()
                    ?: throw IllegalStateException("VPN 建立失败，请检查是否允许了 VPN 权限")
                // 建接口期间用户可能已经按了停止：此时 stopVpn 拿到的 vpnInterface 还是 null，
                // 没人会关这个 fd。继续往下走会留下一条没有人读的 TUN（整机断网），必须自己关掉。
                if (stale()) {
                    AppController.cancelConnecting()
                    runCatching { iface.close() }
                    return@Thread
                }
                // detachFd 把 TUN fd 的所有权直接交给 mihomo，避免 ParcelFileDescriptor 生命周期干扰。
                val tunFd = iface.detachFd()
                vpnInterface = ParcelFileDescriptor.adoptFd(tunFd)
                notifyState("connecting", "正在启动代理内核…")
                AppController.connectVpn(tunFd, scope) { stale() }
                // 连接期间被停止/切模式/服务销毁：connectVpn 已自行收尾，不能再发「已连接」
                // 广播或补一条驻留通知（以前会留下一张假“已连接”的通知）。
                if (stale() || !AppController.connected) {
                    AppController.cancelConnecting()
                    return@Thread
                }
                scopeText = scopeLabel(scope)
                notifyState("connected", notificationText(AppController.selected))
            } catch (error: Exception) {
                if (stale()) {
                    AppController.cancelConnecting()
                    return@Thread
                }
                Log.e(TAG, "vpn start failed", error)
                val message = error.message ?: error.toString()
                AppController.failConnect(message)
                AppController.log("VPN 启动失败: $message", "error")
                notifyState("error", message)
                stopVpn(silent = true)
            }
        }.start()
    }

    /** 把本应用排除在外，避免内核和更新请求自己绕进 VPN。 */
    private fun excludeSelf(builder: Builder) {
        try {
            builder.addDisallowedApplication(packageName)
        } catch (error: Exception) {
            AppController.log("排除本应用失败: " + (error.message ?: ""), "error")
        }
    }

    fun stopVpn(silent: Boolean = false) {
        // AppController.disconnect() 要等 tun2socks 与内核退出，最坏会同步阻塞约 3.7 秒。
        // onStartCommand / onDestroy 都跑在主线程（也就是 Compose 的 UI 线程），
        // 直接在这里等会让整个界面卡住、还可能 ANR：先把收尾丢到后台线程。
        // 记下发起停止时的连接代际：先作废当前这一代（正在连接/自愈的线程立刻收手），
        // 收尾线程再用新的代际判断这期间用户有没有已经重新连上。
        val generation = AppController.nextGeneration()
        AppController.cancelConnecting()
        AppController.restarting = false
        scopeEpoch += 1
        switching = false
        pendingScopeRequest = null
        stopGeneration = generation
        stopping = true
        val closing = vpnInterface
        vpnInterface = null
        started = false
        activeScope = ""
        scopeText = ""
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
        scopeEpoch += 1
        switching = false
        pendingScopeRequest = null
        stopping = true
        val closing = vpnInterface
        vpnInterface = null
        started = false
        scopeText = ""
        lastNotificationText = ""
        if (instance === this) {
            instance = null
            AppController.restarting = false
        }
        try { closing?.close() } catch (_: Exception) {}
        Thread {
            try { AppController.disconnectIfCurrent(generation) } catch (_: Exception) {}
        }.apply { isDaemon = true; name = "xf-destroy-vpn" }.start()
        super.onDestroy()
    }
}
