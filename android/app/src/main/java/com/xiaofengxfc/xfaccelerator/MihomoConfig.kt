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
     * 规则代理的直连清单：国内域名走手机自己的网络，其余走节点。
     *
     * 这里刻意不用 `GEOIP,CN,DIRECT`：那条规则要求内核先拿到 GeoIP 数据库，
     * 手机上首次启动会现场下载 mmdb，国内网络下经常卡到 25 秒启动超时（实测见过）。
     * 域名后缀清单不需要任何数据库，启动即生效。
     */
    private val CN_DIRECT_RULES = listOf(
        "DOMAIN-SUFFIX,cn,DIRECT",
        "DOMAIN-SUFFIX,qq.com,DIRECT",
        "DOMAIN-SUFFIX,tencent.com,DIRECT",
        "DOMAIN-SUFFIX,myqcloud.com,DIRECT",
        "DOMAIN-SUFFIX,weixin.com,DIRECT",
        "DOMAIN-SUFFIX,baidu.com,DIRECT",
        "DOMAIN-SUFFIX,bdstatic.com,DIRECT",
        "DOMAIN-SUFFIX,taobao.com,DIRECT",
        "DOMAIN-SUFFIX,tmall.com,DIRECT",
        "DOMAIN-SUFFIX,alicdn.com,DIRECT",
        "DOMAIN-SUFFIX,aliyun.com,DIRECT",
        "DOMAIN-SUFFIX,alipay.com,DIRECT",
        "DOMAIN-SUFFIX,jd.com,DIRECT",
        "DOMAIN-SUFFIX,163.com,DIRECT",
        "DOMAIN-SUFFIX,126.net,DIRECT",
        "DOMAIN-SUFFIX,bilibili.com,DIRECT",
        "DOMAIN-SUFFIX,hdslb.com,DIRECT",
        "DOMAIN-SUFFIX,douyin.com,DIRECT",
        "DOMAIN-SUFFIX,bytedance.com,DIRECT",
        "DOMAIN-SUFFIX,zhihu.com,DIRECT",
        "DOMAIN-SUFFIX,weibo.com,DIRECT",
        "DOMAIN-SUFFIX,xiaohongshu.com,DIRECT",
        "DOMAIN-SUFFIX,mi.com,DIRECT",
        "DOMAIN-SUFFIX,xiaomi.com,DIRECT",
        "DOMAIN-SUFFIX,huawei.com,DIRECT",
        "DOMAIN-SUFFIX,csdn.net,DIRECT",
        "DOMAIN-SUFFIX,gitee.com,DIRECT",
        "DOMAIN-SUFFIX,iqiyi.com,DIRECT",
        "DOMAIN-SUFFIX,youku.com,DIRECT",
        // Steam 下载 CDN：走国内直连比绕境外节点快得多。
        "DOMAIN-SUFFIX,steamcontent.com,DIRECT",
        "DOMAIN-SUFFIX,steamstatic.com,DIRECT",
    )

    fun build(
        nodes: List<ProxyNode>,
        settings: AppPrefs,
        tunFd: Int,
        secret: String,
        testUrl: String = "https://www.gstatic.com/generate_204",
        ruleMode: Boolean = false,
    ): String {
        if (nodes.isEmpty()) throw IllegalStateException("没有可用节点，无法生成配置")
        val request = ConfigRequest(
            nodesJson = nodes.map { node ->
                org.json.JSONObject(node.proxy as Map<*, *>).toString()
            },
            tun = tunFd > 0,
            // 两种模式都让内核把流量交给节点组；区别只在分流规则。
            global = true,
            // splitChina 始终关掉：它带的 `GEOIP,CN,DIRECT` 需要 GeoIP 数据库，
            // 手机上会现场下载 mmdb 并卡住启动。规则代理改用域名清单（见 CN_DIRECT_RULES）。
            splitChina = false,
            secret = secret,
            // 手机端不暴露端口设置，沿用旧值。
            mixedPort = 7890.toUShort(),
            controlPort = 9090.toUShort(),
            dnsPort = 1053.toUShort(),
            tunFd = if (tunFd > 0) tunFd else null,
            perProcessRules = false,
            extraDirectRules = if (ruleMode) CN_DIRECT_RULES + PLAY_CACHE_DIRECT else listOf(PLAY_CACHE_DIRECT),
            // VpnService 的隧道 MTU 就是 1500。
            tunMtu = 1500u,
        )
        val outcome = XfCore.buildConfig(request)
        if (!outcome.ok) throw IllegalStateException(outcome.error)
        return outcome.yaml
    }
}
