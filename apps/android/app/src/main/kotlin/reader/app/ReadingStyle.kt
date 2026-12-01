package reader.app

import android.content.Context
import android.graphics.Typeface
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextPaint
import android.text.style.AbsoluteSizeSpan
import android.text.style.ClickableSpan
import android.text.style.ForegroundColorSpan
import android.text.style.TtsSpan
import android.text.style.LeadingMarginSpan
import android.text.style.LineHeightSpan
import android.text.style.MetricAffectingSpan
import android.text.style.RelativeSizeSpan
import android.text.style.StyleSpan
import android.text.style.SuperscriptSpan
import android.text.style.TabStopSpan
import android.text.style.TypefaceSpan
import android.util.TypedValue
import android.view.View
import androidx.compose.ui.graphics.toArgb
import androidx.core.content.edit
import reader.app.ui.RuneDark
import reader.app.ui.RuneLight
import reader.engine.FlowBlock
import kotlin.math.pow
import kotlin.math.roundToInt

/**
 * How reading mode sets text (as iOS does): its size (the system's font size, then steps of 10% up
 * or down), serif or sans, and the theme (the flow's only: the bars follow the system). The same for
 * every document, kept between launches.
 */
data class ReadingStyle(val step: Int = 0, val sans: Boolean = false, val theme: Theme = Theme.AUTO) {
    enum class Theme { AUTO, LIGHT, SEPIA, DARK }

    /** The flow's colours: Rune's in light and dark; sepia's paper and ink the design's (Rune has none). */
    class Colors(val background: Int, val ink: Int, val muted: Int, val faint: Int, val line: Int) {
        companion object {
            val light = Colors(RuneLight.bgBase.toArgb(), RuneLight.text.toArgb(), RuneLight.textMuted.toArgb(), RuneLight.textFaint.toArgb(), RuneLight.border.toArgb())
            val dark = Colors(RuneDark.bgBase.toArgb(), RuneDark.text.toArgb(), RuneDark.textMuted.toArgb(), RuneDark.textFaint.toArgb(), RuneDark.border.toArgb())
            val sepia = Colors(0xFFF6EEDB.toInt(), 0xFF3C2F1D.toInt(), 0xFF6B5A40.toInt(), 0xFF9A8768.toInt(), 0x263C2F1D)
        }
    }

    fun colors(systemDark: Boolean) = when (theme) {
        Theme.SEPIA -> Colors.sepia
        Theme.DARK -> Colors.dark
        Theme.LIGHT -> Colors.light
        Theme.AUTO -> if (systemDark) Colors.dark else Colors.light
    }

    fun dark(systemDark: Boolean) = theme == Theme.DARK || (theme == Theme.AUTO && systemDark)

