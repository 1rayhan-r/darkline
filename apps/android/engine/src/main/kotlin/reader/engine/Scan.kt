package reader.engine

import android.graphics.Bitmap
import java.io.Closeable
import java.nio.ByteBuffer
import java.nio.ByteOrder
import reader.ffi.Native

/**
 * A page of a scan (ReaderScanPageInfo): where it is in its photo ([corners], TL, TR, BR, BL, x
 * then y, normalised to the photo turned upright; null: the whole photo), where the detector
 * found it ([found], what Reset goes back to), its colour [mode] (Scan.AUTO...), the quarter
 * [turn]s added, the photo's [exif] degrees, how many recognised [words] it has, its bytes in
 * the file in each mode ([sizes], 0 until processed) and its size as a page in points.
 */
class ScanPageInfo(val corners: FloatArray?, val found: FloatArray?, val mode: Int, val turn: Int, val exif: Int, val words: Int, val sizes: LongArray, val width: Float, val height: Float) {
    val processed get() = sizes.any { it > 0 }

    internal companion object {
        const val SIZE = 120

        fun read(bytes: ByteArray): ScanPageInfo {
            val b = ByteBuffer.wrap(bytes).order(ByteOrder.nativeOrder())
            fun quad(at: Int) = FloatArray(8) { b.getFloat(at + it * 4) }
            return ScanPageInfo(
                corners = quad(0).takeIf { b.getInt(64) != 0 }, found = quad(32).takeIf { b.getInt(68) != 0 },
                mode = b.getInt(72), turn = b.getInt(76), exif = b.getInt(80), words = b.getInt(84),
                sizes = LongArray(3) { b.getLong(88 + it * 8) }, width = b.getFloat(112), height = b.getFloat(116),
            )
        }
    }
}

/**
 * A scan in progress (reader_scan_*), over its draft folder: every photo and change is on the
 * disk before its call returns, so a scan opened on the same folder later (after a close or a
 * crash) has every page. Its calls may take a while (processing a page, recognising its words):
 * off the main thread, one at a time.
 */
class Scan private constructor(private var handle: Long) : Closeable {
    val pageCount: Int get() = Native.scanPageCount(handle)

    fun page(i: Int): ScanPageInfo? = Native.scanPage(handle, i)?.let(ScanPageInfo::read)

    /** Keeps [jpeg] (the camera's, as it is) as a new page, or in place of page [replace]: its index, or -1. */
    fun add(jpeg: ByteArray, corners: FloatArray?, exif: Int, replace: Int = -1): Int = Native.scanAdd(handle, jpeg, corners, exif, replace)

    /** Attaches the detector's recent preview burst frames to page [i] for glare / low-light restoration. */
    fun attachBurst(i: Int, detector: Detector): Boolean = detector.nativeHandle != 0L && Native.scanAttachBurst(handle, i, detector.nativeHandle) == 0

    /** Non-destructive hint: true if a thumb/finger appears to cover printed text on page [i]. */
    fun thumbOverText(i: Int): Boolean = Native.scanThumbOverText(handle, i) == 1

    /** Applies a manual margin brush mask to page [i] (text-safe, 0 ink px touched); returns guarded share (0..1) or < 0 on error. */
    fun fillMargin(i: Int, mask: ByteArray, width: Int, height: Int): Float = Native.scanFillMargin(handle, i, mask, width, height)

    /** Clears any manual margin brush strokes on page [i], restoring the untouched original page. */
    fun clearMargin(i: Int): Boolean = Native.scanClearMargin(handle, i) == 0

    fun set(i: Int, corners: FloatArray?, mode: Int, turn: Int): Boolean = Native.scanSet(handle, i, corners, mode, turn) == 0

    fun move(from: Int, to: Int): Boolean = Native.scanMove(handle, from, to) == 0

    fun delete(i: Int): Boolean = Native.scanDelete(handle, i) == 0

