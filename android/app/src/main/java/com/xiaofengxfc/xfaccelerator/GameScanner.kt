package com.xiaofengxfc.xfaccelerator

import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import org.json.JSONArray
import org.json.JSONObject

/**
 * 手机端的应用清单。
 * 不假设"游戏一定叫什么名字"：把已安装的第三方应用都列出来，
 * 识别成游戏的排在前面。内置游戏库靠它判断"装没装"，游戏库外的游戏也靠它进列表。
 */
object GameScanner {
    data class InstalledApp(val packageName: String, val label: String, val game: Boolean)

    // 只用来排序和标注，不作为过滤条件——过滤掉会让用户根本选不到自己的游戏。
    // 用足够具体的片段，避免 "tencent" 这类发行商前缀把 QQ、企业微信也标成游戏。
    private val KEYWORDS = listOf(
        "game", "games", ".tmgp", "mihoyo", "hypergryph", "kuro", "lilith",
        "supercell", ".riot", "moonton", "habby", "epicgames", "hoyoverse",
        "garena", "funplus", "centurygame", "perfectworld", "shadowverse",
        "pokemon", "arcade", ".m4399", "gamecenter", "cloudgame",
    )
    // 商店、社区、助手类应用名字里也常带 game/发行商名，不能当游戏进"本机游戏"。
    // 商店、社区、助手、系统服务类应用名字里也常带 game/发行商名，不能当游戏进"本机游戏"。
    private val NOT_GAME_LABEL = Regex(
        "游戏盒|游戏中心|助手|社区|论坛|盒子|商店|市场|大厅|平台|攻略|资讯|加速器|俱乐部|" +
            "游戏服务|游戏高能|高能时刻|米游社|街区|服务|中心|插件|管理|SDK"
    )
    private val NOT_GAME_PACKAGE = Regex("\\.(bbs|forum|community|store|market|assistant|helper|toolbox|sdk|service|provider|plugin)(\\.|$)")

    fun isGame(packageName: String): Boolean {
        val lower = packageName.lowercase()
        if (NOT_GAME_PACKAGE.containsMatchIn(lower)) return false
        return KEYWORDS.any { lower.contains(it) }
    }

    /** 清单外的应用要不要当作"本机游戏"：名字像商店/社区的排除掉。 */
    fun isExtraGame(app: InstalledApp): Boolean =
        app.game && !NOT_GAME_LABEL.containsMatchIn(app.label)

    /**
     * 应用名和游戏库里的名字/别名对得上，也算游戏。
     * 只看包名会漏掉一大票国内手游：包名是 com.xxx.yyy，既没有关键词，
     * 也没打 CATEGORY_GAME 标记，用户在自己的游戏列表里根本找不到。
     */
    @Volatile
    private var catalogLabels: Set<String>? = null

    private fun normalizeLabel(value: String): String {
        val builder = StringBuilder(value.length)
        for (char in value.lowercase()) {
            if (char.isLetterOrDigit()) builder.append(char)
        }
        return builder.toString()
    }

    private fun catalogLabelSet(context: Context): Set<String> {
        catalogLabels?.let { return it }
        val set = HashSet<String>()
        for (entry in GameLibrary.entries(context)) {
            set.add(normalizeLabel(entry.name))
            for (alias in entry.aliases) set.add(normalizeLabel(alias))
        }
        // 太短的名字（"游戏""传奇"这类）容易误伤，只留 3 个字以上的。
        val filtered = set.filter { it.length >= 3 }.toSet()
        catalogLabels = filtered
        return filtered
    }

    fun matchesCatalog(context: Context, label: String): Boolean {
        val key = normalizeLabel(label)
        if (key.length < 3) return false
        return catalogLabelSet(context).contains(key)
    }

    @Volatile var lastApiCount: Int = -1
        private set
    @Volatile var lastShellCount: Int = -1
        private set

    /** 已安装应用（包名、名称、是否像游戏）。内置游戏库与"任意已装游戏"都用这一份数据。 */
    fun installedApps(context: Context): List<InstalledApp> {
        val pm = context.packageManager
        val names = installedPackages(pm)
        val found = ArrayList<Triple<String, String, Boolean>>()
        for (packageName in names) {
            if (packageName == context.packageName) continue
            val app = try { pm.getApplicationInfo(packageName, 0) } catch (_: Exception) { null }
            val label = if (app != null) runCatching { pm.getApplicationLabel(app).toString() }.getOrDefault(packageName) else packageName
            val isSystem = app != null && (app.flags and ApplicationInfo.FLAG_SYSTEM) != 0
            val category = try { app?.category ?: -1 } catch (_: Throwable) { -1 }
            // 系统应用只有在"确实是游戏"时才留下：小米的"游戏服务/游戏高能时刻"这类
            // 包名带 game 的系统组件混进列表后，用户根本没法用它加速。
            val byCatalog = matchesCatalog(context, label)
            val looksLikeGame = category == ApplicationInfo.CATEGORY_GAME ||
                byCatalog ||
                (isGame(packageName) && !isSystem)
            if (isSystem && !looksLikeGame) continue
            found.add(Triple(packageName, label, looksLikeGame))
        }
        found.sortWith(compareByDescending<Triple<String, String, Boolean>> { it.third }.thenBy { it.second.lowercase() })
        return found.map { InstalledApp(it.first, it.second, it.third) }
    }

    fun scan(context: Context): JSONArray {
        val result = JSONArray()
        for (app in installedApps(context)) {
            result.put(JSONObject().put("package", app.packageName).put("label", app.label).put("game", app.game))
        }
        return result
    }

    /**
     * 取已安装应用列表。
     * 某些机型上 QUERY_ALL_PACKAGES 不生效，getInstalledPackages 只返回一两个包，
     * 这时退回系统命令，保证总能看到用户装的应用。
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

    /** 用户勾选的应用 id，保存在 prefs 里，格式是逗号分隔。 */
    fun selected(context: Context, prefs: AppPrefs): List<String> =
        prefs.gamePackages.split(",").map { it.trim() }.filter { it.isNotEmpty() }

    fun saveSelection(prefs: AppPrefs, packages: List<String>) {
        prefs.gamePackages = packages.distinct().joinToString(",")
    }
}