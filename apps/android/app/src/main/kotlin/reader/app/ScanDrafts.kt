package reader.app

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import androidx.core.graphics.createBitmap
import java.io.File
import java.io.FileOutputStream
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject

/**
 * A captured page as the camera gave it: its [file] (the JPEG, untouched), the page's [corners]
 * in it (TL, TR, BR, BL, x then y, normalised to the upright photo; null: the whole photo) and
 * those the detector [found] (Reset goes back to them), its
 * colour [mode] (SCAN_AUTO, SCAN_TEXT, SCAN_COLOUR), [turn] quarter turns the person added, and
 * [exif] degrees the photo is turned from upright (the camera's).
 */
class ScanPage(val name: String, val file: File, val corners: FloatArray?, val found: FloatArray?, val mode: Int, val turn: Int, val exif: Int) {
    fun with(corners: FloatArray? = this.corners, mode: Int = this.mode, turn: Int = this.turn) = ScanPage(name, file, corners, found, mode, turn, exif)
}

/** Where a scan goes: after page [after] (0-based) of the document at [uri] called [name]; or, with no target, a new document in Scans. */
class ScanTarget(val uri: String, val name: String, val after: Int)

/** A scan in progress: its pages, kept in [dir] as they're taken, until it's added or discarded. */
class ScanDraft(val id: String, val dir: File, val created: Long, val target: ScanTarget?, val pages: List<ScanPage>)

/**
 * The scans in progress, each a folder of the app's own (left out of backups): the photos as
 * the camera gave them and a manifest, every file synced to the disk before the page shows, so a
 * crash or a kill loses nothing taken. Off the main thread.
 */
class ScanDrafts(files: File) {
    private val root = File(files, "scan-drafts")

    fun list(): List<ScanDraft> = root.listFiles { f -> f.isDirectory }.orEmpty().mapNotNull { runCatching { read(it) }.getOrNull() }.sortedByDescending { it.created }

    fun create(target: ScanTarget?): ScanDraft {
        val id = System.currentTimeMillis().toString(36)
        val d = ScanDraft(id, File(root, id).apply { mkdirs() }, System.currentTimeMillis(), target, emptyList())
        write(d)
        return d
    }

    /** The photo [jpeg] written and synced, as page [n] (named once, never reused) of [draft]. */
    fun keep(draft: ScanDraft, n: Int, jpeg: ByteArray, corners: FloatArray?, exif: Int): ScanPage {
        val name = "page-%04d".format(n)
        val f = File(draft.dir, "$name.jpg")
        durable(f) { it.write(jpeg) }
        return ScanPage(name, f, corners, corners, SCAN_AUTO, 0, exif)
    }

    /** The manifest, written whole (a temporary file synced, then renamed over it). */
    fun write(d: ScanDraft) {
        val o = JSONObject().put("created", d.created)
        d.target?.let { o.put("target", JSONObject().put("uri", it.uri).put("name", it.name).put("after", it.after)) }
        o.put("pages", JSONArray().apply {
            for (p in d.pages) put(JSONObject().put("name", p.name).put("mode", p.mode).put("turn", p.turn).put("exif", p.exif).apply {
                p.corners?.let { c -> put("corners", JSONArray().apply { for (v in c) put(v.toDouble()) }) }
                p.found?.let { c -> put("found", JSONArray().apply { for (v in c) put(v.toDouble()) }) }
            })
        })
        durable(File(d.dir, MANIFEST)) { it.write(o.toString().toByteArray()) }
    }

    /** Gone: the folder and everything in it. */
    fun delete(d: ScanDraft) {
        d.dir.deleteRecursively()
    }

    /** Drops the photos no page names any more (a retake or a delete), once the manifest no longer has them. */
    fun tidy(d: ScanDraft) {
        val kept = d.pages.map { it.file.name }.toSet()
        d.dir.listFiles { f -> f.name.endsWith(".jpg") && f.name !in kept }?.forEach { it.delete() }
    }

    private fun read(dir: File): ScanDraft {
        val o = JSONObject(File(dir, MANIFEST).readText())
        val t = o.optJSONObject("target")?.let { ScanTarget(it.getString("uri"), it.getString("name"), it.getInt("after")) }
        val a = o.getJSONArray("pages")
        val pages = List(a.length()) { i ->
            val p = a.getJSONObject(i)
            val c = p.optJSONArray("corners")?.let { j -> FloatArray(8) { j.getDouble(it).toFloat() } }
            val f = p.optJSONArray("found")?.let { j -> FloatArray(8) { j.getDouble(it).toFloat() } }
            ScanPage(p.getString("name"), File(dir, p.getString("name") + ".jpg"), c, f, p.optInt("mode"), p.optInt("turn"), p.optInt("exif"))
        }.filter { it.file.exists() }
        return ScanDraft(dir.name, dir, o.getLong("created"), t, pages)
    }

    private companion object {
        const val MANIFEST = "manifest.json"

        /** [f] written whole and on the disk before this returns (a temporary file, synced, renamed). */
        fun durable(f: File, write: (FileOutputStream) -> Unit) {
            val tmp = File(f.path + ".tmp")
            FileOutputStream(tmp).use { out ->
                write(out)
                out.flush()
                out.fd.sync()
            }
            if (!tmp.renameTo(f)) throw java.io.IOException("can't keep " + f.name)
        }
    }
}

const val SCAN_AUTO = 0
const val SCAN_TEXT = 1
const val SCAN_COLOUR = 2

/**
 * A page's look before it's processed: the photo cut along its corners and straightened (a
 * perspective transform), at most [height] pixels high, turned upright and by its turns. Read
 * at a fraction of the photo's size: a 12 MP photo isn't decoded whole for a thumbnail.
 */
fun scanPreview(p: ScanPage, height: Int): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(p.file.path, bounds)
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
    val src = BitmapFactory.decodeFile(p.file.path, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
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

/** A page's photo turned upright (its camera's degrees), at most [long] pixels on its long side. */
fun scanPhoto(p: ScanPage, long: Int): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(p.file.path, bounds)
    var sample = 1
    while (max(bounds.outWidth, bounds.outHeight) / (sample * 2) >= long) sample *= 2
    val src = BitmapFactory.decodeFile(p.file.path, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
    if (p.exif % 360 == 0) return src
    val turned = Bitmap.createBitmap(src, 0, 0, src.width, src.height, Matrix().apply { postRotate(p.exif.toFloat()) }, true)
    src.recycle()
    return turned
}