    /** The body text's size in pixels: 17 sp (the system's font size applied), then the steps. */
    fun size(context: Context): Float = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 17f * 1.1f.pow(step), context.resources.displayMetrics).roundToInt().toFloat()

    /** A comfortable line: about 36 ems, at most 680 dp. */
    fun maxLineWidth(context: Context): Float {
        val dp = context.resources.displayMetrics.density
        return minOf(680f * dp, 36f * 17f * 1.1f.pow(step) * dp)
    }

    val body: Typeface get() = if (sans) Typeface.DEFAULT else Typeface.SERIF

    fun save(context: Context) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit {
            putInt("step", step)
            putBoolean("sans", sans)
            putString("theme", theme.name)
        }
    }

    /** Space above and below a block's text, in pixels. */
    fun padding(kind: FlowBlock.Kind, size: Float): Pair<Int, Int> = when (kind) {
        FlowBlock.Kind.TITLE -> (0.5f * size).roundToInt() to (0.8f * size).roundToInt()
        FlowBlock.Kind.HEADING -> (0.9f * size).roundToInt() to (0.35f * size).roundToInt()
        FlowBlock.Kind.CAPTION -> 0 to (0.9f * size).roundToInt()
        FlowBlock.Kind.FOOTNOTE -> 0 to (0.45f * size).roundToInt()
        FlowBlock.Kind.FIGURE, FlowBlock.Kind.TABLE -> (0.3f * size).roundToInt() to (0.3f * size).roundToInt()
        else -> 0 to (0.6f * size).roundToInt()
    }

    /** Whether a block's text is hyphenated (body text is; titles, headings and code aren't). */
    fun hyphenated(b: FlowBlock) = b.kind != FlowBlock.Kind.TITLE && b.kind != FlowBlock.Kind.HEADING && b.kind != FlowBlock.Kind.CODE &&
        b.spans.none { it.code } && b.items.none { i -> i.spans.any { it.code } }

    /**
     * A block's text, set: spans with their weight, slant, code and superscripts; footnote marks and
     * links tappable through [links] (a footnote's number, a page and the point at its top, or a URI,
     * checked when it's opened). The text view's own size is the body's; other sizes are spans, so one
     * set of text measures fits every row.
     */
    fun text(b: FlowBlock, colors: Colors, size: Float, links: Links): CharSequence? {
        val out = SpannableStringBuilder()
        var base = 1f
        var bold = false
        var italic = false
        var face: Typeface? = null
        var color = colors.ink
        var lineHeight = 1.2f
        when (b.kind) {
            FlowBlock.Kind.PAGE, FlowBlock.Kind.FIGURE, FlowBlock.Kind.TABLE -> return null
            FlowBlock.Kind.TITLE -> {
                base = 1.45f
                bold = true
                face = Typeface.DEFAULT
                lineHeight = 1.05f
            }
            FlowBlock.Kind.HEADING -> {
                base = floatArrayOf(1.3f, 1.18f, 1.08f, 1f, 1f, 1f)[b.level - 1]
                bold = true
                face = Typeface.DEFAULT
                lineHeight = 1.05f
            }
            FlowBlock.Kind.CAPTION -> {
                base = 0.85f
                italic = true
                face = Typeface.DEFAULT
                color = colors.muted
            }
            FlowBlock.Kind.FOOTNOTE -> {
                base = 0.85f
                color = colors.muted
            }
            FlowBlock.Kind.CODE -> {
                out.append(b.lines.joinToString("\n"))
                out.setSpan(TypefaceSpan("monospace"), 0, out.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                out.setSpan(RelativeSizeSpan(0.82f), 0, out.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                out.setSpan(ForegroundColorSpan(color), 0, out.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                out.setSpan(LineHeightSpan.Standard((size * 0.82f * 1.25f).roundToInt()), 0, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
                return out
            }
            else -> {}
        }
        fun add(spans: List<FlowBlock.Span>) {
            for (sp in spans) {
                val start = out.length
                out.append(sp.text)
                val end = out.length
                if (end == start) continue
                val b2 = bold || sp.bold || sp.note != null
                val i2 = italic || sp.italic
                if (b2 || i2) out.setSpan(StyleSpan(if (b2 && i2) Typeface.BOLD_ITALIC else if (b2) Typeface.BOLD else Typeface.ITALIC), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                if (sp.code) {
                    out.setSpan(TypefaceSpan("monospace"), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    out.setSpan(RelativeSizeSpan(0.9f), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                }
                if (sp.sup) {
                    out.setSpan(SuperscriptSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    out.setSpan(RelativeSizeSpan(0.7f), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                }
                val note = sp.note
                val uri = sp.uri
                val tap: ClickableSpan? = when {
                    note != null -> links.note(note)
                    sp.page >= 0 -> links.page(sp.page, sp.top)
                    uri != null && linkAllowed(uri) -> links.uri(uri)
                    else -> null
                }
                tap?.let { out.setSpan(it, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
                // A footnote's mark: TalkBack says "Footnote 1" (the mark stays a link to tap).
                if (note != null) out.setSpan(TtsSpan.TextBuilder(links.noteName(sp.text.trim())).build(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        when (b.kind) {
            FlowBlock.Kind.FOOTNOTE -> {
                out.append(b.mark).append(' ')
                out.setSpan(StyleSpan(Typeface.BOLD), 0, b.mark.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                // Said "Footnote 4", as its mark's link is: not a bare number before the note.
                out.setSpan(TtsSpan.TextBuilder(links.noteName(b.mark.trim())).build(), 0, b.mark.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                add(b.spans)
            }
            FlowBlock.Kind.LIST -> b.items.forEachIndexed { k, it ->
                val start = out.length
                if (k > 0) out.append('\n')
                val bullet = if (b.ordered) it.number ?: "${k + 1}." else "•"
                val paint = TextPaint().apply {
                    textSize = size
                    typeface = body
                }
                val indent = (it.depth * size * 1.2f).roundToInt()
                val w = maxOf(paint.measureText(bullet) + size * 0.5f, size * 1.2f).roundToInt()
                out.append(bullet).append('\t')
                // A bullet says nothing the list doesn't (TalkBack read "bullet" before each item); a number does.
                if (!b.ordered) out.setSpan(TtsSpan.TextBuilder(" ").build(), out.length - 2, out.length - 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                add(it.spans)
                val from = if (k > 0) start + 1 else start
                out.setSpan(Hanging(indent, indent + w), from, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
                // A tab stop counts from where the line's text begins (after the indent), not from the view's edge.
                out.setSpan(TabStopSpan.Standard(w), from, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
            }
            else -> add(b.spans)
        }
        if (out.isEmpty()) return null
        if (base != 1f) out.setSpan(AbsoluteSizeSpan((size * base).roundToInt()), 0, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
        if (face != null) out.setSpan(FaceSpan(face), 0, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
        if (bold && b.kind != FlowBlock.Kind.FOOTNOTE) out.setSpan(StyleSpan(Typeface.BOLD), 0, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
        out.setSpan(ForegroundColorSpan(color), 0, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
        out.setSpan(LineHeightSpan.Standard((size * base * lineHeight).roundToInt()), 0, out.length, Spanned.SPAN_INCLUSIVE_EXCLUSIVE)
        return out
    }

    /** What a footnote's mark, a link to a page and a web link do when tapped. */
    interface Links {
        fun note(n: Int): ClickableSpan
        /** A footnote's [mark] as a screen reader says it ("Footnote 4"; by its mark: a window's note numbers start at 1). */
        fun noteName(mark: String): String
        fun page(page: Int, top: Float): ClickableSpan
        fun uri(uri: String): ClickableSpan
    }

    companion object {
        const val PREFS = "reading"
        val STEPS = -3..8

        fun saved(context: Context): ReadingStyle {
            val p = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            return ReadingStyle(p.getInt("step", 0).coerceIn(STEPS), p.getBoolean("sans", false), runCatching { Theme.valueOf(p.getString("theme", null) ?: "") }.getOrDefault(Theme.AUTO))
        }
    }
}

/** A typeface for a span (TypefaceSpan(Typeface) needs API 28; this keeps the span's own style). */
private class FaceSpan(private val face: Typeface) : MetricAffectingSpan() {
    override fun updateDrawState(p: TextPaint) = apply(p)
    override fun updateMeasureState(p: TextPaint) = apply(p)
    private fun apply(p: TextPaint) {
        val style = p.typeface?.style ?: Typeface.NORMAL
        p.typeface = Typeface.create(face, style)
    }
}

/** A list item's hanging indent: its first line from [first], the rest (and the text after its bullet's tab) from [rest]. */
private class Hanging(private val first: Int, private val rest: Int) : LeadingMarginSpan.LeadingMarginSpan2 {
    override fun getLeadingMargin(firstLine: Boolean) = if (firstLine) first else rest
    override fun getLeadingMarginLineCount() = 1
    override fun drawLeadingMargin(c: android.graphics.Canvas, p: android.graphics.Paint, x: Int, dir: Int, top: Int, baseline: Int, bottom: Int, text: CharSequence, start: Int, end: Int, first: Boolean, layout: android.text.Layout?) {}
}

/** The view a span's tap came from, for a footnote's pop-up placed by its mark. */
internal fun View.spanBounds(text: CharSequence, span: Any): android.graphics.Rect? {
    val tv = this as? android.widget.TextView ?: return null
    val layout = tv.layout ?: return null
    val s = (text as? Spanned) ?: return null
    val start = s.getSpanStart(span)
    val end = s.getSpanEnd(span)
    if (start < 0) return null
    val line = layout.getLineForOffset(start)
    val x0 = layout.getPrimaryHorizontal(start).roundToInt()
    val x1 = if (layout.getLineForOffset(end) == line) layout.getPrimaryHorizontal(end).roundToInt() else layout.getLineRight(line).roundToInt()
    return android.graphics.Rect(x0 + tv.totalPaddingLeft, layout.getLineTop(line) + tv.totalPaddingTop, x1 + tv.totalPaddingLeft, layout.getLineBottom(line) + tv.totalPaddingTop)
}
