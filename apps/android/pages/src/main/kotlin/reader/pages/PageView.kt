package reader.pages

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.drawable.Drawable
import android.util.TypedValue
import android.view.ActionMode
import android.view.GestureDetector
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.widget.OverScroller
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.ln
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import reader.engine.PageText
import reader.engine.SearchHit

/**
 * The pages, in a column. Their boxes come from their sizes before any pixels (nothing moves as
 * pixels land); each page draws its paper, then its preview, then the last complete tile level,
 * then the current one, so a pinch or a fling never shows a blank tile or a flash: what's there is
 * scaled until sharper tiles replace it. Direct input lands 1:1 on the next frame; nothing animates
 * but a fling's own deceleration.
 *
 * Geometry: page sizes are in points; at zoom 1 the widest page fits the width less [margin] each
 * side ([fit] pixels per point); scroll offsets are in content pixels at the current scale.
 */
class PageView(context: Context) : View(context) {
    interface Listener {
        fun onPage(page: Int) {}
        fun onTap() {}
        fun onUri(uri: String) {}
        /** The first time every page on screen is sharp (the reader's "fully drawn"). */
        fun onSharp() {}
    }

    var listener: Listener? = null
    private var pages: Pages? = null
    private var sizes = emptyList<reader.engine.PageSize>()

    private val density = resources.displayMetrics.density
    private val margin = 8 * density
    private val gap = 8 * density
    private var tops = FloatArray(0) // each page's top in points
    private var total = 0f
    private var widest = 1f
    private var fit = 1f
    private var zoom = 1f
    private val scale get() = fit * zoom
    private var sx = 0f
    private var sy = 0f

    /** Space the chrome covers (status bar and toolbar above, navigation bar below), in pixels. */
    var padTop = 0
        set(v) { field = v; clamp(); invalidate() }
    var padBottom = 0
        set(v) { field = v; clamp(); invalidate() }

    /** The tile level shown when complete, and the one being completed. */
    private var targetQ = 0
    private var fallbackQ = 0
    private var pinching = false
    private var sharpOnce = false
    private var page = -1
    private var pending: Pair<Int, Float>? = null

    private val paper = Paint().apply { color = Color.WHITE }
    private val edge = Paint().apply { style = Paint.Style.STROKE; strokeWidth = 1f }
    private val bitmapPaint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val hitPaint = Paint()
    private val currentHitPaint = Paint()
    private val selectionPaint = Paint()
    private val r = Rect()
    private val rf = RectF()

    private val scroller = OverScroller(context)
    private val onLanded: () -> Unit = { invalidate() }

    fun setColors(surround: Int, border: Int, hit: Int, currentHit: Int, selection: Int) {
        setBackgroundColor(surround)
        edge.color = border
        hitPaint.color = hit
        currentHitPaint.color = currentHit
        selectionPaint.color = selection
        invalidate()
    }

    fun setPages(p: Pages?) {
        pages?.removeListener(onLanded)
        pages = p
        p?.addListener(onLanded)
        sizes = p?.doc?.pageSizes ?: emptyList()
        sharpOnce = false
        clearSelection()
        relayout()
        invalidate()
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        pages?.removeListener(onLanded)
        mode?.finish()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        pages?.let {
            it.removeListener(onLanded)
            it.addListener(onLanded)
        }
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        val keep = if (oldw > 0) position() else null
        relayout()
        keep?.let { goTo(it.first, it.second) }
    }

    private fun relayout() {
        if (sizes.isEmpty() || width == 0) return
        widest = sizes.maxOf { it.width }
        fit = (width - 2 * margin) / widest
        val gapPts = gap / fit
        tops = FloatArray(sizes.size)
        var y = 0f
        for (i in sizes.indices) {
            tops[i] = y
            y += sizes[i].height + gapPts
        }
        total = y - gapPts
        targetQ = levelQ()
        fallbackQ = targetQ
        pending?.let { (p, o) -> pending = null; goTo(p, o) }
        clamp()
    }

