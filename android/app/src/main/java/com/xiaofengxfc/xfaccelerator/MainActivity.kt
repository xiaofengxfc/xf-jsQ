package com.xiaofengxfc.xfaccelerator

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Toast
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : Activity() {
    companion object {
        const val REQUEST_VPN = 2001
        const val REQUEST_UNKNOWN_SOURCES = 2002
        const val REQUEST_NOTIFICATIONS = 2003

        /** 控制中心磁贴第一次点按、还没授权 VPN 时带这个标记打开 App，授权后自动连接。 */
        const val EXTRA_CONNECT = "vpn_connect"
    }

    private lateinit var webView: WebView
    private var pendingVpnRequest = false
    /** 授权完成后要用的连接范围：global = 整机，game = 只加速选中的应用。 */
    private var pendingScope = "global"
    private var receiverRegistered = false

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent == null) return
            when (intent.action) {
                UpdateManager.ACTION_PROGRESS -> UpdateManager.onProgress(intent)
                UpdateManager.ACTION_DONE -> UpdateManager.onDownloaded(this@MainActivity, intent)
                UpdateManager.ACTION_ERROR -> UpdateManager.onDownloadFailed(this@MainActivity, intent)
                MihomoVpnService.ACTION_STATE -> {
                    val state = intent.getStringExtra(MihomoVpnService.EXTRA_STATE)
                    if (state == "connected") {
                        UpdateManager.check(this@MainActivity, manual = false)
                    }
                    val message = intent.getStringExtra(MihomoVpnService.EXTRA_MESSAGE) ?: ""
                    webView.evaluateJavascript(
                        "window.XFOnState && window.XFOnState(" +
                            org.json.JSONObject.quote(state ?: "") + "," +
                            org.json.JSONObject.quote(message) + ")",
                        null
                    )
                }
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        AppController.ensureInit(applicationContext)
        UpdateManager.attach(this)

        WindowCompat.setDecorFitsSystemWindows(window, false)
        val root = android.widget.FrameLayout(this)
        root.setBackgroundColor(Color.parseColor("#F6F7F9"))
        webView = WebView(this)
        webView.setBackgroundColor(Color.parseColor("#F6F7F9"))
        root.addView(webView, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        setContentView(root)
        configureWebView()

        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(0, bars.top, 0, bars.bottom)
            insets
        }
        ViewCompat.requestApplyInsets(root)
        WindowInsetsControllerCompat(window, root).isAppearanceLightStatusBars = true

        requestNotificationPermission()

        Thread {
            val port = LocalServer.start(applicationContext)
            runOnUiThread { webView.loadUrl("http://127.0.0.1:" + port + "/") }
        }.start()

        // 从磁贴点进来时接管连接，等界面起来后再弹授权页。
        webView.post { handleLaunchIntent() }
    }

    private fun configureWebView() {
        webView.setBackgroundColor(Color.parseColor("#F6F7F9"))
        val settings = webView.settings
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.databaseEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
        settings.cacheMode = WebSettings.LOAD_NO_CACHE
        settings.useWideViewPort = false
        settings.loadWithOverviewMode = false
        settings.userAgentString = settings.userAgentString + " XFAccelerator/" + BuildConfig.VERSION_NAME
        webView.addJavascriptInterface(Bridge(), "XFNative")
        webView.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                val url = request?.url?.toString() ?: return false
                if (url.startsWith("http://127.0.0.1:")) return false
                if (url.startsWith("xf://")) {
                    val action = url.removePrefix("xf://").substringBefore('?')
                    when (action) {
                        "connect" -> requestVpnAndConnect(request?.url?.getQueryParameter("scope") ?: "global")
                        "disconnect" -> startService(Intent(this@MainActivity, MihomoVpnService::class.java).setAction(MihomoVpnService.ACTION_STOP))
                        "check-update" -> UpdateManager.check(this@MainActivity, manual = true)
                        "open" -> {
                            val target = request?.url?.getQueryParameter("url")
                            if (!target.isNullOrBlank()) openExternal(target)
                        }
                    }
                    return true
                }
                return openExternal(url)
            }
        }
        webView.webChromeClient = object : WebChromeClient() {
            override fun onConsoleMessage(message: android.webkit.ConsoleMessage): Boolean {
                android.util.Log.i("XFWeb", message.message() + " @" + message.lineNumber())
                return true
            }
        }
        if (BuildConfig.DEBUG) WebView.setWebContentsDebuggingEnabled(true)
    }

    inner class Bridge {
        @JavascriptInterface
        fun connect(scope: String) {
            runOnUiThread { requestVpnAndConnect(scope) }
        }

        @JavascriptInterface
        fun disconnect() {
            runOnUiThread {
                startService(Intent(this@MainActivity, MihomoVpnService::class.java).setAction(MihomoVpnService.ACTION_STOP))
            }
        }

        @JavascriptInterface
        fun checkUpdate() {
            runOnUiThread { UpdateManager.check(this@MainActivity, manual = true) }
        }

        @JavascriptInterface
        fun installDownloaded() {
            runOnUiThread { UpdateManager.hasDownloadedFile(this@MainActivity) }
        }

        @JavascriptInterface
        fun openUrl(url: String) {
            runOnUiThread { openExternal(url) }
        }

        @JavascriptInterface
        fun launchGame(gameId: String) {
            runOnUiThread { launchGameById(gameId) }
        }

        @JavascriptInterface
        fun toast(message: String) {
            runOnUiThread { Toast.makeText(this@MainActivity, message, Toast.LENGTH_SHORT).show() }
        }

        @JavascriptInterface
        fun version(): String = BuildConfig.VERSION_NAME
    }

    /** 按游戏库 id 拉起对应游戏；没装或没有启动入口时给出提示。 */
    private fun launchGameById(gameId: String) {
        val pkg = GameLibrary.packageFor(this, gameId)
        if (pkg == null) {
            Toast.makeText(this, "没有找到这个游戏，请先安装", Toast.LENGTH_SHORT).show()
            return
        }
        val intent = packageManager.getLaunchIntentForPackage(pkg)
        if (intent == null) {
            Toast.makeText(this, "这个游戏没有可启动的界面", Toast.LENGTH_SHORT).show()
            return
        }
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            startActivity(intent)
        } catch (error: Exception) {
            Toast.makeText(this, "启动失败：" + (error.message ?: ""), Toast.LENGTH_SHORT).show()
        }
    }

    /** scope 由入口决定：代理页/磁贴传 global，游戏页传 game。 */
    private fun requestVpnAndConnect(scope: String = "global") {
        pendingScope = if (scope == "game") "game" else "global"
        if (AppController.nodes.isEmpty()) {
            Toast.makeText(this, "请先在设置里导入节点订阅", Toast.LENGTH_SHORT).show()
            return
        }
        val prepare = VpnService.prepare(this)
        if (prepare != null) {
            pendingVpnRequest = true
            startActivityForResult(prepare, REQUEST_VPN)
        } else {
            startVpnService()
        }
    }

    private fun startVpnService() {
        try {
            ContextCompat.startForegroundService(
                this,
                Intent(this, MihomoVpnService::class.java)
                    .setAction(MihomoVpnService.ACTION_START)
                    .putExtra(MihomoVpnService.EXTRA_SCOPE, pendingScope)
            )
        } catch (error: Exception) {
            Toast.makeText(this, "启动加速服务失败：" + (error.message ?: ""), Toast.LENGTH_LONG).show()
        }
    }

    private fun openExternal(url: String): Boolean {
        if (!url.startsWith("http://") && !url.startsWith("https://")) return false
        return try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
            true
        } catch (_: Exception) {
            false
        }
    }

    private fun requestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQUEST_NOTIFICATIONS)
        }
    }

    override fun onResume() {
        super.onResume()
        // 回到前台开始定时测速，离开时停掉，避免后台一直发请求耗电。
        try { AppController.onAppForeground() } catch (_: Exception) {}
        UpdateManager.attach(this)
        UpdateManager.retryPendingInstall(this)
        handleOpenUpdateIntent()
        UpdateManager.showWhatsNewIfNeeded(this)
        maybeAutoCheck()
    }

    /**
     * 磁贴第一次点按时系统还没有 VPN 授权，会带着 EXTRA_CONNECT 打开 App：
     * 直接走进授权流程，授权成功后自动连接，用户不用回控制中心再点一次。
     */
    private fun handleLaunchIntent() {
        if (intent?.getBooleanExtra(EXTRA_CONNECT, false) != true) return
        intent.removeExtra(EXTRA_CONNECT)
        // 磁贴没有页面上下文，统一按全局代理连接。
        requestVpnAndConnect("global")
    }

    private fun handleOpenUpdateIntent() {
        val shouldOpen = intent?.getBooleanExtra("open_update", false) == true
        if (shouldOpen) {
            intent.removeExtra("open_update")
            UpdateManager.hasDownloadedFile(this)
        }
    }

    private fun maybeAutoCheck() {
        val last = AppController.prefs.lastUpdateCheckAt
        val now = System.currentTimeMillis()
        if (now - last < 10 * 60 * 1000L) return
        AppController.prefs.lastUpdateCheckAt = now
        webView.postDelayed({
            if (!isFinishing && !isDestroyed) UpdateManager.check(this, manual = false)
        }, 2200)
    }

    override fun onNewIntent(intent: Intent?) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleOpenUpdateIntent()
        handleLaunchIntent()
    }

    override fun onStart() {
        super.onStart()
        if (!receiverRegistered) {
            val filter = IntentFilter().apply {
                addAction(UpdateManager.ACTION_PROGRESS)
                addAction(UpdateManager.ACTION_DONE)
                addAction(UpdateManager.ACTION_ERROR)
                addAction(MihomoVpnService.ACTION_STATE)
            }
            ContextCompat.registerReceiver(this, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
            receiverRegistered = true
        }
    }

    override fun onStop() {
        if (receiverRegistered) {
            try { unregisterReceiver(receiver) } catch (_: Exception) {}
            receiverRegistered = false
        }
        try { AppController.onAppBackground() } catch (_: Exception) {}
        super.onStop()
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQUEST_VPN) {
            if (resultCode == RESULT_OK) {
                startVpnService()
            } else {
                pendingVpnRequest = false
                Toast.makeText(this, "没有获得 VPN 权限，无法开启加速", Toast.LENGTH_LONG).show()
            }
        } else if (requestCode == REQUEST_UNKNOWN_SOURCES) {
            UpdateManager.retryPendingInstall(this)
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (webView.canGoBack()) webView.goBack() else moveTaskToBack(true)
    }

    override fun onDestroy() {
        try { webView.destroy() } catch (_: Exception) {}
        super.onDestroy()
    }
}
