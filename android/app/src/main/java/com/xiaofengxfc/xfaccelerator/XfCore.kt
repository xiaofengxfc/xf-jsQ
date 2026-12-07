package com.xiaofengxfc.xfaccelerator

import uniffi.xf_ffi.SubscriptionOutcome
import uniffi.xf_ffi.buildMihomoConfig
import uniffi.xf_ffi.coreVersion
import uniffi.xf_ffi.gameRegions
import uniffi.xf_ffi.latencyStats
import uniffi.xf_ffi.nodeRegion
import uniffi.xf_ffi.parseSubscriptionText

/**
 * Rust 核心的 Kotlin 入口。
 *
 * 这一层刻意做得极薄：只做类型转换和错误兜底，不放任何业务判断。
 * 协议解析、订阅格式、区服表、测速打分、配置生成全在 [uniffi.xf_ffi] 背后的
 * Rust 实现里，桌面端用的是同一份代码——旧版那种「两端各写一套、靠脚本同步防漂移」
 * 的问题从此不存在。
 */
object XfCore {

    /** 核心版本：用于确认 APK 里的 .so 与安装包版本一致。 */
    fun version(): String = coreVersion()

    /** 节点出口区域代码（hk / jp / us …），认不出返回空串。 */
    fun regionOf(nodeName: String): String = nodeRegion(nodeName)

    /** 区域代码 → 中文名（hk → 香港）。 */
    fun regionLabel(code: String): String = uniffi.xf_ffi.regionLabel(code)

    /** 区服 → 可接受的节点区域，按优先级排列。 */
    fun regionTargets(target: String): List<String> = uniffi.xf_ffi.regionTargets(target)

    /** 节点是否属于当前区服；`nodeRegion` 传空串时按节点名现场识别。 */
    fun nodeInRegion(nodeRegion: String, nodeName: String, target: String): Boolean =
        uniffi.xf_ffi.nodeInRegion(nodeRegion, nodeName, target)

    /** 区服规划：决定用区内节点、借用现有节点还是直连。 */
    fun planForRegion(target: String, nodeNames: List<String>) =
        uniffi.xf_ffi.planForRegion(target, nodeNames)

    /** 某款游戏可选的区服。空列表表示这款游戏没有区服概念，界面不显示选择器。 */
    fun regionsOf(gameId: String) = gameRegions(gameId)

    /** 解析订阅文本（Base64 节点列表或 Clash YAML）。 */
    fun parseSubscription(content: String, source: String): SubscriptionOutcome =
        parseSubscriptionText(content, source)

    /** 一组延迟样本 → 综合分。 */
    fun score(values: List<UInt>, failures: UInt, samples: UInt) =
        latencyStats(values, failures, samples)

    /**
     * 生成 mihomo 配置。Android 侧写完 `config.yaml` 后交给内核加载。
     * 参数直接透传，字段含义见 Rust 侧 `ConfigRequest`。
     */
    fun buildConfig(request: uniffi.xf_ffi.ConfigRequest) = buildMihomoConfig(request)

    /**
     * 节点代理对象：Rust 侧的 JSON 文本 → 纯 Kotlin 集合。
     *
     * 必须是纯 `Map` / `List` / 基本类型：配置最后由 SnakeYAML 序列化，
     * 它认 `java.util.Map`，但**不认 `org.json.JSONObject`**——直接把 JSONObject
     * 塞进 proxies 会写出格式错误的 YAML，而那个错误只有内核加载时才暴露。
     */
    fun proxyOf(node: uniffi.xf_ffi.NodeRecord): Map<String, Any?> =
        plain(org.json.JSONObject(node.proxyJson)) as? Map<String, Any?> ?: emptyMap()

    /**
     * 这条代理内核认不认。写配置前过滤用——
     * 一条内核不认识的代理会让整份配置校验失败，表现是「所有协议忽然都不能用」。
     */
    fun isUsableProxy(proxy: Map<String, Any?>): Boolean {
        val json = org.json.JSONObject(proxy as Map<*, *>).toString()
        return uniffi.xf_ffi.sanitizeProxyJson(json).ok
    }

    private fun plain(value: Any?): Any? = when (value) {
        is org.json.JSONObject -> value.keys().asSequence()
            .associateWith { key -> plain(value.get(key)) }
        is org.json.JSONArray -> (0 until value.length()).map { index -> plain(value.get(index)) }
        else -> value
    }
}
