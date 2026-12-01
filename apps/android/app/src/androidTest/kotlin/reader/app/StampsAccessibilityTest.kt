package reader.app

import android.content.Intent
import android.graphics.Rect
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.content.FileProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A stamp as TalkBack has it, through the accessibility tree a screen reader reads: placed from Add ▸
 * Stamp, it's a node named by its words with actions to turn, move, resize and delete it; each does
 * what it says; Opacity is a button in its bar. On a device or emulator: ./gradlew :app:connectedDebugAndroidTest
 * (ANDROID_SERIAL picks one).
 */
@RunWith(AndroidJUnit4::class)
class StampsAccessibilityTest {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val ui get() = inst.uiAutomation

    /** The first node anywhere on screen that [match]es, waited for. */
    private fun find(timeout: Long = 10_000, match: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        val until = System.currentTimeMillis() + timeout
        while (System.currentTimeMillis() < until) {
            val roots = ui.windows.mapNotNull { it.root } + listOfNotNull(ui.rootInActiveWindow)
            for (r in roots) {
                val q = ArrayDeque(listOf(r))
                while (q.isNotEmpty()) {
                    val n = q.removeFirst()
                    if (match(n)) return n
                    for (i in 0 until n.childCount) n.getChild(i)?.let(q::add)
                }
            }
            Thread.sleep(200)
        }
        return null
    }

    private fun named(words: String) = find { it.text?.toString() == words || it.contentDescription?.toString() == words }

    private fun stamp(timeout: Long = 10_000) = find(timeout) { it.contentDescription?.toString()?.startsWith("Stamp: Approved") == true }

    /** A press on [words]: the node, or the nearest one above it that takes a click. */
    private fun press(words: String) {
        var n = assertNotNull("$words on screen", named(words)).let { named(words)!! }
        while (!n.isClickable) n = n.parent ?: break
        assertTrue("$words pressed", n.performAction(AccessibilityNodeInfo.ACTION_CLICK))
        Thread.sleep(800)
    }

    /** Where [n] is now: fetched again, past the tree's cache. */
    private fun bounds(n: AccessibilityNodeInfo) = Rect().also { n.refresh(); n.getBoundsInScreen(it) }

    /** Stamp's action called [label], performed; the stamp once its node has changed (or gone), else as it was. */
    private fun act(label: String): AccessibilityNodeInfo? {
        val n = stamp()!!
        val before = bounds(n)
        val a = n.actionList.firstOrNull { it.label?.toString() == label }
        assertNotNull("$label among its actions", a)
        assertTrue(n.performAction(a!!.id))
        val until = System.currentTimeMillis() + 5_000
        while (System.currentTimeMillis() < until) {
            Thread.sleep(300)
            val now = stamp(500) ?: return null
            if (bounds(now) != before) return now
        }
        return stamp(1_000)
    }

    @Test
    fun aStampIsPlacedTurnedMovedResizedFadedAndDeletedThroughItsNode() {
        val ctx = inst.targetContext
        // Beside the app's own sample (Home's Try a sample), handed over as it hands that one.
        val f = File(ctx.filesDir, "sample/a11y-${System.currentTimeMillis()}.pdf").apply {
            parentFile?.mkdirs()
            ctx.assets.open("Sample.pdf").use { input -> outputStream().use { input.copyTo(it) } }
        }
        inst.startActivitySync(Intent(ctx, ReaderActivity::class.java).setData(FileProvider.getUriForFile(ctx, ctx.packageName + SCANS_AUTHORITY, f)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION))
        assertNotNull("the reader", named("Add"))
        press("Add")
        press("Stamp")
        press("Approved")

        // Named by its words, the date among them, with its nine actions.
        val placed = assertNotNull("the stamp's node", stamp()).let { stamp()!! }
        assertTrue(placed.contentDescription.toString(), placed.contentDescription.contains(Regex("20[0-9]{2}")))
        val labels = placed.actionList.mapNotNull { it.label?.toString() }
        for (l in listOf("Turn clockwise", "Turn anticlockwise", "Move left", "Move right", "Move up", "Move down", "Make bigger", "Make smaller", "Delete")) assertTrue("$l in $labels", l in labels)

        val b0 = bounds(placed)
        val b1 = bounds(act("Move right")!!)
        assertTrue("moved right: $b0 -> $b1", b1.left > b0.left && kotlin.math.abs(b1.width() - b0.width()) <= 2)
        val b2 = bounds(act("Make bigger")!!)
        assertTrue("bigger: $b1 -> $b2", b2.width() > b1.width())
        val b3 = bounds(act("Turn clockwise")!!)
        assertTrue("turned 15°: its box taller, $b2 -> $b3", b3.height() > b2.height())
        val b4 = bounds(act("Turn anticlockwise")!!)
        assertEquals("turned back", b2.height().toFloat(), b4.height().toFloat(), 3f)

        // Opacity: a button in its bar, then a level.
        press("Opacity")
        press("50%")
        assertNotNull("still there, faded", stamp())

        assertEquals("deleted", null, act("Delete"))
    }
}
