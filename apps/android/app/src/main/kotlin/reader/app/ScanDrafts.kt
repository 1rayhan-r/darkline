package reader.app

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import androidx.core.graphics.createBitmap
import java.io.File
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt
import org.json.JSONObject
import reader.engine.Scan

/**
 * A page of a scan as the screens show it: its [corners] in its photo (TL, TR, BR, BL, x then y,
 * normalised to the photo turned upright; null: the whole photo), those the detector [found]
 * (Reset goes back to them), its colour [mode] (Scan.AUTO, TEXT, COLOUR), the quarter [turn]s
 * added, and the photo's [exif] degrees. Immutable: a change is a new page (its look and sizes
 * are made again); [photo] names the photo it was taken as, for the corner editor.
 */
class ScanPage(val photo: Long, val corners: FloatArray?, val found: FloatArray?, val mode: Int, val turn: Int, val exif: Int) {
    fun with(corners: FloatArray? = this.corners, mode: Int = this.mode, turn: Int = this.turn) = ScanPage(photo, corners, found, mode, turn, exif)

    companion object {
        private val next = AtomicLong(1)

        /** A name for a photo taken now. */
        fun newPhoto() = next.getAndIncrement()
    }
}

/** Where a scan goes: after page [after] (0-based) of the document at [uri] called [name]; or, with no target, a new document in Scans. */
class ScanTarget(val uri: String, val name: String, val after: Int) {
    fun json(): String = JSONObject().put("uri", uri).put("name", name).put("after", after).toString()

    companion object {
        fun parse(json: String?): ScanTarget? = json?.let { runCatching { JSONObject(it).let { o -> ScanTarget(o.getString("uri"), o.getString("name"), o.getInt("after")) } }.getOrNull() }
    }
}

/** A scan closed before its pages went anywhere: its draft folder, when it began, where it's for, how many pages. */
class ScanDraft(val id: String, val dir: File, val created: Long, val target: ScanTarget?, val pages: Int)

/**
 * The scans in progress, each a draft folder of the app's own (left out of backups) that the
 * core keeps (reader_scan_*: the photos as the camera gave them, synced before a page shows, and
 * the manifest). Off the main thread.
 */
class ScanDrafts(files: File) {
    private val root = File(files, "scan-drafts")

    fun dir(id: String) = File(root, id)

    /** Each draft with a page, newest first. */
    fun list(): List<ScanDraft> = root.listFiles { f -> f.isDirectory }.orEmpty().mapNotNull { dir ->
        Scan.open(dir.path)?.use { s -> s.pageCount.takeIf { it > 0 }?.let { ScanDraft(dir.name, dir, created(dir.name), ScanTarget.parse(s.target), it) } }
    }.sortedByDescending { it.created }

    /** A new draft for [target]: its id and its open scan. */
    fun create(target: ScanTarget?): Pair<String, Scan>? {
        val id = System.currentTimeMillis().toString(36)
        val s = Scan.open(dir(id).path) ?: return null
        target?.let { s.target = it.json() }
        return id to s
    }

    /**
     * The draft's first page as Home shows it, at most [height] pixels high: the small look the
     * scanner keeps in the draft (one left before its first page was made: made here, then kept).
     */
    fun look(d: ScanDraft, height: Int): Bitmap? {
        val f = File(d.dir, LOOK)
        if (f.exists()) BitmapFactory.decodeFile(f.path)?.let { return it }
        val made = Scan.open(d.dir.path)?.use { it.preview(0, height * 3 / 4, height) } ?: return null
        runCatching { keepLook(d.id, made) }
        return made
    }

    /** [look] as draft [id]'s first page for Home: written beside, then renamed over the last. */
    fun keepLook(id: String, look: Bitmap) {
        val f = File(dir(id), LOOK)
        val tmp = File(f.path + ".tmp")
        tmp.outputStream().use { look.compress(Bitmap.CompressFormat.JPEG, 85, it) }
        tmp.renameTo(f)
    }

