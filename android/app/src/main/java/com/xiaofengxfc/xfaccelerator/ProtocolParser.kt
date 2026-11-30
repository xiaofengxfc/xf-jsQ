package com.xiaofengxfc.xfaccelerator

import android.util.Base64
import org.json.JSONObject
import java.net.URLDecoder

class ProtocolError(message: String, val uri: String = "") : Exception(message)

private data class ParsedNode(
    val proxy: MutableMap<String, Any?>,
    val type: String,
    val server: String,
    val port: Int,
    val defaultName: String = ""
)

object ProtocolParser {
    fun decodeBase64(input: String): String {
        var value = input.trim().replace('-', '+').replace('_', '/')
        if (value.isEmpty()) throw ProtocolError("空的 Base64 内容")
        if (Regex("[^A-Za-z0-9+/=]").containsMatchIn(value)) throw ProtocolError("不是合法的 Base64")
        while (value.length % 4 != 0) value += "="
        return try {
            String(Base64.decode(value, Base64.DEFAULT), Charsets.UTF_8).trim()
        } catch (error: Exception) {
            throw ProtocolError("Base64 解码失败")
        }
    }

    fun safeDecode(value: String?): String {
        val text = value ?: return ""
        return try {
            URLDecoder.decode(text.replace("+", "%2B"), "UTF-8")
        } catch (_: Exception) {
            text
        }
    }

    fun parseQuery(query: String?): Map<String, String> {
        val out = LinkedHashMap<String, String>()
        for (part in (query ?: "").split("&")) {
            if (part.isEmpty()) continue
            val index = part.indexOf('=')
            val key = if (index == -1) part else part.substring(0, index)
            val value = if (index == -1) "" else part.substring(index + 1)
            out[safeDecode(key).lowercase()] = safeDecode(value)
        }
        return out
    }

    private fun splitHostPort(value: String): Pair<String, Int> {
        val input = value.trim().replace(Regex("^/+|/+$"), "")
        var host: String
        var port: String
        if (input.startsWith("[")) {
            val end = input.indexOf(']')
            if (end == -1) throw ProtocolError("IPv6 地址格式不正确")
            host = input.substring(1, end)
            port = input.substring(end + 1).replace(Regex("^:"), "")
        } else {
            val index = input.lastIndexOf(':')
            if (index == -1) throw ProtocolError("节点缺少端口")
            host = input.substring(0, index)
            port = input.substring(index + 1)
        }
        val numeric = port.toIntOrNull() ?: 0
        if (host.isBlank() || numeric <= 0) throw ProtocolError("节点地址或端口无效")
        return host to numeric
    }

    private fun splitCredentials(main: String): Pair<String, String> {
        val at = main.lastIndexOf('@')
        if (at == -1) throw ProtocolError("节点缺少认证信息")
        return main.substring(0, at) to main.substring(at + 1)
    }

    private fun splitMainQuery(rest: String): Pair<String, Map<String, String>> {
        val index = rest.indexOf('?')
        if (index == -1) return rest.replace(Regex("/+$"), "") to emptyMap()
        return rest.substring(0, index).replace(Regex("/+$"), "") to parseQuery(rest.substring(index + 1))
    }

    private fun wsOptions(query: Map<String, String>): Map<String, Any?> {
        val opts = LinkedHashMap<String, Any?>()
        opts["path"] = query["path"] ?: "/"
        val host = query["host"] ?: query["ws-host"] ?: ""
        if (host.isNotBlank()) opts["headers"] = mapOf("Host" to host)
        return opts
    }

    private fun tlsOptions(proxy: MutableMap<String, Any?>, query: Map<String, String>, fallbackHost: String, field: String = "servername") {
        proxy["tls"] = true
        proxy[field] = query["sni"] ?: query["host"] ?: fallbackHost
        if (query["allowinsecure"] == "1" || query["insecure"] == "1" || query["allow_insecure"] == "1") {
            proxy["skip-cert-verify"] = true
        }
        query["fp"]?.let { proxy["client-fingerprint"] = it }
        query["alpn"]?.let { proxy["alpn"] = it.split(",").map(String::trim).filter(String::isNotEmpty) }
    }

    private fun applyTransport(proxy: MutableMap<String, Any?>, query: Map<String, String>, network: String) {
        when (network) {
            "ws" -> {
                proxy["network"] = "ws"
                proxy["ws-opts"] = wsOptions(query)
            }
            "grpc" -> {
                proxy["network"] = "grpc"
                proxy["grpc-opts"] = mapOf("grpc-service-name" to (query["servicename"] ?: query["service-name"] ?: ""))
            }
            "http", "h2" -> {
                proxy["network"] = "http"
                proxy["http-opts"] = mapOf(
                    "method" to "GET",
                    "path" to listOf(query["path"] ?: "/"),
                    "headers" to (query["host"]?.let { mapOf("Host" to listOf(it)) } ?: emptyMap<String, Any>())
                )
            }
            "", "tcp" -> Unit
            else -> proxy["network"] = network
        }
    }

