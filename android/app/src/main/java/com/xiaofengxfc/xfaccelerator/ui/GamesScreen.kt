package com.xiaofengxfc.xfaccelerator.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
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
fun GamesScreen(state: XfUiState) {
    var query by remember { mutableStateOf("") }
    var selectedId by remember { mutableStateOf<String?>(null) }
    var regionId by remember(selectedId) { mutableStateOf<String?>(null) }

    val installed = state.games.filter { it.installed }
    val selected = installed.firstOrNull { it.id == selectedId } ?: installed.firstOrNull()
    val keyword = query.trim().lowercase()
    val filtered = installed.filter {
        keyword.isEmpty() || it.name.lowercase().contains(keyword) || it.category.lowercase().contains(keyword)
    }
    val snapshot = state.snapshot
    // 区服默认值：上次给这款游戏选的那个（并且还在它的区服列表里），否则用第一个。
    // 以前这里直接取 firstOrNull()，导致记住的区服永远读不出来，还会在点「只加速这款」
    // 时把第一个区服重新写回去——用户上次选的亚服就这么被国服顶掉了。
    val rememberedRegion = snapshot?.gameRegion.orEmpty()
    val defaultRegion = selected?.let { game ->
        game.regions.firstOrNull { it.id == rememberedRegion }?.id ?: game.regions.firstOrNull()?.id
    }
    val acceleratingThis = snapshot?.connected == true &&
        snapshot.scopeGlobal.not() &&
        selected != null &&
        snapshot.selected != null

    LazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column {
                Text("游戏", style = MaterialTheme.typography.headlineMedium)
                Spacer(Modifier.height(4.dp))
                Hint(
                    if (state.gamesLoading) "正在识别本机已安装的游戏…"
                    else "只列出本机已安装的游戏，选中后可单独加速",
                )
            }
        }

        item {
            SectionCard(padding = 14.dp) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text("搜索游戏") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

        if (selected != null) {
            item {
                SectionCard {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        GameIcon(selected, 52.dp)
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text(
                                selected.name,
                                style = MaterialTheme.typography.titleLarge,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Spacer(Modifier.height(4.dp))
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                Pill(selected.category, TextMuted, SurfaceSoft)
                                Pill("已安装", Success, SuccessSoft)
                            }
                        }
                    }

                    if (selected.regions.isNotEmpty()) {
                        Spacer(Modifier.height(14.dp))
                        SectionTitle("区服")
                        Spacer(Modifier.height(8.dp))
                        val activeRegion = regionId ?: defaultRegion
                        // 一行两个：区服名都不短，三个挤一行会截断得看不出区别。
                        selected.regions.chunked(2).forEach { pair ->
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                pair.forEach { region ->
                                    RegionChip(
                                        name = region.name,
                                        active = region.id == activeRegion,
                                        modifier = Modifier.weight(1f),
                                        onClick = { regionId = region.id },
                                    )
                                }
                                if (pair.size == 1) {
                                    Box(Modifier.weight(1f))
                                }
                            }
                            Spacer(Modifier.height(8.dp))
                        }
                    }

                    Spacer(Modifier.height(16.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        val busy = state.busyLabel != null || snapshot?.busy != null
                        if (acceleratingThis) {
                            Button(
                                onClick = { state.disconnect() },
                                enabled = !busy,
                                colors = ButtonDefaults.buttonColors(containerColor = Danger),
                                shape = RoundedCornerShape(12.dp),
                                modifier = Modifier.weight(1f),
                            ) { Text("停止加速") }
                        } else {
                            Button(
                                onClick = {
                                    state.connect("game", selected.id, regionId ?: defaultRegion)
                                },
                                enabled = !busy && !snapshot?.nodes.isNullOrEmpty(),
                                shape = RoundedCornerShape(12.dp),
                                modifier = Modifier.weight(1f),
                            ) { Text(if (busy) "请稍候…" else "只加速这款") }
                        }
                        OutlinedButton(
                            onClick = { state.launchGame(selected.id) },
                            shape = RoundedCornerShape(12.dp),
                        ) { Text("打开游戏") }
                    }
                }
            }
        }

        item {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                SectionTitle("本机已安装 ${installed.size} 款")
                Spacer(Modifier.weight(1f))
                Text(
                    "刷新",
                    style = MaterialTheme.typography.labelMedium,
                    color = Primary,
                    modifier = Modifier
                        .clickable {
                            com.xiaofengxfc.xfaccelerator.GameLibrary.invalidate()
                            state.refreshGames(force = true)
                        }
                        .padding(8.dp),
                )
            }
        }

        items(filtered, key = { it.id }) { game ->
            SectionCard(padding = 12.dp) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    GameIcon(game, 40.dp)
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            game.name,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.height(2.dp))
                        Text(game.category, style = MaterialTheme.typography.labelSmall)
                    }
                    val isSelected = game.id == selected?.id
                    Surface(
                        modifier = Modifier.clickable { selectedId = game.id },
                        color = if (isSelected) PrimarySoft else SurfaceSoft,
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, if (isSelected) Primary else Border),
                    ) {
                        Text(
                            if (isSelected) "已选择" else "选择",
                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                            style = MaterialTheme.typography.labelMedium,
                            color = if (isSelected) PrimaryDark else TextMuted,
                        )
                    }
                }
            }
        }

        if (filtered.isEmpty()) {
            item { EmptyState("没有匹配的游戏", "换个关键词，或点「刷新」重新扫描") }
        }

        item {
            Box(Modifier.height(8.dp))
        }
    }
}

@Composable
private fun RegionChip(
    name: String,
    active: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    Surface(
        modifier = modifier.clickable { onClick() },
        color = if (active) PrimarySoft else SurfaceSoft,
        shape = RoundedCornerShape(10.dp),
        border = BorderStroke(1.dp, if (active) Primary else Border),
    ) {
        Text(
            name,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 7.dp),
            style = MaterialTheme.typography.labelMedium,
            color = if (active) PrimaryDark else TextMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
