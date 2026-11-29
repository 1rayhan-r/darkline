package reader.app

import android.view.HapticFeedbackConstants
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import reader.app.ui.DarkTokens
import reader.app.ui.LocalTokens
import reader.app.ui.rememberOpenSheet

// The camera scanner (the approved mockups, 2026-11-29): the preview is the screen, with a page
// outline, one line of guidance, a shutter that always takes a page, the pages so far and a way
// out that keeps them. Its review is a sheet over the camera (which stays warm under it); a page's
// corners are moved full screen. Everything appears complete on the frame it's asked for.

/** The camera's surfaces are dark whatever the system's appearance, as a camera is. */
@Composable
internal fun CameraDark(content: @Composable () -> Unit) {
    val t = DarkTokens
    val scheme = darkColorScheme(primary = t.accent, onPrimary = Color.White, surface = Color.Black, onSurface = Color.White, background = Color.Black)
    MaterialTheme(colorScheme = scheme, typography = MaterialTheme.typography, shapes = MaterialTheme.shapes) {
        CompositionLocalProvider(LocalTokens provides t, content = content)
    }
}

/** The camera's state for the screen: what can be done with it ([camera] null until it's allowed). */
internal class CameraUi(val camera: ScanCamera?, val allowed: Boolean, val failed: Boolean, val onSettings: () -> Unit)

@Composable
internal fun CameraScreen(model: ScanModel, ui: CameraUi, title: String, onClose: () -> Unit, onTake: () -> Unit, onReview: () -> Unit) {
    val pages by model.pages.collectAsStateWithLifecycle()
    val thumbs by model.thumbs.collectAsStateWithLifecycle()
    val seen by model.seen.collectAsStateWithLifecycle()
    var auto by remember { mutableStateOf(true) }
    var torch by remember { mutableStateOf(false) }
    val view = LocalView.current

    // Auto capture: once the page is found and held steady, the ring closes round the shutter, then
    // it takes the page; then not again until the page has left the frame (the next one comes in).
    val locked = ui.allowed && seen.quad != null && seen.steady && !seen.small
    var armed by remember { mutableStateOf(true) }
    val ring = remember { Animatable(0f) }
    LaunchedEffect(seen.quad == null) { if (seen.quad == null) armed = true }
    LaunchedEffect(locked) { if (locked) view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK) }
    LaunchedEffect(locked && auto && armed) {
        ring.snapTo(0f)
        if (!(locked && auto && armed)) return@LaunchedEffect
        ring.animateTo(1f, tween(AUTO_MS, easing = LinearEasing))
        armed = false
        onTake()
        ring.snapTo(0f)
    }

    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
        val wide = maxWidth > maxHeight
        // The frame as it's upright: 3:4 held upright, 4:3 on its side (the detector's frame, no crop).
        val aspect = if (wide) 4f / 3f else 3f / 4f
        val preview: @Composable (Modifier) -> Unit = { m -> Preview(ui, seen, guidance(seen, ui), aspect, m) }
        val stack: @Composable () -> Unit = { PageStack(pages, thumbs, onReview) }
        val shutter: @Composable () -> Unit = { Shutter(if (auto) ring.value else null, onTake) }
        val chip: @Composable () -> Unit = { AutoChip(auto) { auto = it } }
        val bar: @Composable () -> Unit = {
            TopBar(title, onClose, torch.takeIf { ui.camera?.hasTorch == true }) {
                torch = it
                ui.camera?.torch(it)
            }
        }
        if (wide) {
            Row(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
                Column(Modifier.weight(1f).fillMaxHeight()) {
                    bar()
                    Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) { preview(Modifier.fillMaxHeight()) }
                }
                Column(Modifier.width(140.dp).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(40.dp, Alignment.CenterVertically), horizontalAlignment = Alignment.CenterHorizontally) {
                    chip()
                    shutter()
                    stack()
                }
            }
        } else {
            Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
                bar()
                preview(Modifier.fillMaxWidth())
                Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.width(96.dp)) { stack() }
                        Spacer(Modifier.weight(1f))
                        shutter()
                        Spacer(Modifier.weight(1f))
                        Box(Modifier.width(96.dp), contentAlignment = Alignment.CenterEnd) { chip() }
                    }
                }
            }
        }
    }
}

