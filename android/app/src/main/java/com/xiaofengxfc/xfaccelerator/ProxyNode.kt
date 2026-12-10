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

/**
 * 机场写在节点列表里的「信息条目」，不是可以加速的线路。
 *
 * 常见写法是 `剩余流量：968.02 GB`、`套餐到期：长期有效`：它们往往还指向一个真实入口，
 * 所以测速能测通，甚至可能比真正的线路还快——于是自动选路会把当前线路切到
 * 「套餐到期：长期有效」上，节点列表里也多出几条永远不该点的条目。
 *
 * 判定刻意收窄成「关键词 + 分隔符或数值」：正常节点名里出现「流量」「官网」
 * （例如 `日本大流量落地`、`官网加速`）不能被误伤。与电脑端 xf-core 的
 * `is_info_entry` 同源。
 */
fun isInfoEntry(name: String): Boolean {
    val text = name.trim()
    if (text.isEmpty()) return false
    // 长关键词在前：`套餐到期时间：…` 要先被 `套餐到期时间` 认掉，
    // 否则会被 `套餐到期` 截成「时间：…」而判不出来。
    val keywords = listOf(
        "距离下次重置时间",
        "距离下次重置",
        "套餐到期时间",
        "流量重置时间",
        "剩余流量",
        "套餐到期",
        "到期时间",
        "下次重置",
        "订阅链接",
        "流量重置",
        "官网",
    )
    for (keyword in keywords) {
        if (!text.startsWith(keyword)) continue
        val rest = text.removePrefix(keyword).trimStart()
        // 关键词后面紧跟冒号或数字/日期，才是信息条目的写法。
        val first = rest.firstOrNull() ?: return true
        if (first == '：' || first == ':' || first.isDigit()) return true
    }
    val lower = text.lowercase()
    return listOf("traffic:", "expire:", "expire date:", "expires:", "website:", "reset:", "subscription:")
        .any { lower.startsWith(it) }
}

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

/** 一条订阅：链接、名称、节点和导入时间。 */
data class SubscriptionEntry(
    val id: Int,
    val url: String,
    val name: String,
    val nodes: List<ProxyNode>,
    val format: String,
    val importedAt: String
)

object NodeStore {
    private fun file(context: Context) = File(context.filesDir, "nodes.json")

    private fun readNodes(array: JSONArray): List<ProxyNode> {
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
        return nodes
    }

    /** 读取订阅列表；老版本只存了单个节点的数组，这里迁移成"订阅 1"。 */
    fun loadSubscriptions(context: Context): List<SubscriptionEntry> {
        return try {
            val root = JSONObject(file(context).readText(Charsets.UTF_8))
            val subs = root.optJSONArray("subscriptions")
            if (subs != null && subs.length() > 0) {
                val out = ArrayList<SubscriptionEntry>(subs.length())
                for (i in 0 until subs.length()) {
                    val item = subs.getJSONObject(i)
                    out.add(
                        SubscriptionEntry(
                            id = item.optInt("id", i + 1),
                            url = item.optString("url"),
                            name = item.optString("name", "订阅 " + (i + 1)),
                            nodes = readNodes(item.optJSONArray("nodes") ?: JSONArray()),
                            format = item.optString("format"),
                            importedAt = item.optString("importedAt")
                        )
                    )
                }
                out
            } else {
                val legacy = root.optJSONArray("nodes") ?: return emptyList()
                if (legacy.length() == 0) return emptyList()
                val sub = root.optJSONObject("subscription")
                listOf(
                    SubscriptionEntry(
                        id = 1,
                        url = sub?.optString("url") ?: "",
                        name = "订阅 1",
                        nodes = readNodes(legacy),
                        format = sub?.optString("format") ?: "",
                        importedAt = sub?.optString("importedAt") ?: ""
                    )
                )
            }
        } catch (_: Exception) {
            emptyList()
        }
    }

    fun saveSubscriptions(context: Context, subscriptions: List<SubscriptionEntry>) {
        val root = JSONObject()
        val subs = JSONArray()
        for (entry in subscriptions) {
            val array = JSONArray()
            for (node in entry.nodes) {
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
            subs.put(
                JSONObject()
                    .put("id", entry.id)
                    .put("url", entry.url)
                    .put("name", entry.name)
                    .put("format", entry.format)
                    .put("importedAt", entry.importedAt)
                    .put("nodes", array)
            )
        }
        root.put("subscriptions", subs)
        val target = file(context)
        target.parentFile?.mkdirs()
        target.writeText(root.toString(2), Charsets.UTF_8)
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
