package com.xiaofengxfc.xfaccelerator

import org.yaml.snakeyaml.DumperOptions
import org.yaml.snakeyaml.Yaml

object MihomoConfig {
    private val privateRules = listOf(
        "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
        "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve",
        "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve",
        "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve",
        "IP-CIDR,100.64.0.0/10,DIRECT,no-resolve",
        "IP-CIDR6,fc00::/7,DIRECT,no-resolve",
        "IP-CIDR6,fe80::/10,DIRECT,no-resolve",
        "DOMAIN-SUFFIX,local,DIRECT",
        "DOMAIN-SUFFIX,lan,DIRECT",
        "DOMAIN,localhost,DIRECT"
    )

    /**
     * Google Play 下载会被 302 到 gvt1-cn.com（Google 中国缓存，203.208.32.0/19）。
     * 全局加速时这段流量如果也塞进境外节点，节点侧连不上国内缓存：
     * 实测 302 后 19 秒超时，Play 商店的下载就一直卡在很低的速率。
     * 这一段直连手机自己的网络（中国移动/联通/电信）反而是最快的。
     */
    private val vpnDirectRules = listOf(
        "IP-CIDR,203.208.32.0/19,DIRECT,no-resolve"
    )

    fun build(
        nodes: List<ProxyNode>,
        settings: AppPrefs,
        tunFd: Int,
        secret: String,
        testUrl: String = "https://www.gstatic.com/generate_204"
    ): String {
        if (nodes.isEmpty()) throw IllegalStateException("没有可用节点，无法生成配置")
        val tunEnabled = tunFd > 0
        // 兜底过滤：缓存里可能留着内核不认的代理，混进去会让整份配置加载失败。
        val usable = nodes.filter { ProtocolParser.isUsableProxy(it.proxy) }
        if (usable.isEmpty()) throw IllegalStateException("没有可用节点，全部被内核拒绝")
        val names = usable.map { it.name }
        val dns = linkedMapOf<String, Any?>(
            "enable" to true,
            "listen" to "127.0.0.1:1053",
            "ipv6" to false,
            "enhanced-mode" to (if (tunEnabled) "fake-ip" else "redir-host"),
            "fake-ip-range" to "198.18.0.1/16",
            "fake-ip-filter" to listOf(
                "*.lan", "*.local", "+.msftconnecttest.com", "+.msftncsi.com", "+.stun.*.*"
            ),
            "default-nameserver" to listOf("223.5.5.5", "119.29.29.29"),
            "proxy-server-nameserver" to listOf("223.5.5.5", "119.29.29.29"),
            "nameserver" to listOf("https://dns.alidns.com/dns-query", "https://doh.pub/dns-query")
        )

        val config = linkedMapOf<String, Any?>(
            "mixed-port" to 7890,
            "allow-lan" to false,
            "bind-address" to "127.0.0.1",
            "mode" to "rule",
            "log-level" to "info",
            "external-controller" to "127.0.0.1:9090",
            "secret" to secret,
            "ipv6" to false,
            "unified-delay" to true,
            "tcp-concurrent" to true,
            "find-process-mode" to "off",
            "profile" to linkedMapOf("store-selected" to true, "store-fake-ip" to true),
            "dns" to dns,
            "proxies" to usable.map { it.proxy },
            "proxy-groups" to listOf(
                linkedMapOf(
                    // 不要用 url-test：内核会周期性对全部节点做健康检查，
                    // 和应用的测速互相抢连接，刚连上只测出一小部分节点、下载也会被拖慢。
                    "name" to "AUTO",
                    "type" to "select",
                    "proxies" to names
                ),
                linkedMapOf(
                    "name" to "GAME",
                    "type" to "select",
                    "proxies" to (listOf("AUTO") + names)
                )
            ),
            // 国内下载缓存直连，其余流量仍按原来的范围（全局/仅游戏）走 GAME。
            "rules" to (privateRules + vpnDirectRules + listOf("MATCH,GAME"))
        )

        if (tunEnabled) {
            config["tun"] = linkedMapOf<String, Any?>(
                "enable" to true,
                "stack" to "mixed",
                "dns-mode" to "hijack",
                "auto-route" to false,
                "auto-detect-interface" to true,
                "strict-route" to false,
                "dns-hijack" to listOf("any:53"),
                "mtu" to 1500,
                "file-descriptor" to 3
            )
        }

        val options = DumperOptions().apply {
            defaultFlowStyle = DumperOptions.FlowStyle.BLOCK
            isPrettyFlow = true
            indent = 2
            width = 140
        }
        return Yaml(options).dump(config)
    }
}