    // ---- Geometry ----

    private fun contentWidth() = max(width.toFloat(), (widest + 2 * margin / fit) * scale)

    private fun contentHeight() = padTop + total * scale + padBottom

    private fun pageLeft(i: Int) = (contentWidth() - sizes[i].width * scale) / 2 - sx

    private fun pageTop(i: Int) = padTop + tops[i] * scale - sy

    /** The tile scale for this zoom: steps of √2 above it, so tiles are never softer than the screen. */
    private fun levelQ(): Int {
        val level = ceil(2 * ln(zoom.toDouble()) / ln(2.0) - 0.01).toInt().coerceIn(0, 6)
        return (fit * 2.0.pow(level / 2.0) * 1000).roundToInt()
    }

    private fun clamp() {
        sx = sx.coerceIn(0f, max(0f, contentWidth() - width))
        sy = sy.coerceIn(0f, max(0f, contentHeight() - height))
    }

    /** The page at a view point, and the point in its points, or null between pages. */
    private fun pageAt(x: Float, y: Float): Triple<Int, Float, Float>? {
        for (i in visible()) {
            val px = (x - pageLeft(i)) / scale
            val py = (y - pageTop(i)) / scale
            if (px >= 0 && py >= 0 && px <= sizes[i].width && py <= sizes[i].height) return Triple(i, px, py)
        }
        return null
    }

    private fun visible(): IntRange {
        if (sizes.isEmpty()) return IntRange.EMPTY
        // The first page whose bottom is below the view's top, by binary search on the tops.
        val topPts = (sy - padTop) / scale
        var lo = 0
        var hi = sizes.size - 1
        while (lo < hi) {
            val mid = (lo + hi) / 2
            if (tops[mid] + sizes[mid].height < topPts) lo = mid + 1 else hi = mid
        }
        var last = lo
        val bottomPts = (sy + height - padTop) / scale
        while (last + 1 < sizes.size && tops[last + 1] < bottomPts) last++
        return lo..last
    }

    /** Where the view is: the page at its top edge, and how far down that page, in points ([goTo] returns here). */
    fun position(): Pair<Int, Float> {
        if (sizes.isEmpty()) return 0 to 0f
        val y = sy / scale
        val i = tops.indexOfLast { it <= y }.coerceAtLeast(0)
        return i to max(0f, y - tops[i])
    }

    /** The page being read: the one a third of the way down the space under the chrome. */
    fun currentPage(): Int {
        if (sizes.isEmpty()) return 0
        val y = (sy + (height - padTop - padBottom) / 3f) / scale
        return tops.indexOfLast { it <= y }.coerceAtLeast(0)
    }

    /** Scrolls so [page]'s point [offset] (from its top, in points) is just under the chrome. */
    fun goTo(page: Int, offset: Float = 0f) {
        if (width == 0 || sizes.isEmpty()) {
            pending = page to offset
            return
        }
        scroller.forceFinished(true)
        sy = (tops[page.coerceIn(0, sizes.size - 1)] + offset) * scale
        clamp()
        changed()
    }

    private fun changed() {
        val p = currentPage()
        if (p != page) {
            page = p
            listener?.onPage(p)
        }
        invalidate()
    }

    private fun scrollByPx(dx: Float, dy: Float) {
        sx += dx
        sy += dy
        clamp()
        changed()
    }

    private fun zoomTo(z: Float, fx: Float, fy: Float) {
        val nz = z.coerceIn(1f, 8f)
        if (nz == zoom) return
        // Keep the document point under the focus where it is.
        val docX = (sx + fx - contentWidth() / 2) / scale
        val docY = (sy + fy - padTop) / scale
        zoom = nz
        sx = docX * scale + contentWidth() / 2 - fx
        sy = docY * scale + padTop - fy
        clamp()
        if (!pinching) targetQ = levelQ()
        changed()
    }

    // ---- Drawing ----

