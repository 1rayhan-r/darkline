package reader.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import reader.app.ui.LocalTokens

/** Over the reader after scanned pages were added: how many, and Undo (the one step they were). */
@Composable
internal fun AddedPill(count: Int, modifier: Modifier, onUndo: () -> Unit) {
    val t = LocalTokens.current
    Box(Modifier.fillMaxSize().then(modifier), contentAlignment = Alignment.BottomCenter) {
        Surface(Modifier.semantics { liveRegion = LiveRegionMode.Polite }, shape = RoundedCornerShape(6.dp), color = t.bgBase, border = BorderStroke(1.dp, t.border)) {
            Row(Modifier.padding(start = 16.dp, end = 4.dp).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(pluralStringResource(R.plurals.pages_added, count, count), style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"), color = t.text)
                Text("  ·", style = MaterialTheme.typography.labelLarge, color = t.textMuted)
                TextButton(onClick = onUndo, modifier = Modifier.heightIn(min = 48.dp)) {
                    Text(stringResource(R.string.undo), color = t.textAccent, style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold))
                }
            }
        }
    }
}
