package reader.app

import android.content.Context
import android.util.Size
import android.view.View
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.UseCaseGroup
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleOwner
import java.io.Closeable
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import reader.engine.Detector
import reader.engine.Scan

/**
 * What the page detector saw in a frame: the page's [quad] (TL, TR, BR, BL, x then y, normalised
 * to the upright frame) or null, whether it's [steady] enough to take (still and sharp), too
 * [small] in the frame (move closer), whether the frame is too [dark] to see it, and with no page
 * the core's [tip] (Detector.TIP_*), and the [progress] (0 to 1) towards steady as it's held
 * still (Auto's ring). Equal by value: a frame that sees what the last one did changes nothing on
 * screen (the state flow drops it).
 */
class Seen(val quad: FloatArray?, val steady: Boolean, val small: Boolean, val dark: Boolean, val tip: Int = 0, val progress: Float = 0f) {
    override fun equals(other: Any?) =
        other is Seen && steady == other.steady && small == other.small && dark == other.dark && tip == other.tip && progress == other.progress && quad.contentEquals(other.quad)

    override fun hashCode() = (((quad.contentHashCode() * 31 + steady.hashCode()) * 31 + small.hashCode()) * 31 + dark.hashCode() * 7 + tip) * 31 + progress.hashCode()
}

/** Looks for a page in a frame's luma or YUV 4:2:0 planes ([rotation]: degrees the frame is turned from upright), on the analysis thread. */
interface PageDetector : Closeable {
    fun look(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, rotation: Int): Seen

    fun lookYuv(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, cb: ByteBuffer?, cr: ByteBuffer?, uvStride: Int, uvPx: Int, rotation: Int): Seen =
        look(luma, width, height, rowStride, rotation)

    /** Attach recent preview burst frames to [scan]'s [page] for glare / low-light restoration. */
    fun attachBurst(scan: Scan, page: Int) {}

    /** A page was just taken: it isn't steady again until a page turns or the camera moves. */
    fun taken() {}

    override fun close() {}
}

/** No page, only whether the frame is too dark to find one (its mean light, every 16th pixel): what's left when the core can't look. */
object LightMeter : PageDetector {
    override fun look(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, rotation: Int): Seen {
        var sum = 0L
        var n = 0
        var y = 0
        while (y < height) {
            var x = 0
            while (x < width) {
                sum += luma.get(y * rowStride + x).toInt() and 0xFF
                n++
                x += 16
            }
            y += 16
        }
        val dark = n > 0 && sum / n < DARK
        return Seen(null, false, false, dark, if (dark) Detector.TIP_DARK else Detector.TIP_NO_PAGE)
    }

    private const val DARK = 40
}

/**
 * The core's page detector (reader_detector_*: the page's outline, held steady, too small, too dark); the light meter when it can't look.
 * With [neural] on (a developer's switch) its pages come from the page model ([open]ed when first wanted) on keyframes, about 5 a
 * second, instead of the core's own search; the core's tracker follows the page between them. [onKeyframe] hears each one's milliseconds.
 */
class CoreDetector(private val open: () -> PageModel? = { null }, private val onKeyframe: (Float) -> Unit = {}) : PageDetector {
    private val d = Detector()

    /** Set from any thread; applied at the next frame, on the analysis thread. */
    @Volatile
    var neural = false

    private var model: PageModel? = null
    private var unopened = false
    private var using = false
    private var keyframeAt = 0L

    override fun look(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, rotation: Int): Seen {
        keyframe(luma, width, height, rowStride, null, null, 0, 0, rotation)
        return d.look(luma, width, height, rowStride, rotation)?.let { Seen(it.quad, it.steady, it.small, it.dark, it.tip, it.progress) } ?: LightMeter.look(luma, width, height, rowStride, rotation)
    }

