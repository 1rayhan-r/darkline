package reader.engine

import java.io.Closeable
import java.nio.ByteBuffer
import java.nio.ByteOrder
import reader.ffi.Native

/** A session's state after a change (ReaderEditState). */
class EditState(val revision: Long, val pageCount: Int, val pagesMoved: Boolean, val canUndo: Boolean, val canRedo: Boolean, val unsaved: Boolean, val journaled: Boolean)

/** What a change redrew: [rect] (x0, y0, x1, y1, page space) of [page], or the whole page. */
class Dirty(val page: Int, val whole: Boolean, val rect: FloatArray)

/** A change's outcome: the core's [status] (0: done), the state after it, what it redrew. */
class Change(val status: Int, val state: EditState, val dirty: List<Dirty>) {
    val ok get() = status == 0

    /** Whether it changed the document: done, or stopped part way (a restore whose later edits no longer apply). */
    val changed get() = ok || dirty.isNotEmpty()
}

/**
 * An annotation as edited now: [id] (stable through undo), [kind] (Edit.HIGHLIGHT...),
 * [abilities] (Edit.MOVABLE...), [rect] (x0, y0, x1, y1, page space), colour (r, g, b 0..1),
 * opacity, [width] (a line's, or a text box's text size), and a note's or text box's [text].
 */
class Annot(val page: Int, val id: Long, val kind: Int, val abilities: Int, val rect: FloatArray, val color: FloatArray, val opacity: Float, val width: Float, val text: String?) {
    val movable get() = abilities and Edit.MOVABLE != 0
    val resizable get() = abilities and Edit.RESIZABLE != 0
    val restylable get() = abilities and Edit.RESTYLABLE != 0
}

/** How a markup looks: colour (r, g, b 0..1), opacity, and width (a line's in points, a text box's text size). */
class Style(val r: Float, val g: Float, val b: Float, val opacity: Float, val width: Float) {
    internal fun array() = floatArrayOf(r, g, b, opacity, width)
}

/**
 * An edit session on a document (reader_edit_*, the desktop's editing): every change is journaled
 * in the app's own folder as it's made, so a session that ends without saving (a crash, a kill)
 * is offered back the next time ([recoverable]). The core serialises its calls, and each may
 * write the journal: off the main thread, one at a time.
 */
class Edit private constructor(private var handle: Long) : Closeable {
    private val state = LongArray(7)

    /** Edits a journal holds from a session that ended without saving them (0: none). */
    fun recoverable(): Int = Native.editRecoverable(handle)

    fun recover() = change(Native.editRecover(handle))

    fun discard() = change(Native.editDiscard(handle))

    fun state(): EditState {
        Native.editState(handle, state)
        return EditState(state[0], state[1].toInt(), state[2] != 0L, state[3] != 0L, state[4] != 0L, state[5] != 0L, state[6] != 0L)
    }

    /** The document as edited now, to render and read (a new handle: the caller closes it). */
    fun document(): Document? = Document.adopt(Native.editDocument(handle))

    fun undo() = change(Native.editUndo(handle))

    fun redo() = change(Native.editRedo(handle))

    /** Marks [selection]'s text ([HIGHLIGHT], [UNDERLINE] or [STRIKE]): a step to undo, whatever pages it covers. */
    fun markSelection(selection: TextSelection, kind: Int, style: Style) = change(selection.withHandle { Native.editMarkSelection(handle, it, kind, style.array()) })

    /** [points]: x, y, pressure per point; [strokes]: points a stroke. */
    fun addInk(page: Int, points: FloatArray, strokes: IntArray, style: Style) = change(Native.editAddInk(handle, page, points, strokes, style.array()))

    fun addNote(page: Int, x: Float, y: Float, text: String?, style: Style) = change(Native.editAddNote(handle, page, x, y, text, style.array()))

    /** [SQUARE] from corner to corner, or [ARROW] from its tail to its head. */
    fun addShape(page: Int, kind: Int, x0: Float, y0: Float, x1: Float, y1: Float, style: Style) = change(Native.editAddShape(handle, page, kind, x0, y0, x1, y1, style.array()))

    /** Status [UNSUPPORTED] when the text has letters the box's font lacks. */
    fun addTextBox(page: Int, x0: Float, y0: Float, x1: Float, y1: Float, text: String, style: Style) = change(Native.editAddTextBox(handle, page, x0, y0, x1, y1, text, style.array()))

