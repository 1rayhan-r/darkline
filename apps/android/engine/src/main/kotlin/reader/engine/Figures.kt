package reader.engine

import org.json.JSONObject
import reader.ffi.Native

/**
 * A figure as reading mode shows it, by its place among the document's (reader.figures/1, the same index on every
 * platform): its page (0-based) and region (page points from the top left, its flow region's), its alt text (its
 * caption's start, else "Figure") and the caption under it, if any.
 */
class Figure(val page: Int, val x0: Float, val y0: Float, val x1: Float, val y1: Float, val alt: String, val caption: String?) {
    val width get() = x1 - x0
    val height get() = y1 - y0

    /** The same region as a flow block's (to find a tile's place among them). */
    fun at(page: Int, x0: Float, y0: Float, x1: Float, y1: Float): Boolean =
        page == this.page && kotlin.math.abs(x0 - this.x0) < 0.5f && kotlin.math.abs(y0 - this.y0) < 0.5f &&
            kotlin.math.abs(x1 - this.x1) < 0.5f && kotlin.math.abs(y1 - this.y1) < 0.5f
}

/** Every figure in reading order, or null when cancelled or failed. Flows the whole document: off the main thread. */
fun Document.figures(cancel: Cancel): List<Figure>? = withHandle(null) { h -> Native.figures(h, cancel.handle) }?.let { json ->
    runCatching {
        val a = JSONObject(json).getJSONArray("figures")
        (0 until a.length()).map { i ->
            val f = a.getJSONObject(i)
            val r = f.getJSONArray("rect")
            Figure(
                f.getInt("page") - 1, r.getDouble(0).toFloat(), r.getDouble(1).toFloat(), r.getDouble(2).toFloat(), r.getDouble(3).toFloat(),
                f.optString("alt", "Figure"), if (f.has("caption") && !f.isNull("caption")) f.getString("caption") else null,
            )
        }
    }.getOrNull()
}

/**
 * The image file figure [f] is, when it's exactly one: its bytes and kind (Native.IMAGE_JPEG, IMAGE_JP2 or IMAGE_PNG),
 * else null (render its region). Off the main thread.
 */
fun Document.figureImage(f: Figure, cancel: Cancel): Pair<ByteArray, Int>? = withHandle(null) { h ->
    val format = IntArray(1)
    Native.figureImage(h, f.page, f.x0, f.y0, f.x1, f.y1, cancel.handle, format)?.let { it to format[0] }
}
