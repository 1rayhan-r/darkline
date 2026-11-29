package reader.app

import android.text.format.Formatter
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlin.math.hypot
import kotlin.math.roundToInt
import reader.app.ui.LocalTokens
import reader.app.ui.mainButtonColors
import reader.app.ui.rememberOpenSheet

/**
 * The review, a sheet over the camera: the pages in order (a tap picks one), the picked page large
 * (a tap moves its corners), what can be done to it, its colour mode with the size each mode makes
 * of it, and the one thing the scan is for, named for what it does.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReviewSheet(model: ScanModel, primary: String, error: String?, saving: Boolean, onKeepScanning: () -> Unit, onCrop: (Int) -> Unit, onRetake: (Int) -> Unit, onPrimary: () -> Unit, onDismiss: () -> Unit) {
    val t = LocalTokens.current
    val c = LocalContext.current
    val pages by model.pages.collectAsStateWithLifecycle()
    val thumbs by model.thumbs.collectAsStateWithLifecycle()
    val sizes by model.sizes.collectAsStateWithLifecycle()
    var selected by remember { mutableIntStateOf(pages.lastIndex.coerceAtLeast(0)) }
    if (selected > pages.lastIndex) selected = pages.lastIndex.coerceAtLeast(0)
    val page = pages.getOrNull(selected) ?: return
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberOpenSheet(), containerColor = t.bgBase, shape = RoundedCornerShape(topStart = 10.dp, topEnd = 10.dp)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).windowInsetsPadding(WindowInsets.navigationBars), horizontalAlignment = Alignment.CenterHorizontally) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(pluralStringResource(R.plurals.page_count, pages.size, pages.size), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, color = t.text)
                TextButton(onClick = onKeepScanning, modifier = Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.keep_scanning), color = t.text) }
            }
            LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                itemsIndexed(pages) { i, p ->
                    val size = sizes[p]?.get(p.mode)?.let { Formatter.formatShortFileSize(c, it) }
                    val name = if (size != null) stringResource(R.string.scanned_page, i + 1, size) else stringResource(R.string.page, i + 1)
                    val on = i == selected
                    Column(Modifier.clickable(role = Role.Tab) { selected = i }.padding(4.dp).semantics(mergeDescendants = true) { contentDescription = name }, horizontalAlignment = Alignment.CenterHorizontally) {
                        Box(Modifier.size(60.dp, 84.dp).border(if (on) 3.dp else 1.dp, if (on) t.text else t.border, RoundedCornerShape(3.dp)).padding(if (on) 3.dp else 1.dp).background(Color.White)) {
                            thumbs[p]?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
                        }
                        Text((i + 1).toString(), style = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum"), color = if (on) t.text else t.textMuted, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal)
                    }
                }
            }
            Spacer(Modifier.height(12.dp))
            // One fixed area whatever the page's shape or state: the page fitted in it, swapped in place
            // when it's made anew (nothing moves, nothing blinks).
            Box(Modifier.fillMaxWidth().height(340.dp).clickable(role = Role.Button) { onCrop(selected) }, contentAlignment = Alignment.Center) {
                // The page's edge, drawn round the page as it's shown (white paper on a white sheet).
                thumbs[page]?.let { img ->
                    Image(img, stringResource(R.string.page, selected + 1), Modifier.aspectRatio(img.width.toFloat() / img.height).border(1.dp, t.border), contentScale = ContentScale.Fit)
                }
            }
            Spacer(Modifier.height(16.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Action(stringResource(R.string.crop), t.text, Modifier.weight(1f)) { onCrop(selected) }
                Action(stringResource(R.string.rotate), t.text, Modifier.weight(1f)) { model.change(selected, page.with(turn = (page.turn + 1) % 4)) }
                Action(stringResource(R.string.retake), t.text, Modifier.weight(1f)) { onRetake(selected) }
                Action(stringResource(R.string.delete), t.danger, Modifier.weight(1f)) { model.delete(selected) }
            }
            Spacer(Modifier.height(12.dp))
            Modes(page.mode, sizes[page]) { model.change(selected, page.with(mode = it)) }
            Spacer(Modifier.height(20.dp))
            Button(onClick = onPrimary, modifier = Modifier.fillMaxWidth().height(52.dp), shape = MaterialTheme.shapes.small, colors = mainButtonColors()) {
                // Saving (the last page's words, then the file): the button says so where it's pressed.
                if (saving) CircularProgressIndicator(Modifier.size(20.dp), color = LocalContentColor.current, strokeWidth = 2.dp)
                else Text(primary, maxLines = 1, overflow = TextOverflow.MiddleEllipsis, style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold))
            }
            Spacer(Modifier.height(8.dp))
            // The pages' size in the file once each is made (exact bytes, not an estimate); else what failed.
            val total = pages.map { sizes[it]?.get(it.mode) }
            // Always its line: the summary as last known while a page is made (the sheet never changes height).
            var summary by remember { mutableStateOf("") }
            if (total.all { it != null }) summary = pluralStringResource(R.plurals.scan_summary, pages.size, pages.size, Formatter.formatShortFileSize(c, total.sumOf { it ?: 0L }))
            Text(
                error ?: summary, style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"), color = if (error != null) t.danger else t.textMuted,
                textAlign = TextAlign.Center, minLines = 1, maxLines = 2,
            )
            Spacer(Modifier.height(12.dp))
        }
    }
}

/** A page's action: lit only while it's pressed (a ripple would stay lit after the tap). */
@Composable
private fun Action(label: String, color: Color, modifier: Modifier, onClick: () -> Unit) {
    val t = LocalTokens.current
    val press = remember { MutableInteractionSource() }
    val pressed by press.collectIsPressedAsState()
    val shape = MaterialTheme.shapes.small
    Box(
        modifier.heightIn(min = 48.dp).clip(shape).background(if (pressed) t.layer02 else Color.Transparent).border(1.dp, MaterialTheme.colorScheme.outline, shape)
            .clickable(interactionSource = press, indication = null, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = color, style = MaterialTheme.typography.labelLarge, maxLines = 1)
    }
}

