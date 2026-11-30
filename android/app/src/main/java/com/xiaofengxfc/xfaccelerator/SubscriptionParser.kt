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


    /**
     * 内置的 proxies 段解析：只处理 Clash 订阅里节点真正用到的写法。
     * 当完整 YAML 库在个别机场配置上崩溃时用这条路径兜底。
     */
    private fun parseProxiesSection(text: String): List<Map<String, Any?>> {
        val lines = text.split(Regex("\\r?\\n"))
        var startIndex = -1
        var blockIndent = 0
        for ((i, raw) in lines.withIndex()) {
            if (Regex("^\\s*proxies\\s*:").containsMatchIn(raw)) {
                startIndex = i
                blockIndent = raw.length - raw.trimStart().length
                break
            }
        }
        if (startIndex < 0) return emptyList()

        val body = ArrayList<String>()
        for (i in (startIndex + 1) until lines.size) {
            val raw = lines[i]
            if (raw.isBlank()) continue
            val indent = raw.length - raw.trimStart().length
            if (indent <= blockIndent && Regex("^\\s*[A-Za-z_-]+\\s*:").containsMatchIn(raw)) break
            body.add(raw)
        }
        if (body.isEmpty()) return emptyList()

        val itemIndent = body.firstOrNull { it.trimStart().startsWith("- ") }?.let { it.length - it.trimStart().length } ?: return emptyList()
        val items = ArrayList<MutableList<String>>()
        var current: MutableList<String>? = null
        for (raw in body) {
            val indent = raw.length - raw.trimStart().length
            val trimmed = raw.trimStart()
            if (indent == itemIndent && (trimmed.startsWith("- ") || trimmed == "-")) {
                val bucket = ArrayList<String>()
                items.add(bucket)
                current = bucket
                bucket.add(trimmed.removePrefix("-").trim())
            } else if (current != null) {
                current.add(trimmed)
            }
        }

        val out = ArrayList<Map<String, Any?>>()
        for (item in items) {
            val map = parseProxyItem(item)
            if (map["name"] != null && map["type"] != null && map["server"] != null) out.add(map)
        }
        return out
    }

    private fun parseProxyItem(lines: List<String>): Map<String, Any?> {
        val map: MutableMap<String, Any?> = LinkedHashMap()
        val stack = ArrayList<Pair<Int, MutableMap<String, Any?>>>()
        stack.add(-1 to map)
        for (line in lines) {
            if (line.isBlank()) continue
            val indent = line.length - line.trimStart().length
            val content = line.trim()
            while (stack.size > 1 && indent <= stack[stack.size - 1].first) stack.removeAt(stack.size - 1)
            val parent = stack[stack.size - 1].second
            if (content.endsWith(":")) {
                val key = unquote(content.dropLast(1).trim())
                val child = LinkedHashMap<String, Any?>()
                parent[key] = child
                stack.add(indent to child)
                continue
            }
            val sep = content.indexOf(":")
            if (sep <= 0) continue
            val key = unquote(content.substring(0, sep).trim())
            parent[key] = parseScalar(content.substring(sep + 1).trim())
        }
        return map
    }

    private fun unquote(value: String): String {
        val text = value.trim()
        val first = if (text.isNotEmpty()) text[0] else ' '
        val last = if (text.isNotEmpty()) text[text.length - 1] else ' '
        val quoted = text.length >= 2 && first == '"' && last == '"'
        val single = text.length >= 2 && first == '\'' && last == '\''
        return if (quoted || single) text.substring(1, text.length - 1) else text
    }

    private fun parseScalar(raw: String): Any? {
        if (raw.isEmpty()) return ""
        if (raw.startsWith("[") && raw.endsWith("]")) {
            val inner = raw.substring(1, raw.length - 1).trim()
            if (inner.isEmpty()) return emptyList<String>()
            return inner.split(",").map { unquote(it.trim()) }
        }
        val text = unquote(raw)
        return when {
            text == "true" -> true
            text == "false" -> false
            text.toIntOrNull() != null -> text.toInt()
            else -> text
        }
    }

    fun parse(content: String, sourceUrl: String = ""): SubscriptionResult {
        val text = content.trim()
        if (text.isEmpty()) throw IllegalArgumentException("订阅内容为空")
        val errors = ArrayList<String>()
        var nodes: List<ProxyNode> = emptyList()
        var format = "uri"

        if (looksLikeClashYaml(text)) {
            format = "clash"
            var proxies: List<*>? = null
            var lastError: Exception? = null
            // 先试标准 YAML 解析；个别机场配置会让 SnakeYAML 内部越界，
            // 这时退回内置的 proxies 段落解析，保证 Clash 订阅不会整体不可用。
            try {
                val options = LoaderOptions().apply {
                    isAllowDuplicateKeys = true
                    codePointLimit = 32 * 1024 * 1024
                    maxAliasesForCollections = 1000
                }
                val document = Yaml(SafeConstructor(options)).load<Any?>(text)
                val root = document as? Map<*, *> ?: throw IllegalArgumentException("Clash 订阅格式不正确")
                proxies = root["proxies"] as? List<*>
            } catch (error: Exception) {
                lastError = error
            }
            if (proxies == null || proxies.isEmpty()) {
                proxies = parseProxiesSection(text)
                if (proxies.isEmpty() && lastError != null) {
                    val detail = (lastError.message ?: "").ifBlank { lastError.toString() }
                    throw IllegalArgumentException("Clash 订阅 YAML 解析失败: " + detail.take(200))
                }
            }
            if (proxies.isEmpty()) throw IllegalArgumentException("Clash 订阅中没有可用的 proxies 节点")
            val accepted = ArrayList<ProxyNode>()
            proxies.forEachIndexed { index, item ->
                val map = stringifyKeys(item) as? Map<*, *> ?: return@forEachIndexed
                if (map["name"] == null || map["type"] == null || map["server"] == null) return@forEachIndexed
                @Suppress("UNCHECKED_CAST")
                val raw = map as Map<String, Any?>
                if (!ProtocolParser.isUsableProxy(raw)) {
                    // 单条坏节点只跳过，不能让它拖垮整份订阅。
                    errors.add("跳过不可用节点：" + raw["name"].toString())
                    return@forEachIndexed
                }
                accepted.add(ProtocolParser.proxyFromClash(raw, accepted.size))
            }
            nodes = accepted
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
