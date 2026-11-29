package reader.app

import android.app.Application
import android.os.LocaleList
import android.util.Log
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.FileProvider
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.io.File
import kotlin.math.hypot
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import reader.engine.Scan
import reader.ffi.Native

/**
 * A scan in progress: the core's scan over its draft (every photo on the disk before its page
 * shows), the pages' looks and sizes, and what the camera sees now. Three workers: the draft's
 * calls in the order they're made, the pages being made (a few hundred ms each), and their words
 * recognised (seconds each), so a page is taken while others are made and read.
 */
class ScanModel(app: Application) : AndroidViewModel(app) {
    private val drafts = ScanDrafts(app.filesDir)
    private val disk = Dispatchers.IO.limitedParallelism(1)
    private val make = Dispatchers.Default.limitedParallelism(1)
    private val read = Dispatchers.Default.limitedParallelism(1)
    private var scan: Scan? = null

    /** The draft's id once its first page is taken (or it was resumed). */
    var draftId: String? = null
        private set

    private val _target = MutableStateFlow<ScanTarget?>(null)
    /** Where the pages go: after a page of an open document, or (null) a new document in Scans. */
    val target: StateFlow<ScanTarget?> = _target

    private val _pages = MutableStateFlow<List<ScanPage>>(emptyList())
    val pages: StateFlow<List<ScanPage>> = _pages

    private val _thumbs = MutableStateFlow<Map<ScanPage, ImageBitmap>>(emptyMap())
    /** Each page's look: straightened from its photo at once, then as the core makes it. */
    val thumbs: StateFlow<Map<ScanPage, ImageBitmap>> = _thumbs

    private val _sizes = MutableStateFlow<Map<ScanPage, LongArray>>(emptyMap())
    /** Each page's size in the file in each mode (Auto, Text, Colour), once the core has made it. */
    val sizes: StateFlow<Map<ScanPage, LongArray>> = _sizes

    private val _seen = MutableStateFlow(Seen(null, false, false, false))
    val seen: StateFlow<Seen> = _seen

    private val _armed = MutableStateFlow(true)
    /**
     * Whether Auto may take the page in view. Not after a capture (Auto's or the shutter's) or a
     * resume, until that page has left the frame or moved clearly: a page is never taken twice by
     * itself, and a resumed draft adds nothing on its own.
     */
    val armed: StateFlow<Boolean> = _armed

    /** The page Auto waits to see go (where it was when Auto stopped), on the analysis thread. */
    @Volatile
    private var stayed: FloatArray? = null

    private val _busy = MutableStateFlow(false)
    /** A still is being taken: the shutter answers again when it's kept. */
    val busy: StateFlow<Boolean> = _busy

    private val _reading = MutableStateFlow(0)
    /** Pages still being made or their words recognised (saving waits for them), from when they're kept or changed. */
    val reading: StateFlow<Int> = _reading

    /** The page the next still replaces (Retake), or null: it's added. */
    var retaking: Int? = null

    private var begun = false

    /** Starts a scan for [target], or goes on with the draft [resume] (its pages, its target). */
    fun begin(target: ScanTarget?, resume: String?) {
        if (begun) return
        begun = true
        _target.value = target
        if (resume == null) return
        disarm()
        viewModelScope.launch(disk) {
            val s = Scan.open(drafts.dir(resume).path) ?: return@launch
            scan = s
            draftId = resume
            val list = List(s.pageCount) { i -> s.page(i)?.let { ScanPage(ScanPage.newPhoto(), it.corners, it.found, it.mode, it.turn, it.exif) } }.filterNotNull()
            withContext(Dispatchers.Main) {
                _target.value = ScanTarget.parse(s.target)
                _pages.value = list
            }
            list.forEach(::made)
        }
    }

    /** From the camera's analysis thread. */
    fun saw(s: Seen) {
        _seen.value = s
        if (_armed.value) return
        val q = s.quad
        val at = stayed
        when {
            q == null -> _armed.value = true
            at == null -> stayed = q.copyOf()
            moved(q, at) > MOVED -> _armed.value = true
        }
    }

