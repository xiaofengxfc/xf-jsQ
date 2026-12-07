package com.xiaofengxfc.xfaccelerator

import android.content.Context

/**
 * 区服：游戏服务器在哪，就用哪里的出口节点。加速器和梯子的区别就在这——
 * 梯子永远挑延迟最低的节点，加速器先认区服，再在区服对应的节点里选。
 *
 * 规则现在只有一份：`xf-core` 里的 Rust 实现（桌面端用的是同一份代码）。
 * 这个 object 只剩两个职责：把 Kotlin 的 [Region] 类型翻译成绑定的类型，
 * 以及在需要节点对象本身的地方（[candidates]）按区域优先级排序。
 *
 * 旧版这里从 `assets/www/regions.json` 读正则和区服表，靠 `sync-shared` 脚本
 * 与电脑端保持同步；那份副本已经删掉——副本一旦落后就会出现"界面显示亚服、
 * 实际选了美服节点"的问题。
 */
object ServerRegions {
    data class Region(val id: String, val name: String, val target: String)

    /** node：区内节点；fallback：没有该区服节点，只能借用现有线路；direct：国服没有国内节点，直连最快。 */
    data class Plan(val mode: String, val candidates: List<String>, val targets: List<String>)

    /** 保留签名：调用方仍在启动时调一次，但规则已经在 Rust 里，无需加载资源。 */
    @Suppress("UNUSED_PARAMETER")
    fun ensure(context: Context) = Unit

    /** 节点出口区域，判不出来返回空字符串。 */
    fun nodeRegion(nodeName: String): String = XfCore.regionOf(nodeName)

    fun label(code: String): String = XfCore.regionLabel(code)

    /** 保留签名：区域判定没有 Kotlin 侧缓存了，同名节点换了机房也不会读到旧值。 */
    fun clearCache() = Unit

    /** 一款游戏可选的区服；表里没有的游戏返回空列表，界面不显示区服选择。 */
    @Suppress("UNUSED_PARAMETER")
    fun regionsFor(context: Context, gameId: String): List<Region> {
        if (gameId.isBlank()) return emptyList()
        return XfCore.regionsOf(gameId).map { Region(it.id, it.name, it.target) }
    }

    /** 记住的区服失效（换游戏/数据更新）时回退到默认区服（列表第一项）。 */
    fun pickRegion(regions: List<Region>, savedId: String?): Region? {
        if (regions.isEmpty()) return null
        return regions.firstOrNull { it.id == savedId } ?: regions.first()
    }

    fun targets(region: Region?): List<String> =
        region?.let { XfCore.regionTargets(it.target) } ?: emptyList()

    /** 区服匹配的节点，按预设优先级排（亚服：香港 → 台湾 → 日本 → 韩国 → 新加坡）。 */
    fun candidates(region: Region?, nodes: List<ProxyNode>): List<ProxyNode> {
        val wanted = targets(region)
        if (wanted.isEmpty() || nodes.isEmpty()) return emptyList()
        val ranked = ArrayList<Triple<ProxyNode, Int, Int>>(nodes.size)
        nodes.forEachIndexed { index, node ->
            val rank = wanted.indexOf(nodeRegion(node.name))
            if (rank >= 0) ranked.add(Triple(node, rank, index))
        }
        // 先按区服优先级，同优先级保持订阅顺序（sortedWith 是稳定排序）。
        return ranked.sortedWith(compareBy({ it.second }, { it.third })).map { it.first }
    }

    /** 区服方案；没有区服概念的游戏返回 auto 模式且不限制候选，调用方按全表处理。 */
    fun plan(region: Region?, nodes: List<ProxyNode>): Plan {
        if (region == null) return Plan("auto", emptyList(), emptyList())
        val result = XfCore.planForRegion(region.target, nodes.map { it.name })
        return Plan(result.mode, result.candidates, result.targets)
    }

    /** 节点是否属于当前区服；没有区服约束时一律算匹配。 */
    fun nodeInRegion(code: String, region: Region?): Boolean {
        if (region == null) return true
        return XfCore.nodeInRegion(code, "", region.target)
    }
}
