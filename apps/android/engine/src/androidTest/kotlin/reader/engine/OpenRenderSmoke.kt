package reader.engine

import android.graphics.Bitmap
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The critical path through the real JNI library on a device or emulator: open a PDF, render a
 * tile, read its text, search it. Opt-in: it runs only with `./gradlew :engine:connectedAndroidTest`.
 */
@RunWith(AndroidJUnit4::class)
class OpenRenderSmoke {
    /** One page with a line of Helvetica text. */
    private fun pdf(): ByteArray {
        val content = "BT /F1 36 Tf 72 700 Td (Hello reader) Tj ET"
        val objs = listOf(
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            "<< /Length ${content.length} >>\nstream\n$content\nendstream",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        )
        val out = StringBuilder("%PDF-1.7\n")
        val offsets = objs.mapIndexed { i, o -> out.length.also { out.append("${i + 1} 0 obj\n$o\nendobj\n") } }
        val xref = out.length
        out.append("xref\n0 ${objs.size + 1}\n0000000000 65535 f\r\n")
        offsets.forEach { out.append(String.format("%010d 00000 n\r\n", it)) }
        out.append("trailer\n<< /Size ${objs.size + 1} /Root 1 0 R >>\nstartxref\n$xref\n%%EOF\n")
        return out.toString().toByteArray(Charsets.ISO_8859_1)
    }

    @Test
    fun opensRendersReadsAndSearches() {
        val dir = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val file = File(dir, "smoke.pdf").apply { writeBytes(pdf()) }
        Document.open(file.path).use { doc ->
            assertEquals(1, doc.pageCount)
            assertEquals(612f, doc.pageSizes[0].width, 0.01f)
            // The text's corner: x 72, y 792 - 700 - 36 from the top, at one pixel a point.
            val bmp = Bitmap.createBitmap(256, 64, Bitmap.Config.ARGB_8888)
            Cancel().use { assertEquals(Document.RENDERED, doc.renderInto(0, 1f, 64, 50, 256, 64, bmp, it)) }
            val dark = (0 until 256 * 64).count { (bmp.getPixel(it % 256, it / 256) and 0xFF) < 128 }
            assertTrue("the text drew ($dark dark pixels)", dark > 100)
            val text = doc.text(0)
            assertTrue(text.count >= "Hello reader".length)
            assertEquals("Hello reader", doc.textRange(0, 0, text.count).trim())
            Cancel().use { assertEquals(1, doc.search("READER", 0, 1, it).size) }
        }
        file.delete()
    }
}
