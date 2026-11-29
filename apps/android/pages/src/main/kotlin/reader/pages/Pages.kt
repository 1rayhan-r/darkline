package reader.pages

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.os.Trace
import android.util.LruCache
import androidx.core.graphics.createBitmap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.math.ceil
import kotlin.math.min
import reader.engine.Cancel
import reader.engine.Document
import reader.engine.Link
import reader.engine.PageSize
import reader.engine.PageText

/** Pixels on a tile's side: 512 keeps a phone screen to about 20 draws and a tile to 1 MB. */
const val TILE = 512

/**
 * A tile of [page] at [scaleQ] (render scale × 1000, so a rotation's new scale gets new keys), or
 * the page's preview when [col] is -1. Packed in one long, so a frame looks its tiles up through
 * one reused key ([set]) and allocates only for a tile it's missing ([copy]).
 */
class TileKey(bits: Long = 0) {
    constructor(page: Int, scaleQ: Int, col: Int, row: Int) : this(pack(page, scaleQ, col, row))

    var bits = bits
        private set
    val page get() = (bits ushr 40).toInt()
    val scaleQ get() = ((bits ushr 22) and 0x3FFFF).toInt()
    val col get() = ((bits ushr 11) and 0x7FF).toInt() - 1
    val row get() = (bits and 0x7FF).toInt() - 1
    val preview get() = col < 0

    /** Makes this key another tile's: only for a lookup key, never one a cache or a list holds. */
    fun set(page: Int, scaleQ: Int, col: Int, row: Int): TileKey {
        bits = pack(page, scaleQ, col, row)
        return this
    }

    fun copy() = TileKey(bits)

    override fun equals(other: Any?) = other is TileKey && other.bits == bits

    override fun hashCode() = (bits xor (bits ushr 32)).toInt()

    override fun toString() = "TileKey(page=$page, scaleQ=$scaleQ, col=$col, row=$row)"

    private companion object {
        // Page 24 bits, scale 18, column and row 11 each (stored + 1, so a preview's -1 is 0).
        fun pack(page: Int, scaleQ: Int, col: Int, row: Int): Long =
            (page.toLong() shl 40) or ((scaleQ.toLong() and 0x3FFFF) shl 22) or (((col + 1).toLong() and 0x7FF) shl 11) or ((row + 1).toLong() and 0x7FF)
    }
}

/**
 * One document's pixels and page data, shared by its page view and thumbnails and kept across a
 * rotation. Tiles and previews render on [WORKERS] threads in the order the view wants them
 * ([want]); a tile no longer wanted is skipped, or cancelled if it's being drawn. Text and links
 * load on a thread of their own, so a long press never waits behind tiles.
 *
 * Memory: tiles are bounded by [tileBytes] (most recently drawn kept), previews by a quarter of it;
 * [trim] drops what isn't on screen when the system asks.
 */
class Pages(val doc: Document, val previewWidth: Int, tileBytes: Int) {
    private val main = Handler(Looper.getMainLooper())
    private val tiles = object : LruCache<TileKey, Bitmap>(tileBytes) {
        override fun sizeOf(key: TileKey, value: Bitmap) = value.byteCount
    }
    private val previews = object : LruCache<TileKey, Bitmap>(tileBytes / 4) {
        override fun sizeOf(key: TileKey, value: Bitmap) = value.byteCount
    }
    private val texts = LruCache<Int, PageText>(8)
    private val links = LruCache<Int, List<Link>>(64)
    private val strings = LruCache<Int, String>(16)
    // Pages whose links, text or string are loading: each is asked for once however often it's wanted.
    private val loadingLinks: MutableSet<Int> = ConcurrentHashMap.newKeySet()
    private val loadingTexts: MutableSet<Int> = ConcurrentHashMap.newKeySet()
    private val loadingStrings: MutableSet<Int> = ConcurrentHashMap.newKeySet()
    private val data = Executors.newSingleThreadExecutor { Thread(it, "pages-data") }

    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    private var wanted: List<TileKey> = emptyList()
    private var extra: List<TileKey> = emptyList()
    // What each worker is drawing, and its cancel flag.
    private val inFlight = arrayOfNulls<TileKey>(WORKERS)
    private val cancels = arrayOfNulls<Cancel>(WORKERS)
    private var running = true
    // Copy-on-write: a listener may remove itself while they're being called (the recent list's
    // thumbnail does, once page 1's preview lands).
    private val listeners = CopyOnWriteArrayList<() -> Unit>()
    private val previewListeners = CopyOnWriteArrayList<() -> Unit>()
    private val sizeListeners = CopyOnWriteArrayList<() -> Unit>()
    private val workers = List(WORKERS) { n -> Thread({ work(n) }, "pages-render-$n").apply { start() } }

