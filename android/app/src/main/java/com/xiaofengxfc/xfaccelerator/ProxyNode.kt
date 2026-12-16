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

/** 订阅流量与到期信息：响应头数值 + 节点信息条目原文兜底。 */
data class SubscriptionQuota(
    val upload: Long = 0L,
    val download: Long = 0L,
    val total: Long = 0L,
    val expireAt: Long = 0L,
    val info: List<String> = emptyList(),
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
    val importedAt: String,
    val quota: SubscriptionQuota = SubscriptionQuota()
)

/** 一条订阅：链接、名称、节点和导入时间。 */
data class SubscriptionEntry(
    val id: Int,
    val url: String,
    val name: String,
    val nodes: List<ProxyNode>,
    val format: String,
    val importedAt: String,
    val quota: SubscriptionQuota = SubscriptionQuota()
)

/**
 * 节点名全局唯一，且不能和内核保留的分组名（AUTO / GAME）重名：
 * 配置生成时 xf-core 会按同一规则改名，这里先改好，界面/内核/选路用的才是同一个名字。
 */
internal fun reserveNodeName(base: String, used: MutableSet<String>): String {
    var name = base
    var suffix = 1
    while (!used.add(name)) {
        suffix += 1
        name = "$base #$suffix"
    }
    return name
}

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

    private fun parseQuota(item: JSONObject?, fallbackInfo: List<String>): SubscriptionQuota {
        val infoArray = item?.optJSONArray("info")
        val info = ArrayList<String>()
        if (infoArray != null) {
            for (index in 0 until infoArray.length()) {
                val line = infoArray.optString(index).trim()
                if (line.isNotEmpty()) info.add(line)
            }
        }
        return SubscriptionQuota(
            upload = item?.optLong("upload", 0L) ?: 0L,
            download = item?.optLong("download", 0L) ?: 0L,
            total = item?.optLong("total", 0L) ?: 0L,
            expireAt = item?.optLong("expireAt", 0L) ?: 0L,
            info = if (info.isNotEmpty()) info else fallbackInfo
        )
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
                    val rawNodes = readNodes(item.optJSONArray("nodes") ?: JSONArray())
                    // 信息条目不是线路：从节点里拿掉，同时保留原文给订阅列表兜底显示。
                    val info = rawNodes.filter { isInfoEntry(it.name) }
                        .map { it.name.trim() }
                        .distinct()
                        .take(6)
                    out.add(
                        SubscriptionEntry(
                            id = item.optInt("id", i + 1),
                            url = item.optString("url"),
                            name = item.optString("name", "订阅 " + (i + 1)),
                            nodes = rawNodes.filter { !isInfoEntry(it.name) },
                            format = item.optString("format"),
                            importedAt = item.optString("importedAt"),
                            quota = parseQuota(item.optJSONObject("quota"), info)
                        )
                    )
                }
                out
            } else {
                val legacy = root.optJSONArray("nodes") ?: return emptyList()
                if (legacy.length() == 0) return emptyList()
                val sub = root.optJSONObject("subscription")
                val rawNodes = readNodes(legacy)
                val info = rawNodes.filter { isInfoEntry(it.name) }
                    .map { it.name.trim() }
                    .distinct()
                    .take(6)
                listOf(
                    SubscriptionEntry(
                        id = 1,
                        url = sub?.optString("url") ?: "",
                        name = "订阅 1",
                        nodes = rawNodes.filter { !isInfoEntry(it.name) },
                        format = sub?.optString("format") ?: "",
                        importedAt = sub?.optString("importedAt") ?: "",
                        quota = SubscriptionQuota(info = info)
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
                    .put(
                        "quota",
                        JSONObject()
                            .put("upload", entry.quota.upload)
                            .put("download", entry.quota.download)
                            .put("total", entry.quota.total)
                            .put("expireAt", entry.quota.expireAt)
                            .put("info", JSONArray(entry.quota.info))
                    )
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
