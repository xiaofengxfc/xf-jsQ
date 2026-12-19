package com.xiaofengxfc.xfaccelerator.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

@Composable
fun HomeScreen(state: XfUiState) {
    val snapshot = state.snapshot
    val connected = snapshot?.connected ?: false
    val connecting = snapshot?.connecting ?: false
    // 切模式那两秒 connected 已经是 false：状态胶囊也别翻成「未代理」。
    val restarting = snapshot?.restarting == true
    // 启动预热/后台测速（busy = "test"）不该挡住开机加速：点下模式会立刻取消那一轮并建连。
    val busy = connecting || (snapshot?.busy != null && snapshot.busy != "test") ||
        state.busyLabel != null || restarting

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
    val scope = snapshot?.scope ?: "global"

    LazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column {
                Text("代理", style = MaterialTheme.typography.headlineMedium)
                Spacer(Modifier.height(4.dp))
                Hint(
                    when {
                        snapshot == null -> "正在读取状态…"
                        snapshot?.recovering == true -> "检测到线路异常，正在自动恢复…"
                        restarting -> "正在按新模式重建连接，隧道会短暂中断…"
                        connected -> "连接正常，状态每 1.5 秒刷新"
                        connecting -> "正在启动代理，请稍候…"
                        snapshot?.nodes.isNullOrEmpty() -> "先在设置页导入订阅，再选代理模式"
                        else -> "选一种代理模式即可开始，规则代理按域名分流"
                    },
                )
            }
        }

        // ---------------------------------------------------------- 连接状态
        item {
            SectionCard {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    StatusPill(connected, connecting || restarting)
                    if (connected) {
                        Spacer(Modifier.width(8.dp))
                        Pill(
                            if (scope == "rule") "规则代理" else "全局代理",
                            PrimaryDark,
                            PrimarySoft,
                        )
                    }
                }
                Spacer(Modifier.height(12.dp))
                Text(
                    text = when {
                        connected -> snapshot?.selected ?: "自动选择中"
                        state.busyLabel != null -> state.busyLabel ?: "正在连接…"
                        restarting -> "正在切换代理模式…"
                        connecting -> "正在连接…"
                        snapshot == null -> "正在读取状态…"
                        else -> "点下方模式开始代理"
                    },
                    style = MaterialTheme.typography.titleLarge,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(4.dp))
                Hint(
                    if (connected) {
                        val latency = snapshot?.nodes?.firstOrNull { it.name == snapshot.selected }?.latency
                        "出口节点 · ${formatLatency(latency)} · ${networkLabel(snapshot?.network.orEmpty())}"
                    } else if (connecting || restarting) {
                        "正在建立连接，请稍候…"
                    } else {
                        "节点 ${snapshot?.nodes?.size ?: 0} 个 · ${networkLabel(snapshot?.network.orEmpty())}"
                    },
                )
                if (connected) {
                    Spacer(Modifier.height(16.dp))
                    Button(
                        onClick = { state.disconnect() },
                        enabled = !busy,
                        colors = xfButtonColors(danger = true),
                        border = XfButtonBorder,
                        shape = RoundedCornerShape(12.dp),
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text("停止代理") }
                }
            }
        }

        // ---------------------------------------------------------- 加速模式
        item {
            SectionCard {
                SectionTitle("代理模式")
                Spacer(Modifier.height(4.dp))
                Hint("点一下模式就会开始代理；已连接时点另一个模式会切换并重建连接。")
                Spacer(Modifier.height(12.dp))
                // 两张卡按最高的一张拉齐：说明一行两行不同，卡片也不该一高一低。
                Row(
                    modifier = Modifier.height(IntrinsicSize.Min),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    ModeOption(
                        title = "全局代理",
                        detail = "所有流量走节点",
                        active = connected && scope == "global",
                        enabled = !busy,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight(),
                        onClick = { state.connect("global") },
                    )
                    ModeOption(
                        title = "规则代理",
                        detail = "国内站点直连，其余走节点",
                        active = connected && scope == "rule",
                        enabled = !busy,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight(),
                        onClick = { state.connect("rule") },
                    )
                }
            }
        }

        // ---------------------------------------------------------- 实时数据
        item {
            SectionCard {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    StatBlock(formatDuration(sessionMs), "本次已代理", Modifier.weight(1f))
                    Box(
                        Modifier
                            .width(1.dp)
                            .height(38.dp)
                            .background(Border),
                    )
                    StatBlock(
                        "${snapshot?.nodes?.count { it.tested || it.latency != null } ?: 0}/${snapshot?.nodes?.size ?: 0}",
                        "已测速节点",
                        Modifier.weight(1f),
                    )
                }
                Box(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = 10.dp)
                        .height(1.dp)
                        .background(Border),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    StatBlock(formatRate(state.downRate), "下行", Modifier.weight(1f))
                    Box(
                        Modifier
                            .width(1.dp)
                            .height(38.dp)
                            .background(Border),
                    )
                    StatBlock(formatRate(state.upRate), "上行", Modifier.weight(1f))
                    Box(
                        Modifier
                            .width(1.dp)
                            .height(38.dp)
                            .background(Border),
                    )
                    StatBlock((snapshot?.connections ?: 0).toString(), "活跃连接", Modifier.weight(1f))
                }
            }
        }
        if (snapshot?.lastError != null) {
            item {
                SectionCard {
                    Text("上次错误", style = MaterialTheme.typography.labelSmall, color = Danger)
                    Spacer(Modifier.height(4.dp))
                    Text(snapshot.lastError ?: "", style = MaterialTheme.typography.bodySmall)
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
private fun ModeOption(
    title: String,
    detail: String,
    active: Boolean,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val container = when {
        active -> PrimarySoft
        enabled -> SurfaceSoft
        else -> SurfaceSoft.copy(alpha = 0.6f)
    }
    Surface(
        // 用 clickable 而不是 Surface(onClick)：后者在真机上点不动（同版本 Material3 的已知问题），
        // 导航栏与按钮用的都是 clickable，这里保持一致。
        modifier = modifier.clickable(enabled = enabled) { onClick() },
        color = container,
        shape = RoundedCornerShape(14.dp),
        border = BorderStroke(1.dp, if (active) Primary else Border),
    ) {
        Column(Modifier.padding(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    title,
                    style = MaterialTheme.typography.titleMedium,
                    color = if (active) PrimaryDark else TextMain,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (active) {
                    Spacer(Modifier.width(6.dp))
                    Pill("当前", PrimaryDark, Color.White)
                }
            }
            Spacer(Modifier.height(4.dp))
            Text(detail, style = MaterialTheme.typography.labelSmall, color = TextMuted)
        }
    }
}
