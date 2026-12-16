package com.xiaofengxfc.xfaccelerator.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xiaofengxfc.xfaccelerator.XfCore
import kotlinx.coroutines.launch
import uniffi.xf_ffi.NodeOrderItem

private data class SubscriptionOption(
    val id: Int,
    val name: String,
)

@Composable
fun NodesScreen(state: XfUiState) {
    val snapshot = state.snapshot
    var query by remember { mutableStateOf("") }
    var sortLatency by remember { mutableStateOf(false) }
    var onlyAvailable by remember { mutableStateOf(false) }
    val allNodes = snapshot?.nodes.orEmpty()
    val favorites = snapshot?.favorites.orEmpty()
    val orderedNodes = remember(allNodes, query, sortLatency, onlyAvailable, favorites) {
        val items = allNodes.map { NodeOrderItem(it.name, it.type, it.server, it.latency?.toDouble()) }
        XfCore.orderNodeIndices(query, onlyAvailable, sortLatency, favorites, items)
            .mapNotNull { allNodes.getOrNull(it) }
    }
    val subscriptions = remember(state.subscriptions, allNodes) {
        if (state.subscriptions.isNotEmpty()) {
            state.subscriptions.map { sub ->
                SubscriptionOption(sub.id, sub.name)
            }
        } else {
            allNodes.groupBy { it.subscriptionId }.map { (id, nodes) ->
                val name = nodes.firstOrNull()?.subscriptionName.orEmpty()
                    .ifBlank { if (id == 0) "未分组" else "订阅 $id" }
                SubscriptionOption(id, name)
            }
        }
    }
    val pagerState = rememberPagerState(pageCount = { subscriptions.size })
    val tabState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    LaunchedEffect(subscriptions.size) {
        if (subscriptions.isNotEmpty() && pagerState.currentPage > subscriptions.lastIndex) {
            pagerState.scrollToPage(subscriptions.lastIndex)
        }
    }
    LaunchedEffect(pagerState.currentPage, subscriptions.size) {
        if (subscriptions.isNotEmpty()) {
            tabState.animateScrollToItem(pagerState.currentPage.coerceIn(0, subscriptions.lastIndex))
        }
    }
    val selectedId = subscriptions.getOrNull(pagerState.currentPage)?.id
    val selectedNodes = remember(allNodes, selectedId) {
        allNodes.filter { it.subscriptionId == selectedId }
    }
    val nodes = remember(orderedNodes, selectedId) {
        orderedNodes.filter { it.subscriptionId == selectedId }
    }
    val testing = snapshot?.testRunning == true

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 16.dp),
    ) {
        Spacer(Modifier.height(16.dp))
        Column {
            Text("节点", style = MaterialTheme.typography.headlineMedium)
            Spacer(Modifier.height(4.dp))
            Hint("延迟越低越好；手动选一条线路后会锁定它")
        }
        Spacer(Modifier.height(12.dp))
        if (subscriptions.isNotEmpty()) {
            LazyRow(
                state = tabState,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                itemsIndexed(subscriptions, key = { _, option -> option.id }) { index, option ->
                    val active = index == pagerState.currentPage
                    SubscriptionChip(option, active) {
                        scope.launch { pagerState.animateScrollToPage(index) }
                    }
                }
            }
            Spacer(Modifier.height(8.dp))
        }

        SectionCard(padding = 12.dp) {
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text("搜索节点 / 类型 / 地址") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(6.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterPill("延迟优先", sortLatency) { sortLatency = !sortLatency }
                FilterPill("仅显示可用", onlyAvailable) { onlyAvailable = !onlyAvailable }
            }
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Hint(
                    "${nodes.size} / ${selectedNodes.size} 个节点 · " +
                        "${selectedNodes.count { it.latency != null }} 个可用",
                )
                Spacer(Modifier.weight(1f))
                OutlinedButton(
                    onClick = { state.testNodes() },
                    // 未连接也能测：AppController 会临时拉起一个只做测速的内核。
                    enabled = !testing && snapshot?.busy == null && !snapshot?.nodes.isNullOrEmpty(),
                    colors = xfOutlinedButtonColors(),
                    border = XfButtonBorder,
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
            Spacer(Modifier.height(2.dp))
            if (snapshot?.connected != true) {
                Hint("未连接也可以测速（会临时启动测速内核）；选中的线路作为下次建连的偏好")
            }
            if (snapshot?.connected == true || snapshot?.selected != null) {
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
        Spacer(Modifier.height(10.dp))

        if (subscriptions.isNotEmpty()) {
            HorizontalPager(
                state = pagerState,
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) { page ->
                val option = subscriptions.getOrNull(page)
                val pageNodes = remember(orderedNodes, option?.id) {
                    orderedNodes.filter { it.subscriptionId == option?.id }
                }
                val pageAll = remember(allNodes, option?.id) {
                    allNodes.filter { it.subscriptionId == option?.id }
                }
                NodeList(
                    nodes = pageNodes,
                    subscriptionEmpty = pageAll.isEmpty(),
                    hasSubscriptions = true,
                    snapshot = snapshot,
                    favorites = favorites,
                    state = state,
                )
            }
        } else {
            NodeList(
                nodes = emptyList(),
                subscriptionEmpty = false,
                hasSubscriptions = false,
                snapshot = snapshot,
                favorites = favorites,
                state = state,
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            )
        }
    }
}

@Composable
private fun NodeList(
    nodes: List<NodeItem>,
    subscriptionEmpty: Boolean,
    hasSubscriptions: Boolean,
    snapshot: StatusSnapshot?,
    favorites: List<String>,
    state: XfUiState,
    modifier: Modifier = Modifier,
) {
    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(nodes, key = { it.name }) { node ->
            val current = snapshot?.selected == node.name
            val favorite = favorites.contains(node.name)
            val label = when {
                node.latency != null -> formatLatency(node.latency)
                node.tested -> "不可用"
                else -> "--"
            }
            val fg = when {
                node.latency != null -> latencyColor(node.latency)
                node.tested -> Danger
                else -> TextFaint
            }
            val bg = when {
                node.latency == null && !node.tested -> SurfaceSoft
                node.latency != null && node.latency < 100 -> SuccessSoft
                node.latency != null && node.latency < 200 -> WarnSoft
                else -> DangerSoft
            }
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
                    Pill(label, fg, bg)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            node.name,
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.height(2.dp))
                        Text(
                            "${node.type} · ${node.server}",
                            style = MaterialTheme.typography.labelSmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (current) {
                        Spacer(Modifier.width(8.dp))
                        Pill(
                            if (snapshot?.connected == true) "当前" else "偏好",
                            PrimaryDark,
                            Surface,
                        )
                    }
                    Spacer(Modifier.width(4.dp))
                    Text(
                        if (favorite) "★" else "☆",
                        style = MaterialTheme.typography.titleMedium,
                        color = if (favorite) Warn else TextMuted,
                        modifier = Modifier
                            .clickable { state.toggleFavorite(node.name) }
                            .padding(4.dp),
                    )
                }
            }
        }

        if (nodes.isEmpty()) {
            item {
                when {
                    !hasSubscriptions -> EmptyState("还没有订阅", "先在设置页导入订阅")
                    subscriptionEmpty -> EmptyState("该订阅没有节点", "左右滑动切换到其他订阅")
                    else -> EmptyState("没有匹配的节点", "换个关键词，或先取消筛选")
                }
            }
        }
    }
}

/** 顶部订阅切换胶囊：选中态与页面里的筛选胶囊一致。 */
@Composable
private fun SubscriptionChip(option: SubscriptionOption, active: Boolean, onClick: () -> Unit) {
    Surface(
        modifier = Modifier.clickable(onClick = onClick),
        color = if (active) PrimarySoft else Surface,
        shape = RoundedCornerShape(12.dp),
        border = BorderStroke(1.dp, if (active) Primary else Border),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                option.name,
                style = MaterialTheme.typography.bodyMedium,
                color = if (active) PrimaryDark else TextMuted,
                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 180.dp),
            )
        }
    }
}

@Composable
private fun FilterPill(text: String, active: Boolean, onClick: () -> Unit) {
    Surface(
        modifier = Modifier.clickable(onClick = onClick),
        color = if (active) PrimarySoft else SurfaceSoft,
        shape = RoundedCornerShape(999.dp),
        border = BorderStroke(1.dp, if (active) Primary else Border),
    ) {
        Text(
            text,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
            style = MaterialTheme.typography.labelMedium,
            color = if (active) PrimaryDark else TextMuted,
        )
    }
}
