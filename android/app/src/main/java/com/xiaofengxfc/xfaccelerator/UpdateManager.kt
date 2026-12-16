package com.xiaofengxfc.xfaccelerator

import android.app.Activity
import android.app.AlertDialog
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import org.json.JSONObject
import java.io.BufferedReader
import java.io.File
import java.io.IOException
import java.io.InputStreamReader
import java.lang.ref.WeakReference
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.URL

data class UpdateInfo(
    val version: String,
    val notes: String,
    val apkUrl: String,
    val apkName: String,
    val size: Long,
    val sha256: String?
)

object UpdateManager {
    /** 未知来源安装授权的请求码；与旧版 MainActivity 保持一致，避免两处不一致。 */
    const val REQUEST_UNKNOWN_SOURCES = 2002
    const val ACTION_PROGRESS = "com.xiaofengxfc.xfaccelerator.UPDATE_PROGRESS"
    const val ACTION_DONE = "com.xiaofengxfc.xfaccelerator.UPDATE_DONE"
    const val ACTION_ERROR = "com.xiaofengxfc.xfaccelerator.UPDATE_ERROR"
    const val EXTRA_PERCENT = "percent"
    const val EXTRA_MESSAGE = "message"
    const val EXTRA_PATH = "path"
    const val EXTRA_VERSION = "version"
    const val EXTRA_NOTES = "notes"
    /** 「更新已下载」通知点进来时带上：界面要把下载好的安装包接着装。 */
    const val EXTRA_OPEN_UPDATE = "open_update"

    private const val TAG = "XFUpdate"
    private val main = Handler(Looper.getMainLooper())
    private var activityRef: WeakReference<Activity>? = null

    @Volatile var checking: Boolean = false
        private set
    @Volatile var downloading: Boolean = false
        private set
    @Volatile var lastError: String? = null
        private set
    @Volatile var lastSuccessAt: Long = 0L
        private set
    @Volatile var lastInfo: UpdateInfo? = null
        private set

    private var progressDialog: AlertDialog? = null
    private var progressBar: ProgressBar? = null
    private var progressText: TextView? = null
    private var pendingInstallFile: File? = null
    private var pendingInstallInfo: UpdateInfo? = null
    private var retryScheduled = false
    private var receiver: BroadcastReceiver? = null