    private fun parseVless(body: String, name: String): ParsedNode {
        val (main, query) = splitMainQuery(body)
        val (credentials, address) = splitCredentials(main)
        val uuid = safeDecode(credentials).replace(Regex("^/+"), "")
        val (host, port) = splitHostPort(address)
        if (uuid.isBlank()) throw ProtocolError("VLESS 缺少 UUID")
        val network = (query["type"] ?: "tcp").lowercase()
        val security = (query["security"] ?: "none").lowercase()
        val proxy = linkedMapOf<String, Any?>("name" to name, "type" to "vless", "server" to host, "port" to port, "uuid" to uuid, "udp" to true)
        query["flow"]?.let { proxy["flow"] = it }
        if (security == "tls" || security == "reality" || security == "xtls") tlsOptions(proxy, query, host)
        if (security == "reality") {
            proxy["reality-opts"] = mapOf("public-key" to (query["pbk"] ?: ""), "short-id" to (query["sid"] ?: ""))
        }
        applyTransport(proxy, query, network)
        return ParsedNode(proxy, "vless", host, port)
    }

    private fun parseVmess(body: String, name: String): ParsedNode {
        val (main, _) = splitMainQuery(body)
        val encoded = main.substringBefore(':')
        val data = try {
            JSONObject(decodeBase64(encoded))
        } catch (_: Exception) {
            throw ProtocolError("VMess 链接不是合法的 Base64 JSON")
        }
        val host = data.optString("add").trim()
        val port = data.optInt("port")
        val uuid = data.optString("id")
        if (host.isBlank() || port <= 0 || uuid.isBlank()) throw ProtocolError("VMess 缺少服务器地址、端口或 UUID")
        val network = data.optString("net", "tcp").lowercase()
        val proxy = linkedMapOf<String, Any?>(
            "name" to name, "type" to "vmess", "server" to host, "port" to port,
            "uuid" to uuid, "alterId" to data.optInt("aid", 0), "cipher" to data.optString("scy", "auto"), "udp" to true
        )
        if (data.optString("tls").lowercase() == "tls" || data.optBoolean("tls")) {
            proxy["tls"] = true
            proxy["servername"] = data.optString("sni").ifBlank { data.optString("host").ifBlank { host } }
            proxy["skip-cert-verify"] = true
        }
        when (network) {
            "ws" -> {
                proxy["network"] = "ws"
                proxy["ws-opts"] = mapOf(
                    "path" to data.optString("path", "/"),
                    "headers" to (data.optString("host").takeIf { it.isNotBlank() }?.let { mapOf("Host" to it) } ?: emptyMap<String, Any>())
                )
            }
            "grpc" -> {
                proxy["network"] = "grpc"
                proxy["grpc-opts"] = mapOf("grpc-service-name" to data.optString("path", ""))
            }
            "", "tcp" -> Unit
            else -> proxy["network"] = network
        }
        return ParsedNode(proxy, "vmess", host, port, data.optString("ps").trim())
    }

    private fun parseTrojan(body: String, name: String): ParsedNode {
        val (main, query) = splitMainQuery(body)
        val (credentials, address) = splitCredentials(main)
        val password = safeDecode(credentials)
        val (host, port) = splitHostPort(address)
        val proxy = linkedMapOf<String, Any?>("name" to name, "type" to "trojan", "server" to host, "port" to port, "password" to password, "udp" to true)
        tlsOptions(proxy, query, host, "sni")
        applyTransport(proxy, query, (query["type"] ?: "tcp").lowercase())
        return ParsedNode(proxy, "trojan", host, port)
    }

    private fun parseHysteria2(body: String, name: String): ParsedNode {
        val (main, query) = splitMainQuery(body)
        val (credentials, address) = splitCredentials(main)
        val password = safeDecode(credentials)
        val (host, port) = splitHostPort(address)
        val proxy = linkedMapOf<String, Any?>("name" to name, "type" to "hysteria2", "server" to host, "port" to port, "password" to password, "udp" to true)
        query["sni"]?.let { proxy["sni"] = it }
        if (query["insecure"] == "1" || query["allowinsecure"] == "1") proxy["skip-cert-verify"] = true
        query["obfs"]?.let {
            proxy["obfs"] = it
            query["obfs-password"]?.let { pwd -> proxy["obfs-password"] = pwd }
        }
        query["pinsha256"]?.let { proxy["fingerprint"] = it }
        query["up"]?.let { proxy["up"] = it.toIntOrNull() ?: it }
        query["down"]?.let { proxy["down"] = it.toIntOrNull() ?: it }
        return ParsedNode(proxy, "hysteria2", host, port)
    }

