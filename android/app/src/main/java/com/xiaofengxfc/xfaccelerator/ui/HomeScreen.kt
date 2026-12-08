package com.xiaofengxfc.xfaccelerator.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

@Composable
fun HomeScreen(state: XfUiState, onGoGames: () -> Unit) {
    val snapshot = state.snapshot
    val connected = snapshot?.connected ?: false
    val connecting = snapshot?.connecting ?: false
    val busy = snapshot?.busy != null || state.busyLabel != null

    // 秒表在本地跑：statusJson 每 1.5 秒才轮询一次，跟着它跳会看到「两秒跳一格」。
    var now by remember { mutableStateOf(System.currentTimeMillis()) }
    LaunchedEffect(snapshot?.connectedSince, connected) {
        while (true) {
            now = System.currentTimeMillis()
            kotlinx.coroutines.delay(1000)
        }
    }
    val sessionMs = if (connected && (snapshot?.connectedSince ?: 0L) > 0) {
        (now - (snapshot?.connectedSince ?: 0L)).coerceAtLeast(0)
    } else {
        0L
    }

    LazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column {
                Text("加速", style = MaterialTheme.typography.headlineMedium)
                Spacer(Modifier.height(4.dp))
                Hint(
                    if (connected) {
                        "连接正常，状态每 1.5 秒刷新"
                    } else {
                        "选好节点后点「开始加速」，也可以先在游戏页挑一款"
                    },
                )
            }
        }

        item {
            SectionCard {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    StatusPill(connected, connecting || (state.busyLabel != null))
                    Spacer(Modifier.width(8.dp))
                    if (connected) {
                        Pill(snapshot?.scopeLabel ?: "全局加速", PrimaryDark, PrimarySoft)
                    }
                }
                Spacer(Modifier.height(12.dp))
                Text(
                    text = when {
                        connected -> snapshot?.selected ?: "自动选择中"
                        snapshot?.nodes.isNullOrEmpty() -> "还没有导入订阅"
                        else -> "点下面按钮开始加速"
                    },
                    style = MaterialTheme.typography.titleLarge,
                    maxLines = 2,
                )
                Spacer(Modifier.height(4.dp))
                Hint(
                    if (connected) {
                        val latency = snapshot?.nodes?.firstOrNull { it.name == snapshot.selected }?.latency
                        "出口节点 · ${formatLatency(latency)}"
                    } else {
                        "可用节点 ${snapshot?.nodes?.size ?: 0} 个 · ${networkLabel(snapshot?.network.orEmpty())}"
                    },
                )
                Spacer(Modifier.height(16.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (connected) {
                        Button(
                            onClick = { state.disconnect() },
                            enabled = !busy,
                            colors = ButtonDefaults.buttonColors(containerColor = Danger),
                            shape = RoundedCornerShape(12.dp),
                            modifier = Modifier.weight(1f),
                        ) { Text("停止加速") }
                    } else {
                        Button(
                            onClick = { state.connect("global") },
                            enabled = !busy && !snapshot?.nodes.isNullOrEmpty(),
                            shape = RoundedCornerShape(12.dp),
                            modifier = Modifier.weight(1f),
                        ) { Text(if (state.busyLabel != null) "请稍候…" else "开始加速") }
                    }
                    OutlinedButton(
                        onClick = {
                            if (connected) state.testNodes() else onGoGames()
                        },
                        shape = RoundedCornerShape(12.dp),
                    ) { Text(if (connected) "测速" else "选游戏") }
                }
            }
        }

        item {
            SectionCard {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    StatBlock(formatDuration(sessionMs), "本次已加速", Modifier.weight(1f))
                    Box(
                        Modifier
                            .width(1.dp)
                            .height(38.dp)
                            .background(Border),
                    )
                    StatBlock(
                        "${snapshot?.tested ?: 0}/${snapshot?.nodes?.size ?: 0}",
                        "已测速节点",
                        Modifier.weight(1f),
                    )
                    Box(
                        Modifier
                            .width(1.dp)
                            .height(38.dp)
                            .background(Border),
                    )
                    StatBlock("${snapshot?.alive ?: 0}", "可用节点", Modifier.weight(1f))
                }
            }
        }

        item {
            SectionCard {
                SectionTitle("加速范围")
                Spacer(Modifier.height(4.dp))
                Hint("全局加速让手机所有流量走节点；单游戏加速只放行选中游戏。")
                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    ScopeOption(
                        title = "全局加速",
                        detail = "整机流量走节点",
                        active = connected && (snapshot?.scopeGlobal ?: true),
                        modifier = Modifier.weight(1f),
                        onClick = { if (!connected || snapshot?.scopeGlobal != true) state.connect("global") },
                    )
                    ScopeOption(
                        title = "单游戏加速",
                        detail = "只加速选中的游戏",
                        active = connected && snapshot?.scopeGlobal == false,
                        modifier = Modifier.weight(1f),
                        onClick = onGoGames,
                    )
                }
            }
        }

        if (snapshot?.lastError != null) {
            item {
                SectionCard {
                    Text(
                        "上次错误",
                        style = MaterialTheme.typography.labelSmall,
                        color = Danger,
                    )
                    Spacer(Modifier.height(4.dp))
                    Text(
                        snapshot.lastError ?: "",
                        style = MaterialTheme.typography.bodySmall,
                        color = TextMain,
                    )
                }
            }
        }

        if (snapshot?.nodes.isNullOrEmpty()) {
            item {
                SectionCard {
                    SectionTitle("先导入订阅")
                    Spacer(Modifier.height(4.dp))
                    Hint("订阅里带着节点列表；导入一次之后会自动后台测速选路。")
                }
            }
        }
    }
}

@Composable
private fun ScopeOption(
    title: String,
    detail: String,
    active: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    androidx.compose.material3.Surface(
        onClick = onClick,
        modifier = modifier,
        color = if (active) PrimarySoft else SurfaceSoft,
        shape = RoundedCornerShape(14.dp),
        border = androidx.compose.foundation.BorderStroke(
            1.dp,
            if (active) Primary else Border,
        ),
    ) {
        Column(Modifier.padding(12.dp)) {
            Text(
                title,
                style = MaterialTheme.typography.titleMedium,
                color = if (active) PrimaryDark else TextMain,
            )
            Spacer(Modifier.height(2.dp))
            Text(detail, style = MaterialTheme.typography.labelSmall, color = TextMuted)
        }
    }
}