    /** Page [i]'s photo in the draft: the camera's JPEG as it came (for its corners to be moved on). */
    fun photoPath(i: Int): String? = Native.scanPhotoPath(handle, i)

    /** The app's own note of where the pages go (JSON), kept in the draft. */
    var target: String?
        get() = Native.scanTarget(handle)
        set(v) {
            Native.scanSetTarget(handle, v)
        }

    /** Makes page [i] in every mode: its sizes and page size, or null (the status in [Native.lastStatus]). */
    fun process(i: Int, cancel: Cancel? = null): ScanPageInfo? = Native.scanProcess(handle, i, cancel?.handle ?: 0L)?.let(ScanPageInfo::read)

    /** Page [i] as it will be, upright, fitted to [maxWidth] x [maxHeight] (processed first if it isn't). */
    fun preview(i: Int, maxWidth: Int, maxHeight: Int): Bitmap? {
        val pixels = ByteBuffer.allocateDirect(maxWidth * maxHeight * 4)
        val size = IntArray(2)
        if (Native.scanPreview(handle, i, maxWidth, maxHeight, pixels, maxWidth * 4, RGBX, size) != 0 || size[0] <= 0 || size[1] <= 0) return null
        val bmp = Bitmap.createBitmap(maxWidth, size[1], Bitmap.Config.ARGB_8888)
        pixels.rewind()
        bmp.copyPixelsFromBuffer(pixels)
        return if (size[0] == maxWidth) bmp else Bitmap.createBitmap(bmp, 0, 0, size[0], size[1]).also { bmp.recycle() }
    }

    /** Recognises page [i]'s words (PP-OCR, once [OcrModels.use] has the models): seconds. */
    fun recognize(i: Int, languages: String?, cancel: Cancel? = null): Int = Native.scanRecognize(handle, i, languages, cancel?.handle ?: 0L)

    /** Every page, processed in its mode with its words, as a new document at [path]. */
    fun writePdf(path: String, cancel: Cancel? = null): Int = Native.scanWritePdf(handle, path, -1, cancel?.handle ?: 0L)

    internal val raw get() = handle

    /** Closes it; the draft stays. */
    override fun close() {
        if (handle != 0L) Native.scanClose(handle)
        handle = 0L
    }

    /** Closes it and deletes its draft (its pages are in a document now, or thrown away). */
    fun discard() {
        if (handle != 0L) Native.scanDiscard(handle)
        handle = 0L
    }

    companion object {
        // READER_SCAN_*.
        const val AUTO = 0
        const val TEXT = 1
        const val COLOUR = 2

        private const val RGBX = 2

        /** The scan whose draft is [dir] (made if it isn't there), or null (the status in [Native.lastStatus]). */
        fun open(dir: String): Scan? = Native.scanOpen(dir).takeIf { it != 0L }?.let(::Scan)
    }
}

/**
 * What the page detector saw in a frame: the page's [quad] (normalised to the upright frame) or
 * null, held [steady], too [small], too [dark], the [tip] with no page, and the [progress] (0 to 1)
 * towards steady as it's held still (it leaks rather than restarting over a frame of jitter).
 */
class Look(val quad: FloatArray?, val steady: Boolean, val small: Boolean, val dark: Boolean, val tip: Int, val progress: Float)

/** The live page detector for one camera (reader_detector_*): its smoothing spans frames, so one thread. */
class Detector : Closeable {
    private var handle = Native.detectorNew()
    internal val nativeHandle: Long get() = handle
    private val quad = FloatArray(8)

    /** [luma]: CameraX's plane 0 (direct); [rotation]: degrees the frame is turned from upright. Null when the detector can't run. */
    fun look(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, rotation: Int): Look? {
        if (handle == 0L) return null
        val f = Native.detectorLook(handle, luma, width, height, rowStride, rotation, quad)
        if (f < 0) return null
        return Look(if (f and FOUND != 0) quad.copyOf() else null, f and STEADY != 0, f and SMALL != 0, f and DARK != 0, (f shr 8) and 0xFF, ((f shr 16) and 0xFF) / 255f)
    }

