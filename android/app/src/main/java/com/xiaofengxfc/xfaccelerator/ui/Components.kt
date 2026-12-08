package com.xiaofengxfc.xfaccelerator.ui

import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.Image

@Composable
fun SectionCard(
    modifier: Modifier = Modifier,
    padding: Dp = 16.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = Surface,
        shape = RoundedCornerShape(18.dp),
        border = BorderStroke(1.dp, Border),
    ) {
        Column(Modifier.padding(padding), content = content)
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text = text,
        modifier = modifier,
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.SemiBold,
    )
}

@Composable
fun Hint(text: String, modifier: Modifier = Modifier, color: Color = TextMuted) {
    Text(
        text = text,
        modifier = modifier,
        style = MaterialTheme.typography.bodySmall,
        color = color,
    )
}

@Composable
fun Pill(text: String, fg: Color, bg: Color, modifier: Modifier = Modifier) {
    Surface(color = bg, shape = RoundedCornerShape(999.dp), modifier = modifier) {
        Text(
            text = text,
            modifier = Modifier.padding(horizontal = 9.dp, vertical = 3.dp),
            style = MaterialTheme.typography.labelSmall,
            color = fg,
            maxLines = 1,
        )
    }
}

@Composable
fun StatusPill(connected: Boolean, connecting: Boolean = false, modifier: Modifier = Modifier) {
    val text = when {
        connected -> "代理中"
        connecting -> "连接中"
        else -> "未代理"
    }
    val fg = when {
        connected -> Success
        connecting -> Warn
        else -> TextMuted
    }
    val bg = when {
        connected -> SuccessSoft
        connecting -> WarnSoft
        else -> Color(0xFFF0F2F7)
    }
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(999.dp))
            .background(bg)
            .padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            Modifier
                .size(6.dp)
                .clip(RoundedCornerShape(999.dp))
                .background(fg),
        )
        Text(text, style = MaterialTheme.typography.labelSmall, color = fg)
    }
}

/// 首字母色块：没有图标时用它，保证列表整齐。
@Composable
fun LetterTile(name: String, short: String, size: Dp = 40.dp, modifier: Modifier = Modifier) {
    val letter = short.ifBlank { name.take(1) }.uppercase().take(2)
    Box(
        modifier
            .size(size)
            .clip(RoundedCornerShape(size * 0.3f))
            .background(tileColor(name)),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = letter,
            color = Color.White,
            fontSize = (size.value * 0.36f).sp,
            fontWeight = FontWeight.SemiBold,
        )
    }
}

private val iconCache = HashMap<String, ImageBitmap?>()

private fun decodeIcon(data: String?): ImageBitmap? {
    if (data.isNullOrEmpty()) return null
    iconCache[data]?.let { return it }
    val payload = data.substringAfter("base64,", "")
    if (payload.isEmpty()) return null
    val image = runCatching {
        val bytes = Base64.decode(payload, Base64.DEFAULT)
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
    }.getOrNull()
    iconCache[data] = image
    return image
}

@Composable
fun GameIcon(game: GameItem, size: Dp = 40.dp, modifier: Modifier = Modifier) {
    val image = remember(game.id, game.icon) { decodeIcon(game.icon) }
    if (image != null) {
        Image(
            bitmap = image,
            contentDescription = null,
            contentScale = ContentScale.Crop,
            modifier = modifier
                .size(size)
                .clip(RoundedCornerShape(size * 0.3f)),
        )
    } else {
        LetterTile(game.name, game.short, size, modifier)
    }
}

@Composable
fun StatBlock(value: String, label: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(value, style = MaterialTheme.typography.titleLarge, color = TextMain)
        Text(label, style = MaterialTheme.typography.labelSmall, color = TextMuted)
    }
}

@Composable
fun EmptyState(title: String, detail: String = "", modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(vertical = 20.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(title, style = MaterialTheme.typography.bodyMedium, color = TextMuted)
        if (detail.isNotEmpty()) {
            Text(detail, style = MaterialTheme.typography.bodySmall, color = TextFaint)
        }
    }
}

data class NavEntry(val key: String, val label: String)

