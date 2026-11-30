package reader.app.ui

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString

private val DIGITS = Regex("\\p{Nd}+")

/**
 * [text] with tabular figures on its digits alone, for a line of words and numbers ("Page 3 of 12
 * · 5 minutes ago"). Inter's tnum sets punctuation at a figure's width too, so on a whole line it
 * spreads a hyphen apart ("PDF - Dateien").
 */
fun tabularDigits(text: String): AnnotatedString = buildAnnotatedString {
    append(text)
    for (m in DIGITS.findAll(text)) addStyle(SpanStyle(fontFeatureSettings = "tnum"), m.range.first, m.range.last + 1)
}
