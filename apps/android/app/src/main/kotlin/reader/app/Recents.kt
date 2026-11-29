package reader.app

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.Immutable
import androidx.core.content.edit
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import org.json.JSONArray
import org.json.JSONObject

/** A document opened before: where it is, what it's called, and where reading stopped ([page], [offset] points down it). */
@Immutable
data class Recent(val uri: Uri, val name: String, val page: Int, val pages: Int, val opened: Long, val offset: Float = 0f, val from: String? = null)

/**
 * The recent documents, newest first, in a small JSON list in shared preferences, and each one's
 * first page as a thumbnail in the cache. Called off the main thread.
 *
 * A document another app handed over for a moment (its grant ends with the activity) is copied
 * into the app's files, for the newest [COPIES] such recents up to [COPY_LIMIT] each; the rest
 * keep their thumbnail and ask to be opened again from where they're stored.
 */
class Recents(private val context: Context) {
    private val prefs = context.getSharedPreferences("recents", Context.MODE_PRIVATE)

    fun list(): List<Recent> {
        val a = JSONArray(prefs.getString("list", "[]"))
        return List(a.length()) { i ->
            val o = a.getJSONObject(i)
            Recent(Uri.parse(o.getString("uri")), o.getString("name"), o.optInt("page"), o.optInt("pages"), o.optLong("opened"), o.optDouble("offset", 0.0).toFloat(), o.optString("from").ifEmpty { null })
        }
    }

    fun put(r: Recent) {
        val list = listOf(r) + list().filter { it.uri != r.uri }
        save(list.take(MAX))
        for (old in list.drop(MAX)) forget(old.uri)
        prune()
    }

    fun remove(uri: Uri) {
        save(list().filter { it.uri != uri })
        forget(uri)
    }

    private fun forget(uri: Uri) {
        thumbnail(uri).delete()
        copy(uri).delete()
    }

    fun copy(uri: Uri) = File(context.filesDir, "opened/${key(uri)}.pdf")

    /** Copies the file behind [uri] (readable now) for reopening once the grant has gone. */
    fun keepCopy(uri: Uri) {
        val f = copy(uri)
        f.parentFile?.mkdirs()
        val tmp = File(f.path + ".part")
        val r = context.contentResolver
        val size = r.openFileDescriptor(uri, "r")?.use { it.statSize } ?: return
        if (size > COPY_LIMIT) return
        // Counted as it's copied too: a stream of unknown length (a pipe's size is -1) past the limit isn't kept.
        val whole = r.openInputStream(uri)?.use { input -> tmp.outputStream().use { copyAtMost(input, it, COPY_LIMIT) } } ?: return
        if (!whole || !tmp.renameTo(f)) tmp.delete()
        prune()
    }

    /**
     * Keeps the copies of the newest [COPIES] recents; a copy whose recent has gone goes too, and
     * so does a thumbnail (one named as before keys were hashes of the whole address, too).
     */
    private fun prune() {
        val recents = list()
        File(context.filesDir, "opened").listFiles()?.let { files ->
            val keep = recents.map { copy(it.uri) }.filter { it.exists() }.take(COPIES).map { it.name }.toSet()
            for (f in files) if (f.name !in keep && !f.name.endsWith(".part")) f.delete()
        }
        File(context.cacheDir, "thumbnails").listFiles()?.let { files ->
            val keep = recents.map { thumbnail(it.uri).name }.toSet()
            for (f in files) if (f.name !in keep) f.delete()
        }
    }

    /** A document's name among the copies and thumbnails: its address's SHA-256 (128 bits of it), so no two share one. */
    private fun key(uri: Uri): String =
        MessageDigest.getInstance("SHA-256").digest(uri.toString().toByteArray()).take(16).joinToString("") { "%02x".format(it) }

    /** Copies [input] to [out] unless it's longer than [limit] bytes: whether it all went. */
    private fun copyAtMost(input: InputStream, out: OutputStream, limit: Long): Boolean {
        val buf = ByteArray(1 shl 16)
        var total = 0L
        while (true) {
            val n = input.read(buf)
            if (n < 0) return true
            total += n
            if (total > limit) return false
            out.write(buf, 0, n)
        }
    }

    fun find(uri: Uri) = list().firstOrNull { it.uri == uri }

    fun thumbnail(uri: Uri) = File(context.cacheDir, "thumbnails/${key(uri)}.png")

    private fun save(list: List<Recent>) {
        val a = JSONArray()
        for (r in list) a.put(JSONObject().put("uri", r.uri.toString()).put("name", r.name).put("page", r.page).put("pages", r.pages).put("opened", r.opened).put("offset", r.offset.toDouble()).put("from", r.from ?: ""))
        prefs.edit { putString("list", a.toString()) }
    }

    private companion object {
        const val MAX = 50
        const val COPIES = 10
        const val COPY_LIMIT = 512L shl 20
    }
}
