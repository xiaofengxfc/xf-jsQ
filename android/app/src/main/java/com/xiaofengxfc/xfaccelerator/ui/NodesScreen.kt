package com.xiaofengxfc.xfaccelerator.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

@Composable
fun NodesScreen(state: XfUiState) {
    val snapshot = state.snapshot
    var query by remember { mutableStateOf("") }
    val keyword = query.trim().lowercase()
    val nodes = snapshot?.nodes.orEmpty().filter {
        keyword.isEmpty() ||
            it.name.lowercase().contains(keyword) ||
            state.regionName(it.region).contains(keyword)
    }
    val testing = snapshot?.testRunning == true

    LazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column {
                Text("节点", style = MaterialTheme.typography.headlineMedium)
                Spacer(Modifier.height(4.dp))
                Hint("延迟越低越好；手动选一条线路后会锁定它")
            }
        }

        item {
            SectionCard(padding = 14.dp) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text("搜索节点 / 区域") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(10.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Hint(
                        "${snapshot?.nodes?.size ?: 0} 个节点 · " +
                            "${snapshot?.nodes?.count { it.latency != null } ?: 0} 个可用",
                    )
                    Spacer(Modifier.weight(1f))
                    OutlinedButton(
                        onClick = { state.testNodes() },
                        // 未连接也能测：AppController 会临时拉起一个只做测速的内核。
                        enabled = !testing && snapshot?.busy == null && !snapshot?.nodes.isNullOrEmpty(),
                        shape = RoundedCornerShape(10.dp),
                    ) { Text(if (testing) "测速中" else "全部测速") }
                }
                if (testing) {
                    Spacer(Modifier.height(10.dp))
                    val total = snapshot?.total ?: 0
                    val tested = snapshot?.tested ?: 0
                    LinearProgressIndicator(
                        progress = { if (total == 0) 0f else tested.toFloat() / total },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(6.dp))
                    Hint("测速进度 $tested/$total")
                }
                Spacer(Modifier.height(4.dp))
                if (snapshot?.connected != true) {
                    Hint("未连接也可以测速（会临时启动测速内核）；选中的线路作为下次建连的偏好")
                }
                if (snapshot?.connected == true) {
                    Text(
                        "自动选择",
                        style = MaterialTheme.typography.labelMedium,
                        color = Primary,
                        modifier = Modifier
                            .clickable { state.selectNode("") }
                            .padding(top = 4.dp),
                    )
                }
            }
        }

        items(nodes, key = { it.name }) { node ->
            val current = snapshot?.selected == node.name
            Surface(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { if (!current) state.selectNode(node.name) },
                color = if (current) PrimarySoft else Surface,
                shape = RoundedCornerShape(14.dp),
                border = BorderStroke(1.dp, if (current) Primary else Border),
            ) {
                Row(
                    Modifier.padding(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Pill(
                        formatLatency(node.latency),
                        latencyColor(node.latency),
                        when {
                            node.latency == null -> SurfaceSoft
                            node.latency < 100 -> SuccessSoft
                            node.latency < 200 -> WarnSoft
                            else -> DangerSoft
                        },
                    )
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            node.name,
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.height(2.dp))
                        val region = state.regionName(node.region)
                        Text(
                            "${if (region.isEmpty()) "未知区域" else region} · ${node.type} · ${node.server}",
                            style = MaterialTheme.typography.labelSmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (current) {
                        Spacer(Modifier.width(8.dp))
                        Pill("当前", PrimaryDark, PrimarySoft)
                    }
                }
            }
        }

        if (nodes.isEmpty()) {
            item { EmptyState("没有匹配的节点", "换个关键词，或先在设置页导入订阅") }
        }
    }
}