    /** Gone: its folder and everything in it. */
    fun delete(d: ScanDraft) {
        Scan.open(d.dir.path)?.discard() ?: d.dir.deleteRecursively()
    }

    /** When draft [id] began (its name is the time, base 36). */
    private fun created(id: String) = id.toLongOrNull(36) ?: 0L

    private companion object {
        /** Home's look of a draft's first page, kept in its folder (the core keeps only its photos and manifest there). */
        const val LOOK = "home-look.jpg"
    }
}

/**
 * A page's look while the core makes it: its photo ([jpeg]) cut along its corners and
 * straightened (a perspective transform), at most [height] pixels high, turned upright and by its
 * turns. Read at a fraction of the photo's size: a 12 MP photo isn't decoded whole for a thumbnail.
 */
fun scanPreview(jpeg: ByteArray, p: ScanPage, height: Int): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, bounds)
    if (bounds.outWidth <= 0) return null
    // The photo upright: its size once turned by the camera's degrees.
    val sideways = p.exif % 180 != 0
    val uw = if (sideways) bounds.outHeight else bounds.outWidth
    val uh = if (sideways) bounds.outWidth else bounds.outHeight
    val c = p.corners ?: floatArrayOf(0f, 0f, 1f, 0f, 1f, 1f, 0f, 1f)
    // The page's size in the upright photo, from its sides.
    val pw = max(hypot((c[2] - c[0]) * uw, (c[3] - c[1]) * uh), hypot((c[4] - c[6]) * uw, (c[5] - c[7]) * uh))
    val ph = max(hypot((c[6] - c[0]) * uw, (c[7] - c[1]) * uh), hypot((c[4] - c[2]) * uw, (c[5] - c[3]) * uh))
    var sample = 1
    while (ph / (sample * 2) >= height) sample *= 2
    val src = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
    val sw = src.width.toFloat()
    val sh = src.height.toFloat()
    // From the upright photo's normalised points to the stored photo's pixels.
    fun stored(x: Float, y: Float): Pair<Float, Float> = when (p.exif) {
        90 -> (y * sw) to ((1 - x) * sh)
        180 -> ((1 - x) * sw) to ((1 - y) * sh)
        270 -> ((1 - y) * sw) to (x * sh)
        else -> (x * sw) to (y * sh)
    }
    val k = height / max(1f, ph)
    var w = max(1, (pw * k).roundToInt())
    var h = max(1, (ph * k).roundToInt())
    val from = FloatArray(8)
    for (i in 0 until 4) stored(c[i * 2], c[i * 2 + 1]).let { (x, y) -> from[i * 2] = x; from[i * 2 + 1] = y }
    val m = Matrix()
    if (!m.setPolyToPoly(from, 0, floatArrayOf(0f, 0f, w.toFloat(), 0f, w.toFloat(), h.toFloat(), 0f, h.toFloat()), 0, 4)) {
        src.recycle()
        return null
    }
    // The person's turns, about the page's middle.
    val q = ((p.turn % 4) + 4) % 4
    if (q != 0) {
        m.postRotate(90f * q, w / 2f, h / 2f)
        if (q % 2 == 1) {
            m.postTranslate((h - w) / 2f, (w - h) / 2f)
            val t = w; w = h; h = t
        }
    }
    val out = createBitmap(w, h)
    Canvas(out).apply {
        drawColor(android.graphics.Color.WHITE)
        drawBitmap(src, m, Paint(Paint.FILTER_BITMAP_FLAG))
    }
    src.recycle()
    return out
}

/** A photo ([jpeg]) turned upright by its camera's [exif] degrees, at most [long] pixels on its long side. */
fun scanPhoto(jpeg: ByteArray, exif: Int, long: Int): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, bounds)
    var sample = 1
    while (max(bounds.outWidth, bounds.outHeight) / (sample * 2) >= long) sample *= 2
    val src = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
    if (exif % 360 == 0) return src
    val turned = Bitmap.createBitmap(src, 0, 0, src.width, src.height, Matrix().apply { postRotate(exif.toFloat()) }, true)
    src.recycle()
    return turned
}