    /**
     * 界面接上，同时把下载服务的进度广播接起来。
     *
     * 进度和结果都是 UpdateDownloadService 用 sendBroadcast 发出来的，而广播**不会**投递到
     * Activity 的 intent——ComposeActivity.handleUpdateIntent 那种写法只对 startActivity 带过来的
     * action 有效。以前没有这个动态注册的接收器，onProgress / onDownloaded 一次都跑不到：
     * 进度框停在 0% 且不可取消，下载完了也不会拉起系统安装器。
     */
    fun attach(activity: Activity) {
        activityRef = WeakReference(activity)
        // 服务已结束但结束广播在界面不在时丢了：别让 downloading 永远停在 true。
        if (downloading && !UpdateDownloadService.isRunning) {
            downloading = false
            progressDialog?.dismiss()
            progressDialog = null
        }
        if (receiver != null) return
        val stateReceiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                val current = activityRef?.get() ?: return
                when (intent?.action) {
                    ACTION_PROGRESS -> intent?.let { onProgress(it) }
                    ACTION_DONE -> intent?.let { onDownloaded(current, it) }
                    ACTION_ERROR -> intent?.let { onDownloadFailed(current, it) }
                }
            }
        }
        val filter = IntentFilter().apply {
            addAction(ACTION_PROGRESS)
            addAction(ACTION_DONE)
            addAction(ACTION_ERROR)
        }
        try {
            ContextCompat.registerReceiver(activity, stateReceiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
            receiver = stateReceiver
        } catch (error: Exception) {
            Log.w(TAG, "注册更新广播失败", error)
        }
    }

    /** 界面销毁时注销：Activity 已经没了还留着注册会漏接收器。 */
    fun detach() {
        val current = receiver ?: return
        receiver = null
        try {
            activityRef?.get()?.unregisterReceiver(current)
        } catch (_: Exception) {
        }
        activityRef = null
        progressDialog?.dismiss()
        progressDialog = null
        progressBar = null
        progressText = null
    }

    fun statusJson(): JSONObject {
        return JSONObject()
            .put("checking", checking)
            .put("downloading", downloading)
            .put("lastError", lastError ?: JSONObject.NULL)
            .put("version", lastInfo?.version ?: JSONObject.NULL)
            .put("notes", lastInfo?.notes ?: JSONObject.NULL)
            .put("lastSuccessAt", lastSuccessAt)
    }

    fun requestCheckFromUi() {
        main.post {
            val activity = activityRef?.get() ?: return@post
            // 网络请求可能几秒才回来：先把「正在检查」给用户看到，别像点了没反应。
            toast(activity, "正在检查更新…")
            check(activity, manual = true)
        }
    }

    fun check(activity: Activity, manual: Boolean) {
        if (checking) {
            if (manual) toast(activity, "正在检查更新…")
            return
        }
        checking = true
        lastError = null
        Thread {
            try {
                val info = fetchLatest(activity)
                main.post {
                    checking = false
                    lastSuccessAt = System.currentTimeMillis()
                    AppController.prefs.lastUpdateCheckAt = lastSuccessAt
                    if (info == null) {
                        if (manual) toast(activity, "当前已是最新版本 v" + BuildConfig.VERSION_NAME)
                        return@post
                    }
                    lastInfo = info
                    AppController.log("发现新版本 v" + info.version)
                    showUpdateDialog(activity, info)
                }
            } catch (error: Exception) {
                Log.e(TAG, "check failed", error)
                main.post {
                    checking = false
                    lastError = error.message ?: error.toString()
                    AppController.log("检查更新失败: " + lastError, "error")
                    if (manual) {
                        AlertDialog.Builder(activity)
                            .setTitle("检查更新失败")
                            .setMessage(lastError + "\n\n请检查网络；如果 GitHub 无法直连，可以先开启全局代理后重试。")
                            .setPositiveButton("知道了", null)
                            .show()
                    } else {
                        scheduleRetry(activity)
                    }
                }
            }
        }.start()
    }

    private fun scheduleRetry(activity: Activity) {
        if (retryScheduled) return
        retryScheduled = true
        main.postDelayed({
            retryScheduled = false
            val current = activityRef?.get() ?: return@postDelayed
            if (lastSuccessAt == 0L) check(current, false)
        }, 30000)
    }

    private fun fetchLatest(activity: Activity): UpdateInfo? {
        val base = BuildConfig.UPDATE_API_BASE.trimEnd('/')
        val url = base + "/repos/" + BuildConfig.UPDATE_OWNER + "/" + BuildConfig.UPDATE_REPO + "/releases/latest"
        val token = AppController.prefs.githubToken
        val payload = httpGet(url, token)
        val root = JSONObject(payload)
        val rawTag = root.optString("tag_name").ifBlank { root.optString("name") }
        val version = rawTag.trim().removePrefix("v").removePrefix("V")
        if (version.isBlank()) return null
        if (compareVersions(version, BuildConfig.VERSION_NAME) <= 0) return null

        val notes = cleanNotes(root.optString("body"))
        val assets = root.optJSONArray("assets") ?: return null
        var best: JSONObject? = null
        var bestScore = -1
        for (i in 0 until assets.length()) {
            val asset = assets.optJSONObject(i) ?: continue
            val name = asset.optString("name")
            if (!name.endsWith(".apk", ignoreCase = true)) continue
            val lower = name.lowercase()
            if (lower.contains("x86")) continue
            var score = 0
            if (lower.contains("arm64") || lower.contains("aarch64")) score += 4
            if (lower.contains("universal")) score += 3
            if (lower.contains("android")) score += 2
            if (lower.contains("xf-accelerator")) score += 1
            if (score > bestScore) {
                bestScore = score
                best = asset
            }
        }
        val asset = best ?: return null
        val digest = asset.optString("digest")
        val sha = if (digest.startsWith("sha256:")) digest.substring("sha256:".length) else null
        return UpdateInfo(
            version = version,
            notes = notes,
            apkUrl = asset.optString("browser_download_url"),
            apkName = asset.optString("name"),
            size = asset.optLong("size"),
            sha256 = sha
        )
    }

    private fun httpGet(url: String, token: String): String {
        var lastError: Exception? = null
        val candidates = if (AppController.connected) listOf(true, false) else listOf(false, true)
        for (useProxy in candidates) {
            try {
                return httpGetOnce(url, token, useProxy)
            } catch (error: Exception) {
                lastError = error
            }
        }
        throw lastError ?: IOException("网络请求失败")
    }

    private fun httpGetOnce(url: String, token: String, useProxy: Boolean): String {
        val target = URL(url)
        val connection = if (useProxy && AppController.connected) {
            target.openConnection(Proxy(Proxy.Type.HTTP, InetSocketAddress("127.0.0.1", MihomoManager.mixedPort()))) as HttpURLConnection
        } else {
            target.openConnection(Proxy.NO_PROXY) as HttpURLConnection
        }
        connection.connectTimeout = 15000
        connection.readTimeout = 20000
        connection.instanceFollowRedirects = true
        connection.setRequestProperty("Accept", "application/vnd.github+json")
        connection.setRequestProperty("X-GitHub-Api-Version", "2022-11-28")
        connection.setRequestProperty("User-Agent", "XF-Accelerator-Android/" + BuildConfig.VERSION_NAME)
        if (token.isNotBlank()) connection.setRequestProperty("Authorization", "Bearer " + token)
        val code = connection.responseCode
        val text = (if (code in 200..299) connection.inputStream else connection.errorStream)
            ?.use { input -> BufferedReader(InputStreamReader(input, Charsets.UTF_8)).readText() } ?: ""
        connection.disconnect()
        if (code == 404) throw IOException("Release 不存在（仓库可能是私有的）")
        if (code == 403) throw IOException("GitHub API 拒绝访问（限流或 Token 无效）")
        if (code !in 200..299) throw IOException("GitHub API HTTP " + code)
        return text
    }

    fun compareVersions(remote: String, current: String): Int {
        fun parts(value: String): List<Int> {
            return value.trim().removePrefix("v").removePrefix("V")
                .split(Regex("[^0-9]+"))
                .filter { it.isNotBlank() }
                .map { it.toIntOrNull() ?: 0 }
        }
        val a = parts(remote)
        val b = parts(current)
        val size = maxOf(a.size, b.size)
        for (i in 0 until size) {
            val left = a.getOrElse(i) { 0 }
            val right = b.getOrElse(i) { 0 }
            if (left != right) return if (left > right) 1 else -1
        }
        return 0
    }

    private fun cleanNotes(raw: String): String {
        if (raw.isBlank()) return "本次更新包含稳定性改进。"
        var text = raw.replace(Regex("<[^>]+>"), "")
        text = text.replace(Regex("!\\[[^\\]]*\\]\\([^)]*\\)"), "")
        text = text.replace(Regex("\\[([^\\]]+)\\]\\([^)]*\\)"), "$1")
        text = text.replace(Regex("(?m)^#{1,6}\\s*"), "")
        text = text.replace("**", "").replace("__", "")
        text = text.replace(Regex("(?m)^\\s*[-*]\\s+"), "• ")
        return text.trim().take(4000).ifBlank { "本次更新包含稳定性改进。" }
    }

    private fun showUpdateDialog(activity: Activity, info: UpdateInfo) {
        AlertDialog.Builder(activity)
            .setTitle("发现新版本 v" + info.version)
            .setMessage(info.notes.ifBlank { "本次更新包含稳定性改进。" })
            .setNegativeButton("稍后更新", null)
            .setPositiveButton("下载应用") { _, _ -> startDownload(activity, info) }
            .setCancelable(true)
            .show()
    }

    private fun buildProgressDialog(activity: Activity, title: String): AlertDialog {
        val density = activity.resources.displayMetrics.density
        val layout = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding((24 * density).toInt(), (8 * density).toInt(), (24 * density).toInt(), 0)
        }
        val text = TextView(activity).apply {
            text = "正在连接下载服务器…"
            textSize = 13f
            setTextColor(0xFF475467.toInt())
        }
        val bar = ProgressBar(activity, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            progress = 0
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = (14 * density).toInt()
            }
        }
        layout.addView(text)
        layout.addView(bar)
        progressText = text
        progressBar = bar
        return AlertDialog.Builder(activity)
            .setTitle(title)
            .setView(layout)
            .setCancelable(false)
            .create()
    }

    private fun startDownload(activity: Activity, info: UpdateInfo) {
        if (downloading) {
            toast(activity, "更新正在下载中…")
            return
        }
        downloading = true
        val dialog = buildProgressDialog(activity, "正在下载更新")
        progressDialog = dialog
        dialog.show()
        try {
            val intent = Intent(activity, UpdateDownloadService::class.java).apply {
                putExtra(EXTRA_VERSION, info.version)
                putExtra(EXTRA_NOTES, info.notes)
                putExtra("url", info.apkUrl)
                putExtra("name", info.apkName)
                putExtra("sha256", info.sha256 ?: "")
                putExtra("size", info.size)
            }
            ContextCompat.startForegroundService(activity, intent)
        } catch (error: Exception) {
            downloading = false
            dialog.dismiss()
            showDownloadError(activity, error.message ?: error.toString(), info)
        }
    }

    private fun showDownloadError(activity: Activity, message: String, info: UpdateInfo?) {
        AlertDialog.Builder(activity)
            .setTitle("下载失败")
            .setMessage(message + "\n\n请检查网络；如果 GitHub 无法直连，请先开启全局代理后重试。")
            .setNegativeButton("取消", null)
            .setPositiveButton("重试") { _, _ ->
                if (info != null) startDownload(activity, info)
            }
            .show()
    }

    fun onProgress(intent: Intent) {
        val percent = intent.getIntExtra(EXTRA_PERCENT, 0)
        val message = intent.getStringExtra(EXTRA_MESSAGE) ?: ("正在下载 " + percent + "%")
        main.post {
            progressBar?.progress = percent
            progressText?.text = message
        }
    }

    fun onDownloaded(activity: Activity, intent: Intent) {
        val path = intent.getStringExtra(EXTRA_PATH)
        val version = intent.getStringExtra(EXTRA_VERSION) ?: lastInfo?.version ?: ""
        val notes = intent.getStringExtra(EXTRA_NOTES) ?: lastInfo?.notes ?: ""
        main.post {
            downloading = false
            progressDialog?.dismiss()
            progressDialog = null
            if (path.isNullOrBlank()) {
                showDownloadError(activity, "安装包保存失败", lastInfo)
                return@post
            }
            val file = File(path)
            val info = UpdateInfo(version, notes, "", file.name, file.length(), null)
            pendingInstallInfo = info
            installApk(activity, file, info)
        }
    }

    fun onDownloadFailed(activity: Activity, intent: Intent) {
        val message = intent.getStringExtra(EXTRA_MESSAGE) ?: "下载失败"
        main.post {
            downloading = false
            progressDialog?.dismiss()
            progressDialog = null
            showDownloadError(activity, message, lastInfo)
        }
    }

    fun retryPendingInstall(activity: Activity) {
        val file = pendingInstallFile ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !activity.packageManager.canRequestPackageInstalls()) return
        val info = pendingInstallInfo
        pendingInstallFile = null
        pendingInstallInfo = null
        launchInstaller(activity, file, info)
    }

    fun installApk(activity: Activity, file: File, info: UpdateInfo?) {
        if (!file.exists()) {
            clearDownloadedPrefs()
            showDownloadError(activity, "安装包不存在", info)
            return
        }
        val prefs = AppController.prefs
        prefs.pendingVersion = info?.version ?: ""
        prefs.pendingNotes = info?.notes ?: ""
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !activity.packageManager.canRequestPackageInstalls()) {
            pendingInstallFile = file
            pendingInstallInfo = info
            AlertDialog.Builder(activity)
                .setTitle("需要允许安装未知应用")
                .setMessage("系统需要你允许 XF Accelerator 安装应用，才能完成更新。")
                .setNegativeButton("取消", null)
                .setPositiveButton("去允许") { _, _ ->
                    try {
                        val intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + activity.packageName))
                        activity.startActivityForResult(intent, REQUEST_UNKNOWN_SOURCES)
                    } catch (error: Exception) {
                        toast(activity, "无法打开权限设置：" + (error.message ?: ""))
                    }
                }
                .show()
            return
        }
        launchInstaller(activity, file, info)
    }

    private fun launchInstaller(activity: Activity, file: File, info: UpdateInfo?) {
        try {
            val uri = FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", file)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(intent)
            // 安装器已经接过去，清掉"待安装"记录：否则升级完成重启后还会再弹一次安装。
            clearDownloadedPrefs()
            AppController.log("已打开系统安装器: v" + (info?.version ?: ""))
        } catch (error: Exception) {
            toast(activity, "无法打开系统安装器：" + (error.message ?: ""))
        }
    }

    private fun clearDownloadedPrefs() {
        val prefs = AppController.prefs
        prefs.downloadedApkPath = ""
        prefs.downloadedVersion = ""
        prefs.downloadedNotes = ""
    }

    fun showWhatsNewIfNeeded(activity: Activity) {
        val prefs = AppController.prefs
        val pendingVersion = prefs.pendingVersion
        if (pendingVersion.isBlank() || pendingVersion != BuildConfig.VERSION_NAME) return
        val notes = prefs.pendingNotes.ifBlank { "本次更新包含稳定性改进。" }
        prefs.clearPendingUpdate()
        AlertDialog.Builder(activity)
            .setTitle("更新完成")
            .setMessage("已更新到 v" + pendingVersion + "\n\n" + notes)
            .setPositiveButton("知道了", null)
            .show()
    }

    fun hasDownloadedFile(activity: Activity): Boolean {
        val prefs = AppController.prefs
        val path = prefs.downloadedApkPath
        if (path.isBlank()) return false
        val file = File(path)
        val version = prefs.downloadedVersion
        // 已装到当前版本（或文件已丢）就清掉旧记录，别每次启动都问一遍。
        if (!file.exists() ||
            (version.isNotBlank() && compareVersions(version, BuildConfig.VERSION_NAME) <= 0)
        ) {
            clearDownloadedPrefs()
            return false
        }
        val info = UpdateInfo(version, prefs.downloadedNotes, "", file.name, file.length(), null)
        AlertDialog.Builder(activity)
            .setTitle("更新已下载")
            .setMessage("v" + version + " 安装包已下载完成，是否立即安装？")
            .setNegativeButton("稍后", null)
            .setPositiveButton("立即安装") { _, _ ->
                installApk(activity, file, info)
            }
            .show()
        return true
    }

    private fun toast(activity: Activity, message: String) {
        main.post { Toast.makeText(activity, message, Toast.LENGTH_SHORT).show() }
    }
}
