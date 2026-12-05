package com.xiaofengxfc.xfaccelerator

import android.content.Context
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import java.util.regex.Pattern

/**
 * 区服：游戏服务器在哪，就用哪里的出口节点。加速器和梯子的区别就在这——
 * 梯子永远挑延迟最低的节点，加速器先认区服，再在区服对应的节点里选。
 *
 * 数据来自 shared/server-regions.js：npm run sync-shared 把它写成 assets/www/regions.json，
 * 电脑端、网页层和这里读的是同一张表，Kotlin 侧不另写关键词（另写一套必然漂移）。
 */
object ServerRegions {
    data class Region(val id: String, val name: String, val target: String)

    /** node：区内节点；fallback：没有该区服节点，只能借用现有线路；direct：国服没有国内节点，直连最快。 */
    data class Plan(val mode: String, val candidates: List<String>, val targets: List<String>)

    private class Rule(val code: String, val pattern: Pattern)

    @Volatile
    private var loaded = false

    private var labels: Map<String, String> = emptyMap()
    private var rules: List<Rule> = emptyList()
    private var presets: Map<String, List<String>> = emptyMap()
    private var games: Map<String, List<Region>> = emptyMap()

    /** 节点名 → 区域只在订阅变化时变，缓存一份，状态接口每两秒轮询不用重跑一遍正则。 */
    private val regionCache = ConcurrentHashMap<String, String>()

    @Synchronized
    fun ensure(context: Context) {
        if (loaded) return
        loaded = true
        val text = try {
            context.applicationContext.assets.open("www/regions.json")
                .bufferedReader(Charsets.UTF_8).use { it.readText() }
        } catch (_: Exception) {
            return
        }
        try {
            parse(text)
        } catch (_: Exception) {
            // 区服表读不出来就退化成「没有区服概念」，自动选路仍按原来的逻辑工作。
        }
    }

    private fun parse(text: String) {
        val root = JSONObject(text)
        val labelObject = root.optJSONObject("labels")
        if (labelObject != null) {
            val map = HashMap<String, String>()
            for (key in labelObject.keys()) map[key] = labelObject.optString(key)
            labels = map
        }
        val ruleArray = root.optJSONArray("rules")
        if (ruleArray != null) {
            val list = ArrayList<Rule>(ruleArray.length())
            for (index in 0 until ruleArray.length()) {
                val item = ruleArray.optJSONObject(index) ?: continue
                val code = item.optString("code").trim()
                val pattern = item.optString("pattern")
                if (code.isEmpty() || pattern.isEmpty()) continue
                try {
                    list.add(Rule(code, Pattern.compile(pattern)))
                } catch (_: Exception) {
                    // 单条正则不合法就跳过这一条，不影响其它区域。
                }
            }
            rules = list
        }
        val presetObject = root.optJSONObject("presets")
        if (presetObject != null) {
            val map = HashMap<String, List<String>>()
            for (key in presetObject.keys()) {
                val array = presetObject.optJSONArray(key) ?: continue
                val list = ArrayList<String>(array.length())
                for (index in 0 until array.length()) {
                    val value = array.optString(index).trim()
                    if (value.isNotEmpty()) list.add(value)
                }
                map[key] = list
            }
            presets = map
        }
        val gameObject = root.optJSONObject("games")
        if (gameObject != null) {
            val map = HashMap<String, List<Region>>()
            for (gameId in gameObject.keys()) {
                val array = gameObject.optJSONArray(gameId) ?: continue
                val list = ArrayList<Region>(array.length())
                for (index in 0 until array.length()) {
                    val item = array.optJSONObject(index) ?: continue
                    val id = item.optString("id").trim()
                    if (id.isEmpty()) continue
                    val name = item.optString("name").trim().ifEmpty { id }
                    val target = item.optString("target").trim().ifEmpty { "auto" }
                    list.add(Region(id, name, target))
                }
                map[gameId] = list
            }
            games = map
        }
    }

    /**
     * 节点出口区域，判不出来返回空字符串。
     * 取最后一个命中的区域：机场把中转链路写成「入口 出口」（沪日 / 香港中转 日本），
     * 出口在后面，按最后一个命中判定才不会把「香港中转 日本」当成香港。
     */
    fun nodeRegion(nodeName: String): String {
        val text = nodeName.trim().lowercase()
        if (text.isEmpty() || rules.isEmpty()) return ""
        regionCache[nodeName]?.let { return it }
        var found = ""
        for (rule in rules) {
            if (rule.pattern.matcher(text).find()) found = rule.code
        }
        if (regionCache.size < 4000) regionCache[nodeName] = found
        return found
    }

    fun label(code: String): String = labels[code] ?: ""

    /** 换了订阅就清缓存：同名节点可能换了机房，区域判定要重新算。 */
    fun clearCache() {
        regionCache.clear()
    }

    /** 一款游戏可选的区服；表里没有的游戏返回空列表，界面不显示区服选择。 */
    fun regionsFor(context: Context, gameId: String): List<Region> {
        if (gameId.isBlank()) return emptyList()
        ensure(context)
        return games[gameId] ?: emptyList()
    }

    /** 记住的区服失效（换游戏/数据更新）时回退到默认区服（列表第一项）。 */
    fun pickRegion(regions: List<Region>, savedId: String?): Region? {
        if (regions.isEmpty()) return null
        return regions.firstOrNull { it.id == savedId } ?: regions.first()
    }

    fun targets(region: Region?): List<String> = presets[region?.target ?: ""] ?: emptyList()

    /** 区服匹配的节点，按预设优先级排（亚服：香港 → 台湾 → 日本 → 韩国 → 新加坡）。 */
    fun candidates(region: Region?, nodes: List<ProxyNode>): List<ProxyNode> {
        val wanted = targets(region)
        if (wanted.isEmpty() || nodes.isEmpty()) return emptyList()
        val ranked = ArrayList<Pair<ProxyNode, Int>>(nodes.size)
        for (node in nodes) {
            val rank = wanted.indexOf(nodeRegion(node.name))
            if (rank >= 0) ranked.add(node to rank)
        }
        // sortedWith 是稳定排序：同一优先级保持订阅里的顺序。
        return ranked.sortedWith(compareBy { it.second }).map { it.first }
    }

    /** 区服方案；没有区服概念的游戏返回 node 模式且不限制候选，调用方按全表处理。 */
    fun plan(region: Region?, nodes: List<ProxyNode>): Plan {
        if (region == null) return Plan("auto", emptyList(), emptyList())
        val wanted = targets(region)
        val pool = candidates(region, nodes)
        if (pool.isNotEmpty()) return Plan("node", pool.map { it.name }, wanted)
        return Plan(if (wanted.contains("cn")) "direct" else "fallback", emptyList(), wanted)
    }

    /** 节点是否属于当前区服；没有区服约束时一律算匹配。 */
    fun nodeInRegion(code: String, region: Region?): Boolean {
        val wanted = targets(region)
        if (wanted.isEmpty()) return true
        return wanted.contains(code)
    }
}
