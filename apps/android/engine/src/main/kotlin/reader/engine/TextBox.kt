package reader.engine

import android.graphics.Bitmap
import android.graphics.Color
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import reader.ffi.Native

/**
 * A text box's text as it's set while it's typed in place (the desktop's text box, through
 * Native.textBoxLayout): its [lines], how [width] and [height] its text is (page points, its
 * padding included), and its glyphs drawn as the saved file will draw them, [bitmap] at [scale]
 * pixels a point from page point [x], [y]. Indices are the text's UTF-16 ones (a String's). Made
 * off the main thread ([of]).
 */
class TextBoxSet(val text: String, val lines: List<Line>, val width: Float, val height: Float, val bitmap: Bitmap?, val x: Float, val y: Float, val scale: Float) {
    /** A line: the text it shows ([start] until [end]), its [top] and [bottom], and the caret's x at each index from [start] to [end] (page points). */
    class Line(val start: Int, val end: Int, val top: Float, val bottom: Float, val carets: FloatArray)

    /** The index nearest page point [px], [py]. */
    fun indexAt(px: Float, py: Float): Int {
        val l = lines.firstOrNull { py < it.bottom } ?: lines.lastOrNull() ?: return 0
        var best = 0
        for (i in l.carets.indices) if (abs(l.carets[i] - px) < abs(l.carets[best] - px)) best = i
        return l.start + best
    }

    /** The line [index] is on. */
    fun lineOf(index: Int): Int = max(0, lines.indexOfLast { index >= it.start })

    /** The caret's x at [index] on line [k]. */
    fun caretX(k: Int, index: Int): Float {
        val l = lines[k]
        return l.carets.getOrElse(index.coerceIn(l.start, l.end) - l.start) { l.carets.lastOrNull() ?: 0f }
    }

    /** The box that holds the text set in [rect]: as wide as it was given, or (one that [grows]) as its text; as tall as its lines. */
    fun fitted(rect: FloatArray, grows: Boolean, size: Float): FloatArray {
        // A point over its widest line, whole: set again at exactly its width, rounding wrapped the last word.
        val w = if (grows) max(ceil(width + 1f), size) else rect[2] - rect[0]
        return floatArrayOf(rect[0], rect[1], rect[0] + w, rect[1] + height)
    }

    /** Whether, set at its width, it wraps nowhere but at its line breaks: a box that goes on growing. */
    val wrapsNowhere get() = lines.size == text.split('\n').size

    companion object {
        private const val LINE = 20 // a ReaderTextBoxLine record

        /**
         * [text] set in a box at [rect] (page points: its top-left, and the width it wraps at),
         * [size] points high; its glyphs drawn in [color] (ARGB) at [scale] pixels a point when
         * [scale] is above 0. Null when it can't be set: Native.lastStatus() says why
         * (Edit.UNSUPPORTED: a letter no font has). Not on the main thread.
         */
        fun of(text: String, rect: FloatArray, size: Float, color: Int, scale: Float): TextBoxSet? {
            val h = Native.textBoxLayout(text, rect[0], rect[1], rect[2], rect[3], size)
            if (h == 0L) return null
            try {
                val lb = Native.textBoxLines(h)?.let { ByteBuffer.wrap(it).order(ByteOrder.nativeOrder()) }
                val cb = Native.textBoxCarets(h)?.let { ByteBuffer.wrap(it).order(ByteOrder.nativeOrder()).asFloatBuffer() }
                val carets = FloatArray(cb?.remaining() ?: 0).also { cb?.get(it) }
                val ext = FloatArray(2)
                Native.textBoxExtent(h, ext)
                val lines = List((lb?.capacity() ?: 0) / LINE) { i ->
                    val b = i * LINE
                    val start = lb!!.getInt(b)
                    val end = lb.getInt(b + 4)
                    val off = lb.getInt(b + 16).coerceIn(0, carets.size)
                    Line(start, end, lb.getFloat(b + 8), lb.getFloat(b + 12), carets.copyOfRange(off, minOf(carets.size, off + end - start + 1)))
                }
                if (scale <= 0f) return TextBoxSet(text, lines, ext[0], ext[1], null, rect[0], rect[1], scale)
                // The box the text takes, a little over for glyphs that reach past their advance.
                val x = floor(rect[0] * scale - 2f) / scale
                val y = floor(rect[1] * scale - 2f) / scale
                val w = ceil((rect[0] + max(ext[0], rect[2] - rect[0])) * scale + 2f - x * scale).toInt().coerceIn(1, 4096)
                val hh = ceil((rect[1] + ext[1]) * scale + 2f - y * scale).toInt().coerceIn(1, 4096)
                val buf = ByteBuffer.allocateDirect(w * hh * 4)
                val c = floatArrayOf(Color.red(color) / 255f, Color.green(color) / 255f, Color.blue(color) / 255f)
                val bmp = if (Native.textBoxDraw(h, c, scale, x, y, w, hh, buf, w * 4) == 0) {
                    runCatching { Bitmap.createBitmap(w, hh, Bitmap.Config.ARGB_8888).also { it.copyPixelsFromBuffer(buf.rewind()) } }.getOrNull()
                } else null
                return TextBoxSet(text, lines, ext[0], ext[1], bmp, x, y, scale)
            } finally {
                Native.textBoxFree(h)
            }
        }
    }
}