    override fun lookYuv(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, cb: ByteBuffer?, cr: ByteBuffer?, uvStride: Int, uvPx: Int, rotation: Int): Seen {
        keyframe(luma, width, height, rowStride, cb, cr, uvStride, uvPx, rotation)
        return d.lookYuv(luma, width, height, rowStride, cb, cr, uvStride, uvPx, rotation)?.let { Seen(it.quad, it.steady, it.small, it.dark, it.tip, it.progress) }
            ?: LightMeter.look(luma, width, height, rowStride, rotation)
    }

    /** Before a frame's look: the switch applied (the core's search when the model can't be had), and on a keyframe the model's answer given to the core. */
    private fun keyframe(luma: ByteBuffer, width: Int, height: Int, rowStride: Int, cb: ByteBuffer?, cr: ByteBuffer?, uvStride: Int, uvPx: Int, rotation: Int) {
        if (!neural) unopened = false
        if (neural && model == null && !unopened) model = open().also { unopened = it == null }
        val want = neural && model != null
        if (want != using) {
            using = want
            d.useModel(want)
            keyframeAt = 0L
        }
        val m = model?.takeIf { using } ?: return
        val now = android.os.SystemClock.uptimeMillis()
        if (now - keyframeAt < KEYFRAME_MS) return
        keyframeAt = now
        m.answer(d, luma, width, height, rowStride, cb, cr, uvStride, uvPx, rotation)?.let(onKeyframe)
    }

    override fun attachBurst(scan: Scan, page: Int) {
        scan.attachBurst(page, d)
    }

    override fun taken() = d.taken()

    override fun close() {
        model?.close()
        d.close()
    }
}

/** The page model's keyframes, ms apart (about 5 a second). */
private const val KEYFRAME_MS = 200L

/** Where the scanner's pages come from: the camera (or, in a debug build, a feed of photos). */
interface ScanSource {
    /** What it shows, 3:4. */
    val view: View

    /** Whether it looks for a page in its frames (not under the review). */
    var looking: Boolean

    val hasTorch: Boolean

    fun torch(on: Boolean)

    /** Starts it; [failed] when it can't. */
    fun start(failed: () -> Unit)

    /** Attach buffered preview burst frames to [scan]'s [page] for glare / low-light restoration. */
    fun attachBurst(scan: Scan, page: Int) {}

    /** A still: its JPEG bytes and the degrees it's turned from upright, on the main thread. */
    fun take(done: (ByteArray, Int) -> Unit, failed: () -> Unit)

    fun close()
}

/**
 * The back camera for scanning: a 4:3 preview, frames for [detector] (about 640 x 480, the
 * newest only: analysis never queues), and stills at the sensor's full 4:3 resolution. Bound to
 * [owner]'s lifecycle: it stops when the screen goes, and starts again when it comes back.
 */
class ScanCamera(context: Context, private val owner: LifecycleOwner, private val detector: () -> PageDetector, private val onSeen: (Seen) -> Unit) : ScanSource {
    private val app = context.applicationContext
    override val view = PreviewView(context).apply {
        // A SurfaceView: the frames go straight to the display, not through the view's own drawing.
        implementationMode = PreviewView.ImplementationMode.PERFORMANCE
        scaleType = PreviewView.ScaleType.FILL_CENTER
    }
    private val analysisThread = Executors.newSingleThreadExecutor { Thread(it, "scan-detect") }
    private var capture: ImageCapture? = null
    private var camera: Camera? = null
    private var analysis: ImageAnalysis? = null

    /** Whether frames are looked at: not under the review or the corners, where the analyzer is let go (no frames at all). */
    override var looking = true
        set(v) {
            if (field == v) return
            field = v
            analysis?.let { if (v) it.setAnalyzer(analysisThread, ::analyse) else it.clearAnalyzer() }
        }

    /** When the last frame was looked at, and whether it found no page (searching: about 15 a second, not 30). */
    private var lookedAt = 0L
    private var searching = true

