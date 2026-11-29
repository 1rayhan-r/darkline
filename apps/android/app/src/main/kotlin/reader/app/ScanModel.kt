package reader.app

import android.app.Application
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * A scan in progress: its draft (every page on the disk before it shows), the pages' looks,
 * and what the camera sees now. The draft's files are written on one thread of their own, in
 * the order they're made.
 */
class ScanModel(app: Application) : AndroidViewModel(app) {
    private val drafts = ScanDrafts(app.filesDir)
    private val disk = Dispatchers.IO.limitedParallelism(1)
    private var draft: ScanDraft? = null
    private var next = 1

    private val _target = MutableStateFlow<ScanTarget?>(null)
    /** Where the pages go: after a page of an open document, or (null) a new document in Scans. */
    val target: StateFlow<ScanTarget?> = _target

    private val _pages = MutableStateFlow<List<ScanPage>>(emptyList())
    val pages: StateFlow<List<ScanPage>> = _pages

    private val _thumbs = MutableStateFlow<Map<ScanPage, ImageBitmap>>(emptyMap())
    /** Each page's look, straightened from its photo, by page (a page changed is a new one). */
    val thumbs: StateFlow<Map<ScanPage, ImageBitmap>> = _thumbs

    private val _sizes = MutableStateFlow<Map<ScanPage, LongArray>>(emptyMap())
    /** Each page's size in the file in each mode (Auto, Text, Colour), once the core has made it. */
    val sizes: StateFlow<Map<ScanPage, LongArray>> = _sizes

    private val _seen = MutableStateFlow(Seen(null, false, false, false))
    val seen: StateFlow<Seen> = _seen

    private val _busy = MutableStateFlow(false)
    /** A still is being taken: the shutter answers again when it's kept. */
    val busy: StateFlow<Boolean> = _busy

    /** The page the next still replaces (Retake), or null: it's added. */
    var retaking: Int? = null

    private var begun = false

    /** Starts a scan for [target], or goes on with the draft [resume] (its pages, its target). */
    fun begin(target: ScanTarget?, resume: String?) {
        if (begun) return
        begun = true
        _target.value = target
        if (resume == null) return
        viewModelScope.launch(disk) {
            val d = drafts.list().firstOrNull { it.id == resume } ?: return@launch
            draft = d
            next = d.pages.maxOfOrNull { it.name.removePrefix("page-").toIntOrNull() ?: 0 }?.plus(1) ?: 1
            withContext(Dispatchers.Main) {
                _target.value = d.target
                _pages.value = d.pages
            }
            d.pages.forEach { look(it) }
        }
    }

    /** From the camera's analysis thread. */
    fun saw(s: Seen) {
        _seen.value = s
    }

    /** A still taken: written and synced, the manifest too, then shown (its look made from it). */
    fun keep(jpeg: ByteArray, rotation: Int, corners: FloatArray?, failed: () -> Unit) {
        val replace = retaking
        retaking = null
        viewModelScope.launch(disk) {
            val kept = runCatching {
                val d = draft ?: drafts.create(_target.value).also { draft = it }
                val p = drafts.keep(d, next++, jpeg, corners, rotation)
                val list = _pages.value.toMutableList()
                if (replace != null && replace in list.indices) list[replace] = p else list += p
                val now = ScanDraft(d.id, d.dir, d.created, d.target, list)
                drafts.write(now)
                drafts.tidy(now)
                draft = now
                p to list
            }.getOrNull()
            withContext(Dispatchers.Main) {
                _busy.value = false
                if (kept == null) failed() else _pages.value = kept.second
            }
            kept?.first?.let { look(it) }
        }
    }

    fun taking() {
        _busy.value = true
    }

    fun tookNothing() {
        _busy.value = false
    }

    /** Page [i] as [p] (its corners, mode or turn changed): kept in the manifest, its look made again. */
    fun change(i: Int, p: ScanPage) {
        val list = _pages.value.toMutableList()
        if (i !in list.indices) return
        list[i] = p
        store(list)
        viewModelScope.launch(disk) { look(p) }
    }

    fun delete(i: Int) {
        val list = _pages.value.toMutableList()
        if (i !in list.indices) return
        list.removeAt(i)
        store(list)
    }

    private fun store(list: List<ScanPage>) {
        _pages.value = list
        viewModelScope.launch(disk) {
            val d = draft ?: return@launch
            val now = ScanDraft(d.id, d.dir, d.created, d.target, list)
            runCatching {
                drafts.write(now)
                drafts.tidy(now)
            }
            draft = now
        }
    }

    /** The draft's gone (the pages are in a document now, or thrown away). */
    fun finish() {
        viewModelScope.launch(disk) { draft?.let(drafts::delete) }
    }

    val draftId get() = draft?.id

    /** A page's photo upright, about as large as a screen, for its corners to be moved on. */
    suspend fun photo(p: ScanPage): ImageBitmap? = withContext(Dispatchers.IO) { runCatching { scanPhoto(p, PHOTO) }.getOrNull()?.asImageBitmap() }

    private suspend fun look(p: ScanPage) {
        val bmp = runCatching { scanPreview(p, THUMB) }.getOrNull() ?: return
        val img = bmp.asImageBitmap()
        withContext(Dispatchers.Main) {
            // Only pages still in the scan keep a look.
            val live = _pages.value.toSet()
            _thumbs.value = _thumbs.value.filterKeys { it in live } + (p to img)
        }
    }

    private companion object {
        /** A page's look: enough for the review's large page on a tablet. */
        const val THUMB = 1200

        /** The corner editor's photo, on its long side. */
        const val PHOTO = 1600
    }
}
