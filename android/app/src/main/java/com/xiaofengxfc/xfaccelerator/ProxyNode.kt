package com.xiaofengxfc.xfaccelerator

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

data class ProxyNode(
    val id: String,
    val name: String,
    val type: String,
    val server: String,
    val port: Int,
    val proxy: Map<String, Any?>
)

data class SubscriptionMeta(
    val url: String = "",
    val importedAt: String = "",
    val format: String = "",
    val count: Int = 0
)

data class SubscriptionResult(
    val nodes: List<ProxyNode>,
    val errors: List<String>,
    val format: String,
    val source: String,
    val importedAt: String
)

object NodeStore {
    private fun file(context: Context) = File(context.filesDir, "nodes.json")

    fun load(context: Context): Pair<List<ProxyNode>, SubscriptionMeta> {
        return try {
            val root = JSONObject(file(context).readText(Charsets.UTF_8))
            val array = root.optJSONArray("nodes") ?: JSONArray()
            val nodes = ArrayList<ProxyNode>(array.length())
            for (i in 0 until array.length()) {
                val item = array.getJSONObject(i)
                val proxyObject = item.optJSONObject("proxy") ?: JSONObject()
                nodes.add(
                    ProxyNode(
                        id = item.optString("id"),
                        name = item.optString("name"),
                        type = item.optString("type"),
                        server = item.optString("server"),
                        port = item.optInt("port"),
                        proxy = jsonToMap(proxyObject)
                    )
                )
            }
            val sub = root.optJSONObject("subscription")
            val meta = SubscriptionMeta(
                url = sub?.optString("url") ?: "",
                importedAt = sub?.optString("importedAt") ?: "",
                format = sub?.optString("format") ?: "",
                count = sub?.optInt("count") ?: nodes.size
            )
            nodes to meta
        } catch (_: Exception) {
            emptyList<ProxyNode>() to SubscriptionMeta()
        }
    }

    fun save(context: Context, nodes: List<ProxyNode>, meta: SubscriptionMeta) {
        val root = JSONObject()
        val array = JSONArray()
        for (node in nodes) {
            array.put(
                JSONObject()
                    .put("id", node.id)
                    .put("name", node.name)
                    .put("type", node.type)
                    .put("server", node.server)
                    .put("port", node.port)
                    .put("proxy", mapToJson(node.proxy))
            )
        }
        root.put("nodes", array)
        root.put(
            "subscription",
            JSONObject()
                .put("url", meta.url)
                .put("importedAt", meta.importedAt)
                .put("format", meta.format)
                .put("count", meta.count)
        )
        val target = file(context)
        target.parentFile?.mkdirs()
        target.writeText(root.toString(2), Charsets.UTF_8)
    }

    private fun mapToJson(value: Any?): Any? = when (value) {
        null -> JSONObject.NULL
        is Map<*, *> -> {
            val obj = JSONObject()
            for ((key, item) in value) obj.put(key.toString(), mapToJson(item))
            obj
        }
        is List<*> -> {
            val arr = JSONArray()
            for (item in value) arr.put(mapToJson(item))
            arr
        }
        is Array<*> -> {
            val arr = JSONArray()
            for (item in value) arr.put(mapToJson(item))
            arr
        }
        else -> value
    }

    private fun jsonToMap(obj: JSONObject): Map<String, Any?> {
        val out = LinkedHashMap<String, Any?>()
        val keys = obj.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            out[key] = when (val value = obj.get(key)) {
                is JSONObject -> jsonToMap(value)
                is JSONArray -> {
                    val list = ArrayList<Any?>()
                    for (i in 0 until value.length()) {
                        list.add(
                            when (val item = value.get(i)) {
                                is JSONObject -> jsonToMap(item)
                                JSONObject.NULL -> null
                                else -> item
                            }
                        )
                    }
                    list
                }
                JSONObject.NULL -> null
                else -> value
            }
        }
        return out
    }
}
