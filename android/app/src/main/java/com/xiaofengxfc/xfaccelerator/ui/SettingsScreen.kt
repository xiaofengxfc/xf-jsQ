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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xiaofengxfc.xfaccelerator.BuildConfig
import com.xiaofengxfc.xfaccelerator.UpdateManager

@Composable
fun SettingsScreen(state: XfUiState) {
    val snapshot = state.snapshot
    var url by remember { mutableStateOf("") }
    var editingSubscriptionId by remember { mutableStateOf<Int?>(null) }
    var subscriptionNameInput by remember { mutableStateOf("") }

    LaunchedEffect(Unit) { state.refreshSubscriptions() }
    // 只有导入成功才清空输入框：失败时保留用户刚贴的链接，改一改就能重试。
    LaunchedEffect(state.importDone) {
        if (state.importDone > 0) url = ""
    }

    LazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column {
                Text("设置", style = MaterialTheme.typography.headlineMedium)
                Spacer(Modifier.height(4.dp))
                Hint("订阅、更新与日志都在这里")
            }
        }

        // ---------------------------------------------------------- 订阅
        item {
            SectionCard {
                SectionTitle("导入订阅")
                Spacer(Modifier.height(4.dp))
                Hint("粘贴机场订阅链接即可；Clash YAML 与 Base64 节点列表都认。")
                Spacer(Modifier.height(10.dp))
                XfTextField(
                    value = url,
                    onValueChange = { url = it },
                    placeholder = "订阅链接 https://…",
                )
                Spacer(Modifier.height(10.dp))
                Button(
                    onClick = { state.importSubscription(url) },
                    enabled = url.isNotBlank() && state.busyLabel == null,
                    colors = xfButtonColors(),
                    border = XfButtonBorder,
                    shape = RoundedCornerShape(12.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(if (state.busyLabel != null) "请稍候…" else "导入") }
            }
        }

        item {
            SectionCard {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    SectionTitle("已导入")
                    Spacer(Modifier.weight(1f))
                    Hint(
                        "${state.subscriptions.size} 条 · " +
                            "${state.subscriptions.sumOf { it.count }} 个节点",
                    )
                }
                Spacer(Modifier.height(10.dp))
                if (state.subscriptions.isEmpty()) {
                    EmptyState("还没有订阅", "在上面粘贴链接导入一条")
                } else {
                    state.subscriptions.forEach { sub ->
                        Surface(
                            color = SurfaceSoft,
                            shape = RoundedCornerShape(12.dp),
                            border = BorderStroke(1.dp, Border),
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(bottom = 8.dp),
                        ) {
                            Column(Modifier.padding(12.dp)) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        sub.name.ifEmpty { "订阅 ${sub.id}" },
                                        style = MaterialTheme.typography.titleMedium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f),
                                    )
                                    Spacer(Modifier.width(6.dp))
                                    Pill("${sub.count} 节点", PrimaryDark, PrimarySoft)
                                }
                                Spacer(Modifier.height(4.dp))
                                Text(
                                    sub.url,
                                    style = MaterialTheme.typography.labelSmall,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                sub.quotaLines.forEach { line ->
                                    Spacer(Modifier.height(2.dp))
                                    Text(
                                        line,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = TextMuted,
                                    )
                                }
                                val updated = formatSubscriptionUpdateTime(sub.importedAt)
                                if (updated.isNotEmpty()) {
                                    Spacer(Modifier.height(2.dp))
                                    Text(
                                        "上次更新 $updated",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = TextFaint,
                                    )
                                }
                                if (editingSubscriptionId == sub.id) {
                                    Spacer(Modifier.height(10.dp))
                                    XfTextField(
                                        value = subscriptionNameInput,
                                        onValueChange = { subscriptionNameInput = it },
                                        label = "订阅名称",
                                        placeholder = "给这条订阅起个名字",
                                    )
                                    Spacer(Modifier.height(8.dp))
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        Button(
                                            onClick = {
                                                val target = subscriptionNameInput.trim()
                                                if (target.isEmpty()) {
                                                    state.showMessage("订阅名称不能为空")
                                                } else {
                                                    state.renameSubscription(sub.id, target)
                                                    editingSubscriptionId = null
                                                }
                                            },
                                            enabled = state.busyLabel == null,
                                            colors = xfButtonColors(),
                                            border = XfButtonBorder,
                                            shape = RoundedCornerShape(10.dp),
                                        ) { Text("保存名称") }
                                        OutlinedButton(
                                            onClick = { editingSubscriptionId = null },
                                            colors = xfOutlinedButtonColors(),
                                            border = XfButtonBorder,
                                            shape = RoundedCornerShape(10.dp),
                                        ) { Text("取消") }
                                    }
                                }
                                Spacer(Modifier.height(10.dp))
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    OutlinedButton(
                                        onClick = { state.refreshSubscription(sub.id) },
                                        colors = xfOutlinedButtonColors(),
                                        border = XfButtonBorder,
                                        shape = RoundedCornerShape(10.dp),
                                        enabled = state.busyLabel == null,
                                    ) { Text("刷新") }
                                    OutlinedButton(
                                        onClick = {
                                            editingSubscriptionId = sub.id
                                            subscriptionNameInput = sub.name
                                        },
                                        colors = xfOutlinedButtonColors(),
                                        border = XfButtonBorder,
                                        shape = RoundedCornerShape(10.dp),
                                    ) { Text("改名") }
                                    OutlinedButton(
                                        onClick = { state.removeSubscription(sub.id) },
                                        colors = xfOutlinedButtonColors(danger = true),
                                        border = XfButtonBorder,
                                        shape = RoundedCornerShape(10.dp),
                                    ) {
                                        Text("删除")
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // ---------------------------------------------------------- 自动更新订阅
        item {
            SectionCard {
                val enabled = snapshot?.autoUpdateSubscription ?: true
                val interval = snapshot?.subscriptionUpdateInterval ?: 1440
                SettingSwitchRow(
                    title = "自动更新订阅",
                    hint = if (enabled) {
                        "每 ${formatSubscriptionInterval(interval)}自动检查并刷新；节点未变化时保持当前连接"
                    } else {
                        "已关闭：只在手动点「刷新」时更新订阅"
                    },
                    checked = enabled,
                    onCheckedChange = { state.setSubscriptionAutoUpdate(it) },
                )
                Spacer(Modifier.height(12.dp))
                Hint("更新间隔")
                Spacer(Modifier.height(8.dp))
                val options = listOf(
                    30 to "30 分钟",
                    60 to "1 小时",
                    360 to "6 小时",
                    720 to "12 小时",
                    1440 to "24 小时",
                )
                val rows = options.chunked(3)
                rows.forEachIndexed { index, row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { (minutes, label) ->
                            IntervalChip(label, interval == minutes) {
                                state.setSubscriptionUpdateInterval(minutes)
                            }
                        }
                    }
                    if (index < rows.lastIndex) Spacer(Modifier.height(8.dp))
                }
                Spacer(Modifier.height(8.dp))
                Hint("到点且订阅已到期时自动刷新；正在测速会先停掉当前测速，下完新节点再重新测速。")
            }
        }

        // ---------------------------------------------------------- 关于
        item {
            SectionCard {
                SectionTitle("关于")
                Spacer(Modifier.height(10.dp))
                InfoRow(
                    "程序版本",
                    snapshot?.version?.ifEmpty { BuildConfig.VERSION_NAME } ?: BuildConfig.VERSION_NAME,
                )
                InfoRow("内核版本", snapshot?.coreVersion?.ifEmpty { "未连接" } ?: "未连接")
                InfoRow("本地代理端口", (snapshot?.mixedPort ?: 7890).toString())
                InfoRow("节点数量", (snapshot?.nodes?.size ?: 0).toString())
                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedButton(
                        onClick = { UpdateManager.requestCheckFromUi() },
                        colors = xfOutlinedButtonColors(),
                        border = XfButtonBorder,
                        shape = RoundedCornerShape(10.dp),
                    ) { Text("检查更新") }
                    OutlinedButton(
                        onClick = { state.openUrl("https://github.com/xiaofengxfc/xf-jsQ") },
                        colors = xfOutlinedButtonColors(),
                        border = XfButtonBorder,
                        shape = RoundedCornerShape(10.dp),
                    ) { Text("项目主页") }
                }
            }
        }

        // ---------------------------------------------------------- 日志
        item {
            SectionCard {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    SectionTitle("最近日志")
                    Spacer(Modifier.weight(1f))
                    OutlinedButton(
                        onClick = { state.downloadLogs() },
                        colors = xfOutlinedButtonColors(),
                        border = XfButtonBorder,
                        shape = RoundedCornerShape(10.dp),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                    ) { Text("下载日志") }
                    Spacer(Modifier.width(6.dp))
                    OutlinedButton(
                        onClick = { state.shareLogs() },
                        colors = xfOutlinedButtonColors(),
                        border = XfButtonBorder,
                        shape = RoundedCornerShape(10.dp),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                    ) { Text("分享日志") }
                }
                // 下载后的保存路径放在日志列表上面，用户能直接照着路径去文件管理器找。
                state.exportedLogPath?.let { path ->
                    Spacer(Modifier.height(8.dp))
                    androidx.compose.foundation.text.selection.SelectionContainer {
                        Text(
                            text = "日志已保存：$path",
                            style = MaterialTheme.typography.labelSmall,
                            color = TextMuted,
                        )
                    }
                }
                Spacer(Modifier.height(8.dp))
                val logs = snapshot?.logs.orEmpty().takeLast(50).reversed()
                if (logs.isEmpty()) {
                    Hint("暂时没有日志；连接、测速、切换节点都会留下记录")
                } else {
                    logs.forEach { row ->
                        Text(
                            text = "${logClock(row.time)} [${row.level}] ${row.line}",
                            style = MaterialTheme.typography.labelSmall,
                            color = when (row.level) {
                                "error" -> Danger
                                "warn", "warning" -> Warn
                                "switch" -> Primary
                                else -> TextMuted
                            },
                            maxLines = 3,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(vertical = 2.dp),
                        )
                    }
                }
            }
        }
    }
}

private fun formatSubscriptionInterval(minutes: Int): String =
    if (minutes >= 60 && minutes % 60 == 0) "${minutes / 60} 小时" else "$minutes 分钟"

@Composable
private fun IntervalChip(text: String, active: Boolean, onClick: () -> Unit) {
    Surface(
        modifier = Modifier.clickable(onClick = onClick),
        color = if (active) PrimarySoft else Surface,
        shape = RoundedCornerShape(10.dp),
        border = BorderStroke(1.dp, if (active) Primary else Border),
    ) {
        Text(
            text,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
            style = MaterialTheme.typography.labelMedium,
            color = if (active) PrimaryDark else TextMuted,
            fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
        )
    }
}

@Composable
private fun InfoRow(label: String, value: String) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodySmall)
        Spacer(Modifier.weight(1f))
        Text(value, style = MaterialTheme.typography.bodyMedium, color = TextMain)
    }
}