    fun tile(key: TileKey): Bitmap? = tiles.get(key)

    fun preview(key: TileKey): Bitmap? = previews.get(key)

    fun preview(page: Int): Bitmap? = previews.get(TileKey(page, 0, -1, -1))

    fun has(key: TileKey) = if (key.preview) previews.get(key) != null else tiles.get(key) != null

    /** Called on the main thread when a tile or preview lands. */
    fun addListener(l: () -> Unit) = listeners.add(l)

    fun removeListener(l: () -> Unit) = listeners.remove(l)

    /** Called on the main thread when the pages' sizes change ([useSizes]). */
    fun addSizeListener(l: () -> Unit) = sizeListeners.add(l)

    fun removeSizeListener(l: () -> Unit) = sizeListeners.remove(l)

    /**
     * Swaps in the document's exact page sizes, on the main thread (the view lays out again where it
     * was). Tiles already drawn at the quick sizes are left to the cache: the new layout's scale
     * keys new ones.
     */
    fun useSizes(sizes: List<PageSize>) {
        doc.pageSizes = sizes
        previews.evictAll()
        sizeListeners.forEach { it() }
    }

    /** Called on the main thread when a preview lands (the thumbnails' redraw; tiles don't call it). */
    fun addPreviewListener(l: () -> Unit) = previewListeners.add(l)

    fun removePreviewListener(l: () -> Unit) = previewListeners.remove(l)

    /** What to draw, most wanted first; replaces the last list. Cancels renders no longer in it. */
    fun want(keys: List<TileKey>) = lock.withLock {
        wanted = keys
        // Under the lock, as the worker frees its flag under it when done (setting it is one store).
        for (n in 0 until WORKERS) {
            val k = inFlight[n] ?: continue
            if (!keys.contains(k)) cancels[n]?.cancel()
        }
        changed.signalAll()
    }

    /** What else to draw after the view's own list, which [want] doesn't replace (the thumbnails' previews). */
    fun wantExtra(keys: List<TileKey>) = lock.withLock {
        extra = keys
        changed.signalAll()
    }

    /** The page's text, from the cache or loaded off the main thread; [done] runs on the main thread. */
    fun text(page: Int, done: (PageText) -> Unit) {
        texts.get(page)?.let { return done(it) }
        data.execute {
            val t = runCatching { doc.text(page) }.getOrNull() ?: return@execute
            texts.put(page, t)
            main.post { done(t) }
        }
    }

    /** The page's text if it's loaded; else it loads (the view redraws when it lands) and null comes back. */
    fun textNow(page: Int): PageText? {
        texts.get(page)?.let { return it }
        if (!loadingTexts.add(page)) return null
        data.execute {
            if (texts.get(page) == null) runCatching { doc.text(page) }.getOrNull()?.let { texts.put(page, it) }
            loadingTexts.remove(page)
            landed()
        }
        return null
    }

    /**
     * The text from character [aIndex] of [aPage] to before [bIndex] of [bPage], pages joined by line
     * breaks, cut at [limit] characters; [done] runs on the main thread.
     */
    fun selectionText(aPage: Int, aIndex: Int, bPage: Int, bIndex: Int, limit: Int, done: (String) -> Unit) {
        data.execute {
            val out = StringBuilder()
            for (page in aPage..bPage) {
                if (out.length >= limit) break
                if (page > aPage) out.append('\n')
                val from = if (page == aPage) aIndex else 0
                val count = if (page == bPage) (texts.get(page) ?: runCatching { doc.text(page) }.getOrNull())?.count ?: 0 else Int.MAX_VALUE
                val to = if (page == bPage) min(bIndex, count) else Int.MAX_VALUE
                out.append(runCatching { if (from == 0 && to == Int.MAX_VALUE) doc.pageString(page) else doc.textRange(page, from, to) }.getOrDefault(""))
            }
            val s = if (out.length > limit) out.substring(0, limit) else out.toString()
            main.post { done(s) }
        }
    }

    /** The page's text as one string (TalkBack reads it), if loaded; else it loads, [landed] runs on the main thread, and null comes back. */
    fun pageString(page: Int, landed: (String) -> Unit): String? {
        strings.get(page)?.let { return it }
        if (!loadingStrings.add(page)) return null
        data.execute {
            val s = strings.get(page) ?: runCatching { doc.pageString(page) }.getOrDefault("").also { strings.put(page, it) }
            loadingStrings.remove(page)
            main.post { landed(s) }
        }
        return null
    }

    /** Characters [start] to [end] of [page] as text, for Copy; [done] runs on the main thread. */
    fun textRange(page: Int, start: Int, end: Int, done: (String) -> Unit) {
        data.execute {
            val s = runCatching { doc.textRange(page, start, end) }.getOrDefault("")
            main.post { done(s) }
        }
    }