    override fun onDraw(canvas: Canvas) {
        val p = pages ?: return
        if (sizes.isEmpty()) return
        want.clear()
        var complete = true
        val vis = visible()
        for (i in vis) {
            val left = pageLeft(i)
            val top = pageTop(i)
            val w = sizes[i].width * scale
            val h = sizes[i].height * scale
            rf.set(left, top, left + w, top + h)
            canvas.drawRect(rf, paper)
            canvas.drawRect(rf, edge)
            p.preview(i)?.let { canvas.drawBitmap(it, null, rf, bitmapPaint) }
            if (fallbackQ != targetQ) drawTiles(canvas, p, i, fallbackQ, left, top, null)
            if (!drawTiles(canvas, p, i, targetQ, left, top, if (pinching) null else want)) complete = false
            drawOverlays(canvas, i, left, top)
        }
        if (complete && !pinching) {
            fallbackQ = targetQ
            if (!sharpOnce) {
                sharpOnce = true
                listener?.onSharp()
            }
        }
        if (!pinching) request(p, vis)
    }

    /** The tiles this frame missed and the previews around it, for the workers ([want] holds what onDraw found). */
    private val want = ArrayList<TileKey>()
    private var asked: List<TileKey> = emptyList()

    private fun request(p: Pages, vis: IntRange) {
        // Visible tiles first, nearest the middle first; then the previews of the pages on screen
        // and of the three below and two above (the fallback a fling shows first).
        want.sortBy { k -> distance(k) }
        for (i in vis) want += TileKey(i, 0, -1, -1)
        for (i in vis.last + 1..min(sizes.size - 1, vis.last + 3)) want += TileKey(i, 0, -1, -1)
        for (i in max(0, vis.first - 2) until vis.first) want += TileKey(i, 0, -1, -1)
        // Most frames want what the last one did: the workers' list changes only when this does.
        if (want != asked) {
            asked = ArrayList(want)
            p.want(asked)
        }
        for (i in vis) p.linksNow(i)
    }

    private fun distance(k: TileKey): Float {
        val s = k.scaleQ / 1000f
        val k2 = scale / s
        val cx = pageLeft(k.page) + (k.col + 0.5f) * TILE * k2
        val cy = pageTop(k.page) + (k.row + 0.5f) * TILE * k2
        return hypot(cx - width / 2f, cy - height / 2f)
    }

    /** Draws [page]'s tiles at [q] that are in view; adds the missing ones to [want]. True when none was missing. */
    private fun drawTiles(canvas: Canvas, p: Pages, page: Int, q: Int, left: Float, top: Float, want: MutableList<TileKey>?): Boolean {
        val rs = q / 1000f
        val k = scale / rs
        val pw = ceil(sizes[page].width * rs)
        val ph = ceil(sizes[page].height * rs)
        val x0 = max(0f, -left / k)
        val y0 = max(0f, -top / k)
        val x1 = min(pw, (width - left) / k)
        val y1 = min(ph, (height - top) / k)
        if (x1 <= x0 || y1 <= y0) return true
        var all = true
        for (row in floor(y0 / TILE).toInt()..floor((y1 - 1) / TILE).toInt()) {
            for (col in floor(x0 / TILE).toInt()..floor((x1 - 1) / TILE).toInt()) {
                val key = TileKey(page, q, col, row)
                val bmp = p.tile(key)
                if (bmp == null) {
                    all = false
                    want?.add(key)
                    continue
                }
                // Rounded edges shared by neighbours: no hairline seams at fractional scales.
                r.set(
                    (left + col * TILE * k).roundToInt(), (top + row * TILE * k).roundToInt(),
                    (left + (col * TILE + bmp.width) * k).roundToInt(), (top + (row * TILE + bmp.height) * k).roundToInt(),
                )
                canvas.drawBitmap(bmp, null, r, bitmapPaint)
            }
        }
        return all
    }

    // ---- Search hits and selection ----

    private var hits: List<SearchHit> = emptyList()
    private var currentHit = -1

    fun setHits(list: List<SearchHit>, current: Int) {
        hits = list
        currentHit = current
        invalidate()
    }

