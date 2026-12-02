package reader.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.View
import android.widget.ImageView
import androidx.core.graphics.scale
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.math.roundToInt

/**
 * A debug build's stand-in for the camera, to check the scanner where there's none to point (an
 * emulator): photos pushed to files/scan-feed/ (adb, run-as) are its frames, the one named in
 * files/scan-feed/current (its index, 0 if none) shown and looked at about 15 times a second as
 * CameraX's 640 x 480 luma would be, its JPEG what the shutter takes. Each look's time goes to the
 * log ("scan-feed"). No photos there: the camera.
 */
internal object ScanFeed {
    fun source(context: Context, detector: PageDetector, onSeen: (Seen) -> Unit): ScanSource? {
        val dir = File(context.filesDir, "scan-feed")
        val photos = dir.listFiles { f -> f.name.endsWith(".jpg") }?.sortedBy { it.name }.orEmpty()
        return if (photos.isEmpty()) null else Feed(context, dir, photos, detector, onSeen)
    }

    private class Feed(context: Context, private val dir: File, private val photos: List<File>, private val detector: PageDetector, private val onSeen: (Seen) -> Unit) : ScanSource {
        private val image = ImageView(context).apply { scaleType = ImageView.ScaleType.CENTER_CROP }
        override val view: View = image
        private val main = Handler(Looper.getMainLooper())
        private val loop = Executors.newSingleThreadScheduledExecutor { Thread(it, "scan-feed") }
        private var shown = -1
        private var yuv: Triple<ByteBuffer, ByteBuffer, ByteBuffer>? = null
        private var looks = 0
        private var nanos = 0L

        @Volatile
        override var looking = true
        override val hasTorch = false

        override fun torch(on: Boolean) {}

        override fun start(failed: () -> Unit) {
            loop.scheduleWithFixedDelay(::frame, 0, 66, TimeUnit.MILLISECONDS)
        }

        /** The photo named now, shown and looked at. */
        private fun frame() {
            val i = (runCatching { File(dir, "current").readText().trim().toInt() }.getOrNull() ?: 0).coerceIn(0, photos.size - 1)
            if (i != shown) {
                shown = i
                val bmp = BitmapFactory.decodeFile(photos[i].path, BitmapFactory.Options().apply { inSampleSize = 4 }) ?: return
                main.post { image.setImageBitmap(bmp) }
                yuv = yuv420(bmp)
            }
            val (y, cb, cr) = yuv ?: return
            if (!looking) return
            val t = System.nanoTime()
            val seen = detector.lookYuv(y, W, H, W, cb, cr, W / 2, 1, 0)
            nanos += System.nanoTime() - t
            if (++looks % 30 == 0) {
                Log.i(TAG, "detector: %.2f ms a frame over 30".format(nanos / 30 / 1e6))
                nanos = 0
            }
            onSeen(seen)
        }

        override fun take(done: (ByteArray, Int) -> Unit, failed: () -> Unit) {
            loop.execute {
                detector.taken()
                val bytes = runCatching { photos[shown.coerceAtLeast(0)].readBytes() }.getOrNull()
                main.post { if (bytes != null) done(bytes, 0) else failed() }
            }
        }

        override fun attachBurst(scan: reader.engine.Scan, page: Int) = detector.attachBurst(scan, page)

        override fun close() {
            loop.execute { detector.close() }
            loop.shutdown()
        }

        /** The photo as the camera's analysis frame: 480 x 640 upright YUV 4:2:0 (planar I420). */
        private fun yuv420(bmp: Bitmap): Triple<ByteBuffer, ByteBuffer, ByteBuffer> {
            val s = bmp.scale(W, H)
            val px = IntArray(W * H)
            s.getPixels(px, 0, W, 0, 0, W, H)
            val y = ByteBuffer.allocateDirect(W * H)
            val cb = ByteBuffer.allocateDirect((W / 2) * (H / 2))
            val cr = ByteBuffer.allocateDirect((W / 2) * (H / 2))
            for (row in 0 until H) {
                for (col in 0 until W) {
                    val p = px[row * W + col]
                    val r = (p shr 16) and 0xFF
                    val g = (p shr 8) and 0xFF
                    val b = p and 0xFF
                    y.put(((77 * r + 150 * g + 29 * b) shr 8).coerceIn(0, 255).toByte())
                    if ((row and 1) == 0 && (col and 1) == 0) {
                        cb.put((128 + ((-43 * r - 85 * g + 128 * b) shr 8)).coerceIn(0, 255).toByte())
                        cr.put((128 + ((128 * r - 107 * g - 21 * b) shr 8)).coerceIn(0, 255).toByte())
                    }
                }
            }
            y.rewind()
            cb.rewind()
            cr.rewind()
            return Triple(y, cb, cr)
        }
    }

    private const val TAG = "scan-feed"

    // The photos are upright and 3:4: the frame as it's held, upright already (rotation 0).
    private const val W = 480
    private const val H = 640
}
