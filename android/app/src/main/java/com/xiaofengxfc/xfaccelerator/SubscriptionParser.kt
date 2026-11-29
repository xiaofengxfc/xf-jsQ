package com.xiaofengxfc.xfaccelerator

import org.yaml.snakeyaml.LoaderOptions
import org.yaml.snakeyaml.Yaml
import org.yaml.snakeyaml.constructor.SafeConstructor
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
    private fun looksLikeClashYaml(text: String): Boolean {
        return Regex("(?m)^\\s*(proxies|proxy-groups|mixed-port|port|socks-port|proxy-providers)\\s*:").containsMatchIn(text)
    }

    private fun uniqueName(seen: MutableMap<String, Int>, rawName: String?): String {
        val base = (rawName ?: "").trim().ifBlank { "未命名节点" }
        val count = seen[base] ?: 0
        seen[base] = count + 1
        return if (count == 0) base else base + " #" + (count + 1)
    }

    private fun stringifyKeys(value: Any?): Any? = when (value) {
        is Map<*, *> -> {
            val out = LinkedHashMap<String, Any?>()
            for ((key, item) in value) out[key.toString()] = stringifyKeys(item)
            out
        }
        is List<*> -> value.map { stringifyKeys(it) }
        else -> value
    }

    fun parse(content: String, sourceUrl: String = ""): SubscriptionResult {
        val text = content.trim()
        if (text.isEmpty()) throw IllegalArgumentException("订阅内容为空")
        val errors = ArrayList<String>()
        var nodes: List<ProxyNode> = emptyList()
        var format = "uri"

        if (looksLikeClashYaml(text)) {
            format = "clash"
            val document = try {
                Yaml(SafeConstructor(LoaderOptions())).load<Any?>(text)
            } catch (error: Exception) {
                throw IllegalArgumentException("Clash 订阅 YAML 解析失败: " + (error.message ?: ""))
            }
            val root = document as? Map<*, *> ?: throw IllegalArgumentException("Clash 订阅格式不正确")
            val proxies = root["proxies"] as? List<*> ?: throw IllegalArgumentException("Clash 订阅中没有可用的 proxies 节点")
            if (proxies.isEmpty()) throw IllegalArgumentException("Clash 订阅中没有可用的 proxies 节点")
            nodes = proxies.mapIndexedNotNull { index, item ->
                val map = stringifyKeys(item) as? Map<*, *> ?: return@mapIndexedNotNull null
                if (map["name"] == null || map["type"] == null || map["server"] == null) return@mapIndexedNotNull null
                @Suppress("UNCHECKED_CAST")
                ProtocolParser.proxyFromClash(map as Map<String, Any?>, index)
            }
        } else {
            var payload = text
            if (!payload.contains("://")) {
                payload = try {
                    ProtocolParser.decodeBase64(payload)
                } catch (error: Exception) {
                    throw IllegalArgumentException("订阅既不是 Clash YAML，也不是可解码的 Base64 节点列表")
                }
            }
            if (!payload.contains("://")) throw IllegalArgumentException("订阅中没有找到节点链接")
            val lines = payload.split(Regex("\\r?\\n")).map(String::trim).filter(String::isNotEmpty)
            val temp = ArrayList<ProxyNode>()
            lines.forEachIndexed { index, line ->
                if (line.startsWith("#") || line.startsWith("//")) return@forEachIndexed
                try {
                    temp.add(ProtocolParser.parseNodeUri(line, index))
                } catch (error: Exception) {
                    errors.add((error.message ?: "解析失败") + "：" + line.take(120))
                }
            }
            nodes = temp
        }

        if (nodes.isEmpty()) {
            throw IllegalArgumentException("没有解析出任何节点" + if (errors.isNotEmpty()) "（" + errors[0] + "）" else "")
        }

        val seen = LinkedHashMap<String, Int>()
        val unique = nodes.mapIndexed { index, node ->
            val name = uniqueName(seen, node.name)
            val proxy = LinkedHashMap(node.proxy)
            proxy["name"] = name
            node.copy(id = "n" + (index + 1), name = name, proxy = proxy)
        }
        return SubscriptionResult(
            nodes = unique,
            errors = errors,
            format = format,
            source = sourceUrl,
            importedAt = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'", Locale.US).apply {
                timeZone = java.util.TimeZone.getTimeZone("UTC")
            }.format(Date())
        )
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
                    return parse(content, target).let {
                        SubscriptionResult(it.nodes, it.errors, it.format, target, it.importedAt)
                    }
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