/** One line of guidance, one state at a time, each shown at least [GUIDANCE_MS] (no flicker between them). */
@Composable
private fun guidance(seen: Seen, ui: CameraUi): String? {
    val wanted = when {
        !ui.allowed || ui.failed -> null
        seen.dark -> R.string.too_dark
        seen.quad == null -> R.string.line_up_page
        seen.small -> R.string.move_closer
        seen.steady -> R.string.page_found
        else -> R.string.hold_steady
    }
    var shown by remember { mutableStateOf(wanted) }
    var since by remember { mutableLongStateOf(0L) }
    LaunchedEffect(wanted) {
        if (wanted == shown) return@LaunchedEffect
        delay((GUIDANCE_MS - (System.currentTimeMillis() - since)).coerceAtLeast(0))
        shown = wanted
        since = System.currentTimeMillis()
    }
    return shown?.let { stringResource(it) }
}

@Composable
private fun TopBar(title: String, onClose: () -> Unit, torch: Boolean?, onTorch: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        RoundIcon(R.drawable.ic_close, stringResource(R.string.close), onClose)
        Text(title, Modifier.weight(1f).padding(horizontal = 8.dp), color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        if (torch != null) RoundIcon(if (torch) R.drawable.ic_flash_on else R.drawable.ic_flash_off, stringResource(R.string.torch)) { onTorch(!torch) }
        else Spacer(Modifier.size(48.dp))
    }
}

@Composable
internal fun RoundIcon(icon: Int, label: String, onClick: () -> Unit) {
    FilledIconButton(onClick = onClick, modifier = Modifier.size(48.dp), colors = IconButtonDefaults.filledIconButtonColors(containerColor = Color(0x33FFFFFF), contentColor = Color.White)) {
        Icon(painterResource(icon), label, Modifier.size(22.dp))
    }
}

/** The preview at the frame's own shape, the page's outline over it (moving at the display's rate), and the guidance. */
@Composable
private fun Preview(ui: CameraUi, seen: Seen, guidance: String?, aspect: Float, modifier: Modifier) {
    val t = LocalTokens.current
    Box(modifier.aspectRatio(aspect)) {
        val cam = ui.camera
        when {
            cam != null && ui.allowed && !ui.failed -> {
                AndroidView({ cam.view }, Modifier.fillMaxSize())
                Outline(seen, t.accent)
            }
            !ui.allowed -> Blocked(stringResource(R.string.camera_off), stringResource(R.string.open_settings), ui.onSettings)
            else -> Blocked(stringResource(R.string.camera_failed), null) {}
        }
        if (guidance != null) {
            Surface(
                Modifier.align(Alignment.BottomCenter).padding(bottom = 20.dp).semantics { liveRegion = LiveRegionMode.Polite },
                shape = RoundedCornerShape(50), color = Color(0xCC161616), contentColor = Color.White,
            ) {
                Text(guidance, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.labelLarge)
            }
        }
    }
}

