package reader.engine

import org.json.JSONArray
import org.json.JSONObject
import reader.ffi.Native

/**
 * A document's pages flowed for reading (reading mode): the core's blocks in reading order
 * (reader_flow, `reader.flow/1`), parsed off the main thread. Pages are 0-based here; the JSON's
 * are 1-based and are converted as it's read.
 */
class FlowBlock(
    val kind: Kind,
    /** The page it starts on (a page marker's own page). */
    val page: Int,
    /** Where it is on its pages: its lines, page points from the top left. */
    val source: List<Source>,
    val spans: List<Span> = emptyList(),
    val items: List<ListItem> = emptyList(),
    val lines: List<String> = emptyList(),
    /** A figure's or table's place on its page, to draw at screen size. */
    val region: Region? = null,
    val alt: String? = null,
    val rows: List<List<String>> = emptyList(),
    val headerRows: Int = 0,
    /** A table's cells over several rows or columns: each its row, column, rows and columns. */
    val merged: List<IntArray> = emptyList(),
    /** A table's columns that hold something (its source columns), and its cells as the desktop draws them. */
    val kept: IntArray = IntArray(0),
    val cells: List<Cell> = emptyList(),
    /** A table found by its rules (lattice, hybrid): its cells read well as text. */
    val ruled: Boolean = false,
    /** A heading's level (1-6). */
    val level: Int = 0,
    /** A list's numbering. */
    val ordered: Boolean = false,
    /** A page marker's page has no text; [reflows] false: it's mostly a form, read and filled as the page. */
    val empty: Boolean = false,
    val reflows: Boolean = true,
    /** A footnote's number (what a span's [Span.note] refers to) and its mark. */
    val note: Int = 0,
    val mark: String = "",
) {
    enum class Kind { PAGE, TITLE, HEADING, PARA, CAPTION, CODE, LIST, FOOTNOTE, FIGURE, TABLE }

    /** Where the core has it, for reader_flow_copy's places: the window it was flowed in (its first page, 0-based, and its pages) and its index in that window's blocks. */
    var firstPage = 0
        internal set
    var pageCount = 0
        internal set
    var index = -1
        internal set

    /** On a run's first figure: the run of figures shown as one row of tiles (the core's grouping). */
    var run: Run? = null
        internal set

    /**
     * A run of figures (two or more, in one window): each figure's index in its window's blocks with its own caption's,
     * a caption under them all, and whether its tiles start at the right.
     */
    class Run(val figures: List<Pair<Int, Int?>>, val shared: Int?, val rtl: Boolean)

    /** A table's cell where it starts: over [rows] rows and [cols] kept columns from kept column [at]. */
    class Cell(val row: Int, val rows: Int, val at: Int, val cols: Int, val text: String)

    /** A run of text: its style, and a footnote it marks or a link it holds ([page] -1: none; [top] NaN: the page's top). */
    class Span(val text: String, val bold: Boolean, val italic: Boolean, val code: Boolean, val sup: Boolean, val note: Int?, val uri: String?, val page: Int, val top: Float)

    class ListItem(val depth: Int, val number: String?, val spans: List<Span>)

    /** A page's part of the block: its lines' boxes, four floats each (x0, y0, x1, y1). */
    class Source(val page: Int, val rects: FloatArray) {
        val lineCount get() = rects.size / 4
    }

    /** [bodySize]: the document's body text size in points (0: it has no text), to draw it at its page's scale to the text. */
    class Region(val page: Int, val x0: Float, val y0: Float, val x1: Float, val y1: Float, val bodySize: Float = 0f) {
        val width get() = x1 - x0
        val height get() = y1 - y0
    }

    /** Which block it is, the same whichever window flowed it: its page and its first line's place. */
    val key: String = run {
        val s = source.firstOrNull()?.rects
        val (x, y) = if (s != null && s.size >= 4) s[0] to s[1] else (region?.x0 ?: 0f) to (region?.y0 ?: 0f)
        "$page:${x.toInt()}:${y.toInt()}:$kind"
    }

    /** Its words as plain text (search, Contents). */
    val text: String
        get() = when (kind) {
            Kind.LIST -> items.joinToString("\n") { i -> i.spans.joinToString("") { it.text } }
            Kind.CODE -> lines.joinToString("\n")
            Kind.FIGURE -> alt.orEmpty()
            Kind.TABLE -> rows.joinToString("\n") { it.joinToString(" ") }
            else -> spans.joinToString("") { it.text }
        }
}