    /** Binds the camera; [failed] when there's none or it can't be opened. */
    override fun start(failed: () -> Unit) {
        val future = ProcessCameraProvider.getInstance(app)
        future.addListener({
            val provider = runCatching { future.get() }.getOrNull() ?: return@addListener failed()
            val ratio = AspectRatioStrategy(androidx.camera.core.AspectRatio.RATIO_4_3, AspectRatioStrategy.FALLBACK_RULE_AUTO)
            val preview = Preview.Builder().setResolutionSelector(ResolutionSelector.Builder().setAspectRatioStrategy(ratio).build()).build()
            preview.surfaceProvider = view.surfaceProvider
            val analysis = ImageAnalysis.Builder()
                .setResolutionSelector(
                    ResolutionSelector.Builder().setAspectRatioStrategy(ratio)
                        .setResolutionStrategy(ResolutionStrategy(Size(640, 480), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)).build(),
                )
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
            this.analysis = analysis
            if (looking) analysis.setAnalyzer(analysisThread, ::analyse)
            // Near 12 MP: a page at 300 dpi needs no more, and a 48 MP photo costs the core three
            // times the time and memory (and four times the disk) for the same page.
            val still = ImageCapture.Builder()
                .setResolutionSelector(ResolutionSelector.Builder().setAspectRatioStrategy(ratio).setResolutionStrategy(ResolutionStrategy(Size(4032, 3024), ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER)).build())
                .setCaptureMode(ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY)
                .setJpegQuality(95)
                .build()
            capture = still
            val group = UseCaseGroup.Builder().addUseCase(preview).addUseCase(analysis).addUseCase(still).apply { view.viewPort?.let(::setViewPort) }.build()
            camera = runCatching {
                provider.unbindAll()
                provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, group)
            }.getOrNull()
            if (camera == null) failed()
        }, ContextCompat.getMainExecutor(app))
    }

    private fun analyse(image: ImageProxy) {
        image.use {
            if (!looking) return
            val at = it.imageInfo.timestamp
            if (searching && at - lookedAt < SEARCH_NS) return
            lookedAt = at
            val y = it.planes[0]
            val seen = if (it.planes.size >= 3) {
                val u = it.planes[1]
                val v = it.planes[2]
                detector().lookYuv(y.buffer, it.width, it.height, y.rowStride, u.buffer, v.buffer, u.rowStride, u.pixelStride, it.imageInfo.rotationDegrees)
            } else {
                detector().look(y.buffer, it.width, it.height, y.rowStride, it.imageInfo.rotationDegrees)
            }
            searching = seen.quad == null
            onSeen(seen)
        }
    }

    override val hasTorch get() = camera?.cameraInfo?.hasFlashUnit() == true

    override fun torch(on: Boolean) {
        camera?.cameraControl?.enableTorch(on)
    }

    /** A still: its JPEG bytes, as the camera encoded them, and the degrees it's turned from upright; on the main thread. The detector hears a page was taken. */
    override fun take(done: (ByteArray, Int) -> Unit, failed: () -> Unit) {
        analysisThread.execute { detector().taken() }
        val c = capture ?: return failed()
        c.takePicture(ContextCompat.getMainExecutor(app), object : ImageCapture.OnImageCapturedCallback() {
            override fun onCaptureSuccess(image: ImageProxy) {
                val bytes = image.use { i -> i.planes[0].buffer.let { b -> ByteArray(b.remaining()).also { b.get(it) } } to i.imageInfo.rotationDegrees }
                done(bytes.first, bytes.second)
            }

            override fun onError(e: ImageCaptureException) = failed()
        })
    }

    override fun attachBurst(scan: Scan, page: Int) = detector().attachBurst(scan, page)

    /** Stops looking; the detector is let go on its own thread, after the last frame it looked at. */
    override fun close() {
        analysisThread.execute { detector().close() }
        analysisThread.shutdown()
    }
}

/** While no page is found, a frame looked at every this many ns (about 15 a second). */
private const val SEARCH_NS = 64_000_000L
