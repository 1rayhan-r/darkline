package reader.app

import kotlin.math.max
import reader.engine.Detector.Companion.TIP_DARK
import reader.engine.Detector.Companion.TIP_FOUND
import reader.engine.Detector.Companion.TIP_NO_PAGE

/**
 * The tip the camera's pill shows when no page is found, by the scanner design's timing, from the
 * core's reason on each frame looked at: none until 2 s without a page, then the reason that took
 * 1 s of the last 1.2; kept 3 s at least, then changed for another lasting 1.5 s, or back to Line
 * up the page 1 s after its reason goes. A page ends it at once. Times in ms on one clock.
 */
internal class Tips {
    /** What's shown: TIP_FOUND (a page), TIP_NO_PAGE (Line up the page) or a tip; since when. */
    private var shown = TIP_FOUND
    private var shownAt = 0L
    private var lostAt = -1L
    private var lastAt = -1L
    /** The last frames' (when, reason), oldest first: each reason lasting until the next frame. */
    private val recent = ArrayDeque<Pair<Long, Int>>()
    /** What would be shown by the last frames, and since when. */
    private var next = TIP_NO_PAGE
    private var nextSince = 0L
    /** Too dark isn't said before this: the torch just came on. */
    private var darkFrom = 0L

    @Synchronized
    fun saw(page: Boolean, reason: Int, at: Long): Int {
        // A page, or frames that stopped a while (the review was over the camera): from the start.
        if (page || (lastAt >= 0 && at - lastAt > GAP)) {
            lostAt = -1
            recent.clear()
        }
        lastAt = at
        if (page) return show(TIP_FOUND, at)
        if (lostAt < 0) {
            lostAt = at
            next = TIP_NO_PAGE
            nextSince = at
            show(TIP_NO_PAGE, at)
        }
        recent.addLast(at to if (reason == TIP_FOUND || (reason == TIP_DARK && at < darkFrom)) TIP_NO_PAGE else reason)
        while (recent.size > 1 && recent[1].first <= at - WINDOW) recent.removeFirst()
        val lasted = HashMap<Int, Long>()
        for (k in recent.indices) {
            val end = if (k + 1 < recent.size) recent[k + 1].first else at
            lasted.merge(recent[k].second, max(0L, end - max(recent[k].first, at - WINDOW)), Long::plus)
        }
        val held = lasted.entries.firstOrNull { it.key != TIP_NO_PAGE && it.value >= MAJORITY }?.key
        val now = if (held != null && at - lostAt >= DELAY) held else TIP_NO_PAGE
        if (now != next) {
            next = now
            nextSince = at
        }
        when {
            now == shown -> {}
            shown == TIP_NO_PAGE -> show(now, at)
            at - shownAt < HOLD -> {}
            now == TIP_NO_PAGE && at - nextSince >= BACK -> show(now, at)
            now != TIP_NO_PAGE && at - nextSince >= SWITCH -> show(now, at)
        }
        return shown
    }

    /** The torch came on (Turn on light): Line up the page at once, and too dark only if it still is a while on. */
    @Synchronized
    fun lightOn(at: Long): Int {
        darkFrom = at + DARK_AGAIN
        recent.clear()
        if (shown == TIP_DARK) show(TIP_NO_PAGE, at)
        return shown
    }

    private fun show(tip: Int, at: Long): Int {
        if (tip != shown) {
            shown = tip
            shownAt = at
        }
        return shown
    }

    private companion object {
        const val DELAY = 2000L
        const val WINDOW = 1200L
        const val MAJORITY = 1000L
        const val HOLD = 3000L
        const val SWITCH = 1500L
        const val BACK = 1000L
        const val GAP = 500L
        /** With the torch on, too dark counts from 1 s, so it's said 2 s after (it takes 1 s to hold). */
        const val DARK_AGAIN = 1000L
    }
}