/** The camera can't be shown: why, in the preview's place, and the one thing to do about it. */
@Composable
private fun Blocked(why: String, action: String?, onAction: () -> Unit) {
    Column(Modifier.fillMaxSize().background(Color(0xFF111111)).padding(24.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
        Text(why, color = Color.White, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
        if (action != null) {
            Spacer(Modifier.height(16.dp))
            Button(onClick = onAction, shape = MaterialTheme.shapes.small, colors = ButtonDefaults.buttonColors(containerColor = Color.White, contentColor = Color.Black), modifier = Modifier.heightIn(min = 48.dp)) { Text(action) }
        }
    }
}

/**
 * The page's outline: the detector's quad, eased toward each new one every frame (detections
 * come slower than the display), filled lightly with the rest dimmed; dashed and plain while the
 * page is too small; its corners marked once it's held steady. Hidden from a screen reader.
 */
@Composable
private fun Outline(seen: Seen, accent: Color) {
    val shown = remember { FloatArray(8) }
    var has by remember { mutableStateOf(false) }
    var tick by remember { mutableLongStateOf(0L) }
    val target = seen.quad
    LaunchedEffect(target) {
        if (target == null) {
            has = false
            return@LaunchedEffect
        }
        if (!has) {
            target.copyInto(shown)
            has = true
        }
        // A fifth of the way each frame: there in about 150 ms, no overshoot.
        repeat(20) {
            withFrameNanos { now ->
                for (i in 0 until 8) shown[i] += (target[i] - shown[i]) * 0.2f
                tick = now
            }
        }
    }
    if (!has) return
    val small = seen.small
    val locked = seen.steady && !small
    Canvas(Modifier.fillMaxSize()) {
        if (tick < 0) return@Canvas // read: each eased frame redraws the outline (and only it)
        val p = List(4) { Offset(shown[it * 2] * size.width, shown[it * 2 + 1] * size.height) }
        val path = Path().apply { moveTo(p[0].x, p[0].y); p.drop(1).forEach { lineTo(it.x, it.y) }; close() }
        if (!small) {
            drawPath(Path().apply { fillType = PathFillType.EvenOdd; addRect(Rect(Offset.Zero, size)); addPath(path) }, Color.Black.copy(alpha = 0.28f))
            drawPath(path, accent.copy(alpha = 0.10f))
        }
        val dash = if (small) PathEffect.dashPathEffect(floatArrayOf(10.dp.toPx(), 8.dp.toPx())) else null
        drawPath(path, if (small) Color.White.copy(alpha = 0.85f) else accent, style = Stroke(3.dp.toPx(), pathEffect = dash))
        if (locked) p.forEach {
            drawCircle(Color.White, 6.dp.toPx(), it)
            drawCircle(accent, 6.dp.toPx(), it, style = Stroke(3.dp.toPx()))
        }
    }
}

/** The shutter: always takes a page. With Auto on, [ring] (0..1) closes round it as the page is held steady. */
@Composable
private fun Shutter(ring: Float?, onTake: () -> Unit) {
    val accent = LocalTokens.current.accent
    val label = stringResource(R.string.capture_page)
    Box(Modifier.size(88.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onTake).semantics { contentDescription = label }) {
        Canvas(Modifier.fillMaxSize()) {
            drawCircle(Color.White, 36.dp.toPx(), style = Stroke(4.dp.toPx()))
            drawCircle(Color.White, 31.dp.toPx())
            if (ring != null && ring > 0f) {
                val r = 42.dp.toPx()
                drawArc(accent, -90f, 360f * ring, false, Offset(center.x - r, center.y - r), Size(2 * r, 2 * r), style = Stroke(4.dp.toPx(), cap = StrokeCap.Round))
            }
        }
    }
}

@Composable
private fun AutoChip(on: Boolean, onChange: (Boolean) -> Unit) {
    val label = stringResource(R.string.auto_capture)
    FilterChip(
        selected = on, onClick = { onChange(!on) }, label = { Text(stringResource(R.string.auto)) },
        modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = label },
        colors = FilterChipDefaults.filterChipColors(containerColor = Color.Transparent, labelColor = Color.White, selectedContainerColor = Color(0x33FFFFFF), selectedLabelColor = Color.White),
        border = FilterChipDefaults.filterChipBorder(enabled = true, selected = on, borderColor = Color(0x66FFFFFF), selectedBorderColor = Color(0x66FFFFFF)),
    )
}

/** The newest pages, fanned, and how many: a tap opens the review. Nothing until the first page. */
@Composable
private fun PageStack(pages: List<ScanPage>, thumbs: Map<ScanPage, ImageBitmap>, onReview: () -> Unit) {
    if (pages.isEmpty()) {
        Spacer(Modifier.size(60.dp, 70.dp))
        return
    }
    val label = pluralStringResource(R.plurals.pages_captured, pages.size, pages.size)
    Column(Modifier.clickable(role = Role.Button, onClick = onReview).padding(4.dp).semantics(mergeDescendants = true) { contentDescription = label }, horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(60.dp, 70.dp), contentAlignment = Alignment.Center) {
            val last = pages.takeLast(3)
            for (k in last.indices.reversed()) {
                val p = last[last.size - 1 - k]
                Box(Modifier.size(44.dp, 62.dp).offset(x = (-4 * k).dp).rotate(-5f * k).background(Color.White).border(1.dp, Color(0x33000000))) {
                    thumbs[p]?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
                }
            }
        }
        Text(pluralStringResource(R.plurals.page_count, pages.size, pages.size), color = Color.White, style = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum"))
    }
}

/** How long a guidance line stays before the next replaces it. */
private const val GUIDANCE_MS = 700L

/** How long the page is held steady, the ring closing, before Auto takes it. */
private const val AUTO_MS = 600
