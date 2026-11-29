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

class MihomoVpnService : VpnService() {
    companion object {
        const val ACTION_START = "com.xiaofengxfc.xfaccelerator.action.START"
        const val ACTION_STOP = "com.xiaofengxfc.xfaccelerator.action.STOP"
        const val ACTION_STATE = "com.xiaofengxfc.xfaccelerator.action.STATE"
        const val EXTRA_STATE = "state"
        const val EXTRA_MESSAGE = "message"
        const val NOTIFICATION_ID = 1001
        private const val CHANNEL_ID = "xf_vpn"
        private const val TAG = "XFVpnService"
    }

    private var vpnInterface: ParcelFileDescriptor? = null
    private var started = false

    override fun onCreate() {
        super.onCreate()
        createChannel()
    }

    private fun createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val manager = getSystemService(NotificationManager::class.java)
            if (manager.getNotificationChannel(CHANNEL_ID) == null) {
                manager.createNotificationChannel(
                    NotificationChannel(CHANNEL_ID, getString(R.string.vpn_notification_channel), NotificationManager.IMPORTANCE_LOW).apply {
                        description = "显示加速连接状态"
                        setShowBadge(false)
                    }
                )
            }
        }
    }

    private fun buildNotification(text: String): Notification {
        val intent = Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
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
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentIntent(pending)
            .setOngoing(true)
            .build()
    }

    private fun notifyState(state: String, message: String) {
        sendBroadcast(Intent(ACTION_STATE).setPackage(packageName).putExtra(EXTRA_STATE, state).putExtra(EXTRA_MESSAGE, message))
        val manager = getSystemService(NotificationManager::class.java)
        manager.notify(NOTIFICATION_ID, buildNotification(message))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action ?: ACTION_START
        Log.i(TAG, "onStartCommand action=" + action)
        if (action == ACTION_STOP) {
            stopVpn()
            return START_NOT_STICKY
        }
        if (started) return START_NOT_STICKY
        started = true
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
                    .addDisallowedApplication(packageName)
                    .setBlocking(false)
                val iface = builder.establish()
                    ?: throw IllegalStateException("VPN 建立失败，请检查是否允许了 VPN 权限")
                // detachFd 把 TUN fd 的所有权直接交给 mihomo，避免 ParcelFileDescriptor 生命周期干扰。
                val tunFd = iface.detachFd()
                vpnInterface = ParcelFileDescriptor.adoptFd(tunFd)
                notifyState("connecting", "正在启动加速内核…")
                AppController.connectVpn(tunFd)
                notifyState("connected", "已连接 · " + (AppController.selected ?: "自动选择"))
            } catch (error: Exception) {
                Log.e(TAG, "vpn start failed", error)
                AppController.log("VPN 启动失败: " + (error.message ?: error.toString()), "error")
                notifyState("error", error.message ?: error.toString())
                stopVpn(silent = true)
            }
        }.start()
        return START_NOT_STICKY
    }

    private fun stopVpn(silent: Boolean = false) {
        try { AppController.disconnect() } catch (_: Exception) {}
        try { vpnInterface?.close() } catch (_: Exception) {}
        vpnInterface = null
        started = false
        if (!silent) notifyState("disconnected", "已断开")
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onRevoke() {
        stopVpn(silent = true)
        super.onRevoke()
    }

    override fun onDestroy() {
        try { AppController.disconnect() } catch (_: Exception) {}
        try { vpnInterface?.close() } catch (_: Exception) {}
        vpnInterface = null
        started = false
        super.onDestroy()
    }
}
