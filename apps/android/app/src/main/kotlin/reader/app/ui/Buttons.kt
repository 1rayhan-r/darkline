package reader.app.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** A screen's one main action: Rune's contrast fill (bg-contrast) and its text, 48 dp tall. */
@Composable
fun MainButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, @DrawableRes icon: Int? = null) {
    Button(onClick, modifier.heightIn(min = 48.dp), shape = MaterialTheme.shapes.small, colors = mainButtonColors(), contentPadding = PADDING, elevation = null) {
        Label(text, icon)
    }
}

/** Every other button: Rune's neutral raised button (bg-button-neutral), a fill with a 0.5 dp ring and a soft shadow. */
@Composable
fun NeutralButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, @DrawableRes icon: Int? = null) {
    val t = LocalTokens.current
    val shape = MaterialTheme.shapes.small
    Button(
        onClick,
        // The soft shadow under an opaque fill only (light): dark's fill is a translucent wash, and a
        // shadow would show through it.
        modifier.heightIn(min = 48.dp).then(if (t.buttonNeutral.alpha == 1f) Modifier.shadow(1.dp, shape, clip = false, ambientColor = t.buttonNeutralShadow, spotColor = t.buttonNeutralShadow) else Modifier),
        shape = shape,
        colors = ButtonDefaults.buttonColors(containerColor = t.buttonNeutral, contentColor = t.text),
        border = BorderStroke(0.5.dp, t.buttonNeutralRing),
        contentPadding = PADDING,
        elevation = null,
    ) {
        Label(text, icon)
    }
}

@Composable
private fun RowScope.Label(text: String, @DrawableRes icon: Int?) {
    if (icon != null) {
        Icon(painterResource(icon), null, Modifier.size(20.dp))
        Spacer(Modifier.width(8.dp))
    }
    Text(text, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

private val PADDING = PaddingValues(horizontal = 16.dp)
