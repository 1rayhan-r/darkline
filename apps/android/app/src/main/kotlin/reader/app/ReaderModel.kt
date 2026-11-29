package reader.app

import android.app.ActivityManager
import android.app.Application
import android.app.DownloadManager
import android.content.Intent
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.MediaStore
import java.io.File
import android.content.Context
import androidx.core.content.edit
import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import android.net.Uri
import androidx.core.os.trace
import android.provider.OpenableColumns
import android.util.Log
import androidx.compose.runtime.Immutable
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import androidx.core.graphics.scale
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.async
import kotlinx.coroutines.CompletableDeferred
import reader.engine.Cancel
import reader.engine.Document
import reader.engine.EngineException
import reader.engine.NeedsPassword
import reader.engine.OutlineItem
import reader.engine.SearchHit
import reader.engine.Snippet
import reader.pages.Pages

/**
 * One open document and what the reader shows of it, kept across a rotation. The file comes from
 * its content:// URI as a descriptor the core takes its own copy of (and maps), so any provider's
 * file opens without copying it.
 */
class ReaderModel(app: Application) : AndroidViewModel(app) {
    /** Why a document didn't open, which decides what its screen offers. */
    enum class Failure { Gone, Damaged, Unreadable, Other }

    sealed interface State {
        data object Opening : State
        data class Ready(val name: String, val pages: Pages) : State
        data class Failed(val name: String, val failure: Failure, val detail: String) : State
        /** Encrypted: asking for the password; [wrong] once one didn't open it ([tries] counts them, so each is news). */
        data class Password(val name: String, val wrong: Boolean, val tries: Int) : State
    }

    @Immutable
    data class Search(val query: String = "", val hits: List<SearchHit> = emptyList(), val current: Int = -1, val done: Boolean = true)

    private val _state = MutableStateFlow<State>(State.Opening)
    val state: StateFlow<State> = _state
    private val _search = MutableStateFlow(Search())
    val search: StateFlow<Search> = _search
    /** Where the open file is: a folder's name or the app it came from, and what shows it there (null: nothing can). */
    @Immutable
    data class Source(val place: String, val open: Intent?)

    private val _source = MutableStateFlow<Source?>(null)
    val source: StateFlow<Source?> = _source

    private val _fitPage = MutableStateFlow(false)
    /** Whole pages fit the screen (true), or the pages fill its width (remembered for every document). */
    val fitPage: StateFlow<Boolean> = _fitPage

    private val _dim = MutableStateFlow(false)
    /** Whether the pages are dimmed (remembered for every document). */
    val dim: StateFlow<Boolean> = _dim
    private val _outline = MutableStateFlow<List<OutlineItem>?>(null)
    val outline: StateFlow<List<OutlineItem>?> = _outline

    var uri: Uri? = null
        private set
    /** Where reading starts: the page it stopped at last time. */
    var startPage = 0
        private set
    var page = 0
    /** How far down [page] reading is, in points. */
    var offset = 0f
    /** The page view's position (page, points down it), while one shows. */
    var where: (() -> Pair<Int, Float>)? = null

    // Lazy: shared preferences read the disk, and the model is made on the main thread.
    private val recents by lazy { Recents(app) }
    // The reader's own settings, read off the main thread with the document.
    private val settings by lazy { app.getSharedPreferences("reader", Context.MODE_PRIVATE) }
    private var doc: Document? = null
    private var pages: Pages? = null
    private var searchJob: Job? = null

    private var name: String? = null
    private var tries = 0

    fun open(uri: Uri) {
        if (this.uri != null) return
        this.uri = uri
        load(uri, null)
    }

    /** Tries [password] on the encrypted document; the prompt stays up, saying so, while it's wrong. */
    fun unlock(password: String) {
        val u = uri ?: return
        if (_state.value is State.Password) load(u, password)
    }

