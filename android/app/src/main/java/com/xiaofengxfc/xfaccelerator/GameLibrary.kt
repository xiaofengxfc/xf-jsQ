package com.xiaofengxfc.xfaccelerator

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import org.json.JSONArray
import org.json.JSONObject

/**
 * 内置手游库。
 * 和电脑端一样，用户从固定清单里挑游戏，不再依赖扫描。
 * 每个条目列出该游戏在国内常见的包名，用于判断是否已安装、以及把选中项交给 VpnService。
 */
object GameLibrary {
    data class Entry(
        val id: String,
        val name: String,
        val category: String,
        val packages: List<String>,
        val short: String = "",
        val tone: String = "#2563eb"
    )

    val GAMES: List<Entry> = listOf(
        Entry("genshin", "原神", "开放世界", listOf("com.miHoYo.Yuanshen", "com.miHoYo.GenshinImpact", "com.miHoYo.yuanshen"), "原", "#4aa8ff"),
        Entry("starrail", "崩坏：星穹铁道", "回合制", listOf("com.miHoYo.hkrpg", "com.miHoYo.starrail"), "星", "#7b61ff"),
        Entry("zzz", "绝区零", "动作", listOf("com.miHoYo.Nap", "com.miHoYo.zzz"), "绝", "#f5a623"),
        Entry("honkai3", "崩坏3", "动作", listOf("com.miHoYo.bh3", "com.miHoYo.enterprise.NGHSoD"), "崩", "#5b8def"),
        Entry("honorofkings", "王者荣耀", "MOBA", listOf("com.tencent.tmgp.sgame"), "王", "#c9a227"),
        Entry("pubgm", "和平精英", "战术竞技", listOf("com.tencent.tmgp.pubgmhd"), "和", "#e8a020"),
        Entry("lolm", "英雄联盟手游", "MOBA", listOf("com.tencent.lolm", "com.tencent.tmgp.lolm"), "L", "#2f6bff"),
        Entry("codm", "使命召唤手游", "FPS", listOf("com.tencent.tmgp.cod"), "C", "#4b5563"),
        Entry("cfm", "穿越火线：枪战王者", "FPS", listOf("com.tencent.tmgp.cf"), "火", "#e23a3a"),
        Entry("dnfm", "地下城与勇士手游", "动作", listOf("com.tencent.tmgp.dnf"), "D", "#a0522d"),
        Entry("qqspeed", "QQ飞车手游", "竞速", listOf("com.tencent.tmgp.speedmobile"), "Q", "#1fb6ff"),
        Entry("naraka_m", "永劫无间手游", "动作竞技", listOf("com.netease.yjwj", "com.netease.yjwjm"), "永", "#d84b3a"),
        Entry("identityv", "第五人格", "非对称竞技", listOf("com.netease.dwrg"), "第", "#6b7280"),
        Entry("onmyoji", "阴阳师", "卡牌", listOf("com.netease.onmyoji"), "阴", "#c0392b"),
        Entry("knivesout", "荒野行动", "战术竞技", listOf("com.netease.hyxd"), "荒", "#3b7f64"),
        Entry("eggy", "蛋仔派对", "休闲竞技", listOf("com.netease.party"), "蛋", "#ff8a3d"),
        Entry("wuthering", "鸣潮", "开放世界", listOf("com.kurogame.wutheringwaves", "com.kuro.cloudgame"), "鸣", "#2f9e8f"),
        Entry("punishing", "战双帕弥什", "动作", listOf("com.kurogame.punishing.grayraven"), "战", "#8c5bd8"),
        Entry("arknights", "明日方舟", "策略", listOf("com.hypergryph.arknights", "com.hypergryph.arknights.bilibili"), "明", "#1f6feb"),
        Entry("azurlane", "碧蓝航线", "策略", listOf("com.bilibili.azurlane"), "碧", "#4aa8ff"),
        Entry("alchemy", "少女前线2：追放", "策略", listOf("com.sunborn.girlsfrontline.neuralcloud"), "少", "#d97706"),
        Entry("nikke", "胜利女神：新的希望", "射击", listOf("com.tencent.tmgp.nikke"), "胜", "#d946a0"),
        Entry("mahjong", "雀魂麻将", "麻将", listOf("com.mahjongsoul.cn", "com.mahjongsoul.azure"), "雀", "#0e9f6e"),
        Entry("brawlstars", "荒野乱斗", "休闲竞技", listOf("com.tencent.tmgp.supercell.brawlstars"), "乱", "#f0a500"),
        Entry("clashroyale", "皇室战争", "策略", listOf("com.tencent.tmgp.supercell.clashroyale"), "皇", "#2f6fb0"),
        Entry("mrfz", "我的勇者", "动作", listOf("com.zhangqiang.game"), "勇", "#b45309"),
        Entry("periphery", "尘白禁区", "射击", listOf("com.seasun.snowbreak"), "尘", "#0ea5e9"),
        Entry("towerfantasy", "幻塔", "开放世界", listOf("com.pwrd.hotta.laohu", "com.hotta.gg"), "幻", "#55a868"),
        Entry("mlbb", "无尽对决", "MOBA", listOf("com.mobile.legends"), "无", "#7c3aed"),
    )

    /** 该游戏在当前设备上能匹配到的包名（可能为空）。 */
    fun installedPackages(context: Context, entry: Entry): List<String> {
        val pm = context.packageManager
        val found = ArrayList<String>()
        for (pkg in entry.packages) {
            val ok = try { pm.getPackageInfo(pkg, 0); true } catch (_: PackageManager.NameNotFoundException) { false }
            if (ok) found.add(pkg)
        }
        return found
    }

    fun isInstalled(context: Context, entry: Entry): Boolean = installedPackages(context, entry).isNotEmpty()

    fun packageFor(context: Context, id: String): String? {
        val entry = GAMES.firstOrNull { it.id == id } ?: return null
        return installedPackages(context, entry).firstOrNull()
    }

    /** 只返回本机已安装的游戏；图标直接用应用自身的官方图标。 */
    fun toJson(context: Context): JSONArray {
        val array = JSONArray()
        val pm = context.packageManager
        for (entry in GAMES) {
            val pkgs = installedPackages(context, entry)
            if (pkgs.isEmpty()) continue
            val icon = drawableToBase64(pm.getApplicationIcon(pkgs[0]))
            array.put(
                JSONObject()
                    .put("id", entry.id)
                    .put("name", entry.name)
                    .put("category", entry.category)
                    .put("short", entry.short.ifBlank { entry.name.take(1) })
                    .put("tone", entry.tone)
                    .put("packages", JSONArray(pkgs))
                    .put("installed", true)
                    .put("icon", icon ?: JSONObject.NULL)
            )
        }
        return array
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