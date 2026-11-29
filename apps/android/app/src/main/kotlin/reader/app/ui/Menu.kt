package reader.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SheetState
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import kotlin.math.max

/**
 * A menu that's complete on the frame it appears in (DESIGN.md: menus never fade, scale or slide
 * in; Material's DropdownMenu does both), under its trigger and aligned to its end, flat with a
 * border like every surface here; it closes at once. Its rows are Material's DropdownMenuItems.
 */
@Composable
fun Menu(expanded: Boolean, onDismissRequest: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    if (!expanded) return
    val t = LocalTokens.current
    val margin = with(LocalDensity.current) { 8.dp.roundToPx() }
    Popup(popupPositionProvider = remember(margin) { UnderEnd(margin) }, onDismissRequest = onDismissRequest, properties = PopupProperties(focusable = true)) {
        Surface(shape = MaterialTheme.shapes.medium, color = t.bgBase, border = BorderStroke(1.dp, t.border)) {
            Column(Modifier.width(IntrinsicSize.Max).widthIn(min = 112.dp, max = 280.dp).verticalScroll(rememberScrollState()).padding(vertical = 8.dp), content = content)
        }
    }
}

/** Under the trigger, its end edge on the trigger's; above it when there's no room below; inside the window. */
private class UnderEnd(private val margin: Int) : PopupPositionProvider {
    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize, layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
        val x = if (layoutDirection == LayoutDirection.Ltr) anchorBounds.right - popupContentSize.width else anchorBounds.left
        val fits = anchorBounds.bottom + popupContentSize.height <= windowSize.height - margin
        val y = if (fits) anchorBounds.bottom else max(margin, anchorBounds.top - popupContentSize.height)
        return IntOffset(x.coerceIn(margin, max(margin, windowSize.width - popupContentSize.width - margin)), y)
    }
}

/**
 * A bottom sheet's state that starts open: the sheet is complete on its first frame instead of
 * sliding up (DESIGN.md). It still follows a drag and dismisses on a flick or past its threshold
 * (Material's own thresholds).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun rememberOpenSheet(): SheetState {
    val density = LocalDensity.current
    return remember {
        SheetState(
            skipPartiallyExpanded = true,
            positionalThreshold = { with(density) { 56.dp.toPx() } },
            velocityThreshold = { with(density) { 125.dp.toPx() } },
            initialValue = SheetValue.Expanded,
        )
    }
}