    private fun load(uri: Uri, password: String?) {
        viewModelScope.launch(Dispatchers.IO) {
            val app = getApplication<Application>()
            // The provider's name for the file (a call to another process) comes while it opens.
            val named = name?.let { CompletableDeferred(it) } ?: async { displayName(uri).also { name = it } }
            try {
                // The synchronous part, traced: nothing in it suspends.
                val p = trace("open document") {
                    // Read before the document shows, so dimmed pages never show undimmed first.
                    _dim.value = settings.getBoolean(DIM, false)
                    _fitPage.value = settings.getBoolean(FIT_PAGE, false)
                    Document.setMemoryBudget(coreBudget(app))
                    val last = recents.find(uri)
                    val d = openDocument(uri, password, last?.page ?: 0)
                    doc = d
                    val metrics = app.resources.displayMetrics
                    val previewWidth = min(480, min(metrics.widthPixels, metrics.heightPixels) / 3)
                    val p = Pages(d, previewWidth, tileBudget())
                    pages = p
                    startPage = (last?.page ?: 0).coerceIn(0, d.pageCount - 1)
                    page = startPage
                    // The exact spot, not just the page: points down the page where reading stopped.
                    offset = if (last != null && last.page == startPage) last.offset else 0f
                    firstTiles(p, startPage, offset)
                    p
                }
                val d = p.doc
                val name = named.await()
                encrypted = password != null
                _state.value = State.Ready(name, p)
                // Asked while the file is readable (its grant may not last); the recent list keeps the place.
                val known = recents.find(uri)?.from
                val source = runCatching { source(uri) }.getOrNull() ?: known?.let { Source(it, null) }
                _source.value = source
                // Written once the document shows: nothing on screen waits for it.
                recents.put(Recent(uri, name, startPage, d.pageCount, System.currentTimeMillis(), offset, source?.place))
                keepThumbnail(p)
                // A long document opened with quick page sizes: the exact ones, once it shows.
                if (!d.sizesExact) launch { d.exactSizes()?.let { s -> withMain { p.useSizes(s) } } }
            } catch (e: NeedsPassword) {
                if (e.wrong) tries++
                _state.value = State.Password(named.await(), e.wrong, tries)
            } catch (e: Exception) {
                Log.w(TAG, "can't open the document: ${e.message}")
                // The provider's own wording ("… has no access to content://…") says nothing to a reader.
                val failure = when {
                    e is SecurityException || e is java.io.FileNotFoundException -> Failure.Gone
                    e is EngineException && e.status == STATUS_INVALID -> Failure.Damaged
                    e is EngineException && e.status == STATUS_IO || e is java.io.IOException -> Failure.Unreadable
                    else -> Failure.Other
                }
                _state.value = State.Failed(named.await(), failure, e.message.orEmpty())
            }
        }
    }

