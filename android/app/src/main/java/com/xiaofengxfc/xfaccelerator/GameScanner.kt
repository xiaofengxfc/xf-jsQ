package com.xiaofengxfc.xfaccelerator

import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import org.json.JSONArray
import org.json.JSONObject

/**
 * 手机端要加速的应用清单。
 * 不假设"游戏一定叫什么名字"：把已安装的第三方应用都列出来，
 * 识别成游戏的排在前面，最终由用户自己勾选。
 */
object GameScanner {
    // 只用来排序和标注，不作为过滤条件——过滤掉会让用户根本选不到自己的游戏。
    // 用足够具体的片段，避免 "tencent" 这类发行商前缀把 QQ、企业微信也标成游戏。
    private val KEYWORDS = listOf(
        "game", "games", ".tmgp", "mihoyo", "hypergryph", "kuro", "lilith",
        "supercell", ".riot", "moonton", "habby", "epicgames", "hoyoverse",
        "garena", "funplus", "centurygame", "perfectworld", "shadowverse",
        "pokemon", "arcade", ".m4399", "gamecenter", "cloudgame",
    )
    fun isGame(packageName: String): Boolean {
        val lower = packageName.lowercase()
        return KEYWORDS.any { lower.contains(it) }
    }

    @Volatile var lastApiCount: Int = -1
        private set
    @Volatile var lastShellCount: Int = -1
        private set

    fun scan(context: Context): JSONArray {
        val pm = context.packageManager
        val names = installedPackages(pm)
        val result = JSONArray()
        val found = ArrayList<Triple<String, String, Boolean>>()
        for (packageName in names) {
            if (packageName == context.packageName) continue
            val app = try { pm.getApplicationInfo(packageName, 0) } catch (_: Exception) { null }
            val label = if (app != null) runCatching { pm.getApplicationLabel(app).toString() }.getOrDefault(packageName) else packageName
            val isSystem = app != null && (app.flags and ApplicationInfo.FLAG_SYSTEM) != 0
            val category = try { app?.category ?: -1 } catch (_: Throwable) { -1 }
            val looksLikeGame = category == ApplicationInfo.CATEGORY_GAME || isGame(packageName)
            if (isSystem && !looksLikeGame) continue
            found.add(Triple(packageName, label, looksLikeGame))
        }
        found.sortWith(compareByDescending<Triple<String, String, Boolean>> { it.third }.thenBy { it.second.lowercase() })
        for ((pkg, label, game) in found) {
            result.put(JSONObject().put("package", pkg).put("label", label).put("game", game))
        }
        return result
    }

    /**
     * 取已安装应用列表。
     * 某些机型上 QUERY_ALL_PACKAGES 不生效，getInstalledPackages 只返回一两个包，
     * 这时退回 `pm list packages` 命令，保证总能看到用户装的应用。
     */
    private fun installedPackages(pm: PackageManager): List<String> {
        val viaApi = try {
            pm.getInstalledPackages(0).map { it.packageName }
        } catch (_: Exception) {
            emptyList()
        }
        lastApiCount = viaApi.size
        if (viaApi.size > 5) return viaApi

        // MIUI 等系统会对 getInstalledPackages 做额外限制（即使 QUERY_ALL_PACKAGES 已授予，
        // 也可能只返回本应用）。桌面可见应用通过 intent 查询不受包可见性过滤，
        // 这条路径拿到的正好是用户能启动的应用，足够用来挑游戏。
        val viaLauncher = LinkedHashSet<String>()
        for (action in listOf(Intent.ACTION_MAIN, "android.intent.action.LEANBACK_LAUNCHER")) {
            try {
                val intent = Intent(action).addCategory(Intent.CATEGORY_LAUNCHER)
                val resolved = pm.queryIntentActivities(intent, 0)
                for (info in resolved) {
                    info.activityInfo?.packageName?.let { viaLauncher.add(it) }
                }
            } catch (_: Exception) {
            }
        }
        lastShellCount = viaLauncher.size
        return (viaApi + viaLauncher).distinct()
    }

    /** 用户勾选的应用包名，保存在 prefs 里，格式是逗号分隔。 */
    fun selected(context: Context, prefs: AppPrefs): List<String> =
        prefs.gamePackages.split(",").map { it.trim() }.filter { it.isNotEmpty() }

    fun saveSelection(prefs: AppPrefs, packages: List<String>) {
        prefs.gamePackages = packages.distinct().joinToString(",")
    }
}