package reader.app

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.Immutable
import androidx.core.content.edit
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

/** A document opened before: where it is, what it's called, and where reading stopped. */
@Immutable
data class Recent(val uri: Uri, val name: String, val page: Int, val pages: Int, val opened: Long)

/**
 * The recent documents, newest first, in a small JSON list in shared preferences, and each one's
 * first page as a thumbnail in the cache. Called off the main thread.
 */
class Recents(private val context: Context) {
    private val prefs = context.getSharedPreferences("recents", Context.MODE_PRIVATE)

    fun list(): List<Recent> {
        val a = JSONArray(prefs.getString("list", "[]"))
        return List(a.length()) { i ->
            val o = a.getJSONObject(i)
            Recent(Uri.parse(o.getString("uri")), o.getString("name"), o.optInt("page"), o.optInt("pages"), o.optLong("opened"))
        }
    }

    fun put(r: Recent) {
        val list = listOf(r) + list().filter { it.uri != r.uri }
        save(list.take(MAX))
    }

    fun remove(uri: Uri) {
        save(list().filter { it.uri != uri })
        thumbnail(uri).delete()
    }

    fun find(uri: Uri) = list().firstOrNull { it.uri == uri }

    fun thumbnail(uri: Uri) = File(context.cacheDir, "thumbnails/${uri.toString().hashCode().toUInt()}.png")

    private fun save(list: List<Recent>) {
        val a = JSONArray()
        for (r in list) a.put(JSONObject().put("uri", r.uri.toString()).put("name", r.name).put("page", r.page).put("pages", r.pages).put("opened", r.opened))
        prefs.edit { putString("list", a.toString()) }
    }

    private companion object {
        const val MAX = 50
    }
}
