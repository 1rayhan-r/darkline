package reader.pages

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.os.Trace
import android.util.LruCache
import androidx.core.graphics.createBitmap
import java.nio.ByteBuffer
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.math.ceil
import kotlin.math.min
import reader.engine.Cancel
import reader.engine.Document
import reader.engine.Link
import reader.engine.PageText

/** Pixels on a tile's side: 512 keeps a phone screen to about 20 draws and a tile to 1 MB. */
const val TILE = 512

/** A tile of [page] at [scaleQ] (render scale × 1000, so a rotation's new scale gets new keys), or the page's preview when [col] is -1. */
data class TileKey(val page: Int, val scaleQ: Int, val col: Int, val row: Int) {
    val preview get() = col < 0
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
    private val previews = object : LruCache<Int, Bitmap>(tileBytes / 4) {
        override fun sizeOf(key: Int, value: Bitmap) = value.byteCount
    }
    private val texts = LruCache<Int, PageText>(8)
    private val links = LruCache<Int, List<Link>>(64)
    private val strings = LruCache<Int, String>(16)
    private val data = Executors.newSingleThreadExecutor { Thread(it, "pages-data") }

    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    private var wanted: List<TileKey> = emptyList()
    private var extra: List<TileKey> = emptyList()
    private val inFlight = HashMap<TileKey, Cancel>()
    private var running = true
    // Copy-on-write: a listener may remove itself while they're being called (the recent list's
    // thumbnail does, once page 1's preview lands).
    private val listeners = CopyOnWriteArrayList<() -> Unit>()
    private val workers = List(WORKERS) { n -> Thread({ work() }, "pages-render-$n").apply { start() } }

    fun tile(key: TileKey): Bitmap? = tiles.get(key)

    fun preview(page: Int): Bitmap? = previews.get(page)

    fun has(key: TileKey) = if (key.preview) previews.get(key.page) != null else tiles.get(key) != null

    /** Called on the main thread when a tile or preview lands. */
    fun addListener(l: () -> Unit) = listeners.add(l)

    fun removeListener(l: () -> Unit) = listeners.remove(l)

    /** What to draw, most wanted first; replaces the last list. Cancels renders no longer in it. */
    fun want(keys: List<TileKey>) = lock.withLock {
        wanted = keys
        if (inFlight.isNotEmpty()) {
            val set = keys.toHashSet()
            for ((k, c) in inFlight) if (k !in set) c.cancel()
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
        data.execute {
            if (texts.get(page) != null) return@execute
            texts.put(page, runCatching { doc.text(page) }.getOrNull() ?: return@execute)
            main.post { listeners.forEach { it() } }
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
        data.execute {
            if (strings.get(page) != null) return@execute
            val s = runCatching { doc.pageString(page) }.getOrDefault("")
            strings.put(page, s)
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
        data.execute {
            if (links.get(page) == null) links.put(page, runCatching { doc.links(page) }.getOrDefault(emptyList()))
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
            inFlight.values.forEach { it.cancel() }
            changed.signalAll()
        }
        workers.forEach { it.join() }
        data.shutdownNow()
        tiles.evictAll()
        previews.evictAll()
    }

    private fun next(): Pair<TileKey, Cancel>? = lock.withLock {
        while (running) {
            val k = wanted.firstOrNull { it !in inFlight && !has(it) } ?: extra.firstOrNull { it !in inFlight && !has(it) }
            if (k != null) {
                val c = Cancel()
                inFlight[k] = c
                return k to c
            }
            changed.await()
        }
        null
    }

    private fun work() {
        // The pixels' way from the core: written into this direct buffer, copied into the bitmap.
        var buf = ByteBuffer.allocateDirect(TILE * TILE * 4)
        while (true) {
            val (key, cancel) = next() ?: return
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
                if (buf.capacity() < w * h * 4) buf = ByteBuffer.allocateDirect(w * h * 4)
                buf.clear()
                Trace.beginSection("render tile")
                val ok = try {
                    doc.renderTile(key.page, scale, x, y, w, h, buf, cancel)
                } finally {
                    Trace.endSection()
                }
                if (!ok) continue
                buf.position(0).limit(w * h * 4)
                val bmp = createBitmap(w, h)
                bmp.copyPixelsFromBuffer(buf)
                // Uploads the texture on the render thread now, not in the frame that first draws it.
                // (Hardware bitmaps, which skip the heap copy, measured slower on the emulator:
                // cold start 300 -> 470 ms, frames 16 -> 20 ms; to be tried on a device.)
                bmp.prepareToDraw()
                if (key.preview) previews.put(key.page, bmp) else tiles.put(key, bmp)
                main.post { listeners.forEach { it() } }
            } finally {
                lock.withLock { inFlight.remove(key) }
                cancel.close()
            }
        }
    }

    companion object {
        /** Render threads: two keep a phone's big cores busy without starving the UI's. */
        const val WORKERS = 2
    }
}
