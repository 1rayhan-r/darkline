// Made by scripts/mobile-theme.sh from msg-bot's palette: edit the script, not this.
package reader.app.ui

import androidx.annotation.StringRes
import androidx.compose.ui.graphics.Color
import reader.app.R

/** The theme colours: each one's id (the setting's value), its name, its primary in light and dark, and what's on it. */
internal enum class ThemeColor(val id: String, @StringRes val title: Int, val light: Color, val dark: Color, val ink: Color) {
    HARBOR("harbor", R.string.theme_colour_harbor, Color(0xFF4075AA), Color(0xFF2C6194), Color(0xFFFFFFFF)),
    LAGOON("lagoon", R.string.theme_colour_lagoon, Color(0xFF208085), Color(0xFF006C70), Color(0xFFFFFFFF)),
    SAGE("sage", R.string.theme_colour_sage, Color(0xFF4C7F5E), Color(0xFF386A4B), Color(0xFFFFFFFF)),
    LAVENDER("lavender", R.string.theme_colour_lavender, Color(0xFF7167A8), Color(0xFF5D5292), Color(0xFFFFFFFF)),
    ROSE("rose", R.string.theme_colour_rose, Color(0xFF995C74), Color(0xFF834860), Color(0xFFFFFFFF)),
    CLAY("clay", R.string.theme_colour_clay, Color(0xFF9B6049), Color(0xFF864C36), Color(0xFFFFFFFF)),
    SLATE("slate", R.string.theme_colour_slate, Color(0xFF627389), Color(0xFF4F5F74), Color(0xFFFFFFFF)),
    HEATHER("heather", R.string.theme_colour_heather, Color(0xFF82668A), Color(0xFF6D5276), Color(0xFFFFFFFF)),
}