    private fun parseShadowsocks(body: String, name: String): ParsedNode {
        val (main, query) = splitMainQuery(body)
        var credentialsText: String
        val address: String
        if (main.contains('@')) {
            val (credentials, addr) = splitCredentials(main)
            credentialsText = if (credentials.contains(':')) safeDecode(credentials) else decodeBase64(credentials)
            address = addr
        } else {
            val decoded = decodeBase64(main)
            val (credentials, addr) = splitCredentials(decoded)
            credentialsText = credentials
            address = addr
        }
        val colon = credentialsText.indexOf(':')
        if (colon == -1) throw ProtocolError("Shadowsocks 缺少加密方式或密码")
        val method = credentialsText.substring(0, colon).trim()
        val password = credentialsText.substring(colon + 1)
        val (host, port) = splitHostPort(address)
        val proxy = linkedMapOf<String, Any?>("name" to name, "type" to "ss", "server" to host, "port" to port, "cipher" to method, "password" to password, "udp" to true)
        val plugin = query["plugin"] ?: ""
        if (plugin.startsWith("obfs-local") || plugin.startsWith("simple-obfs")) {
            val opts = parseQuery(plugin.split(";").drop(1).joinToString("&"))
            proxy["plugin"] = "obfs"
            proxy["plugin-opts"] = mapOf("mode" to (opts["obfs"] ?: "http"), "host" to (opts["obfs-host"] ?: ""))
        } else if (plugin.startsWith("v2ray-plugin")) {
            val opts = parseQuery(plugin.split(";").drop(1).joinToString("&"))
            proxy["plugin"] = "v2ray-plugin"
            proxy["plugin-opts"] = mapOf("mode" to "websocket", "host" to (opts["host"] ?: ""), "path" to (opts["path"] ?: "/"), "tls" to (opts["tls"] == "true"))
        }
        return ParsedNode(proxy, "ss", host, port)
    }

    private fun parseShadowsocksR(body: String, name: String): ParsedNode {
        val decoded = decodeBase64(body)
        val parts = decoded.split("/?")
        val main = parts[0]
        val queryString = if (parts.size > 1) parts[1] else ""
        val fields = main.split(":")
        if (fields.size < 6) throw ProtocolError("SSR 链接字段不完整")
        val password = decodeBase64(fields[5])
        val query = parseQuery(queryString)
        val proxy = linkedMapOf<String, Any?>(
            "name" to name, "type" to "ssr", "server" to fields[0], "port" to (fields[1].toIntOrNull() ?: 0),
            "protocol" to fields[2], "cipher" to fields[3], "obfs" to fields[4], "password" to password
        )
        query["protocolparam"]?.let { proxy["protocol-param"] = safeDecode(decodeBase64(it)) }
        query["obfsparam"]?.let { proxy["obfs-param"] = safeDecode(decodeBase64(it)) }
        return ParsedNode(proxy, "ssr", fields[0], fields[1].toIntOrNull() ?: 0)
    }

    private fun parseTuic(body: String, name: String): ParsedNode {
        val (main, query) = splitMainQuery(body)
        val (credentials, address) = splitCredentials(main)
        val colon = credentials.indexOf(':')
        if (colon == -1) throw ProtocolError("TUIC 缺少 UUID 或密码")
        val uuid = safeDecode(credentials.substring(0, colon))
        val password = safeDecode(credentials.substring(colon + 1))
        val (host, port) = splitHostPort(address)
        val proxy = linkedMapOf<String, Any?>(
            "name" to name, "type" to "tuic", "server" to host, "port" to port, "uuid" to uuid, "password" to password,
            "udp-relay-mode" to "native", "congestion-controller" to (query["congestion_control"] ?: query["congestion"] ?: "bbr")
        )
        query["sni"]?.let { proxy["sni"] = it }
        if (query["allowinsecure"] == "1" || query["insecure"] == "1") proxy["skip-cert-verify"] = true
        query["alpn"]?.let { proxy["alpn"] = it.split(",").map(String::trim).filter(String::isNotEmpty) }
        return ParsedNode(proxy, "tuic", host, port)
    }

