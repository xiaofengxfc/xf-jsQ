package com.xiaofengxfc.xfaccelerator

import uniffi.xf_ffi.ConfigRequest
import java.io.File
import java.io.RandomAccessFile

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

    /** 内核只在这条规则出现时才需要 GeoIP 数据库，所以它必须跟着数据库一起开关。 */
    private const val GEOIP_CN_DIRECT = "GEOIP,CN,DIRECT"

    /** 数据目录里那份 MMDB 至少这么大才算下载完整（残缺的库会让内核起不来）。 */
    private const val GEOIP_MIN_BYTES = 1_000_000L

    /** MMDB 的元数据标记在文件尾部：用它确认下来的是数据库，而不是半截文件或错误页。 */
    private const val MMDB_MARKER = "MaxMind.com"

    /**
     * 有没有可用的 GeoIP 数据库。
     *
     * 有库才能按 IP 判定「是不是国内」；没有库时内核会为了这条规则现场去下载 mmdb，
     * 国内网络下经常卡到 25 秒启动超时——所以宁可只用域名清单。
     *
     * 必须看文件尾部的 MMDB 标记：只看大小会把下了一半的残文件当成可用，
     * 内核加载时判成 `MMDB invalid, remove and download`，连接直接卡死（真机踩过）。
     */
    fun geoipAvailable(): Boolean {
        val file = File(MihomoManager.dataDirPath(), "geoip.metadb")
        if (!file.isFile || file.length() < GEOIP_MIN_BYTES) return false
        return try {
            RandomAccessFile(file, "r").use { handle ->
                val tailLength = minOf(handle.length(), 512L)
                val tail = ByteArray(tailLength.toInt())
                handle.seek(handle.length() - tailLength)
                handle.readFully(tail)
                tail.toString(Charsets.ISO_8859_1).contains(MMDB_MARKER)
            }
        } catch (_: Exception) {
            false
        }
    }

    fun build(
        nodes: List<ProxyNode>,
        tunFd: Int,
        secret: String,
        ruleMode: Boolean = false,
    ): String {
        if (nodes.isEmpty()) throw IllegalStateException("没有可用节点，无法生成配置")
        // 域名清单在 xf-core 里（`CN_DIRECT_RULES` / `CN_BULK_DIRECT_RULES`），两端同一份：
        // - 全局代理：只有视频/下载这类大流量国内直连，其余走节点；
        // - 规则代理：完整国内清单直连（splitChina=true），其余走节点。
        val extraDirectRules = ArrayList<String>()
        extraDirectRules.add(PLAY_CACHE_DIRECT)
        if (ruleMode && geoipAvailable()) {
            // 域名清单总有漏网的（IP 直连、换过域名的 CDN），有库时再按 IP 兜一层。
            extraDirectRules.add(GEOIP_CN_DIRECT)
        }
        val request = ConfigRequest(
            nodesJson = nodes.map { node ->
                org.json.JSONObject(node.proxy as Map<*, *>).toString()
            },
            tun = tunFd > 0,
            // 两种模式都让内核把流量交给节点组；区别只在分流规则。
            global = true,
            // 规则代理打开国内分流；全局代理只直连大流量（见上面的 extraDirectRules）。
            splitChina = ruleMode,
            secret = secret,
            // 手机端不暴露端口设置，沿用旧值。
            mixedPort = 7890.toUShort(),
            controlPort = 9090.toUShort(),
            dnsPort = 1053.toUShort(),
            tunFd = if (tunFd > 0) tunFd else null,
            perProcessRules = false,
            extraDirectRules = extraDirectRules,
            // VpnService 的隧道 MTU 就是 1500。
            tunMtu = 1500u,
        )
        val outcome = XfCore.buildConfig(request)
        if (!outcome.ok) throw IllegalStateException(outcome.error)
        return outcome.yaml
    }
}