    /** Auto waits for the page in view to go (its place taken from the next frame). */
    private fun disarm() {
        stayed = null
        _armed.value = false
    }

    fun taking() {
        _busy.value = true
        disarm()
    }

    fun tookNothing() {
        _busy.value = false
    }

    /** A still taken: into the draft (synced), then shown, then made and read. */
    fun keep(jpeg: ByteArray, rotation: Int, corners: FloatArray?, failed: () -> Unit) {
        val replace = retaking
        retaking = null
        viewModelScope.launch(disk) {
            val s = scan ?: drafts.create(_target.value)?.let { (id, s) ->
                draftId = id
                scan = s
                s
            }
            val i = s?.add(jpeg, corners, rotation, replace ?: -1) ?: -1
            if (i < 0) {
                Log.w(TAG, "a page wasn't kept: " + Native.lastError())
                withContext(Dispatchers.Main) {
                    _busy.value = false
                    failed()
                }
                return@launch
            }
            // On the disk: the page counts from here (its look follows, from the photo, then the core's).
            val p = ScanPage(ScanPage.newPhoto(), corners, corners, Scan.AUTO, 0, rotation)
            withContext(Dispatchers.Main) {
                _busy.value = false
                val list = _pages.value.toMutableList()
                if (replace != null && replace in list.indices) list[replace] = p else list += p
                _pages.value = list
            }
            made(p, jpeg)
        }
    }

    /** Page [i] as [p] (its corners, mode or turn changed): kept in the draft, its look and words made again. */
    fun change(i: Int, p: ScanPage) {
        val list = _pages.value.toMutableList()
        if (i !in list.indices) return
        list[i] = p
        _pages.value = list
        viewModelScope.launch(disk) {
            if (scan?.set(i, p.corners, p.mode, p.turn) != true) return@launch
            // The photo's look straightened anew at once, while the core makes the page.
            jpeg(i)?.let { jpeg -> runCatching { scanPreview(jpeg, p, THUMB) }.getOrNull() }?.let { look ->
                withContext(Dispatchers.Main) { _thumbs.value = live(_thumbs.value) + (p to look.asImageBitmap()) }
            }
            made(p)
        }
    }

    fun delete(i: Int) {
        val list = _pages.value.toMutableList()
        if (i !in list.indices) return
        list.removeAt(i)
        _pages.value = list
        viewModelScope.launch(disk) { scan?.delete(i) }
    }

    /** A page's photo upright, about as large as a screen, for its corners to be moved on. */
    suspend fun photo(p: ScanPage): ImageBitmap? = withContext(disk) {
        _pages.value.indexOf(p).takeIf { it >= 0 }?.let(::jpeg)?.let { scanPhoto(it, p.exif, PHOTO) }?.asImageBitmap()
    }

    /** Page [i]'s photo as the camera gave it, from the draft (on [disk]). */
    private fun jpeg(i: Int): ByteArray? = scan?.photoPath(i)?.let { runCatching { File(it).readBytes() }.getOrNull() }

    /** Waits for the words still being recognised (the last page's, as a rule). */
    suspend fun read() {
        _reading.first { it == 0 }
    }

    /** The pages as a new document at [file] (in Scans); the draft goes once it's written. */
    suspend fun writePdf(file: File): Boolean = withContext(disk) {
        val s = scan ?: return@withContext false
        val dir = file.parentFile ?: return@withContext false
        dir.mkdirs()
        // Written beside its name and renamed whole: a kill part way leaves no broken file in Scans
        // (what one left is swept now), and the draft goes only once the file is there.
        dir.listFiles { f -> f.name.endsWith(PART) }?.forEach { it.delete() }
        val part = File(file.path + PART)
        val ok = s.writePdf(part.path) == 0 && part.renameTo(file)
        if (ok) {
            // On Home before the draft goes (the reader lists it too once it opens): a kill in between leaves it findable.
            val app = getApplication<Application>()
            val uri = FileProvider.getUriForFile(app, app.packageName + SCANS_AUTHORITY, file)
            runCatching { Recents(app).put(Recent(uri, file.name, 0, s.pageCount, System.currentTimeMillis())) }
            s.discard()
            scan = null
        } else {
            Log.w(TAG, "the scan wasn't written: " + Native.lastError())
            part.delete()
        }
        ok
    }

