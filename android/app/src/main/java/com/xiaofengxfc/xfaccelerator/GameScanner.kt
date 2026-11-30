package com.xiaofengxfc.xfaccelerator

import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import org.json.JSONArray
import org.json.JSONObject

/**
 * 手机端需要加速的游戏应用。
 * 安装包里没有内置名单，改为扫描已安装应用、按分类与包名关键词识别游戏，由用户勾选。
 */
object GameScanner {
    // Android 把游戏归在 CATEGORY_GAME；部分渠道包不设置分类，再按包名关键词兜底。
    private val KEYWORDS = listOf(
        "game", "games", "tmgp", "mihoyo", "tencent", "netease", "hypergryph",
        "kuro", "lilith", "supercell", "riot", "moonton", "habby", "epicgames",
        "hoyoverse", "bilibili", "garena", "funplus", "century", "perfectworld",
        "yingxiong", "hikari", "shadowverse", "pokemon", "sports", "arcade",
    )

    fun isGame(packageName: String): Boolean {
        val lower = packageName.lowercase()
        return KEYWORDS.any { lower.contains(it) }
    }

    fun scan(context: Context): JSONArray {
        val pm = context.packageManager
        val result = JSONArray()
        val packages = try {
            pm.getInstalledPackages(PackageManager.GET_META_DATA)
        } catch (_: Exception) {
            emptyList()
        }
        val found = ArrayList<Triple<String, String, Boolean>>()
        for (info in packages) {
            val app = info.applicationInfo ?: continue
            val label = runCatching { pm.getApplicationLabel(app).toString() }.getOrDefault(info.packageName)
            // 优先用系统给的应用分类（API 26+ 提供，值 2 表示游戏）；
            // 老渠道包常常没有分类，再按包名关键词兜底。
            val category = try { info.applicationInfo?.category ?: -1 } catch (_: Throwable) { -1 }
            val looksLikeGame = category == ApplicationInfo.CATEGORY_GAME || isGame(info.packageName)
            if (!looksLikeGame) continue
            if (info.packageName == context.packageName) continue
            found.add(Triple(info.packageName, label, app.flags and ApplicationInfo.FLAG_SYSTEM != 0))
        }
        found.sortBy { it.second.lowercase() }
        for ((pkg, label, system) in found) {
            result.put(
                JSONObject()
                    .put("package", pkg)
                    .put("label", label)
                    .put("system", system)
            )
        }
        return result
    }

    /** 用户勾选的游戏包名，保存在 prefs 里，格式是逗号分隔。 */
    fun selected(context: Context, prefs: AppPrefs): List<String> =
        prefs.gamePackages.split(",").map { it.trim() }.filter { it.isNotEmpty() }

    fun saveSelection(prefs: AppPrefs, packages: List<String>) {
        prefs.gamePackages = packages.distinct().joinToString(",")
    }
}
