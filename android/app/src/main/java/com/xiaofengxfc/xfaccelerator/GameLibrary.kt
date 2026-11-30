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
        val packages: List<String>
    )

    val GAMES: List<Entry> = listOf(
        Entry("genshin", "原神", "开放世界", listOf("com.miHoYo.Yuanshen", "com.miHoYo.GenshinImpact", "com.miHoYo.yuanshen")),
        Entry("starrail", "崩坏：星穹铁道", "回合制", listOf("com.miHoYo.hkrpg", "com.miHoYo.starrail")),
        Entry("zzz", "绝区零", "动作", listOf("com.miHoYo.Nap", "com.miHoYo.zzz")),
        Entry("honkai3", "崩坏3", "动作", listOf("com.miHoYo.bh3", "com.miHoYo.enterprise.NGHSoD")),
        Entry("honorofkings", "王者荣耀", "MOBA", listOf("com.tencent.tmgp.sgame")),
        Entry("pubgm", "和平精英", "战术竞技", listOf("com.tencent.tmgp.pubgmhd")),
        Entry("lolm", "英雄联盟手游", "MOBA", listOf("com.tencent.lolm", "com.tencent.tmgp.lolm")),
        Entry("codm", "使命召唤手游", "FPS", listOf("com.tencent.tmgp.cod")),
        Entry("cfm", "穿越火线：枪战王者", "FPS", listOf("com.tencent.tmgp.cf")),
        Entry("dnfm", "地下城与勇士手游", "动作", listOf("com.tencent.tmgp.dnf")),
        Entry("qqspeed", "QQ飞车手游", "竞速", listOf("com.tencent.tmgp.speedmobile")),
        Entry("naraka_m", "永劫无间手游", "动作竞技", listOf("com.netease.yjwj", "com.netease.yjwjm")),
        Entry("identityv", "第五人格", "非对称竞技", listOf("com.netease.dwrg")),
        Entry("onmyoji", "阴阳师", "卡牌", listOf("com.netease.onmyoji")),
        Entry("knivesout", "荒野行动", "战术竞技", listOf("com.netease.hyxd")),
        Entry("eggy", "蛋仔派对", "休闲竞技", listOf("com.netease.party")),
        Entry("wuthering", "鸣潮", "开放世界", listOf("com.kurogame.wutheringwaves", "com.kuro.cloudgame")),
        Entry("punishing", "战双帕弥什", "动作", listOf("com.kurogame.punishing.grayraven")),
        Entry("arknights", "明日方舟", "策略", listOf("com.hypergryph.arknights", "com.hypergryph.arknights.bilibili")),
        Entry("azurlane", "碧蓝航线", "策略", listOf("com.bilibili.azurlane")),
        Entry("alchemy", "少女前线2：追放", "策略", listOf("com.sunborn.girlsfrontline.neuralcloud")),
        Entry("nikke", "胜利女神：新的希望", "射击", listOf("com.tencent.tmgp.nikke")),
        Entry("mahjong", "雀魂麻将", "麻将", listOf("com.mahjongsoul.cn", "com.mahjongsoul.azure")),
        Entry("brawlstars", "荒野乱斗", "休闲竞技", listOf("com.tencent.tmgp.supercell.brawlstars")),
        Entry("clashroyale", "皇室战争", "策略", listOf("com.tencent.tmgp.supercell.clashroyale")),
        Entry("mrfz", "我的勇者", "动作", listOf("com.zhangqiang.game")),
        Entry("periphery", "尘白禁区", "射击", listOf("com.seasun.snowbreak")),
        Entry("towerfantasy", "幻塔", "开放世界", listOf("com.pwrd.hotta.laohu", "com.hotta.gg")),
        Entry("mlbb", "无尽对决", "MOBA", listOf("com.mobile.legends")),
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

    fun toJson(context: Context): JSONArray {
        val array = JSONArray()
        for (entry in GAMES) {
            val pkgs = installedPackages(context, entry)
            array.put(
                JSONObject()
                    .put("id", entry.id)
                    .put("name", entry.name)
                    .put("category", entry.category)
                    .put("packages", JSONArray(pkgs))
                    .put("installed", pkgs.isNotEmpty())
            )
        }
        return array
    }
}