/** Auto, Text or Colour, with the size each makes of this page under its name (once it's made). */
@Composable
internal fun Modes(mode: Int, sizes: LongArray?, onMode: (Int) -> Unit) {
    val c = LocalContext.current
    val t = LocalTokens.current
    val names = listOf(R.string.auto, R.string.text_mode, R.string.colour_mode)
    Column {
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            for (m in 0..2) {
                SegmentedButton(selected = mode == m, onClick = { onMode(m) }, shape = SegmentedButtonDefaults.itemShape(m, 3), icon = {}) {
                    Text(stringResource(names[m]), maxLines = 1)
                }
            }
        }
        // Always its row (its sizes as last known while the page is made anew), so nothing under it moves.
        Row(Modifier.fillMaxWidth().padding(top = 6.dp).alpha(if (sizes != null) 1f else 0f)) {
            for (m in 0..2) {
                Text(
                    sizes?.let { Formatter.formatShortFileSize(c, it[m]) } ?: "0 kB", Modifier.weight(1f), textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum", fontWeight = if (m == mode) FontWeight.SemiBold else FontWeight.Normal),
                    color = if (m == mode) t.text else t.textMuted,
                )
            }
        }
    }
}

/**
 * A page's corners, full screen over its photo (upright, then by the page's turns): four handles
 * with 48 dp to grab, the rest dimmed; Rotate, Reset (where the camera found them), the colour
 * mode, and Looks right, which keeps them.
 */