    /** Shows match [index] of the hits: scrolled to just under the chrome if it's out of view. */
    fun showHit(index: Int) {
        val h = hits.getOrNull(index) ?: return
        currentHit = index
        if (h.rects.size >= 4) {
            val top = pageTop(h.page) + h.rects[1] * scale
            val bottom = pageTop(h.page) + h.rects[3] * scale
            if (top < padTop || bottom > height - padBottom) goTo(h.page, max(0f, h.rects[1] - 48 / fit))
        }
        invalidate()
    }

    private fun drawOverlays(canvas: Canvas, page: Int, left: Float, top: Float) {
        for ((n, h) in hits.withIndex()) {
            if (h.page != page) continue
            val paint = if (n == currentHit) currentHitPaint else hitPaint
            for (j in 0 until h.rects.size / 4) {
                rf.set(left + h.rects[j * 4] * scale, top + h.rects[j * 4 + 1] * scale, left + h.rects[j * 4 + 2] * scale, top + h.rects[j * 4 + 3] * scale)
                canvas.drawRect(rf, paint)
            }
        }
        val s = selection ?: return
        if (s.page != page) return
        for (b in s.rects()) {
            rf.set(left + b.left * scale, top + b.top * scale, left + b.right * scale, top + b.bottom * scale)
            canvas.drawRect(rf, selectionPaint)
        }
        handles(s, left, top)
        startHandle?.draw(canvas)
        endHandle?.draw(canvas)
    }

    private class Selection(val page: Int, val text: PageText, var start: Int, var end: Int) {
        fun box(i: Int) = RectF(text.boxes[i * 4], text.boxes[i * 4 + 1], text.boxes[i * 4 + 2], text.boxes[i * 4 + 3])

        /** The selected characters' boxes, one per line (the core's line numbers). */
        fun rects(): List<RectF> {
            val out = ArrayList<RectF>()
            var line = -1
            for (i in start until end) {
                val b = box(i)
                if (b.width() <= 0 && b.height() <= 0) continue
                if (text.lines[i] == line) out.last().union(b) else out += b
                line = text.lines[i]
            }
            return out
        }
    }

    private var selection: Selection? = null
    private var mode: ActionMode? = null
    /** The platform's own selection handles, from the theme. */
    private val handleDrawables: Pair<Drawable?, Drawable?> by lazy {
        fun handle(attr: Int): Drawable? {
            val v = TypedValue()
            return if (context.theme.resolveAttribute(attr, v, true)) context.getDrawable(v.resourceId) else null
        }
        handle(android.R.attr.textSelectHandleLeft) to handle(android.R.attr.textSelectHandleRight)
    }
    private var startHandle: Drawable? = null
    private var endHandle: Drawable? = null
    private var dragging = 0 // 1: the start handle, 2: the end handle

    private fun handles(s: Selection, left: Float, top: Float) {
        val (l, rr) = handleDrawables
        val a = s.box(s.start)
        val b = s.box(max(s.start, s.end - 1))
        // The platform's hotspots (TextView's Editor): the left handle's at 3/4 of its width, the right's at 1/4.
        l?.let {
            val x = (left + a.left * scale).roundToInt()
            val y = (top + a.bottom * scale).roundToInt()
            it.setBounds(x - it.intrinsicWidth * 3 / 4, y, x + it.intrinsicWidth / 4, y + it.intrinsicHeight)
        }
        rr?.let {
            val x = (left + b.right * scale).roundToInt()
            val y = (top + b.bottom * scale).roundToInt()
            it.setBounds(x - it.intrinsicWidth / 4, y, x + it.intrinsicWidth * 3 / 4, y + it.intrinsicHeight)
        }
        startHandle = l
        endHandle = rr
    }

    fun clearSelection() {
        selection = null
        mode?.finish()
        mode = null
        invalidate()
    }

