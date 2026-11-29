package reader.ffi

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
    const val ABI = 1

    init {
        System.loadLibrary(BuildConfig.NATIVE_LIB)
    }

    external fun abiVersion(): Int
    external fun lastStatus(): Int
    external fun lastError(): String
    external fun openPath(path: String, password: String?): Long
    external fun openBytes(data: ByteBuffer, password: String?): Long
    /** Dups [fd]: the caller closes its own right after. Large files are mapped, not copied. */
    external fun openFd(fd: Int, password: String?): Long
    external fun close(doc: Long)
    external fun pageCount(doc: Long): Int
    external fun pageSize(doc: Long, page: Int, size: FloatArray): Int
    external fun cancelNew(): Long
    external fun cancel(cancel: Long)
    external fun cancelFree(cancel: Long)
    /** The status, | 0x10000 when the render was cut short at its budget. */
    external fun render(doc: Long, page: Int, scale: Float, x: Int, y: Int, width: Int, height: Int, pixels: ByteBuffer, stride: Int, cancel: Long, flags: Int): Int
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
}