@Composable
internal fun CornerEditor(model: ScanModel, index: Int, onDone: () -> Unit) {
    val pages by model.pages.collectAsStateWithLifecycle()
    val sizes by model.sizes.collectAsStateWithLifecycle()
    val page = pages.getOrNull(index) ?: return onDone()
    var turn by remember(page) { mutableIntStateOf(page.turn) }
    var mode by remember(page) { mutableIntStateOf(page.mode) }
    // In the shown photo's terms (turned), so a handle follows the finger whatever the turn.
    var quad by remember(page) { mutableStateOf(turned(page.corners ?: WHOLE, page.turn)) }
    var photo by remember(page) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(page) { photo = model.photo(page) }
    val accent = LocalTokens.current.contrast
    // Every touch on it is its own: none reaches the camera under it (its shutter among them).
    Column(Modifier.fillMaxSize().background(Color.Black).pointerInput(Unit) { awaitEachGesture { awaitFirstDown(requireUnconsumed = false) } }.windowInsetsPadding(WindowInsets.safeDrawing), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            RoundIcon(R.drawable.ic_close, stringResource(R.string.cancel), onDone)
            Text(stringResource(R.string.page, index + 1), Modifier.weight(1f), color = Color.White, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
            RoundIcon(R.drawable.ic_rotate, stringResource(R.string.rotate)) {
                turn = (turn + 1) % 4
                quad = turned(quad, 1)
            }
        }
        // The drags are read over the whole area, not only the photo: a handle on its edge is half outside it.
        var area by remember { mutableStateOf<LayoutCoordinates?>(null) }
        var photoAt by remember { mutableStateOf(Rect.Zero) }
        var held by remember { mutableIntStateOf(-1) }
        val grab = with(LocalDensity.current) { 48.dp.toPx() }
        Box(
            Modifier.weight(1f).fillMaxWidth().onPlaced { area = it }.pointerInput(page) {
                detectDragGestures(
                    onDragStart = { down ->
                        // The handle nearest the finger, within reach.
                        val at = down - photoAt.topLeft
                        val d = { k: Int -> hypot(quad[k * 2] * photoAt.width - at.x, quad[k * 2 + 1] * photoAt.height - at.y) }
                        held = (0 until 4).minByOrNull(d)?.takeIf { d(it) < grab } ?: -1
                    },
                    onDragEnd = { held = -1 },
                    onDragCancel = { held = -1 },
                ) { change, drag ->
                    if (held < 0 || photoAt.isEmpty) return@detectDragGestures
                    change.consume()
                    quad = quad.copyOf().also {
                        it[held * 2] = (it[held * 2] + drag.x / photoAt.width).coerceIn(0f, 1f)
                        it[held * 2 + 1] = (it[held * 2 + 1] + drag.y / photoAt.height).coerceIn(0f, 1f)
                    }
                }
            },
        ) {
            Box(Modifier.fillMaxSize().padding(horizontal = 28.dp, vertical = 12.dp), contentAlignment = Alignment.Center) {
                val p = photo
                if (p != null) {
                    val sideways = turn % 2 == 1
                    val ratio = if (sideways) p.height.toFloat() / p.width else p.width.toFloat() / p.height
                    Box(Modifier.aspectRatio(ratio).onPlaced { c -> area?.takeIf { it.isAttached }?.let { photoAt = it.localBoundingBoxOf(c) } }) {
                        Image(p, null, Modifier.fillMaxSize().turnedBy(turn), contentScale = ContentScale.FillBounds)
                        // Each handle kept from the system's edge swipes (Back), which would take a drag
                        // that starts on a handle by the screen's edge.
                        for (k in 0 until 4) {
                            Box(
                                Modifier.layout { m, c ->
                                    val s = grab.roundToInt()
                                    val h = m.measure(Constraints.fixed(s, s))
                                    layout(0, 0) { h.place((quad[k * 2] * c.maxWidth - s / 2f).roundToInt(), (quad[k * 2 + 1] * c.maxHeight - s / 2f).roundToInt()) }
                                }.systemGestureExclusion(),
                            )
                        }
                        Canvas(Modifier.fillMaxSize()) {
                            val pts = List(4) { Offset(quad[it * 2] * size.width, quad[it * 2 + 1] * size.height) }
                            val path = Path().apply { moveTo(pts[0].x, pts[0].y); pts.drop(1).forEach { lineTo(it.x, it.y) }; close() }
                            drawPath(Path().apply { fillType = PathFillType.EvenOdd; addRect(Rect(Offset.Zero, size)); addPath(path) }, Color.Black.copy(alpha = 0.55f))
                            drawPath(path, Color.White, style = Stroke(2.dp.toPx()))
                            pts.forEachIndexed { k, it ->
                                drawCircle(Color.White, if (k == held) 16.dp.toPx() else 12.dp.toPx(), it)
                                drawCircle(accent, if (k == held) 16.dp.toPx() else 12.dp.toPx(), it, style = Stroke(3.dp.toPx()))
                            }
                        }
                    }
                }
            }
        }
        Column(Modifier.widthIn(max = 560.dp).padding(16.dp)) {
            Modes(mode, sizes[page]) { mode = it }
            Spacer(Modifier.height(16.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { quad = turned(page.found ?: WHOLE, turn) }, modifier = Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.reset), color = Color.White) }
                Spacer(Modifier.weight(1f))
                Button(
                    onClick = {
                        model.change(index, page.with(corners = turned(quad, 4 - turn), mode = mode, turn = turn))
                        onDone()
                    },
                    shape = MaterialTheme.shapes.small, colors = ButtonDefaults.buttonColors(containerColor = Color.White, contentColor = Color.Black), modifier = Modifier.height(48.dp),
                ) {
                    Text(stringResource(R.string.looks_right), style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold))
                }
            }
        }
    }
}

/** The whole photo: no corners found. */
private val WHOLE = floatArrayOf(0f, 0f, 1f, 0f, 1f, 1f, 0f, 1f)

/** Normalised points turned [q] quarter turns clockwise with their photo: (x, y) to (1 - y, x) each turn. */
internal fun turned(c: FloatArray, q: Int): FloatArray {
    var out = c.copyOf()
    repeat(((q % 4) + 4) % 4) {
        val next = FloatArray(8)
        for (i in 0 until 4) {
            next[i * 2] = 1f - out[i * 2 + 1]
            next[i * 2 + 1] = out[i * 2]
        }
        out = next
    }
    return out
}

/** An upright photo drawn [turn] quarter turns clockwise, filling a box of the turned shape. */
private fun Modifier.turnedBy(turn: Int) = if (turn % 4 == 0) this else this.layout { m, c ->
    // Laid out at the unturned shape, then turned about the middle into the box.
    val sideways = turn % 2 == 1
    val w = if (sideways) c.maxHeight else c.maxWidth
    val h = if (sideways) c.maxWidth else c.maxHeight
    val p = m.measure(Constraints.fixed(w, h))
    layout(c.maxWidth, c.maxHeight) {
        p.placeWithLayer((c.maxWidth - w) / 2, (c.maxHeight - h) / 2) { rotationZ = 90f * turn }
    }
}
