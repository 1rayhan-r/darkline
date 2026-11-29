package reader.app

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import reader.app.ui.LocalTokens
import reader.app.ui.Menu
import reader.engine.Annot
import reader.engine.Edit
import reader.engine.Style
import reader.pages.PageView

// The markup bar, the bar of a selected annotation, the recovery banner and the text dialogs: all
// shown complete on the frame they're asked for (DESIGN.md), each a plain composable over the pages.

/** An annotation colour (the desktop's six) and its name for a screen reader. */
internal class Swatch(val color: Color, val name: Int)

internal val SWATCHES = listOf(
    Swatch(Color(0xFFFFD43B), R.string.colour_yellow),
    Swatch(Color(0xFF40C057), R.string.colour_green),
    Swatch(Color(0xFF339AF0), R.string.colour_blue),
    Swatch(Color(0xFF9775FA), R.string.colour_purple),
    Swatch(Color(0xFFF03E3E), R.string.colour_red),
    Swatch(Color(0xFF000000), R.string.colour_black),
)

internal const val YELLOW = 0
internal const val RED = 4

/** A line's width in points: ink, a rectangle's sides, an arrow. */
internal const val LINE = 2f

/** A text box's text size in points. */
internal const val TEXT_SIZE = 12f

internal fun style(c: Color, width: Float, opacity: Float = 1f) = Style(c.red, c.green, c.blue, opacity, width)

/** The swatch nearest an annotation's colour (the one its chip rings). */
internal fun nearest(a: Annot): Int = SWATCHES.indices.minBy { i ->
    val c = SWATCHES[i].color
    abs(c.red - a.color[0]) + abs(c.green - a.color[1]) + abs(c.blue - a.color[2])
}

/** Picked in the system's picker: read and write kept across restarts (saved in place), else read only. */
internal fun keepAccess(resolver: ContentResolver, uri: Uri) {
    runCatching { resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION) }
        .onFailure { runCatching { resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) } }
}

private val TOOLS = listOf(
    Triple(PageView.TOOL_INK, R.drawable.ic_pen, R.string.ink),
    Triple(PageView.TOOL_NOTE, R.drawable.ic_note, R.string.note),
    Triple(PageView.TOOL_SQUARE, R.drawable.ic_square, R.string.rectangle),
    Triple(PageView.TOOL_ARROW, R.drawable.ic_arrow, R.string.arrow),
    Triple(PageView.TOOL_TEXT, R.drawable.ic_text, R.string.text_box),
)

@Composable
private fun SmallIcon(icon: Int, label: String, onClick: () -> Unit) {
    IconButton(onClick = onClick, modifier = Modifier.size(48.dp)) { Icon(painterResource(icon), label, Modifier.size(20.dp), tint = LocalTokens.current.icon) }
}

@Composable
private fun Chip(colour: Color, size: Int, ringed: Boolean) {
    val t = LocalTokens.current
    Box(
        Modifier.size(size.dp).clip(CircleShape).background(colour)
            .border(BorderStroke(if (ringed) 2.dp else 1.dp, if (ringed) t.accent else t.borderStrong), CircleShape),
    )
}

/**
 * A bar's row of 48 dp buttons: wider than the window (a phone held upright), it scrolls, the
 * edge where it's cut faded rather than cut hard (DESIGN.md).
 */
@Composable
private fun BarRow(content: @Composable RowScope.() -> Unit) {
    val scroll = rememberScrollState()
    Row(Modifier.fadedEdges(scroll).horizontalScroll(scroll).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically, content = content)
}

private fun Modifier.fadedEdges(s: ScrollState) = graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
    drawContent()
    val w = 24.dp.toPx()
    if (s.value > 0) drawRect(Brush.horizontalGradient(listOf(Color.Transparent, Color.Black), endX = w), size = Size(w, size.height), blendMode = BlendMode.DstIn)
    if (s.value < s.maxValue) {
        drawRect(Brush.horizontalGradient(listOf(Color.Black, Color.Transparent), startX = size.width - w, endX = size.width), topLeft = Offset(size.width - w, 0f), size = Size(w, size.height), blendMode = BlendMode.DstIn)
    }
}

/** The bar of tools (a tap turns one on, another tap off), Sign, the colour they mark with, Undo and Redo. */
@Composable
internal fun MarkupBar(tool: Int, colour: Int, onTool: (Int) -> Unit, onSign: () -> Unit, onColour: (Int) -> Unit, onUndo: () -> Unit, onRedo: () -> Unit, modifier: Modifier) {
    val t = LocalTokens.current
    var colours by remember { mutableStateOf(false) }
    Surface(modifier, shape = RoundedCornerShape(10.dp), color = t.bgBase, border = BorderStroke(1.dp, t.border)) {
        BarRow {
            for ((id, icon, label) in TOOLS) {
                val on = tool == id
                Box(
                    Modifier.size(48.dp).padding(2.dp).clip(RoundedCornerShape(8.dp)).background(if (on) t.layer03 else Color.Transparent)
                        .selectable(on, role = Role.Tab) { onTool(if (on) PageView.TOOL_NONE else id) },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(painterResource(icon), stringResource(label), Modifier.size(20.dp), tint = if (on) t.textAccent else t.icon)
                }
            }
            SmallIcon(R.drawable.ic_sign, stringResource(R.string.sign), onSign)
            VerticalDivider(Modifier.height(24.dp).padding(horizontal = 4.dp), color = t.border, thickness = 1.dp)
            val name = stringResource(R.string.colour)
            Box {
                IconButton(onClick = { colours = true }, modifier = Modifier.size(48.dp).semantics { contentDescription = name }) { Chip(SWATCHES[colour].color, 20, false) }
                Menu(colours, onDismissRequest = { colours = false }) {
                    SWATCHES.forEachIndexed { i, s ->
                        DropdownMenuItem(text = { Text(stringResource(s.name)) }, leadingIcon = { Chip(s.color, 18, i == colour) }, onClick = {
                            colours = false
                            onColour(i)
                        })
                    }
                }
            }
            SmallIcon(R.drawable.ic_undo, stringResource(R.string.undo), onUndo)
            SmallIcon(R.drawable.ic_redo, stringResource(R.string.redo), onRedo)
        }
    }
}

