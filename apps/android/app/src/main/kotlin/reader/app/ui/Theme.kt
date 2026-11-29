package reader.app.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import reader.app.R

/**
 * The desktop's look (rune-theme-opencode's v2 tokens) over Material 3: flat surfaces with hairline
 * borders, small radii, Inter. Material components keep their structure and behaviour; only colour,
 * type and shape change.
 */
@Immutable
data class Tokens(
    val bgBase: Color,
    val bgDeep: Color,
    val layer01: Color,
    val layer02: Color,
    val layer03: Color,
    val text: Color,
    val textMuted: Color,
    val textFaint: Color,
    val icon: Color,
    val border: Color,
    val borderMuted: Color,
    val borderStrong: Color,
    val accent: Color,
    val textAccent: Color,
    val danger: Color,
    val dangerBg: Color,
    /** Around the pages. */
    val surround: Color,
    val hit: Color,
    val currentHit: Color,
    val selection: Color,
)

val LightTokens = Tokens(
    bgBase = Color(0xFFFFFFFF), bgDeep = Color(0xFFFAFAFA), layer01 = Color(0xFFFAFAFA), layer02 = Color(0xFFF2F2F2), layer03 = Color(0xFFEEEEEE),
    text = Color(0xFF161616), textMuted = Color(0xFF5C5C5C), textFaint = Color(0xFF808080), icon = Color(0xFF3A3A3A),
    border = Color(0x1A000000), borderMuted = Color(0x14000000), borderStrong = Color(0x33000000),
    accent = Color(0xFF3B5CF6), textAccent = Color(0xFF3B5CF6), danger = Color(0xFFB82D35), dangerBg = Color(0xFFFCECEB),
    surround = Color(0xFFF2F2F2), hit = Color(0x66FFB224), currentHit = Color(0xCCFF8B3D), selection = Color(0x403B5CF6),
)

val DarkTokens = Tokens(
    bgBase = Color(0xFF161616), bgDeep = Color(0xFF080808), layer01 = Color(0xFF242424), layer02 = Color(0xFF2E2E2E), layer03 = Color(0xFF3A3A3A),
    text = Color(0xFFFAFAFA), textMuted = Color(0xFFAEAEAE), textFaint = Color(0xFF808080), icon = Color(0xFFDBDBDB),
    border = Color(0x1AFFFFFF), borderMuted = Color(0x14FFFFFF), borderStrong = Color(0x33FFFFFF),
    accent = Color(0xFF3B5CF6), textAccent = Color(0xFFA2BCFF), danger = Color(0xFFF17471), dangerBg = Color(0xFF461516),
    surround = Color(0xFF080808), hit = Color(0x66FFB224), currentHit = Color(0xCCFF8B3D), selection = Color(0x403B5CF6),
)

val LocalTokens = staticCompositionLocalOf { LightTokens }

private fun inter(weight: Int) = Font(R.font.inter, FontWeight(weight), variationSettings = FontVariation.Settings(FontVariation.weight(weight)))

/** Inter at the theme's weights (regular 400, medium 500, bold 670). */
val Inter = FontFamily(inter(400), inter(500), inter(670))

/** The theme's sizes on a phone: meaning-carrying text is 14 sp or more; lines 20 sp as on the desktop. */
private val typography = typography()

private fun typography(): Typography {
    fun s(size: Int, line: Int, weight: Int, tracking: Double = 0.0) =
        TextStyle(fontFamily = Inter, fontSize = size.sp, lineHeight = line.sp, fontWeight = FontWeight(weight), letterSpacing = tracking.sp)
    return Typography(
        titleLarge = s(20, 28, 500, -0.32),
        titleMedium = s(16, 22, 500, -0.16),
        titleSmall = s(14, 20, 500),
        bodyLarge = s(16, 22, 400),
        bodyMedium = s(14, 20, 400),
        bodySmall = s(14, 20, 400),
        labelLarge = s(14, 20, 500),
        labelMedium = s(14, 20, 500),
        labelSmall = s(13, 16, 500),
    )
}

/** The theme's radii: 4 for controls, 6 for fields and cards, 8 for menus, 10 for sheets and dialogs. */
private val shapes = Shapes(
    extraSmall = RoundedCornerShape(4.dp),
    small = RoundedCornerShape(6.dp),
    medium = RoundedCornerShape(8.dp),
    large = RoundedCornerShape(10.dp),
    extraLarge = RoundedCornerShape(10.dp),
)

@Composable
fun ReaderTheme(content: @Composable () -> Unit) {
    val t = if (isSystemInDarkTheme()) DarkTokens else LightTokens
    MaterialTheme(colorScheme = if (t === DarkTokens) darkScheme else lightScheme, typography = typography, shapes = shapes) {
        CompositionLocalProvider(LocalTokens provides t, content = content)
    }
}

// Made once, not on each recomposition of the theme.
private val lightScheme = scheme(LightTokens, lightColorScheme())
private val darkScheme = scheme(DarkTokens, darkColorScheme())

/** Every tonal surface is the same flat layer: elevation shows as a border, never a tint. */
private fun scheme(t: Tokens, base: ColorScheme) =
    base.copy(
        primary = t.accent, onPrimary = Color.White, primaryContainer = t.layer02, onPrimaryContainer = t.text,
        secondary = t.textMuted, onSecondary = t.bgBase, secondaryContainer = t.layer03, onSecondaryContainer = t.text,
        background = t.bgBase, onBackground = t.text, surface = t.bgBase, onSurface = t.text, surfaceVariant = t.layer02, onSurfaceVariant = t.textMuted,
        surfaceContainerLowest = t.bgBase, surfaceContainerLow = t.bgBase, surfaceContainer = t.bgBase, surfaceContainerHigh = t.bgBase, surfaceContainerHighest = t.layer02,
        surfaceTint = Color.Transparent, outline = t.borderStrong, outlineVariant = t.border, error = t.danger, onError = Color.White, errorContainer = t.dangerBg,
    )
