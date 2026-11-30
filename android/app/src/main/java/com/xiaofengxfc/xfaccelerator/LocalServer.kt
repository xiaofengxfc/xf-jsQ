package com.xiaofengxfc.xfaccelerator

import android.content.Context
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket

object LocalServer {
    private var serverSocket: ServerSocket? = null
    private var listenPort: Int = 0

    fun start(context: Context): Int {
        synchronized(this) {
            if (serverSocket != null) return listenPort
            val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
            serverSocket = server
            listenPort = server.localPort
            Thread({
                while (true) {
                    try {
                        val client = server.accept()
                        Thread { handle(context.applicationContext, client) }.apply { isDaemon = true }.start()
                    } catch (_: Exception) {
                        if (server.isClosed) break
                    }
                }
            }, "xf-local-server").apply { isDaemon = true }.start()
            return listenPort
        }
    }

    private fun readLine(input: InputStream): String? {
        val out = ByteArrayOutputStream()
        var previous = -1
        while (true) {
            val current = input.read()
            if (current == -1) return if (out.size() == 0) null else out.toString("UTF-8")
            if (previous == '\r'.code && current == '\n'.code) {
                val bytes = out.toByteArray()
                return String(bytes, 0, bytes.size - 1, Charsets.UTF_8)
            }
            out.write(current)
            previous = current
        }
    }

    private fun handle(context: Context, client: Socket) {
        client.use { socket ->
            socket.soTimeout = 60000
            val input = BufferedInputStream(socket.getInputStream())
            val output = BufferedOutputStream(socket.getOutputStream())
            val requestLine = readLine(input) ?: return
            val parts = requestLine.split(" ")
            if (parts.size < 2) return
            val method = parts[0].uppercase()
            val rawPath = parts[1]
            val path = rawPath.substringBefore('?')
            val headers = LinkedHashMap<String, String>()
            while (true) {
                val line = readLine(input) ?: break
                if (line.isEmpty()) break
                val index = line.indexOf(':')
                if (index != -1) headers[line.substring(0, index).trim().lowercase()] = line.substring(index + 1).trim()
            }
            val length = headers["content-length"]?.toIntOrNull() ?: 0
            val body = if (length > 0) {
                val bytes = ByteArray(length)
                var offset = 0
                while (offset < length) {
                    val read = input.read(bytes, offset, length - offset)
                    if (read <= 0) break
                    offset += read
                }
                String(bytes, 0, offset, Charsets.UTF_8)
            } else ""

            try {
                if (path == "/api/status" && method == "GET") {
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", AppController.statusJson()))
                }
                if (path == "/api/logs" && method == "GET") {
                    val array = org.json.JSONArray()
                    for (entry in AppController.logTail(200)) {
                        array.put(JSONObject().put("time", entry.time).put("level", entry.level).put("line", entry.line))
                    }
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", array))
                }
                if (path == "/api/subscription" && method == "POST") {
                    val url = JSONObject(body).optString("url")
                    if (url.isBlank()) throw IllegalArgumentException("订阅链接不能为空")
                    val data = AppController.importSubscription(url)
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", data))
                }
                if (path == "/api/test" && method == "POST") {
                    val data = AppController.testNodes()
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", data))
                }
                if (path == "/api/select" && method == "POST") {
                    val node = JSONObject(body).optString("node")
                    val data = AppController.selectNode(node)
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", data))
                }
                if (path == "/api/subscriptions/remove" && method == "POST") {
                    val id = JSONObject(body).optInt("id")
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", AppController.removeSubscription(id)))
                }
                if (path == "/api/subscriptions/refresh" && method == "POST") {
                    val id = JSONObject(body).optInt("id")
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", AppController.refreshSubscription(id)))
                }
                if (path == "/api/games" && method == "GET") {
                    val data = AppController.gameLibrary()
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", data))
                }
                if (path == "/api/settings" && method == "POST") {
                    val data = AppController.updateSettings(JSONObject(body))
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", data))
                }
                if (path == "/api/config" && method == "GET") {
                    val secret = MihomoManager.newSecret()
                    val yaml = MihomoConfig.build(AppController.nodes, AppController.prefs, 0, "***", "https://www.gstatic.com/generate_204")
                    return sendText(output, 200, yaml, "text/yaml; charset=utf-8")
                }
                if (path == "/api/update/check" && method == "POST") {
                    UpdateManager.requestCheckFromUi()
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", JSONObject().put("checking", true)))
                }
                if (path == "/api/update/status" && method == "GET") {
                    return sendJson(output, 200, JSONObject().put("ok", true).put("data", UpdateManager.statusJson()))
                }
                if (path.startsWith("/api/")) {
                    return sendJson(output, 404, JSONObject().put("ok", false).put("error", "接口不存在"))
                }
                return serveAsset(context, output, if (path == "/") "/index.html" else path)
            } catch (error: Exception) {
                val payload = JSONObject().put("ok", false).put("error", error.message ?: error.toString())
                return sendJson(output, 400, payload)
            }
        }
    }

    private fun serveAsset(context: Context, output: BufferedOutputStream, path: String) {
        val assetPath = "www" + path
        val bytes = try {
            context.assets.open(assetPath).use { it.readBytes() }
        } catch (_: Exception) {
            val payload = "Not found".toByteArray(Charsets.UTF_8)
            output.write(("HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: " + payload.size + "\r\nConnection: close\r\n\r\n").toByteArray())
            output.write(payload)
            output.flush()
            return
        }
        val mime = when (path.substringAfterLast('.', "").lowercase()) {
            "html" -> "text/html; charset=utf-8"
            "js" -> "text/javascript; charset=utf-8"
            "css" -> "text/css; charset=utf-8"
            "json" -> "application/json; charset=utf-8"
            "svg" -> "image/svg+xml"
            "png" -> "image/png"
            "ico" -> "image/x-icon"
            else -> "application/octet-stream"
        }
        output.write(("HTTP/1.1 200 OK\r\nContent-Type: " + mime + "\r\nContent-Length: " + bytes.size + "\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n").toByteArray())
        output.write(bytes)
        output.flush()
    }

    private fun sendJson(output: BufferedOutputStream, status: Int, payload: JSONObject) {
        sendText(output, status, payload.toString(), "application/json; charset=utf-8")
    }

    private fun sendText(output: BufferedOutputStream, status: Int, text: String, mime: String) {
        val bytes = text.toByteArray(Charsets.UTF_8)
        val reason = if (status == 200) "OK" else if (status == 404) "Not Found" else "Bad Request"
        output.write(("HTTP/1.1 " + status + " " + reason + "\r\nContent-Type: " + mime + "\r\nContent-Length: " + bytes.size + "\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n").toByteArray())
        output.write(bytes)
        output.flush()
    }
}
