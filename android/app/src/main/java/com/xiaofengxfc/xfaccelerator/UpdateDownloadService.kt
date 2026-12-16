package com.xiaofengxfc.xfaccelerator

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.URL
import java.security.MessageDigest

class UpdateDownloadService : Service() {
    companion object {
        private const val TAG = "XFUpdateDownload"
        private const val CHANNEL_ID = "xf_update"
        private const val NOTIFICATION_ID = 1002
        /** 下载服务是否在跑：界面回来时据此清掉丢广播后残留的「下载中」状态。 */
        @Volatile
        var isRunning: Boolean = false
            private set
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
    }

    private fun createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val manager = getSystemService(NotificationManager::class.java)
            if (manager.getNotificationChannel(CHANNEL_ID) == null) {
                manager.createNotificationChannel(
                    NotificationChannel(CHANNEL_ID, getString(R.string.update_notification_channel), NotificationManager.IMPORTANCE_LOW).apply {
                        description = "下载新版本安装包"
                        setShowBadge(false)
                    }
                )
            }
        }
    }

    private fun progressNotification(percent: Int, text: String): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setContentTitle("正在下载 XF Accelerator 更新")
            .setContentText(text)
            .setSmallIcon(R.drawable.ic_stat_xf)
            .setProgress(100, percent, false)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .build()
    }

    private fun doneNotification(version: String): Notification {
        val intent = Intent(this, ComposeActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            putExtra(UpdateManager.EXTRA_OPEN_UPDATE, true)
        }
        val pending = PendingIntent.getActivity(this, 2, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setContentTitle("XF Accelerator 更新已下载")
            .setContentText("v" + version + " 已下载完成，点击安装")
            .setSmallIcon(R.drawable.ic_stat_xf)
            .setContentIntent(pending)
            .setAutoCancel(true)
            .build()
    }

    private fun failedNotification(message: String): Notification {
        val intent = Intent(this, ComposeActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val pending = PendingIntent.getActivity(this, 3, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setContentTitle("XF Accelerator 更新下载失败")
            .setContentText(message)
            .setSmallIcon(R.drawable.ic_stat_xf)
            .setContentIntent(pending)
            .setAutoCancel(true)
            .build()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val url = intent?.getStringExtra("url") ?: ""
        val name = intent?.getStringExtra("name") ?: "xf-accelerator-update.apk"
        val sha256 = intent?.getStringExtra("sha256") ?: ""
        val version = intent?.getStringExtra("version") ?: ""
        val notes = intent?.getStringExtra("notes") ?: ""
        if (url.isBlank()) {
            stopSelf()
            return START_NOT_STICKY
        }
        isRunning = true
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(NOTIFICATION_ID, progressNotification(0, "准备下载…"), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIFICATION_ID, progressNotification(0, "准备下载…"))
        }
        Thread { download(url, name, sha256, version, notes) }.start()
        return START_NOT_STICKY
    }

    private fun download(url: String, name: String, sha256: String, version: String, notes: String) {
        var lastError: Exception? = null
        val candidates = if (AppController.connected) listOf(true, false) else listOf(false, true)
        for (useProxy in candidates) {
            try {
                val target = URL(url)
                val connection = if (useProxy && AppController.connected) {
                    target.openConnection(Proxy(Proxy.Type.HTTP, InetSocketAddress("127.0.0.1", MihomoManager.mixedPort()))) as HttpURLConnection
                } else {
                    target.openConnection(Proxy.NO_PROXY) as HttpURLConnection
                }
                connection.connectTimeout = 20000
                connection.readTimeout = 60000
                connection.instanceFollowRedirects = true
                connection.setRequestProperty("User-Agent", "XF-Accelerator-Android/" + BuildConfig.VERSION_NAME)
                connection.setRequestProperty("Accept", "application/octet-stream")
                val code = connection.responseCode
                if (code !in 200..299) throw IOException("下载失败: HTTP " + code)
                val total = connection.contentLengthLong
                val dir = File(cacheDir, "updates").apply { mkdirs() }
                val safeName = name.replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "xf-accelerator-" + version + ".apk" }
                val file = File(dir, safeName)
                val digest = MessageDigest.getInstance("SHA-256")
                var downloaded = 0L
                var lastPercent = -1
                var lastNotifyAt = 0L
                connection.inputStream.use { input ->
                    file.outputStream().use { output ->
                        val buffer = ByteArray(64 * 1024)
                        while (true) {
                            val read = input.read(buffer)
                            if (read <= 0) break
                            output.write(buffer, 0, read)
                            digest.update(buffer, 0, read)
                            downloaded += read
                            val percent = if (total > 0) ((downloaded * 100) / total).toInt().coerceIn(0, 100) else 0
                            val now = System.currentTimeMillis()
                            if (percent != lastPercent && (now - lastNotifyAt > 250 || percent == 100)) {
                                lastPercent = percent
                                lastNotifyAt = now
                                updateProgress(percent, downloaded, total)
                            }
                        }
                    }
                }
                connection.disconnect()
                if (sha256.isNotBlank()) {
                    val actual = digest.digest().joinToString("") { "%02x".format(it) }
                    if (!actual.equals(sha256, ignoreCase = true)) {
                        file.delete()
                        throw IOException("安装包校验失败，请重试")
                    }
                }
                val prefs = AppPrefs(this)
                prefs.downloadedApkPath = file.absolutePath
                prefs.downloadedVersion = version
                prefs.downloadedNotes = notes
                sendBroadcast(
                    Intent(UpdateManager.ACTION_DONE).setPackage(packageName)
                        .putExtra(UpdateManager.EXTRA_PATH, file.absolutePath)
                        .putExtra(UpdateManager.EXTRA_VERSION, version)
                        .putExtra(UpdateManager.EXTRA_NOTES, notes)
                )
                // 先撤掉前台通知再发"已下载"：两者用同一个 id，反过来写会把刚发的通知立刻删掉，
                // 用户就完全看不到下载已经完成。
                stopForeground(STOP_FOREGROUND_REMOVE)
                val manager = getSystemService(NotificationManager::class.java)
                manager.notify(NOTIFICATION_ID, doneNotification(version))
                isRunning = false
                stopSelf()
                return
            } catch (error: Exception) {
                Log.e(TAG, "download failed", error)
                lastError = error
            }
        }
        val message = lastError?.message ?: "下载失败"
        sendBroadcast(Intent(UpdateManager.ACTION_ERROR).setPackage(packageName).putExtra(UpdateManager.EXTRA_MESSAGE, message))
        stopForeground(STOP_FOREGROUND_REMOVE)
        // 界面不在前台时只有通知栏能告诉用户下载失败了，别只发一条没人收的广播。
        try {
            getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, failedNotification(message))
        } catch (_: Exception) {
        }
        isRunning = false
        stopSelf()
    }

    override fun onDestroy() {
        isRunning = false
        super.onDestroy()
    }

    private fun updateProgress(percent: Int, downloaded: Long, total: Long) {
        val text = if (total > 0) {
            formatBytes(downloaded) + " / " + formatBytes(total)
        } else {
            formatBytes(downloaded)
        }
        val manager = getSystemService(NotificationManager::class.java)
        manager.notify(NOTIFICATION_ID, progressNotification(percent, text))
        sendBroadcast(
            Intent(UpdateManager.ACTION_PROGRESS).setPackage(packageName)
                .putExtra(UpdateManager.EXTRA_PERCENT, percent)
                .putExtra(UpdateManager.EXTRA_MESSAGE, "正在下载 " + percent + "%  ·  " + text)
        )
    }

    private fun formatBytes(bytes: Long): String {
        if (bytes < 1024) return bytes.toString() + " B"
        if (bytes < 1024 * 1024) return String.format("%.1f KB", bytes / 1024.0)
        return String.format("%.1f MB", bytes / 1024.0 / 1024.0)
    }
}
