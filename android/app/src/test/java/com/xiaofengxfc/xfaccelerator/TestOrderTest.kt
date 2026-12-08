package com.xiaofengxfc.xfaccelerator

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * 测速队列顺序：上次测出延迟的节点排在最前面。
 *
 * 测速是按批推进的，每批测完就先选一次线；第一批里要是随机的十几条，
 * 多节点订阅就得等好几批才选到合适的线路。
 */
class TestOrderTest {
    @After
    fun clearLatencies() {
        AppController.latencies.clear()
    }

    private fun node(name: String) = ProxyNode(
        id = name,
        name = name,
        type = "ss",
        server = "127.0.0.1",
        port = 1,
        proxy = emptyMap()
    )

    @Test
    fun knownFastLinesComeFirst() {
        val nodes = listOf(node("香港 01"), node("日本 02"), node("美国 03"), node("新加坡 04"))
        AppController.latencies["美国 03"] = NodeLatency(280)
        AppController.latencies["新加坡 04"] = NodeLatency(60)
        AppController.latencies["香港 01"] = NodeLatency(140)

        val ordered = AppController.orderForTest(nodes).map { it.name }
        assertEquals(listOf("新加坡 04", "香港 01", "美国 03", "日本 02"), ordered)
        // 队列不能漏节点：整轮仍然要把全部节点测完。
        assertEquals(nodes.size, ordered.size)
    }

    @Test
    fun subscriptionOrderIsKeptWhenNothingIsMeasured() {
        val nodes = listOf(node("A"), node("B"), node("C"))
        assertEquals(listOf("A", "B", "C"), AppController.orderForTest(nodes).map { it.name })
    }
}