    /** Full YUV 4:2:0 look (CameraX planes 0, 1, 2): enables colour silhouette detection and buffers preview burst frames. */
    fun lookYuv(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, cb: ByteBuffer?, cr: ByteBuffer?, uvStride: Int, uvPx: Int, rotation: Int): Look? {
        if (handle == 0L) return null
        val f = Native.detectorLookYuv(handle, luma, width, height, rowStride, cb, cr, uvStride, uvPx, rotation, quad)
        if (f < 0) return null
        return Look(if (f and FOUND != 0) quad.copyOf() else null, f and STEADY != 0, f and SMALL != 0, f and DARK != 0, (f shr 8) and 0xFF, ((f shr 16) and 0xFF) / 255f)
    }

    fun reset() {
        if (handle != 0L) Native.detectorReset(handle)
    }

    /** A page was just taken (Auto or the shutter): steady waits for a page turn or the camera moving, so it isn't taken twice. */
    fun taken() {
        if (handle != 0L) Native.detectorTaken(handle)
    }

    /** Pages from a page model the app runs on keyframes ([modelInput], [modelAnswer]) instead of the core's own search, or that again; either way from a fresh start. */
    fun useModel(on: Boolean) {
        if (handle != 0L) Native.detectorUseModel(handle, if (on) 1 else 0)
    }

    /** A keyframe's input for the model ([side] × [side] × 3 floats into [input]: the frame upright and letterboxed, RGB 0 to 1, channels last), from the planes [lookYuv] takes. */
    fun modelInput(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, cb: ByteBuffer?, cr: ByteBuffer?, uvStride: Int, uvPx: Int, rotation: Int, side: Int, input: FloatArray): Boolean =
        handle != 0L && Native.detectorModelInput(handle, luma, width, height, rowStride, cb, cr, uvStride, uvPx, rotation, side, input) == 0

    /** The model's six outputs for that input (channels last, [grid] a quarter of its side), for the next look: MODEL_*, or -1. */
    fun modelAnswer(hmA: FloatArray, hmB: FloatArray, offA: FloatArray, offB: FloatArray, masks: FloatArray, status: FloatArray, grid: Int): Int =
        if (handle == 0L) -1 else Native.detectorModelAnswer(handle, hmA, hmB, offA, offB, masks, status, grid)

    override fun close() {
        if (handle != 0L) Native.detectorFree(handle)
        handle = 0L
    }

    companion object {
        private const val FOUND = 1
        private const val STEADY = 2
        private const val SMALL = 4
        private const val DARK = 8

        // READER_TIP_*: what would help when there's no page.
        const val TIP_FOUND = 0
        const val TIP_DARK = 1
        const val TIP_BLURRY = 2
        const val TIP_LOW_CONTRAST = 3
        const val TIP_PARTLY_OUT = 4
        const val TIP_NO_PAGE = 5

        // READER_MODEL_*: what the page model saw on a keyframe.
        const val MODEL_NO_PAGE = 0
        const val MODEL_PAGE = 1
        const val MODEL_OUT = 2
    }
}

/** A text recognition model file: where it goes under the models folder, where it comes from, its SHA-256. */
class OcrModel(val index: Int, val path: String, val url: String, val sha256: String)

/** PP-OCR's model files (reader_ocr_*): fetched once, each checked against its SHA-256, then used. */
object OcrModels {
    fun list(): List<OcrModel> = List(Native.ocrModelCount()) { i -> Native.ocrModel(i)?.let { OcrModel(i, it[0], it[1], it[2]) } }.filterNotNull()

    /** Whether the file at [path] is model [m] (its SHA-256). */
    fun check(m: OcrModel, path: String): Boolean = Native.ocrCheckModel(m.index, path) == 0

    /** Recognition uses the models in [dir] (each at its path, every one checked). */
    fun use(dir: String): Boolean = Native.ocrSetModels(dir) == 0
}
