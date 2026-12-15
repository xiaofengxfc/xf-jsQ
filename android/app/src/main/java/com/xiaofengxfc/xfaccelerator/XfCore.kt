package com.xiaofengxfc.xfaccelerator

import uniffi.xf_ffi.CustomRulesOutcome
import uniffi.xf_ffi.QuotaRecord
import uniffi.xf_ffi.RuleTestOutcome
import uniffi.xf_ffi.SubscriptionOutcome
import uniffi.xf_ffi.buildMihomoConfig
import uniffi.xf_ffi.coreVersion
import uniffi.xf_ffi.latencyStats
import uniffi.xf_ffi.normalizeCustomRules
import uniffi.xf_ffi.orderNodes as ffiOrderNodes
import uniffi.xf_ffi.parseSubscriptionText
import uniffi.xf_ffi.parseSubscriptionUserinfo
import uniffi.xf_ffi.subscriptionQuotaLines
import uniffi.xf_ffi.testProxyRule

/**
 * Rust 核心的 Kotlin 入口。
 *
 * 这一层刻意做得极薄：只做类型转换和错误兜底，不放任何业务判断。
 * 协议解析、订阅格式、测速打分、配置生成全在 [uniffi.xf_ffi] 背后的
 * Rust 实现里，桌面端用的是同一份代码——旧版那种「两端各写一套、靠脚本同步防漂移」
 * 的问题从此不存在。
 */
object XfCore {

    /** 核心版本：用于确认 APK 里的 .so 与安装包版本一致。 */
    fun version(): String = coreVersion()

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

    /** 解析订阅响应头 subscription-userinfo（upload/download/total/expire）。 */
    fun parseUserinfo(header: String): QuotaRecord = parseSubscriptionUserinfo(header)

    /** 订阅配额展示行：与桌面端共用 xf_core::format::quota_lines。 */
    fun quotaLines(quota: SubscriptionQuota): List<String> = subscriptionQuotaLines(
        quota.upload,
        quota.download,
        quota.total,
        quota.expireAt,
        quota.info,
    )

    /** 节点列表筛选与排序：与桌面端共用 xf_core::nodes::order_nodes，返回原列表下标。 */
    fun orderNodeIndices(
        query: String,
        onlyAvailable: Boolean,
        sortLatency: Boolean,
        favorites: List<String>,
        items: List<uniffi.xf_ffi.NodeOrderItem>,
    ): List<Int> = ffiOrderNodes(query, onlyAvailable, sortLatency, favorites, items).map { it.toInt() }

    /** 校验并规范自定义规则：空行与注释跳过，第一条不合法的规则返回错误。 */
    fun normalizeRules(lines: List<String>): CustomRulesOutcome = normalizeCustomRules(lines)

    /** 规则测试：与内核配置同一套规则表，离线判断一个域名/IP 的走向。 */
    fun testRule(
        input: String,
        ruleMode: Boolean,
        strictGlobal: Boolean,
        customRules: List<String>,
        geoipAvailable: Boolean,
        geositeAvailable: Boolean,
    ): RuleTestOutcome = testProxyRule(
        input,
        ruleMode,
        strictGlobal,
        customRules,
        geoipAvailable,
        geositeAvailable,
    )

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