    /**
     * The file behind [uri] while its grant lasts, else the copy kept of it. A grant from another
     * app (VIEW or SEND) ends with the activity it was given to, so the recent list can't reopen
     * the URI later; the copy is taken now, while the grant lives, unless the grant was persisted.
     */
    private fun openDocument(uri: Uri, password: String?, startPage: Int): Document {
        val app = getApplication<Application>()
        val pfd = try {
            app.contentResolver.openFileDescriptor(uri, "r")
        } catch (e: SecurityException) {
            null
        } catch (e: java.io.FileNotFoundException) {
            null
        }
        if (pfd == null) {
            val copy = recents.copy(uri)
            if (!copy.exists()) throw java.io.FileNotFoundException(app.getString(R.string.gone))
            return Document.open(copy.path, password, startPage)
        }
        val d = pfd.use { Document.open(it.fd, password, startPage) }
        val persisted = app.contentResolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission }
        if (!persisted) viewModelScope.launch(Dispatchers.IO) { runCatching { recents.keepCopy(uri) } }
        return d
    }

    /**
     * Four screens of tiles (the screen at two levels, and a screen ahead and behind), between 32 and
     * 96 MB: more is prefetch that's evicted again. A quarter of the memory class (128 MB on the
     * emulator) left the process at 160-190 MB after ten flings.
     */
    private fun tileBudget(): Int {
        val m = getApplication<Application>().resources.displayMetrics
        val screen = m.widthPixels.toLong() * m.heightPixels * 4
        return (screen * 4).coerceIn(32L shl 20, 96L shl 20).toInt()
    }

    /** The first page's preview, saved for the recent list once it's drawn. */
    /**
     * The first screen's tiles of [page] start rendering as the document opens, before the page view
     * exists: on a phone held upright, where the view's first request is known (the window's width,
     * one page a row, zoom 1), and asks for these same tiles.
     */
    private fun firstTiles(p: Pages, page: Int, offset: Float) {
        val app = getApplication<Application>()
        val c = app.resources.configuration
        if (c.screenWidthDp >= 600 || c.screenWidthDp > c.screenHeightDp) return
        val m = app.resources.displayMetrics
        p.wantFirstScreen(page, offset, m.widthPixels, m.heightPixels, 8 * m.density)
    }

    private fun keepThumbnail(p: Pages) {
        val u = uri ?: return
        lateinit var l: () -> Unit
        l = {
            p.preview(0)?.let { bmp ->
                p.removePreviewListener(l)
                viewModelScope.launch(Dispatchers.IO) {
                    val f = recents.thumbnail(u)
                    f.parentFile?.mkdirs()
                    // At the size the recent list shows it (44 dp wide), not the preview's.
                    val w = (THUMB_DP * getApplication<Application>().resources.displayMetrics.density).roundToInt()
                    val small = bmp.scale(w, max(1, w * bmp.height / bmp.width))
                    f.outputStream().use { small.compress(Bitmap.CompressFormat.PNG, 100, it) }
                }
            }
        }
        withMain { p.addPreviewListener(l) }
    }

    private fun withMain(f: () -> Unit) = viewModelScope.launch(Dispatchers.Main) { f() }

    /**
     * Where [uri]'s file is: its folder (MediaStore's relative path, or a document's parent), shown in
     * Files or the downloads list; else the app that handed it over, which nothing here can open at
     * the file. Null when neither is known.
     */
    private fun source(uri: Uri): Source? {
        val app = getApplication<Application>()
        val pm = app.packageManager
        fun usable(i: Intent) = i.takeIf { it.resolveActivity(pm) != null }
        fun folder(relative: String): Source {
            val path = relative.trim('/')
            val open = if (path.equals(Environment.DIRECTORY_DOWNLOADS, ignoreCase = true)) {
                Intent(DownloadManager.ACTION_VIEW_DOWNLOADS)
            } else {
                Intent(Intent.ACTION_VIEW).setDataAndType(DocumentsContract.buildDocumentUri(STORAGE, "primary:" + path), DocumentsContract.Document.MIME_TYPE_DIR)
            }
            return Source(path.substringAfterLast('/'), usable(open))
        }
        when {
            uri.scheme == "file" -> return uri.path?.let { File(it).parentFile?.name }?.let { Source(it, null) }
            uri.authority == MediaStore.AUTHORITY -> {
                val relative = app.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns.RELATIVE_PATH), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
                if (!relative.isNullOrBlank()) return folder(relative)
            }
            uri.authority == STORAGE && DocumentsContract.isDocumentUri(app, uri) -> {
                val id = DocumentsContract.getDocumentId(uri)
                val parent = id.substringBeforeLast('/', "")
                if (parent.isNotEmpty()) {
                    val open = Intent(Intent.ACTION_VIEW).setDataAndType(DocumentsContract.buildDocumentUri(STORAGE, parent), DocumentsContract.Document.MIME_TYPE_DIR)
                    return Source(parent.substringAfterLast('/').substringAfterLast(':'), usable(open))
                }
            }
        }
        // Another app's file (a download in Chrome, a mail's attachment): that app's name.
        val provider = uri.authority?.let { pm.resolveContentProvider(it, 0) } ?: return null
        return Source(provider.applicationInfo.loadLabel(pm).toString(), null)
    }

    /** The provider's name for the file; once its grant has gone, the name the recent list kept. */
    private fun displayName(uri: Uri): String {
        val app = getApplication<Application>()
        return runCatching {
            app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull() ?: recents.find(uri)?.name ?: uri.lastPathSegment ?: app.getString(R.string.document)
    }

    fun loadOutline() {
        if (_outline.value != null) return
        val d = doc ?: return
        viewModelScope.launch(Dispatchers.IO) { _outline.value = d.outline() }
    }

    /**
     * Searches every page for [query], from [from] onwards and round, [CHUNK] pages a call off the
     * main thread; hits show as they're found, in page order. A new query cancels the last, in the
     * core too.
     */
    fun search(query: String, from: Int) {
        searchJob?.cancel()
        val q = query.trim()
        _search.value = Search(query, done = q.isEmpty())
        val d = doc ?: return
        if (q.isEmpty()) return
        searchJob = viewModelScope.launch(Dispatchers.IO) {
            // Typing a word shouldn't search each prefix.
            delay(150)
            val byPage = arrayOfNulls<List<SearchHit>>(d.pageCount)
            var last = 0L
            val cancel = Cancel()
            val job = coroutineContext[Job]
            val stop = job?.invokeOnCompletion { cancel.cancel() }
            try {
                var k = 0
                while (k < d.pageCount) {
                    ensureActive()
                    val first = (from + k) % d.pageCount
                    val n = min(CHUNK, d.pageCount - first).coerceAtMost(d.pageCount - k)
                    val hits = d.search(q, first, n, cancel)
                    for (p in first until first + n) byPage[p] = emptyList()
                    hits.groupBy { it.page }.forEach { (p, list) -> byPage[p] = list }
                    k += n
                    val now = System.nanoTime()
                    if (now - last > 100_000_000 || k >= d.pageCount) {
                        last = now
                        ensureActive()
                        publish(query, byPage, from, k >= d.pageCount)
                    }
                }
            } finally {
                stop?.dispose()
                cancel.close()
            }
        }
    }

    private fun publish(query: String, byPage: Array<List<SearchHit>?>, from: Int, done: Boolean) {
        val hits = byPage.flatMap { it ?: emptyList() }
        val keep = _search.value.current.takeIf { it >= 0 && _search.value.hits.isNotEmpty() }
        val current = keep?.let { old -> hits.indexOfFirst { it.page == _search.value.hits[old].page }.takeIf { it >= 0 } }
            ?: hits.indexOfFirst { it.page >= from }.let { if (it < 0 && hits.isNotEmpty()) 0 else it }
        _search.value = Search(query, hits, current, done)
    }

    /** Moves to the next (+1) or previous (-1) match, round the document. */
    /** Makes match [index] the current one. */
    fun jump(index: Int) {
        val s = _search.value
        if (index in s.hits.indices) _search.value = s.copy(current = index)
    }

    /**
     * The words around [hit], one line, cut at word edges (an ellipsis where it was cut); read off the
     * main thread and kept for the rows that ask again.
     */
    suspend fun snippet(hit: SearchHit): Snippet? {
        snippets[hit]?.let { return it }
        val d = doc ?: return null
        return withContext(Dispatchers.IO) {
            val raw = d.snippet(hit, 80) ?: return@withContext null
            fun flat(s: String) = s.replace(Regex("\\s+"), " ")
            val before = flat(raw.before).let { b -> if (b.length >= 80) "…" + b.substring(b.indexOf(' ').coerceAtLeast(0)).trimStart() else b.trimStart() }
            val after = flat(raw.after).let { a -> if (a.length >= 80) a.substring(0, a.lastIndexOf(' ').coerceAtLeast(0)).trimEnd() + "…" else a.trimEnd() }
            Snippet(before, flat(raw.match), after).also { snippets[hit] = it }
        }
    }

    private val snippets = java.util.concurrent.ConcurrentHashMap<SearchHit, Snippet>()

    fun step(by: Int) {
        val s = _search.value
        if (s.hits.isEmpty()) return
        _search.value = s.copy(current = ((max(0, s.current) + by) % s.hits.size + s.hits.size) % s.hits.size)
    }

    fun closeSearch() {
        searchJob?.cancel()
        _search.value = Search()
    }

    fun trim(level: Int) {
        val m = getApplication<Application>().resources.displayMetrics
        pages?.trim(level, m.widthPixels * m.heightPixels * 4 * 2)
        // The core's caches too, once it's loaded (a document is open): off the main thread.
        if (doc == null || level < ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) return
        viewModelScope.launch(Dispatchers.IO) { Document.trim(all = level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL) }
    }

    /** The core's cache budget: a quarter of the app's memory class (64 MB on a 256 MB phone), 48 to 96 MB. */
    private fun coreBudget(app: Application): Long {
        val mb = (app.getSystemService(ActivityManager::class.java).memoryClass / 4).coerceIn(48, 96)
        return mb * 1024L * 1024L
    }

    /** Whether it took a password to open (the system's print preview couldn't read the file). */
    var encrypted = false
        private set

    /** The original file's bytes: from where it is while its grant lasts, else the copy kept of it. */
    fun original(): java.io.InputStream {
        val u = uri ?: throw java.io.FileNotFoundException()
        val app = getApplication<Application>()
        return runCatching { app.contentResolver.openInputStream(u) }.getOrNull() ?: recents.copy(u).inputStream()
    }

    /** Shows [uri] instead of the document showing (a share into the open reader). */
    fun switchTo(uri: Uri) {
        if (uri == this.uri) return
        savePosition()
        searchJob?.cancel()
        val oldPages = pages
        val oldDoc = doc
        pages = null
        doc = null
        // The workers stop before the document closes, off the main thread.
        viewModelScope.launch(Dispatchers.IO) {
            oldPages?.close()
            oldDoc?.close()
        }
        this.uri = uri
        name = null
        tries = 0
        encrypted = false
        offset = 0f
        snippets.clear()
        _search.value = Search()
        _outline.value = null
        _source.value = null
        _state.value = State.Opening
        load(uri, null)
    }

    /**
     * The other files of a share (SEND_MULTIPLE): into the recent list, each read now, while its
     * grant lasts (its name, its pages, a copy kept unless the grant was persisted).
     */
    fun queue(uris: List<Uri>) {
        if (uris.isEmpty()) return
        val app = getApplication<Application>()
        viewModelScope.launch(Dispatchers.IO) {
            for (u in uris.reversed()) {
                runCatching {
                    // An encrypted file can't be counted without its password: it joins without a page count.
                    val n = app.contentResolver.openFileDescriptor(u, "r")?.use { pfd ->
                        try {
                            Document.open(pfd.fd).use { it.pageCount }
                        } catch (_: NeedsPassword) {
                            0
                        }
                    } ?: return@runCatching
                    val persisted = app.contentResolver.persistedUriPermissions.any { it.uri == u && it.isReadPermission }
                    if (!persisted) recents.keepCopy(u)
                    if (recents.find(u) == null) recents.put(Recent(u, displayName(u), 0, n, System.currentTimeMillis()))
                }
            }
        }
    }

    /** Opens the same file again (reading it failed: it may work now). */
    fun retry() {
        val u = uri ?: return
        if (_state.value !is State.Failed) return
        _state.value = State.Opening
        load(u, null)
    }

    /** Drops the document from the recent list: it's gone, and another pick replaces it. */
    fun forget() {
        val u = uri ?: return
        viewModelScope.launch(Dispatchers.IO) { recents.remove(u) }
    }

    fun setFitPage(on: Boolean) {
        _fitPage.value = on
        viewModelScope.launch(Dispatchers.IO) { settings.edit { putBoolean(FIT_PAGE, on) } }
    }

    fun setDim(on: Boolean) {
        _dim.value = on
        viewModelScope.launch(Dispatchers.IO) { settings.edit { putBoolean(DIM, on) } }
    }

    fun savePosition() {
        val u = uri ?: return
        val d = doc ?: return
        where?.invoke()?.let { (p, o) ->
            page = p
            offset = o
        }
        val p = page
        val o = offset
        viewModelScope.launch(Dispatchers.IO) {
            recents.find(u)?.let { recents.put(it.copy(page = p, offset = o, pages = d.pageCount, opened = System.currentTimeMillis())) }
        }
    }

    override fun onCleared() {
        searchJob?.cancel()
        // The workers stop before the document closes.
        pages?.close()
        doc?.close()
    }

    private companion object {
        /** The recent list's thumbnail width (HomeActivity's row). */
        const val THUMB_DP = 44
        const val DIM = "dim"
        const val STATUS_IO = 2 // READER_STATUS_IO
        const val STATUS_INVALID = 3 // READER_STATUS_INVALID_PDF
        const val FIT_PAGE = "fit_page"
        const val STORAGE = "com.android.externalstorage.documents"
        const val TAG = "reader"
        /** Pages a search call covers: enough to keep the core busy, few enough to show hits as they come. */
        const val CHUNK = 8
    }
}