    /** [page]'s annotations, bottom to top. */
    fun annots(page: Int): List<Annot> {
        val a = Native.editAnnots(handle, page)
        if (a == 0L) return emptyList()
        try {
            val items = (Native.annotsItems(a) as ByteBuffer?)?.order(ByteOrder.nativeOrder()) ?: return emptyList()
            val strings = (Native.annotsStrings(a) as ByteBuffer?)?.let { bytes(it) } ?: ByteArray(0)
            return List(items.capacity() / ANNOT) { i ->
                val b = i * ANNOT
                val off = items.getInt(b + 52)
                val len = items.getInt(b + 56)
                Annot(
                    page, items.getLong(b), items.getInt(b + 8), items.getInt(b + 12),
                    FloatArray(4) { items.getFloat(b + 16 + it * 4) },
                    FloatArray(3) { items.getFloat(b + 32 + it * 4) }, items.getFloat(b + 44), items.getFloat(b + 48),
                    if (len > 0 && off + len <= strings.size) String(strings, off, len, Charsets.UTF_8) else null,
                )
            }
        } finally {
            Native.annotsFree(a)
        }
    }

    /** The topmost annotation under the point (page space), or null. */
    fun hit(page: Int, x: Float, y: Float): Annot? {
        val id = Native.editHit(handle, page, x, y)
        if (id == 0L) return null
        return annots(page).firstOrNull { it.id == id }
    }

    /** Moves (same size) or stretches annotation [id] to [rect]. */
    fun move(page: Int, id: Long, rect: FloatArray) = change(Native.editMoveAnnot(handle, page, id, rect[0], rect[1], rect[2], rect[3]))

    /** A new look, and for a note or text box new [text] (null keeps it). */
    fun restyle(page: Int, id: Long, style: Style, text: String?) = change(Native.editRestyleAnnot(handle, page, id, style.array(), text))

    fun delete(page: Int, ids: LongArray) = change(Native.editDeleteAnnots(handle, page, ids))

    /** Saves into the file [fd] is open on, read and write (the caller closes it after). */
    fun save(fd: Int) = change(Native.editSave(handle, fd, null))

    /** Saves to a new file [fd] (emptied first) and goes on from it, journaled as [key]. */
    fun saveAs(fd: Int, key: String) = change(Native.editSaveAs(handle, null, fd, key, null))

    override fun close() {
        if (handle != 0L) Native.editEnd(handle)
        handle = 0L
    }

    private fun change(status: Int): Change {
        val dirty = Native.editDirty(handle)?.let { ByteBuffer.wrap(it).order(ByteOrder.nativeOrder()) }
        val list = if (dirty == null) emptyList() else List(dirty.capacity() / DIRTY) { i ->
            val b = i * DIRTY
            Dirty(dirty.getInt(b), dirty.getInt(b + 4) != 0, FloatArray(4) { dirty.getFloat(b + 8 + it * 4) })
        }
        return Change(status, state(), list)
    }

    companion object {
        // READER_MARKUP_*.
        const val HIGHLIGHT = 1
        const val UNDERLINE = 2
        const val STRIKE = 3
        const val NOTE = 4
        const val INK = 5
        const val SQUARE = 6
        const val ARROW = 7
        const val TEXT_BOX = 8

        // READER_ANNOT_*.
        const val MOVABLE = 1
        const val RESIZABLE = 2
        const val RESTYLABLE = 4

        /** READER_STATUS_UNSUPPORTED: a text box's text has letters its font lacks. */
        const val UNSUPPORTED = 8

        private const val ANNOT = 64 // id, kind, abilities, rect, style, text_offset, text_len (8-aligned)
        private const val DIRTY = 24 // page, whole, rect

        /**
         * Begins editing [doc] (opened from a descriptor or a path), journaled in [journalDir] under
         * [key] (the document's URI: the same name across launches); null if the core can't.
         */
        fun begin(doc: Document, password: String?, journalDir: String, key: String): Edit? {
            val bytes = password?.encodeToByteArray()
            try {
                val h = doc.withHandle(0L) { Native.editBegin(it, bytes, journalDir, key) }
                return if (h == 0L) null else Edit(h)
            } finally {
                bytes?.fill(0)
            }
        }

        private fun bytes(b: ByteBuffer) = ByteArray(b.capacity()).also { b.duplicate().apply { position(0) }.get(it) }
    }
}
