package com.xiaofengxfc.xfaccelerator.ui

import androidx.compose.foundation.BorderStroke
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
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xiaofengxfc.xfaccelerator.UpdateManager

@Composable
fun SettingsScreen(state: XfUiState) {
    val snapshot = state.snapshot
    var url by remember { mutableStateOf("") }
    var autoSelect by remember(snapshot?.autoSelect) { mutableStateOf(snapshot?.autoSelect ?: true) }
    var interval by remember(snapshot?.interval) { mutableStateOf((snapshot?.interval ?: 60).toString()) }
    var testUrl by remember(snapshot?.testUrl) { mutableStateOf(snapshot?.testUrl.orEmpty()) }
    var strictGlobal by remember(snapshot?.strictGlobal) { mutableStateOf(snapshot?.strictGlobal ?: false) }
    var customRules by remember(snapshot?.customRules) { mutableStateOf(snapshot?.customRules.orEmpty()) }
    var ruleTestInput by remember { mutableStateOf("") }
    var editingSubscriptionId by remember { mutableStateOf<Int?>(null) }
    var subscriptionNameInput by remember { mutableStateOf("") }

    LaunchedEffect(Unit) { state.refreshSubscriptions() }

    LazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column {
                Text("设置", style = MaterialTheme.typography.headlineMedium)
                Spacer(Modifier.height(4.dp))
                Hint("订阅、选路偏好与更新都在这里")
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
                    onClick = {
                        state.importSubscription(url)
                        url = ""
                    },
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

        // ---------------------------------------------------------- 选路偏好
        item {
            SectionCard {
                SectionTitle("选路偏好")
                Spacer(Modifier.height(12.dp))
                SettingSwitchRow(
                    title = "自动选路",
                    hint = "关闭后固定使用当前选择的线路",
                    checked = autoSelect,
                    onCheckedChange = { autoSelect = it },
                )
                Spacer(Modifier.height(12.dp))
                XfTextField(
                    value = interval,
                    onValueChange = { value -> interval = value.filter { it.isDigit() }.take(4) },
                    label = "后台探活间隔",
                    suffix = "秒",
                    placeholder = "60",
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                )
                Spacer(Modifier.height(10.dp))
                XfTextField(
                    value = testUrl,
                    onValueChange = { testUrl = it },
                    label = "测速地址",
                    placeholder = "https://www.gstatic.com/generate_204",
                )
                Spacer(Modifier.height(12.dp))
                SettingSwitchRow(
                    title = "严格全局",
                    hint = "全局代理下连国内大流量也交给节点；规则代理不受影响",
                    checked = strictGlobal,
                    onCheckedChange = {
                        strictGlobal = it
                        state.setStrictGlobal(it)
                    },
                )
                Spacer(Modifier.height(12.dp))
                Text("自定义规则", style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(4.dp))
                Hint("每行一条：类型,值,目标（DIRECT 直连 / GAME 走节点）。规则按输入顺序生效。")
                Spacer(Modifier.height(4.dp))
                Hint(
                    "支持 DOMAIN / DOMAIN-SUFFIX / DOMAIN-KEYWORD / IP-CIDR / IP-CIDR6 / " +
                        "PROCESS-NAME / GEOSITE / GEOIP",
                    color = TextFaint,
                )
                Spacer(Modifier.height(8.dp))
                XfTextField(
                    value = customRules,
                    onValueChange = { customRules = it },
                    placeholder = "DOMAIN-SUFFIX,example.com,DIRECT",
                    singleLine = false,
                    minLines = 4,
                    maxLines = 8,
                    monospace = true,
                )
                Spacer(Modifier.height(12.dp))
                Button(
                    onClick = {
                        val value = interval.toIntOrNull() ?: 60
                        state.saveSettings(
                            autoSelect,
                            value,
                            testUrl.ifBlank { snapshot?.testUrl.orEmpty() },
                            strictGlobal,
                            customRules,
                        )
                    },
                    colors = xfButtonColors(),
                    border = XfButtonBorder,
                    shape = RoundedCornerShape(12.dp),
                ) { Text("保存") }
            }
        }

        // ---------------------------------------------------------- 规则测试
        item {
            SectionCard {
                SectionTitle("规则测试")
                Spacer(Modifier.height(4.dp))
                Hint("按已保存的设置与当前模式判断一个域名/IP 会命中哪条规则（未连接时按全局代理；GeoSite/GeoIP 需内核数据库，只作提示）。")
                Spacer(Modifier.height(10.dp))
                XfTextField(
                    value = ruleTestInput,
                    onValueChange = { ruleTestInput = it },
                    placeholder = "例如 github.com 或 1.1.1.1",
                )
                Spacer(Modifier.height(8.dp))
                OutlinedButton(
                    onClick = { state.testRule(ruleTestInput, snapshot?.scope == "rule") },
                    enabled = ruleTestInput.isNotBlank(),
                    colors = xfOutlinedButtonColors(),
                    border = XfButtonBorder,
                    shape = RoundedCornerShape(10.dp),
                ) { Text("测试") }
                state.ruleTestResult?.let { result ->
                    Spacer(Modifier.height(8.dp))
                    Text(
                        result,
                        style = MaterialTheme.typography.bodySmall,
                        color = TextMain,
                    )
                }
            }
        }

        // ---------------------------------------------------------- 关于
        item {
            SectionCard {
                SectionTitle("关于")
                Spacer(Modifier.height(10.dp))
                InfoRow("程序版本", snapshot?.version?.ifEmpty { "0.8.0" } ?: "0.8.0")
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
                SectionTitle("最近日志")
                Spacer(Modifier.height(8.dp))
                val logs = snapshot?.logs.orEmpty().takeLast(30).reversed()
                if (logs.isEmpty()) {
                    Hint("暂时没有日志；连接、测速、切换节点都会留下记录")
                } else {
                    logs.forEach { row ->
                        Text(
                            text = "${logClock(row.time)} ${row.line}",
                            style = MaterialTheme.typography.labelSmall,
                            color = when (row.level) {
                                "error" -> Danger
                                "switch" -> Primary
                                else -> TextMuted
                            },
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(vertical = 2.dp),
                        )
                    }
                }
            }
        }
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
