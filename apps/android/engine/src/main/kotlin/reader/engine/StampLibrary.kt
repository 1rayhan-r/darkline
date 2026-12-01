package reader.engine

import android.graphics.Bitmap
import java.io.Closeable
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import reader.ffi.Native

/**
 * The stamps one has made, the same library as the desktop's and iOS's (reader-ops' edit/stamps.rs,
 * through reader_stamps_*): a folder of the app's own. The standard stamps (Approved, Draft…) aren't
 * in it; each is drawn with its word in the app's language, [name] and the date. The core locks it,
 * so any thread may use it.
 */
class StampLibrary private constructor(private var handle: Long) : Closeable {
    /** One of the person's own: its [id] (what [Edit.placeStamp] takes), [label], and whether it's an [image]. */
    class Mine(val id: String, val label: String, val image: Boolean)

    internal fun <T> use(f: (Long) -> T): T = f(handle)

    fun mine(): List<Mine> = List(Native.stampsCount(handle)) { i ->
        Mine(Native.stampsId(handle, i) ?: "", Native.stampsLabel(handle, i) ?: "", Native.stampsKind(handle, i) == Native.STAMP_IMAGE)
    }

    var name: String
        get() = Native.stampsName(handle)
        set(v) { Native.stampsSetName(handle, v) }

    /** A stamp of words: {date}, {name}, {page} and {pages} filled in when placed; [color] r, g, b 0..1; [border] Native.STAMP_BORDER_*. */
    fun addWords(label: String?, text: String, color: FloatArray, border: Int): Int = Native.stampsAddWords(handle, label, text, color, border)

    /** An image stamp from a PNG, JPEG or PDF file's bytes; [paperOut] takes a photo's paper out, else its own transparency is kept. */
    fun addImage(label: String?, bytes: ByteArray, paperOut: Boolean): Int {
        val b = ByteBuffer.allocateDirect(bytes.size).put(bytes)
        b.flip()
        return Native.stampsAddImage(handle, label, b, paperOut, 1f)
    }

    fun remove(id: String): Int = Native.stampsRemove(handle, id)

    fun export(to: File): Int = Native.stampsExport(handle, to.path)

    /** How many were added (those already here skipped), or -1. */
    fun import(from: File): Int = Native.stampsImport(handle, from.path)

    /** Stamp [key] drawn [height] pixels tall (at most [maxWidth] wide), its fields from [fill], or null. */
    fun picture(key: String, fill: Array<String?>, height: Int, maxWidth: Int = height * 8): Bitmap? {
        val size = IntArray(2)
        if (Native.stampsRender(handle, key, fill, height, maxWidth, null, 0, size) != 0) return null
        val (w, h) = size[0] to size[1]
        if (w <= 0 || h <= 0) return null
        val px = ByteBuffer.allocateDirect(w * h * 4).order(ByteOrder.nativeOrder())
        if (Native.stampsRender(handle, key, fill, height, maxWidth, px, w * 4, size) != 0) return null
        // Premultiplied RGBA: ARGB_8888's own memory order.
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        px.rewind()
        bmp.copyPixelsFromBuffer(px)
        return bmp
    }

    override fun close() {
        if (handle != 0L) Native.stampsFree(handle)
        handle = 0L
    }

    companion object {
        /** The library in [dir] (made when a stamp is first kept), or null. */
        fun open(dir: File): StampLibrary? = Native.stampsOpen(dir.path).takeIf { it != 0L }?.let(::StampLibrary)

        /** The standard stamps' ids, in the sheet's order. */
        val STANDARD = listOf("approved", "rejected", "draft", "final", "confidential", "received", "reviewed", "for-comment")
    }
}
