package reader.app

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.Immutable
import androidx.core.content.edit
import java.io.File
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
        r.openInputStream(uri)?.use { input -> tmp.outputStream().use { input.copyTo(it) } } ?: return
        if (!tmp.renameTo(f)) tmp.delete()
        prune()
    }

    /** Keeps the copies of the newest [COPIES] recents; a copy whose recent has gone goes too. */
    private fun prune() {
        val dir = File(context.filesDir, "opened")
        val files = dir.listFiles() ?: return
        val keep = list().map { copy(it.uri) }.filter { it.exists() }.take(COPIES).map { it.name }.toSet()
        for (f in files) if (f.name !in keep && !f.name.endsWith(".part")) f.delete()
    }

    private fun key(uri: Uri) = uri.toString().hashCode().toUInt()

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
