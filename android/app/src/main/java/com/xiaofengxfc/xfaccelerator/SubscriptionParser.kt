package com.xiaofengxfc.xfaccelerator

import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.URL
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

object SubscriptionParser {

    /**
     * 解析订阅文本（Base64 节点列表或 Clash YAML）。
     *
     * 规则在 Rust 里：与电脑端共用同一份实现，包括「YAML 解析失败时退回宽松段解析」
     * 那条兜底。这里只做类型转换。
     */
    fun parse(content: String, sourceUrl: String = ""): SubscriptionResult {
        val outcome = XfCore.parseSubscription(content, sourceUrl)
        if (!outcome.ok) throw IllegalArgumentException(outcome.error)
        val nodes = outcome.nodes.map { record ->
            ProxyNode(
                id = record.id,
                name = record.name,
                type = record.kind,
                server = record.server,
                port = record.port.toInt(),
                proxy = XfCore.proxyOf(record),
            )
        }
        val errors = ArrayList<String>()
        if (outcome.skipped > 0u) errors.add("跳过 ${outcome.skipped} 个不可用节点")
        return SubscriptionResult(
            nodes = nodes,
            errors = errors,
            format = outcome.format,
            source = sourceUrl,
            importedAt = isoNowUtc(),
            quota = SubscriptionQuota(info = outcome.info)
        )
    }

    private fun isoNowUtc(): String {
        val format = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'", Locale.US)
        format.timeZone = java.util.TimeZone.getTimeZone("UTC")
        return format.format(Date())
    }

    private fun open(url: String, proxyPort: Int?, token: String?): HttpURLConnection {
        val target = URL(url)
        if (target.protocol != "http" && target.protocol != "https") throw IllegalArgumentException("订阅链接必须是 http 或 https")
        val connection = if (proxyPort != null) {
            target.openConnection(Proxy(Proxy.Type.HTTP, InetSocketAddress("127.0.0.1", proxyPort))) as HttpURLConnection
        } else {
            target.openConnection(Proxy.NO_PROXY) as HttpURLConnection
        }
        connection.connectTimeout = 15000
        connection.readTimeout = 30000
        connection.instanceFollowRedirects = true
        connection.setRequestProperty("User-Agent", "mihomo/1.19.34")
        connection.setRequestProperty("Accept", "*/*")
        if (!token.isNullOrBlank()) connection.setRequestProperty("Authorization", "Bearer " + token)
        return connection
    }

    private fun readBody(connection: HttpURLConnection): String {
        val stream = if (connection.responseCode in 200..299) connection.inputStream else connection.errorStream
        val text = stream?.use { input ->
            BufferedReader(InputStreamReader(input, Charsets.UTF_8)).use { it.readText() }
        } ?: ""
        if (connection.responseCode !in 200..299) {
            throw IllegalStateException("订阅下载失败: HTTP " + connection.responseCode + (if (text.isNotBlank()) " " + text.take(160) else ""))
        }
        return text
    }

    fun fetch(url: String, proxyPort: Int? = null, token: String? = null): SubscriptionResult {
        val target = url.trim()
        if (target.isEmpty()) throw IllegalArgumentException("订阅链接不能为空")
        var lastError: Exception? = null
        val candidates = if (proxyPort != null) listOf(proxyPort, null) else listOf<Int?>(null)
        for (port in candidates) {
            try {
                val connection = open(target, port, token)
                try {
                    val content = readBody(connection)
                    // 响应头里的流量/到期最准，响应读完连接就关了，先取出来。
                    val userinfo = connection.getHeaderField("subscription-userinfo")
                    val parsed = parse(content, target)
                    val quota = if (!userinfo.isNullOrBlank()) {
                        val record = XfCore.parseUserinfo(userinfo)
                        if (record.upload > 0 || record.download > 0 || record.total > 0 || record.expireAt > 0) {
                            SubscriptionQuota(
                                upload = record.upload,
                                download = record.download,
                                total = record.total,
                                expireAt = record.expireAt,
                                info = parsed.quota.info
                            )
                        } else {
                            parsed.quota
                        }
                    } else {
                        parsed.quota
                    }
                    return SubscriptionResult(parsed.nodes, parsed.errors, parsed.format, target, parsed.importedAt, quota)
                } finally {
                    connection.disconnect()
                }
            } catch (error: Exception) {
                lastError = error
            }
        }
        throw lastError ?: IllegalStateException("订阅下载失败")
    }
}
