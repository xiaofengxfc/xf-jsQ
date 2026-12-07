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

    fun build(
        nodes: List<ProxyNode>,
        settings: AppPrefs,
        tunFd: Int,
        secret: String,
        testUrl: String = "https://www.gstatic.com/generate_204"
    ): String {
        if (nodes.isEmpty()) throw IllegalStateException("没有可用节点，无法生成配置")
        val request = ConfigRequest(
            nodesJson = nodes.map { node ->
                org.json.JSONObject(node.proxy as Map<*, *>).toString()
            },
            tun = tunFd > 0,
            // 手机端没有「只加速某个游戏」的能力：整机走节点，和旧实现一致。
            global = true,
            // 旧版手机端配置里没有国内直连段：TUN 由 tun2socks 接管，
            // 加 GEOIP,CN,DIRECT 会让部分流量绕开加速，行为和原来不同。
            splitChina = false,
            secret = secret,
            // 手机端不暴露端口设置，沿用旧值。
            mixedPort = 7890.toUShort(),
            controlPort = 9090.toUShort(),
            dnsPort = 1053.toUShort(),
            tunFd = if (tunFd > 0) tunFd else null,
            perProcessRules = false,
            extraDirectRules = listOf(PLAY_CACHE_DIRECT),
            // VpnService 的隧道 MTU 就是 1500。
            tunMtu = 1500u,
        )
        val outcome = XfCore.buildConfig(request)
        if (!outcome.ok) throw IllegalStateException(outcome.error)
        return outcome.yaml
    }
}
