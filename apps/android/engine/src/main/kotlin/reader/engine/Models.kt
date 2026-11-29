package reader.engine

import androidx.compose.runtime.Immutable

/** A page's shown size in points. */
@Immutable
data class PageSize(val width: Float, val height: Float)

/** An outline entry: where it goes (page -1: nowhere in the document; top in points, NaN: the page's top). */
@Immutable
data class OutlineItem(val title: String, val page: Int, val top: Float, val children: List<OutlineItem>)

/** A link's area on its page (points from the top-left), and a page in the document or a URI. */
@Immutable
data class Link(val left: Float, val top: Float, val right: Float, val bottom: Float, val page: Int, val y: Float, val uri: String?)

/**
 * A page's characters in reading order: each one's box ([boxes], four floats: left, top, right,
 * bottom in points) and line ([lines]); [words] as first, count pairs. Selection works on these
 * character indices.
 */
@Immutable
class PageText(val boxes: FloatArray, val lines: IntArray, val words: IntArray) {
    val count get() = lines.size
}

/** One match: its page, characters [start] to [end] there, and rectangles (four floats each, points from the top-left, one per line). */
@Immutable
class SearchHit(val page: Int, val rects: FloatArray, val start: Int = 0, val end: Int = 0)

/** A match with the words around it: [before] it, the match, [after] it, cut at word edges. */
@Immutable
class Snippet(val before: String, val match: String, val after: String)

/** The core couldn't: [status] is its ReaderStatus (2: the file couldn't be read, 3: not a PDF it can read). */
open class EngineException(message: String, val status: Int = 0) : Exception(message)

/** The document is encrypted: no password was given, or [wrong] (the one given didn't open it). */
class NeedsPassword(val wrong: Boolean) : EngineException(if (wrong) "wrong password" else "password needed")
