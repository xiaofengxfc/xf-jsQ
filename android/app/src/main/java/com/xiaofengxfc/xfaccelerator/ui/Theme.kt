package com.xiaofengxfc.xfaccelerator.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// 配色与电脑端同一套：浅灰底、白卡片、一个蓝色主色，层级靠灰度区分。
val Bg = Color(0xFFF4F6FA)
val Surface = Color(0xFFFFFFFF)
val SurfaceSoft = Color(0xFFF7F9FC)
val Border = Color(0xFFE4E8F2)
val TextMain = Color(0xFF101828)
val TextMuted = Color(0xFF667085)
val TextFaint = Color(0xFF98A2B3)
val Primary = Color(0xFF2563EB)
val PrimaryDark = Color(0xFF1D4ED8)
val PrimarySoft = Color(0xFFEAF1FF)
val Success = Color(0xFF12B76A)
val SuccessSoft = Color(0xFFE7F8EF)
val Warn = Color(0xFFF79009)
val WarnSoft = Color(0xFFFFF4E5)
val Danger = Color(0xFFF04438)
val DangerSoft = Color(0xFFFEECEA)

/// 首字母色块底色：和电脑端同一组，两端看到同一款游戏是同一个颜色。
private val tileColors = listOf(
    Color(0xFF3B82F6),
    Color(0xFF8B5CF6),
    Color(0xFFEC4899),
    Color(0xFFF97316),
    Color(0xFF10B981),
    Color(0xFF0EA5E9),
    Color(0xFF6366F1),
    Color(0xFF84CC16),
)

fun tileColor(seed: String): Color {
    var hash = -2128831035
    for (byte in seed.toByteArray()) {
        hash = hash xor byte.toInt()
        hash *= 16777619
    }
    return tileColors[(hash and 0x7FFFFFFF) % tileColors.size]
}

fun latencyColor(value: Int?): Color = when {
    value == null -> TextFaint
    // 与电脑端、Rust 内核同一组阈值：100ms 以内算好，200ms 以内算中。
    value < 100 -> Success
    value < 200 -> Warn
    else -> Danger
}

private val appColorScheme = lightColorScheme(
    primary = Primary,
    onPrimary = Color.White,
    primaryContainer = PrimarySoft,
    onPrimaryContainer = PrimaryDark,
    secondary = Primary,
    background = Bg,
    onBackground = TextMain,
    surface = Surface,
    onSurface = TextMain,
    surfaceVariant = SurfaceSoft,
    onSurfaceVariant = TextMuted,
    outline = Border,
    error = Danger,
    onError = Color.White,
)

private val appTypography = Typography(
    headlineMedium = TextStyle(fontSize = 22.sp, fontWeight = FontWeight.SemiBold, color = TextMain),
    titleLarge = TextStyle(fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = TextMain),
    titleMedium = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.Medium, color = TextMain),
    bodyLarge = TextStyle(fontSize = 14.sp, color = TextMain),
    bodyMedium = TextStyle(fontSize = 13.sp, color = TextMain),
    bodySmall = TextStyle(fontSize = 12.sp, color = TextMuted),
    labelLarge = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.Medium),
    labelMedium = TextStyle(fontSize = 12.sp, color = TextMuted),
    labelSmall = TextStyle(fontSize = 11.sp, color = TextFaint),
)

private val appShapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(10.dp),
    medium = RoundedCornerShape(14.dp),
    large = RoundedCornerShape(18.dp),
    extraLarge = RoundedCornerShape(24.dp),
)

@Composable
fun XfTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = appColorScheme,
        typography = appTypography,
        shapes = appShapes,
        content = content,
    )
}
