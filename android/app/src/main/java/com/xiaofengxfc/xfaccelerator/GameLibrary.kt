package com.xiaofengxfc.xfaccelerator

import android.content.Context
import android.content.pm.PackageManager
import org.json.JSONArray
import org.json.JSONObject

/**
 * 内置手游库 + 本机已安装游戏。
 * 清单来自 shared/games-catalog.json（scripts/build-catalog.mjs 生成，npm run sync-shared 同步到 assets/www/catalog.json），
 * 不再手写在 Kotlin 里：电脑端和手机端看的是同一份清单。
 * 清单里没有包名的条目用应用名兜底匹配；清单外的已安装游戏也作为"本机游戏"进列表。
 */
object GameLibrary {
    data class Entry(
        val id: String,
        val name: String,
        val category: String,
        val packages: List<String>,
        val short: String = "",
        val tone: String = "#2563eb",
        val aliases: List<String> = emptyList(),
        val local: Boolean = false
    )

    private data class Row(val entry: Entry, val packageName: String?, val icon: String?, val order: Int)

    @Volatile
    private var cache: List<Entry>? = null

    fun entries(context: Context): List<Entry> {
        cache?.let { return it }
        val loaded = load(context)
        cache = loaded
        return loaded
    }

    fun invalidate() {
        cache = null
    }

    private fun load(context: Context): List<Entry> {
        return try {
            val text = context.assets.open("www/catalog.json").bufferedReader(Charsets.UTF_8).use { it.readText() }
            val root = JSONObject(text)
            val array = root.optJSONArray("android") ?: return emptyList()
            val list = ArrayList<Entry>(array.length())
            for (index in 0 until array.length()) {
                val item = array.optJSONObject(index) ?: continue
                val id = item.optString("id").trim()
                val name = item.optString("name").trim()
                if (id.isEmpty() || name.isEmpty()) continue
                list.add(
                    Entry(
                        id = id,
                        name = name,
                        category = item.optString("category").ifBlank { "其他" },
                        packages = stringList(item.optJSONArray("packages")),
                        short = item.optString("short").ifBlank { name.take(2) },
                        tone = item.optString("tone").ifBlank { "#2563eb" },
                        aliases = stringList(item.optJSONArray("aliases"))
                    )
                )
            }
            list
        } catch (_: Exception) {
            emptyList()
        }
    }

    private fun stringList(array: JSONArray?): List<String> {
        if (array == null) return emptyList()
        val list = ArrayList<String>(array.length())
        for (index in 0 until array.length()) {
            val value = array.optString(index).trim()
            if (value.isNotEmpty()) list.add(value)
        }
        return list
    }

    /** 应用名归一：去掉空格与标点，中文也能对上（"崩坏：星穹铁道" 对 "崩坏星穹铁道"）。 */
    private fun normalize(value: String): String {
        val builder = StringBuilder(value.length)
        for (char in value.lowercase()) {
            if (char.isLetterOrDigit()) builder.append(char)
        }
        return builder.toString()
    }

    /** 内置条目在本机装好的包名（可能多个服）。 */
    fun installedPackages(context: Context, entry: Entry): List<String> {
        if (entry.packages.isEmpty()) return emptyList()
        val pm = context.packageManager
        val found = ArrayList<String>()
        for (pkg in entry.packages) {
            val ok = try { pm.getPackageInfo(pkg, 0); true } catch (_: PackageManager.NameNotFoundException) { false }
            if (ok) found.add(pkg)
        }
        return found
    }

    fun isInstalled(context: Context, entry: Entry): Boolean = installedPackages(context, entry).isNotEmpty()

    /** 清单里没写包名的条目：按应用名在已装游戏里反查。 */
    private fun packageByLabel(context: Context, entry: Entry): String? {
        val apps = GameScanner.installedApps(context)
        val wanted = (listOf(entry.name) + entry.aliases).map { normalize(it) }.toSet()
        return apps.firstOrNull { it.game && wanted.contains(normalize(it.label)) }?.packageName
    }

    /** 按游戏库 id 找本机实际的包名。pkg: 前缀表示"清单外的本机游戏"。 */
    fun packageFor(context: Context, id: String): String? {
        val clean = id.trim()
        if (clean.isEmpty()) return null
        if (clean.startsWith("pkg:")) return clean.removePrefix("pkg:").ifBlank { null }
        val entry = entries(context).firstOrNull { it.id == clean } ?: return null
        installedPackages(context, entry).firstOrNull()?.let { return it }
        return packageByLabel(context, entry)
    }

