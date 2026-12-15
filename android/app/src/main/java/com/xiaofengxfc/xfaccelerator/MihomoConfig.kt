package com.xiaofengxfc.xfaccelerator

import uniffi.xf_ffi.ConfigRequest

/**
 * 内核配置生成。
 *
 * 规则表、DNS 模板、proxy-groups 顺序都在 `xf-core` 里，与电脑端同源；
 * 这里只填平台差异（VpnService 的 fd、MTU、无进程分流、Play 缓存直连）。
 */
object MihomoConfig {
    /**
     * Google Play 下载会被 302 到 gvt1-cn.com（Google 中国缓存，203.208.32.0/19）。
     * 全局加速时这段流量如果也塞进境外节点，节点侧连不上国内缓存：
     * 实测 302 后 19 秒超时，Play 商店的下载就一直卡在很低的速率。
     * 这一段直连手机自己的网络（中国移动/联通/电信）反而是最快的。
     */
    private const val PLAY_CACHE_DIRECT = "IP-CIDR,203.208.32.0/19,DIRECT,no-resolve"

    /**
     * 有没有可用的 GeoIP 数据库：没有就从 APK 内置的那份复制到数据目录（见 [GeoIpBundle]）。
     *
     * 有库才能按 IP 判定「是不是国内」；没有库时内核会为了这条规则现场去下载 mmdb，
     * 国内网络下经常卡到 25 秒启动超时——所以宁可只用域名清单。
     */
    /** 有没有可用的 GeoIP 库：没有就从 APK 内置的那份复制到数据目录（见 [GeoIpBundle]）。
     *
     * 有库才能按 IP 判定「是不是国内」；没有库时内核会为了这条规则现场去下载 mmdb，
     * 国内网络下经常卡到 25 秒启动超时——所以宁可只用域名清单。
     */
    fun geoipReady(): Boolean = MihomoManager.ensureGeoIp()

    /** GeoSite 库（`geosite.dat`）：GEOSITE,cn 兜底与 DNS 分流策略都按它开关。 */
    fun geositeReady(): Boolean = MihomoManager.ensureGeosite()

    fun build(
        nodes: List<ProxyNode>,
        tunFd: Int,
        secret: String,
        ruleMode: Boolean = false,
        strictGlobal: Boolean = false,
        customRules: List<String> = emptyList(),
    ): String {
        if (nodes.isEmpty()) throw IllegalStateException("没有可用节点，无法生成配置")
        // 域名清单在 xf-core 里（`CN_DIRECT_RULES` / `CN_BULK_DIRECT_RULES`），两端同一份：
        // - 全局代理：只有视频/下载这类大流量国内直连，其余走节点；
        // - 规则代理：完整国内清单直连（splitChina=true），其余走节点；
        // - 严格全局：连大流量也不直连（规则代理不受影响，由核心在 splitChina 下忽略）。
        val extraDirectRules = ArrayList<String>()
        extraDirectRules.add(PLAY_CACHE_DIRECT)
        val request = ConfigRequest(
            nodesJson = nodes.map { node ->
                org.json.JSONObject(node.proxy as Map<*, *>).toString()
            },
            tun = tunFd > 0,
            // 规则代理打开国内分流；全局代理只直连大流量（见上面的 extraDirectRules）。
            splitChina = ruleMode,
            secret = secret,
            // 手机端不暴露端口设置，沿用旧值。
            mixedPort = 7890.toUShort(),
            controlPort = 9090.toUShort(),
            dnsPort = 1053.toUShort(),
            tunFd = if (tunFd > 0) tunFd else null,
            extraDirectRules = extraDirectRules,
            // VpnService 的隧道 MTU 就是 1500。
            tunMtu = 1500u,
            strictGlobal = !ruleMode && strictGlobal,
            customRules = customRules,
            geoipAvailable = geoipReady(),
            geositeAvailable = geositeReady(),
        )
        val outcome = XfCore.buildConfig(request)
        if (!outcome.ok) throw IllegalStateException(outcome.error)
        return outcome.yaml
    }
}