/** Pages [first] to [first] + [count] (0-based) flowed for reading, or null when cancelled or failed. */
fun Document.flow(first: Int, count: Int, cancel: Cancel): List<FlowBlock>? = withHandle(null) { h ->
    Native.flow(h, first, count, cancel.handle)
}?.let { json -> runCatching { Flow.parse(json) }.getOrNull() }

/**
 * reader_flow_copy: the text from [from] to [to] as copying gives it, the same on every platform (paragraphs a blank line
 * apart, list markers, footnote marks, tables as tab-separated rows), or null when cancelled or failed. Each place is
 * [firstPage, pageCount, block, piece, offset] (see Native.flowCopy); pageCount 0 is the document's start or end, -1 the
 * end of a block, piece or text. Off the main thread.
 */
fun Document.flowCopy(from: IntArray, to: IntArray, cancel: Cancel): String? = flowCopyWithHtml(from, to, cancel)?.first

/** [flowCopy]'s text and the same as HTML (headings, lists, tables with their merged cells), for the clipboard's rich text. */
fun Document.flowCopyWithHtml(from: IntArray, to: IntArray, cancel: Cancel): Pair<String, String>? =
    withHandle(null) { h -> Native.flowCopy(h, from, to, cancel.handle) }?.let { it.getOrNull(0)?.let { t -> t to (it.getOrNull(1) ?: "") } }

object Flow {
    private val RULED = setOf("lattice", "hybrid")

    fun parse(json: String): List<FlowBlock> {
        val flow = JSONObject(json)
        val blocks = flow.optJSONArray("blocks") ?: return emptyList()
        val body = flow.optDouble("body_size", 0.0).toFloat().takeIf { it.isFinite() } ?: 0f
        val first = flow.optInt("first_page", 1) - 1
        val count = flow.optInt("page_count")
        val parsed = (0 until blocks.length()).mapNotNull { i ->
            block(blocks.getJSONObject(i), body)?.also {
                it.firstPage = first
                it.pageCount = count
                it.index = i
            }
        }
        val at = parsed.associateBy { it.index }
        flow.optJSONArray("runs")?.let { runs ->
            for (k in 0 until runs.length()) {
                val r = runs.getJSONObject(k)
                val f = r.optJSONArray("figures") ?: continue
                val figures = (0 until f.length()).map { i -> f.getJSONArray(i).let { p -> p.getInt(0) to if (p.isNull(1)) null else p.getInt(1) } }
                val shared = if (r.has("shared") && !r.isNull("shared")) r.getInt("shared") else null
                figures.firstOrNull()?.let { at[it.first] }?.run = FlowBlock.Run(figures, shared, r.optBoolean("rtl"))
            }
        }
        return parsed
    }

    private fun rect(a: JSONArray?): FloatArray? =
        if (a == null || a.length() != 4) null else FloatArray(4) { a.getDouble(it).toFloat() }

    private fun spans(a: JSONArray?): List<FlowBlock.Span> = if (a == null) emptyList() else (0 until a.length()).map { i ->
        val s = a.getJSONObject(i)
        val link = s.optJSONObject("link")
        FlowBlock.Span(
            s.optString("text"), s.optBoolean("bold"), s.optBoolean("italic"), s.optBoolean("code"), s.optBoolean("sup"),
            if (s.has("note")) s.getInt("note") else null,
            link?.optString("uri")?.takeIf { link.has("uri") },
            if (link != null && link.has("page")) link.getInt("page") - 1 else -1,
            if (link != null && link.has("top")) link.getDouble("top").toFloat() else Float.NaN,
        )
    }