    private fun parseSocks(body: String, name: String, scheme: String): ParsedNode {
        val (main, _) = splitMainQuery(body)
        val at = main.lastIndexOf('@')
        var username: String? = null
        var password: String? = null
        var address = main
        if (at != -1) {
            val userinfo = main.substring(0, at)
            val colon = userinfo.indexOf(':')
            username = safeDecode(if (colon == -1) userinfo else userinfo.substring(0, colon))
            password = if (colon == -1) "" else safeDecode(userinfo.substring(colon + 1))
            address = main.substring(at + 1)
        }
        val (host, port) = splitHostPort(address)
        val type = if (scheme == "socks") "socks5" else scheme
        val proxy = linkedMapOf<String, Any?>("name" to name, "type" to type, "server" to host, "port" to port, "udp" to true)
        if (!username.isNullOrBlank()) proxy["username"] = username
        if (!password.isNullOrBlank()) proxy["password"] = password
        return ParsedNode(proxy, type, host, port)
    }

    fun parseNodeUri(uri: String, index: Int): ProxyNode {
        val trimmed = uri.trim()
        val schemeEnd = trimmed.indexOf("://")
        if (schemeEnd == -1) throw ProtocolError("不是合法的节点链接", trimmed)
        val scheme = trimmed.substring(0, schemeEnd).lowercase()
        val hash = trimmed.indexOf('#')
        val body = (if (hash == -1) trimmed else trimmed.substring(0, hash)).substring(schemeEnd + 3)
        val name = if (hash == -1) "" else safeDecode(trimmed.substring(hash + 1)).trim()

        val parsed = when (scheme) {
            "vless" -> parseVless(body, name)
            "vmess" -> parseVmess(body, name)
            "trojan" -> parseTrojan(body, name)
            "hysteria2", "hy2" -> parseHysteria2(body, name)
            "ss" -> parseShadowsocks(body, name)
            "ssr" -> parseShadowsocksR(body, name)
            "tuic" -> parseTuic(body, name)
            "socks5", "socks", "http", "https" -> parseSocks(body, name, scheme)
            else -> throw ProtocolError("不支持的协议: $scheme", trimmed)
        }
        val displayName = name.ifBlank {
            parsed.defaultName.ifBlank { parsed.type + "-" + parsed.server + ":" + parsed.port }
        }
        parsed.proxy["name"] = displayName
        return ProxyNode(
            id = "n" + (index + 1),
            name = displayName,
            type = parsed.type,
            server = parsed.server,
            port = parsed.port,
            proxy = parsed.proxy
        )
    }

    /**
     * 校验一条 Clash 代理配置。
     * mihomo 对配置是整体校验：只要有一条 proxy 不合法（例如 REALITY 的 public-key 为空），
     * 整份配置都会加载失败，表现就是"所有协议都用不了"。所以入库前先逐条清洗。
     */
    fun isUsableProxy(proxy: Map<String, Any?>): Boolean {
        val type = proxy["type"]?.toString()?.lowercase() ?: return false
        if (!MIHOMO_TYPES.contains(type)) return false
        if (proxy["server"]?.toString().isNullOrBlank()) return false
        val port = (proxy["port"] as? Number)?.toInt() ?: proxy["port"]?.toString()?.toIntOrNull() ?: 0
        if (port <= 0) return false
        if (type == "vless") {
            val reality = proxy["reality-opts"] as? Map<*, *>
            if (reality != null) {
                val key = reality["public-key"]?.toString().orEmpty().trim()
                if (base64Bytes(key) != 32) return false
            }
        }
        return true
    }

    private val MIHOMO_TYPES = setOf(
        "ss", "ssr", "vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic",
        "socks5", "http", "wireguard", "snell", "anytls", "ssh"
    )

    private fun base64Bytes(value: String): Int {
        val clean = value.replace("=", "").replace('-', '+').replace('_', '/')
        return clean.length * 3 / 4
    }

    fun proxyFromClash(input: Map<String, Any?>, index: Int): ProxyNode {
        val proxy = LinkedHashMap<String, Any?>()
        for ((key, value) in input) proxy[key] = value
        // https 不是 mihomo 的代理类型，按 http + TLS 处理。
        if (proxy["type"]?.toString()?.equals("https", ignoreCase = true) == true) {
            proxy["type"] = "http"
            proxy["tls"] = true
        }
        val name = proxy["name"]?.toString()?.takeIf { it.isNotBlank() }
            ?: (proxy["type"].toString() + "-" + proxy["server"].toString() + "-" + index)
        proxy["name"] = name
        return ProxyNode(
            id = "n" + (index + 1),
            name = name,
            type = proxy["type"]?.toString() ?: "unknown",
            server = proxy["server"]?.toString() ?: "",
            port = (proxy["port"] as? Number)?.toInt() ?: proxy["port"]?.toString()?.toIntOrNull() ?: 0,
            proxy = proxy
        )
    }
}
