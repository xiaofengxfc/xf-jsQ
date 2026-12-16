package com.xiaofengxfc.xfaccelerator.ui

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
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** 统一按钮配色：白底灰边深色字；危险操作只把文字标红。 */
@Composable
fun xfButtonColors(danger: Boolean = false) = ButtonDefaults.buttonColors(
    containerColor = Surface,
    contentColor = if (danger) Danger else TextMain,
    disabledContainerColor = SurfaceSoft,
    disabledContentColor = TextFaint,
)

@Composable
fun xfOutlinedButtonColors(danger: Boolean = false) = ButtonDefaults.outlinedButtonColors(
    containerColor = Surface,
    contentColor = if (danger) Danger else TextMain,
    disabledContainerColor = SurfaceSoft,
    disabledContentColor = TextFaint,
)

val XfButtonBorder = BorderStroke(1.dp, Border)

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

/**
 * 统一输入框：12dp 圆角、浅灰描边、主色聚焦；标签常驻，值填上后仍看得出这一栏是什么。
 * 规则这类结构化文本用等宽字体，和界面其他单行输入框区分开。
 */
@Composable
fun XfTextField(
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    label: String? = null,
    suffix: String? = null,
    singleLine: Boolean = true,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else 8,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    monospace: Boolean = false,
) {
    val textStyle = MaterialTheme.typography.bodyMedium.let {
        if (monospace) it.copy(fontFamily = FontFamily.Monospace) else it
    }
    OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier.fillMaxWidth(),
        textStyle = textStyle,
        label = label?.let { { Text(it) } },
        placeholder = if (placeholder.isEmpty()) {
            null
        } else {
            { Text(placeholder, style = textStyle, color = TextFaint) }
        },
        suffix = suffix?.let { { Text(it, color = TextMuted) } },
        singleLine = singleLine,
        minLines = if (singleLine) 1 else minLines,
        maxLines = if (singleLine) 1 else maxLines,
        keyboardOptions = keyboardOptions,
        shape = RoundedCornerShape(12.dp),
        colors = OutlinedTextFieldDefaults.colors(
            focusedBorderColor = Primary,
            unfocusedBorderColor = Border,
            disabledBorderColor = Border,
            focusedContainerColor = Surface,
            unfocusedContainerColor = Surface,
            cursorColor = Primary,
            focusedLabelColor = PrimaryDark,
            unfocusedLabelColor = TextMuted,
        ),
    )
}

/** 带开关的设置行：标题与说明靠左、开关固定靠右，说明换行时不挤动开关。 */
@Composable
fun SettingSwitchRow(
    title: String,
    hint: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = TextMain,
                fontWeight = FontWeight.SemiBold,
            )
            Hint(hint)
        }
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color.White,
                checkedTrackColor = Primary,
                checkedBorderColor = Primary,
                uncheckedThumbColor = Color.White,
                uncheckedTrackColor = Color(0xFFD3DBE7),
                uncheckedBorderColor = Color(0xFFB8C4D6),
            ),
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
                .navigationBarsPadding()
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