    private fun block(b: JSONObject, body: Float): FlowBlock? {
        val source = b.optJSONArray("source")?.let { a ->
            (0 until a.length()).mapNotNull { i ->
                val s = a.getJSONObject(i)
                if (!s.has("page")) return@mapNotNull null
                val r = s.optJSONArray("rects")
                val boxes = if (r == null) emptyList() else (0 until r.length()).mapNotNull { rect(r.optJSONArray(it)) }
                FlowBlock.Source(s.getInt("page") - 1, FloatArray(boxes.size * 4) { boxes[it / 4][it % 4] })
            }
        } ?: emptyList()
        val region = b.optJSONObject("region")?.let { r ->
            val rr = rect(r.optJSONArray("rect")) ?: return@let null
            if (!r.has("page")) null else FlowBlock.Region(r.getInt("page") - 1, rr[0], rr[1], rr[2], rr[3], body)
        }
        val page = if (b.has("page")) b.getInt("page") - 1 else source.firstOrNull()?.page ?: region?.page ?: 0
        val kind = when (b.optString("kind")) {
            "page" -> FlowBlock.Kind.PAGE
            "title" -> FlowBlock.Kind.TITLE
            "heading" -> FlowBlock.Kind.HEADING
            "caption" -> FlowBlock.Kind.CAPTION
            "code" -> FlowBlock.Kind.CODE
            "list" -> FlowBlock.Kind.LIST
            "footnote" -> FlowBlock.Kind.FOOTNOTE
            "figure" -> if (region != null) FlowBlock.Kind.FIGURE else FlowBlock.Kind.PARA
            "table" -> if (region != null) FlowBlock.Kind.TABLE else FlowBlock.Kind.PARA
            else -> FlowBlock.Kind.PARA
        }
        val items = b.optJSONArray("items")?.let { a ->
            (0 until a.length()).map { i ->
                val it = a.getJSONObject(i)
                val number = if (it.has("number")) it.get("number").toString() else null
                FlowBlock.ListItem(it.optInt("depth"), number, spans(it.optJSONArray("spans")))
            }
        } ?: emptyList()
        val lines = b.optJSONArray("lines")?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList()
        val rows = b.optJSONArray("rows")?.let { a -> (0 until a.length()).map { r -> a.getJSONArray(r).let { c -> (0 until c.length()).map { c.optString(it) } } } } ?: emptyList()
        val spans = spans(b.optJSONArray("spans"))
        // A block of unknown kind with no words of its own (and no region to draw) shows nothing.
        if (kind == FlowBlock.Kind.PARA && spans.isEmpty() && items.isEmpty() && lines.isEmpty()) return null
        val n = b.optInt("n")
        return FlowBlock(
            kind, page, source, spans, items, lines, region,
            alt = if (b.has("alt") && !b.isNull("alt")) b.getString("alt") else null,
            rows = rows, headerRows = b.optInt("header_rows"),
            merged = b.optJSONArray("merged")?.let { a -> (0 until a.length()).map { i -> a.getJSONArray(i).let { m -> IntArray(4) { m.optInt(it) } } } } ?: emptyList(),
            kept = b.optJSONArray("kept")?.let { a -> IntArray(a.length()) { a.optInt(it) } } ?: IntArray(0),
            cells = b.optJSONArray("cells")?.let { a ->
                (0 until a.length()).map { i -> a.getJSONObject(i).let { c -> FlowBlock.Cell(c.optInt("row"), c.optInt("rows", 1), c.optInt("at"), c.optInt("cols", 1), c.optString("text")) } }
            } ?: emptyList(),
            ruled = b.optString("method") in RULED,
            level = b.optInt("level", 2).coerceIn(1, 6), ordered = b.optBoolean("ordered"),
            empty = b.optBoolean("empty"), reflows = b.optBoolean("reflows", true),
            note = n, mark = if (b.has("mark")) b.getString("mark") else n.toString(),
        )
    }
}