/// 底栏：四项等宽，选中项是浅蓝胶囊 + 主色图标与文字。
///
/// 图标用 Canvas 画：项目没有引入 material-icons 依赖，画几个简单几何形状
/// 反而比多一个图标包更轻，也更容易和这套线条风格统一。
@Composable
fun BottomNav(
    entries: List<NavEntry>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = Surface,
        border = BorderStroke(1.dp, Border),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 10.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            for (entry in entries) {
                val active = entry.key == selected
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(14.dp))
                        .background(if (active) PrimarySoft else Color.Transparent)
                        .clickable { onSelect(entry.key) }
                        .padding(vertical = 7.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(3.dp),
                ) {
                    NavIcon(
                        key = entry.key,
                        tint = if (active) PrimaryDark else TextMuted,
                    )
                    Text(
                        entry.label,
                        style = MaterialTheme.typography.labelSmall,
                        color = if (active) PrimaryDark else TextMuted,
                        fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                    )
                }
            }
        }
    }
}

@Composable
private fun NavIcon(key: String, tint: Color) {
    androidx.compose.foundation.Canvas(Modifier.size(21.dp)) {
        val w = size.width
        val h = size.height
        val stroke = androidx.compose.ui.graphics.drawscope.Stroke(
            width = w * 0.09f,
            cap = androidx.compose.ui.graphics.StrokeCap.Round,
            join = androidx.compose.ui.graphics.StrokeJoin.Round,
        )
        when (key) {
            // 代理：外圈 + 中间的闪电。
            "home" -> {
                drawCircle(color = tint, radius = w * 0.43f, style = stroke)
                val bolt = androidx.compose.ui.graphics.Path().apply {
                    moveTo(w * 0.56f, h * 0.24f)
                    lineTo(w * 0.35f, h * 0.55f)
                    lineTo(w * 0.5f, h * 0.55f)
                    lineTo(w * 0.44f, h * 0.78f)
                    lineTo(w * 0.66f, h * 0.45f)
                    lineTo(w * 0.5f, h * 0.45f)
                    close()
                }
                drawPath(bolt, tint)
            }
            // 游戏：手柄轮廓 + 两个摇杆位。
            "games" -> {
                drawRoundRect(
                    color = tint,
                    topLeft = androidx.compose.ui.geometry.Offset(w * 0.08f, h * 0.28f),
                    size = androidx.compose.ui.geometry.Size(w * 0.84f, h * 0.44f),
                    cornerRadius = androidx.compose.ui.geometry.CornerRadius(w * 0.18f),
                    style = stroke,
                )
                drawCircle(tint, radius = w * 0.06f, center = androidx.compose.ui.geometry.Offset(w * 0.33f, h * 0.5f))
                drawCircle(tint, radius = w * 0.06f, center = androidx.compose.ui.geometry.Offset(w * 0.67f, h * 0.5f))
                drawLine(tint, androidx.compose.ui.geometry.Offset(w * 0.22f, h * 0.82f), androidx.compose.ui.geometry.Offset(w * 0.78f, h * 0.82f), strokeWidth = w * 0.08f, cap = androidx.compose.ui.graphics.StrokeCap.Round)
            }
            // 节点：三层服务器格。
            "nodes" -> {
                for (index in 0..2) {
                    val top = h * (0.22f + index * 0.27f)
                    drawRoundRect(
                        color = tint,
                        topLeft = androidx.compose.ui.geometry.Offset(w * 0.12f, top),
                        size = androidx.compose.ui.geometry.Size(w * 0.76f, h * 0.17f),
                        cornerRadius = androidx.compose.ui.geometry.CornerRadius(w * 0.06f),
                        style = stroke,
                    )
                    drawCircle(tint, radius = w * 0.035f, center = androidx.compose.ui.geometry.Offset(w * 0.27f, top + h * 0.085f))
                }
            }
            // 设置：两条带滑块的横线。
            else -> {
                val lineY1 = h * 0.35f
                val lineY2 = h * 0.66f
                drawLine(tint, androidx.compose.ui.geometry.Offset(w * 0.14f, lineY1), androidx.compose.ui.geometry.Offset(w * 0.86f, lineY1), strokeWidth = w * 0.08f, cap = androidx.compose.ui.graphics.StrokeCap.Round)
                drawLine(tint, androidx.compose.ui.geometry.Offset(w * 0.14f, lineY2), androidx.compose.ui.geometry.Offset(w * 0.86f, lineY2), strokeWidth = w * 0.08f, cap = androidx.compose.ui.graphics.StrokeCap.Round)
                drawCircle(tint, radius = w * 0.1f, center = androidx.compose.ui.geometry.Offset(w * 0.66f, lineY1))
                drawCircle(tint, radius = w * 0.1f, center = androidx.compose.ui.geometry.Offset(w * 0.37f, lineY2))
            }
        }
    }
}