/** A selected annotation's actions: its colours (when it can take another), its words (a note's, a text box's), Delete. */
@Composable
internal fun AnnotBar(annot: Annot, onColour: (Int) -> Unit, onEditText: () -> Unit, onDelete: () -> Unit, onClose: () -> Unit, modifier: Modifier) {
    val t = LocalTokens.current
    Surface(modifier, shape = RoundedCornerShape(10.dp), color = t.bgBase, border = BorderStroke(1.dp, t.border)) {
        BarRow {
            if (annot.restylable) {
                val current = nearest(annot)
                SWATCHES.forEachIndexed { i, s ->
                    val name = stringResource(s.name)
                    Box(
                        Modifier.size(48.dp).selectable(i == current, role = Role.RadioButton) { onColour(i) }.semantics { contentDescription = name },
                        contentAlignment = Alignment.Center,
                    ) { Chip(s.color, 22, i == current) }
                }
                VerticalDivider(Modifier.height(24.dp).padding(horizontal = 4.dp), color = t.border, thickness = 1.dp)
            }
            if (annot.kind == Edit.NOTE || annot.kind == Edit.TEXT_BOX) {
                TextButton(onClick = onEditText, modifier = Modifier.height(48.dp), shape = MaterialTheme.shapes.small) { Text(stringResource(R.string.edit_text), color = t.text) }
            }
            SmallIcon(R.drawable.ic_trash, stringResource(R.string.delete), onDelete)
            SmallIcon(R.drawable.ic_close, stringResource(R.string.done), onClose)
        }
    }
}

/** Under the top bar while the journal holds changes a closed session didn't save. */
@Composable
internal fun RecoveryBanner(onRestore: () -> Unit, onDiscard: () -> Unit) {
    val t = LocalTokens.current
    Row(Modifier.fillMaxWidth().background(t.layer01).padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(R.string.recovery_banner), Modifier.weight(1f).padding(vertical = 12.dp), style = MaterialTheme.typography.bodyMedium, color = t.text)
        TextButton(onClick = onDiscard, shape = MaterialTheme.shapes.small) { Text(stringResource(R.string.discard), color = t.text) }
        TextButton(onClick = onRestore, shape = MaterialTheme.shapes.small) { Text(stringResource(R.string.restore), color = t.textAccent) }
    }
}

/**
 * A note's or a text box's words: [initial] to start from, [error] said under the field (a text
 * box's font lacking letters) until the words change.
 */
@Composable
internal fun TextDialog(title: String, initial: String, error: String?, onDismiss: () -> Unit, onDone: (String) -> Unit) {
    val t = LocalTokens.current
    var text by remember { mutableStateOf(initial) }
    var shownError by remember(error) { mutableStateOf(error) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = t.bgBase,
        title = { Text(title, color = t.text) },
        text = {
            Column {
                OutlinedTextField(
                    value = text,
                    onValueChange = {
                        text = it
                        shownError = null
                    },
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                    minLines = 3,
                    isError = shownError != null,
                )
                shownError?.let {
                    Spacer(Modifier.height(8.dp))
                    Text(it, style = MaterialTheme.typography.bodyMedium, color = t.danger)
                }
            }
        },
        confirmButton = { TextButton(onClick = { onDone(text) }, shape = MaterialTheme.shapes.small) { Text(stringResource(R.string.done)) } },
        dismissButton = { TextButton(onClick = onDismiss, shape = MaterialTheme.shapes.small) { Text(stringResource(R.string.cancel)) } },
    )
}

/** Saving failed: the file is as it was, the changes kept (journaled). */
@Composable
internal fun SaveFailed(name: String, onDismiss: () -> Unit) {
    val t = LocalTokens.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = t.bgBase,
        title = { Text(stringResource(R.string.save_failed, name), color = t.text) },
        text = { Text(stringResource(R.string.save_failed_about), color = t.textMuted) },
        confirmButton = { TextButton(onClick = onDismiss, shape = MaterialTheme.shapes.small) { Text(stringResource(R.string.ok)) } },
    )
}

@Composable
internal fun EditedDot() {
    val t = LocalTokens.current
    val label = stringResource(R.string.edited)
    Box(Modifier.padding(start = 2.dp, end = 4.dp).size(7.dp).clip(CircleShape).background(t.accent).semantics { contentDescription = label })
}