    /** The draft, closed, for the reader to add its pages: its id. */
    suspend fun handOver(): String? = withContext(disk) {
        scan?.close()
        scan = null
        draftId
    }

    /** The scan's gone (its pages thrown away). */
    fun finish() {
        viewModelScope.launch(disk) {
            scan?.discard()
            scan = null
        }
    }

    override fun onCleared() {
        // The draft stays, to resume: only the session closes.
        val s = scan
        scan = null
        viewModelScope.launch(Dispatchers.IO) { s?.close() }
    }

    /**
     * The core makes page [p] (if it's still in the scan): its sizes per mode and its look; then its
     * words are read. Counted in [reading] until they are (or it's gone), so saving waits for it.
     */
    private fun made(p: ScanPage, jpeg: ByteArray? = null) {
        _reading.update { it + 1 }
        viewModelScope.launch(make) {
            var reads = false
            try {
                // A photo just taken: its look straightened from it at once, while the core makes the page.
                jpeg?.let { runCatching { scanPreview(it, p, THUMB) }.getOrNull() }?.let { look ->
                    withContext(Dispatchers.Main) { if (p in _pages.value) _thumbs.value = live(_thumbs.value) + (p to look.asImageBitmap()) }
                }
                val s = scan ?: return@launch
                val i = _pages.value.indexOf(p).takeIf { it >= 0 } ?: return@launch
                val info = s.process(i) ?: return@launch
                val look = s.preview(i, THUMB * 3 / 4, THUMB)
                withContext(Dispatchers.Main) {
                    if (p !in _pages.value) return@withContext
                    _sizes.value = _sizes.value.filterKeys { it in _pages.value } + (p to info.sizes)
                    look?.let { _thumbs.value = live(_thumbs.value) + (p to it.asImageBitmap()) }
                }
                reads = true
                recognize(p)
            } finally {
                if (!reads) _reading.update { it - 1 }
            }
        }
    }

    /** Page [p]'s words, once the models are here (fetched the first time, never holding the camera up); its count in [reading] ends here. */
    private fun recognize(p: ScanPage) {
        viewModelScope.launch(read) {
            try {
                if (!OcrFetch.ready(getApplication<Application>().filesDir)) return@launch
                val s = scan ?: return@launch
                val i = _pages.value.indexOf(p).takeIf { it >= 0 } ?: return@launch
                if (s.recognize(i, LocaleList.getDefault().toLanguageTags()) != 0) Log.w(TAG, "page words: " + Native.lastError())
            } finally {
                _reading.update { it - 1 }
            }
        }
    }

    /** Only the pages still in the scan keep a look. */
    private fun live(m: Map<ScanPage, ImageBitmap>) = m.filterKeys { it in _pages.value }

    private companion object {
        const val TAG = "scan"

        /** A new document being written, beside its name. */
        const val PART = ".part"

        /** How far a corner moves (of the frame) for the page to count as another. */
        const val MOVED = 0.15f

        /** The most any corner of [a] moved from [b]. */
        fun moved(a: FloatArray, b: FloatArray) = (0 until 4).maxOf { hypot(a[it * 2] - b[it * 2], a[it * 2 + 1] - b[it * 2 + 1]) }

        /** A page's look: enough for the review's large page on a tablet. */
        const val THUMB = 1200

        /** The corner editor's photo, on its long side. */
        const val PHOTO = 1600
    }
}