    /** The page's links if they're loaded; else they load and null comes back. */
    fun linksNow(page: Int): List<Link>? {
        links.get(page)?.let { return it }
        if (!loadingLinks.add(page)) return null
        data.execute {
            if (links.get(page) == null) links.put(page, runCatching { doc.links(page) }.getOrDefault(emptyList()))
            loadingLinks.remove(page)
        }
        return null
    }

    /** Memory pressure (ComponentCallbacks2): keep what's on screen when running low, nothing tile-sized when hidden. */
    fun trim(level: Int, onScreenBytes: Int) {
        if (level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) {
            tiles.evictAll()
            previews.trimToSize(previews.maxSize() / 4)
        } else {
            tiles.trimToSize(onScreenBytes)
        }
        texts.evictAll()
        strings.evictAll()
    }

    fun close() {
        lock.withLock {
            running = false
            cancels.forEach { it?.cancel() }
            changed.signalAll()
        }
        workers.forEach { it.join() }
        data.shutdownNow()
        tiles.evictAll()
        previews.evictAll()
    }

    private fun next(n: Int, cancel: Cancel): TileKey? = lock.withLock {
        while (running) {
            val k = first(wanted) ?: first(extra)
            if (k != null) {
                inFlight[n] = k
                cancels[n] = cancel
                return k
            }
            changed.await()
        }
        null
    }

    private fun first(keys: List<TileKey>): TileKey? {
        for (k in keys) if (!inFlight.contains(k) && !has(k)) return k
        return null
    }

    private val landedPosted = AtomicBoolean()
    private val notifyLanded = Runnable {
        landedPosted.set(false)
        listeners.forEach { it() }
    }

    private val previewPosted = AtomicBoolean()
    private val notifyPreviews = Runnable {
        previewPosted.set(false)
        previewListeners.forEach { it() }
    }

    private fun previewLanded() {
        if (previewPosted.compareAndSet(false, true)) main.post(notifyPreviews)
    }

    /** Tiles landing within a frame tell the main thread once. */
    private fun landed() {
        if (landedPosted.compareAndSet(false, true)) main.post(notifyLanded)
    }

    private fun work(n: Int) {
        // The core draws straight into the tile's bitmap; one whose render was cancelled is kept for
        // the next.
        var spare: Bitmap? = null
        while (true) {
            // The flag is made here, not under the lock (it's two calls into the core).
            val cancel = Cancel()
            val key = next(n, cancel)
            if (key == null) {
                cancel.close()
                return
            }
            try {
                val size = doc.pageSizes[key.page]
                val scale = if (key.preview) previewWidth / size.width else key.scaleQ / 1000f
                val pw = ceil(size.width * scale).toInt()
                val ph = ceil(size.height * scale).toInt()
                val x = if (key.preview) 0 else key.col * TILE
                val y = if (key.preview) 0 else key.row * TILE
                val w = if (key.preview) pw else min(TILE, pw - x)
                val h = if (key.preview) ph else min(TILE, ph - y)
                if (w <= 0 || h <= 0) continue
                val bmp = bitmap(spare, w, h)
                spare = null
                Trace.beginSection("render tile")
                val result = try {
                    doc.renderInto(key.page, scale, x, y, w, h, bmp, cancel)
                } finally {
                    Trace.endSection()
                }
                if (result == Document.FAILED) {
                    spare = bmp
                    continue
                }
                // Uploads the texture on the render thread now, not in the frame that first draws it.
                // (Hardware bitmaps, which skip the heap copy, measured slower on the emulator:
                // cold start 300 -> 470 ms, frames 16 -> 20 ms; to be tried on a device.)
                bmp.prepareToDraw()
                if (key.preview) previews.put(key, bmp) else tiles.put(key, bmp)
                landed()
                if (key.preview) previewLanded()
            } finally {
                lock.withLock {
                    inFlight[n] = null
                    cancels[n] = null
                }
                cancel.close()
            }
        }
    }

    /** A [w]×[h] opaque bitmap: [spare] made that size if it's big enough, else a new one. */
    private fun bitmap(spare: Bitmap?, w: Int, h: Int): Bitmap {
        val b = if (spare != null && spare.allocationByteCount >= w * h * 4) {
            spare.apply { reconfigure(w, h, Bitmap.Config.ARGB_8888) }
        } else {
            createBitmap(w, h)
        }
        // Every pixel is opaque (white past the page's edge): drawn without blending.
        b.setHasAlpha(false)
        return b
    }

    companion object {
        /** Render threads: two keep a phone's big cores busy without starving the UI's. */
        const val WORKERS = 2
    }
}