    /** 界面传上来的可能已经是包名：统一成游戏库 id，重启后勾选状态才不会丢。 */
    fun canonicalId(context: Context, value: String): String {
        val clean = value.trim()
        if (clean.isEmpty()) return clean
        val list = entries(context)
        list.firstOrNull { it.id == clean }?.let { return it.id }
        list.firstOrNull { it.packages.contains(clean) }?.let { return it.id }
        if (clean.startsWith("pkg:")) return clean
        return if (clean.contains(".")) "pkg:" + clean else clean
    }

    /**
     * 游戏库列表：
     * 1. 内置清单（已安装的排前面，未安装的也能浏览，和电脑端一致）；
     * 2. 本机扫描到、但清单里没有的游戏（任意已装游戏都能加速）。
     * 图标：装了的直接用应用自身图标；没装的没有图标，界面用首字母色块。
     */
    fun toJson(context: Context): JSONArray {
        val pm = context.packageManager
        val apps = GameScanner.installedApps(context)
        val byLabel = HashMap<String, GameScanner.InstalledApp>()
        for (app in apps) {
            if (app.game) byLabel.putIfAbsent(normalize(app.label), app)
        }

        val rows = ArrayList<Row>()
        val used = HashSet<String>()
        val list = entries(context)
        for (index in list.indices) {
            val entry = list[index]
            val installed = installedPackages(context, entry)
            var packageName = installed.firstOrNull()
            if (packageName == null && entry.packages.isEmpty()) {
                // 清单里没有包名的条目（大量国内手游）：用应用名/别名兜底。
                val candidates = listOf(entry.name) + entry.aliases
                for (candidate in candidates) {
                    val hit = byLabel[normalize(candidate)]
                    if (hit != null) {
                        packageName = hit.packageName
                        break
                    }
                }
            }
            if (!installed.isEmpty()) used.addAll(installed)
            if (packageName != null) used.add(packageName)
            rows.add(Row(entry, packageName, iconOf(pm, packageName), index))
        }

        for (app in apps) {
            if (!GameScanner.isExtraGame(app) || used.contains(app.packageName)) continue
            val entry = Entry(
                id = "pkg:" + app.packageName,
                name = app.label,
                category = "本机游戏",
                packages = listOf(app.packageName),
                short = app.label.take(2),
                local = true
            )
            used.add(app.packageName)
            rows.add(Row(entry, app.packageName, iconOf(pm, app.packageName), Int.MAX_VALUE))
        }

        rows.sortWith(compareByDescending<Row> { it.packageName != null }.thenBy { it.order }.thenBy { it.entry.name.lowercase() })

        val array = JSONArray()
        for (row in rows) {
            val entry = row.entry
            val packages = if (row.packageName != null) listOf(row.packageName) else installedPackages(context, entry)
            array.put(
                JSONObject()
                    .put("id", entry.id)
                    .put("name", entry.name)
                    .put("category", entry.category)
                    .put("short", entry.short.ifBlank { entry.name.take(1) })
                    .put("tone", entry.tone)
                    .put("packages", JSONArray(packages))
                    .put("installed", row.packageName != null)
                    // 区服列表跟着游戏一起给界面：空数组就是没有区服概念（单机/社区服）。
                    .put("regions", regionsJson(context, entry.id))
                    .put("icon", row.icon ?: JSONObject.NULL)
            )
        }
        return array
    }

    private fun regionsJson(context: Context, gameId: String): JSONArray {
        val array = JSONArray()
        for (region in ServerRegions.regionsFor(context, gameId)) {
            array.put(JSONObject().put("id", region.id).put("name", region.name).put("target", region.target))
        }
        return array
    }

    private fun iconOf(pm: PackageManager, packageName: String?): String? {
        if (packageName == null) return null
        return try {
            drawableToBase64(pm.getApplicationIcon(packageName))
        } catch (_: Exception) {
            null
        }
    }

    private fun drawableToBase64(drawable: android.graphics.drawable.Drawable?): String? {
        if (drawable == null) return null
        return try {
            val size = 96
            val bitmap = android.graphics.Bitmap.createBitmap(size, size, android.graphics.Bitmap.Config.ARGB_8888)
            val canvas = android.graphics.Canvas(bitmap)
            drawable.setBounds(0, 0, size, size)
            drawable.draw(canvas)
            val stream = java.io.ByteArrayOutputStream()
            bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, stream)
            "data:image/png;base64," + android.util.Base64.encodeToString(stream.toByteArray(), android.util.Base64.NO_WRAP)
        } catch (_: Exception) {
            null
        }
    }
}