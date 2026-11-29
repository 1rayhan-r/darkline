package reader.ffi

import android.graphics.Bitmap
import java.nio.ByteBuffer
import reader.engine.BuildConfig

/**
 * The Rust core's C interface (crates/ffi), whose JNI shim registers these natives on this class
 * when the library loads; the declarations are the shim's (crates/ffi/src/jni.rs). Handles are
 * longs (0 when a call failed: [lastStatus] and [lastError] say why); results come back as direct
 * buffers over the core's memory, valid until freed, read in native byte order with the header's
 * record layouts (crates/ffi/include/reader.h). Every call does real work: none runs on the main
 * thread.
 */
object Native {
    /** The C interface version this app reads (READER_ABI_VERSION). */
    const val ABI = 2

    init {
        System.loadLibrary(BuildConfig.NATIVE_LIB)
    }

    external fun abiVersion(): Int
    external fun lastStatus(): Int
    external fun lastError(): String
    /**
     * Passwords are UTF-8 bytes the shim copies only into memory it wipes; wipe the array after the
     * call. 0 with [lastStatus] PASSWORD_NEEDED (10) or PASSWORD_WRONG (11): ask, and open again.
     */
    external fun openPath(path: String, password: ByteArray?): Long
    external fun openBytes(data: ByteBuffer, password: ByteArray?): Long
    /** Dups [fd]: the caller closes its own right after. Large files are mapped, not copied. */
    external fun openFd(fd: Int, password: ByteArray?): Long
    external fun close(doc: Long)
    external fun pageCount(doc: Long): Int
    external fun pageSize(doc: Long, page: Int, size: FloatArray): Int
    /**
     * Every page's width and height pairs into [sizes]: the status, | 0x10000 when exact. Quick unless
     * [flags] has READER_PAGE_SIZES_EXACT (1): a long document gives the first page's size to all but
     * [exactPages]; ask again with the flag from a worker.
     */
    external fun pageSizes(doc: Long, flags: Int, exactPages: IntArray?, sizes: FloatArray): Int
    /** How the file asks to be laid out: READER_HINT_TWO_PAGES 1, COVER_ALONE 2, RIGHT_TO_LEFT 4. */
    external fun pageHints(doc: Long): Int
    external fun cancelNew(): Long
    external fun cancel(cancel: Long)
    external fun cancelFree(cancel: Long)
    /**
     * The status, | 0x10000 when the render was cut short at its budget, | 0x20000 when every pixel is
     * the first one's (show that colour). [flags]: READER_RENDER_RGBX (2) for opaque pixels, white past
     * the page's edge (a Bitmap with setHasAlpha(false)).
     */
    external fun render(doc: Long, page: Int, scale: Float, x: Int, y: Int, width: Int, height: Int, pixels: ByteBuffer, stride: Int, cancel: Long, flags: Int): Int
    /** As [render], straight into an ARGB_8888 [bitmap]'s pixels at its top-left (locked for the call): no copy. */
    external fun renderBitmap(doc: Long, page: Int, scale: Float, x: Int, y: Int, width: Int, height: Int, bitmap: Bitmap, cancel: Long, flags: Int): Int
    external fun thumbnail(doc: Long, page: Int, maxWidth: Int, maxHeight: Int, pixels: ByteBuffer, stride: Int, cancel: Long, size: IntArray): Int
    external fun textOpen(doc: Long, page: Int): Long
    external fun textChars(text: Long): ByteBuffer
    external fun textLines(text: Long): ByteBuffer
    external fun textWords(text: Long): ByteBuffer
    external fun textUtf8(text: Long): ByteBuffer
    external fun textRange(text: Long, start: Int, end: Int): String
    external fun textFree(text: Long)
    external fun search(doc: Long, query: String, flags: Int, firstPage: Int, pageCount: Int, maxHits: Int, cancel: Long): Long
    external fun searchHits(search: Long): ByteBuffer
    external fun searchRects(search: Long): ByteBuffer
    external fun searchFree(search: Long)
    external fun outlineOpen(doc: Long): Long
    external fun outlineItems(outline: Long): ByteBuffer
    external fun outlineStrings(outline: Long): ByteBuffer
    external fun outlineFree(outline: Long)
    external fun linksOpen(doc: Long, page: Int): Long
    external fun linksItems(links: Long): ByteBuffer
    external fun linksStrings(links: Long): ByteBuffer
    external fun linksFree(links: Long)
    external fun setMemoryBudget(bytes: Long)
    /** READER_TRIM_MODERATE 1, READER_TRIM_ALL 2. */
    external fun trim(level: Int)
    external fun selectionNew(doc: Long): Long
    external fun selectionFree(selection: Long)
    /** [granularity]: READER_SELECT_CHAR 0, WORD 1, LINE 2; [x], [y] in page space. */
    external fun selectionStart(selection: Long, page: Int, x: Float, y: Float, granularity: Int): Int
    external fun selectionExtend(selection: Long, page: Int, x: Float, y: Float): Int
    /** [end]: READER_SELECTION_START 0, END 1 (a handle dragged). */
    external fun selectionMove(selection: Long, end: Int, page: Int, x: Float, y: Float): Int
    external fun selectionAll(selection: Long): Int
    external fun selectionClear(selection: Long)
    /** 1 when it covers text; [range]: startPage, startIndex, endPage, endIndex. */
    external fun selectionRange(selection: Long, range: IntArray): Int
    /** A search handle (searchHits, searchRects, searchFree): one hit per page in view. */
    external fun selectionRects(selection: Long, firstPage: Int, pageCount: Int): Long
    external fun selectionText(selection: Long): String?
}