    private fun nearestChar(t: PageText, x: Float, y: Float): Int {
        var best = -1
        var bestD = Float.MAX_VALUE
        for (i in 0 until t.boxes.size / 4) {
            val l = t.boxes[i * 4]
            val tp = t.boxes[i * 4 + 1]
            val rt = t.boxes[i * 4 + 2]
            val b = t.boxes[i * 4 + 3]
            if (rt <= l && b <= tp) continue
            val dx = if (x < l) l - x else if (x > rt) x - rt else 0f
            val dy = if (y < tp) tp - y else if (y > b) y - b else 0f
            val d = dx * dx + dy * dy * 4 // nearer lines count more than nearer columns
            if (d < bestD) {
                bestD = d
                best = i
            }
        }
        return best
    }

    private fun selectWord(x: Float, y: Float) {
        val p = pages ?: return
        val (page, px, py) = pageAt(x, y) ?: return
        p.text(page) { t ->
            val i = nearestChar(t, px, py)
            if (i < 0) return@text
            // The core's word around the character, else the character alone.
            var start = i
            var end = i + 1
            for (w in 0 until t.words.size / 2) {
                val first = t.words[w * 2]
                if (i >= first && i < first + t.words[w * 2 + 1]) {
                    start = first
                    end = first + t.words[w * 2 + 1]
                    break
                }
            }
            selection = Selection(page, t, start, end)
            performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS)
            showActions()
            invalidate()
        }
    }

    private fun showActions() {
        if (mode != null) {
            mode?.invalidateContentRect()
            return
        }
        mode = startActionMode(object : ActionMode.Callback2() {
            override fun onCreateActionMode(m: ActionMode, menu: Menu): Boolean {
                menu.add(Menu.NONE, android.R.id.copy, 0, android.R.string.copy).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
                menu.add(Menu.NONE, android.R.id.selectAll, 1, android.R.string.selectAll).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
                return true
            }

            override fun onPrepareActionMode(m: ActionMode, menu: Menu) = false

            override fun onActionItemClicked(m: ActionMode, item: MenuItem): Boolean {
                val s = selection ?: return false
                when (item.itemId) {
                    android.R.id.copy -> {
                        pages?.textRange(s.page, s.start, s.end) { text ->
                            context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(null, text))
                        }
                        clearSelection()
                    }
                    android.R.id.selectAll -> {
                        s.start = 0
                        s.end = s.text.count
                        m.invalidateContentRect()
                        invalidate()
                    }
                }
                return true
            }

            override fun onDestroyActionMode(m: ActionMode) {
                if (mode === m) {
                    mode = null
                    selection = null
                    invalidate()
                }
            }

            override fun onGetContentRect(m: ActionMode, view: View, out: Rect) {
                val s = selection ?: return
                val rs = s.rects()
                if (rs.isEmpty()) return
                val u = RectF(rs[0]).apply { rs.forEach { union(it) } }
                val left = pageLeft(s.page)
                val top = pageTop(s.page)
                out.set((left + u.left * scale).toInt(), (top + u.top * scale).toInt(), (left + u.right * scale).toInt(), (top + u.bottom * scale).toInt())
            }
        }, ActionMode.TYPE_FLOATING)
    }

    /** A drag that starts on a selection handle moves that end of the selection. */
    private fun dragHandle(e: MotionEvent): Boolean {
        val s = selection ?: return false
        val slop = 24 * density
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                dragging = when {
                    startHandle?.bounds?.let { grow(it, slop).contains(e.x.toInt(), e.y.toInt()) } == true -> 1
                    endHandle?.bounds?.let { grow(it, slop).contains(e.x.toInt(), e.y.toInt()) } == true -> 2
                    else -> 0
                }
                if (dragging != 0) mode?.hide(Long.MAX_VALUE)
                return dragging != 0
            }
            MotionEvent.ACTION_MOVE -> {
                if (dragging == 0) return false
                // The point just above the finger, where the handle's text is.
                val px = (e.x - pageLeft(s.page)) / scale
                val py = (e.y - 24 * density - pageTop(s.page)) / scale
                val i = nearestChar(s.text, px, py)
                if (i >= 0) {
                    if (dragging == 1) s.start = min(i, s.end - 1) else s.end = max(i + 1, s.start + 1)
                    invalidate()
                }
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (dragging == 0) return false
                dragging = 0
                mode?.hide(0)
                mode?.invalidateContentRect()
                return true
            }
        }
        return dragging != 0
    }

    private fun grow(b: Rect, by: Float) = Rect(b).apply { inset(-by.toInt(), -by.toInt()) }

    // ---- Input ----

    private var lastFocus: Pair<Float, Float>? = null

    private val scaler = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScaleBegin(d: ScaleGestureDetector): Boolean {
            pinching = true
            scroller.forceFinished(true)
            lastFocus = d.focusX to d.focusY
            return true
        }

        override fun onScale(d: ScaleGestureDetector): Boolean {
            // Two fingers that move together also pan.
            lastFocus?.let { (fx, fy) -> scrollByPx(fx - d.focusX, fy - d.focusY) }
            lastFocus = d.focusX to d.focusY
            zoomTo(zoom * d.scaleFactor, d.focusX, d.focusY)
            return true
        }

        override fun onScaleEnd(d: ScaleGestureDetector) {
            pinching = false
            lastFocus = null
            targetQ = levelQ()
            invalidate()
        }
    }).apply { isQuickScaleEnabled = false }

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent): Boolean {
            scroller.forceFinished(true)
            return true
        }

        override fun onScroll(e1: MotionEvent?, e2: MotionEvent, dx: Float, dy: Float): Boolean {
            if (!pinching) scrollByPx(dx, dy)
            return true
        }

        override fun onFling(e1: MotionEvent?, e2: MotionEvent, vx: Float, vy: Float): Boolean {
            if (pinching) return false
            scroller.fling(sx.toInt(), sy.toInt(), -vx.toInt(), -vy.toInt(), 0, max(0f, contentWidth() - width).toInt(), 0, max(0f, contentHeight() - height).toInt())
            postInvalidateOnAnimation()
            return true
        }

        override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
            if (selection != null) {
                clearSelection()
                return true
            }
            val hit = pageAt(e.x, e.y)
            if (hit != null) {
                val (page, px, py) = hit
                val link = pages?.linksNow(page)?.firstOrNull { px >= it.left && px <= it.right && py >= it.top && py <= it.bottom }
                if (link != null) {
                    val uri = link.uri
                    if (uri != null) listener?.onUri(uri) else if (link.page >= 0) goTo(link.page, max(0f, link.y - 24 / fit))
                    return true
                }
            }
            performClick()
            return true
        }

        override fun onDoubleTap(e: MotionEvent): Boolean {
            // Read a column: 1 → 2.5 at the tap, back to 1 from anything else. Lands at once.
            zoomTo(if (zoom < 1.5f) 2.5f else 1f, e.x, e.y)
            targetQ = levelQ()
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            if (!pinching) selectWord(e.x, e.y)
        }
    })

    /** A tap between links shows or hides the reader's chrome (what TalkBack's click does too). */
    override fun performClick(): Boolean {
        super.performClick()
        listener?.onTap()
        return true
    }

    // performClick runs from the gesture detector's single tap (onSingleTapConfirmed), which lint can't follow.
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (dragHandle(e)) return true
        scaler.onTouchEvent(e)
        if (!scaler.isInProgress) gestures.onTouchEvent(e)
        return true
    }

    override fun computeScroll() {
        if (scroller.computeScrollOffset()) {
            sx = scroller.currX.toFloat()
            sy = scroller.currY.toFloat()
            clamp()
            changed()
            postInvalidateOnAnimation()
        }
    }

    /** Bytes of the tiles on screen now, for trimming to them under memory pressure. */
    fun onScreenBytes(): Int {
        val vis = visible()
        if (vis.isEmpty()) return 0
        val area = width.toLong() * height * 4 * 2 // this level and the one under it
        return min(area, Int.MAX_VALUE.toLong()).toInt()
    }
}
