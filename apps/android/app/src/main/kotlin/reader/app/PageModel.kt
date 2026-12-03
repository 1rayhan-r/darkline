package reader.app

import android.content.Context
import android.os.Build
import android.os.PerformanceHintManager
import android.os.Process
import android.util.Log
import androidx.annotation.RequiresApi
import com.google.ai.edge.litert.Accelerator
import com.google.ai.edge.litert.CompiledModel
import java.io.Closeable
import java.io.File
import java.nio.ByteBuffer
import kotlin.math.roundToInt
import kotlin.math.sqrt
import reader.engine.Detector

/**
 * The scanner's page model, run on keyframes: a LiteRT model file (not in the app's sources: in its
 * files, files/scan/page.tflite, or packed into a test build's assets), on the CPU on 4 threads. The
 * core makes its input and decodes its outputs (reader_scan::model), so only the runtime is here: a
 * native one (LiteRT's, C++), the reason it lives in the app behind [PageDetector] and not in the
 * Rust core. Measured on a Pixel 8a: 21 ms a keyframe for the 352 px student at 15 fps, ADPF on.
 */
class PageModel private constructor(context: Context, model: (CompiledModel.Options) -> CompiledModel) : Closeable {
    // The threads there before LiteRT's: the ones it starts are those the hint session speeds up.
    private val before = threads()
    private val m = model(CompiledModel.Options(Accelerator.CPU).also { it.cpuOptions = CompiledModel.CpuOptions(numThreads = THREADS) })
    private val ins = m.createInputBuffers()
    private val outs = m.createOutputBuffers()
    private val sizes = outs.map { it.readFloat().size }

    /** The heads' grid (a quarter of the input's side), from the first head's size: 8 heatmaps. */
    private val grid = sqrt((sizes.firstOrNull() ?: 0) / 8.0).roundToInt()
    private val side = grid * 4
    private val input = FloatArray(side * side * 3)
    private val app = context.applicationContext
    private var hint: Hint? = null

    /** The outputs as the core reads them: hm_a, hm_b (8 a cell), off_a, off_b (16), masks (4), status (6), in that order (onnx2tf keeps ONNX's). */
    private val fits = grid >= 2 && ins.size == 1 && sizes == listOf(8, 8, 16, 16, 4).map { it * grid * grid } + 6

    /**
     * A keyframe: the frame (the planes [Detector.lookYuv] takes) made the model's input, run, and its
     * answer given to [d] for its next look. Its milliseconds, or null when it couldn't be.
     */
    fun answer(d: Detector, luma: ByteBuffer, width: Int, height: Int, rowStride: Int, cb: ByteBuffer?, cr: ByteBuffer?, uvStride: Int, uvPx: Int, rotation: Int): Float? {
        val t = System.nanoTime()
        if (!d.modelInput(luma, width, height, rowStride, cb, cr, uvStride, uvPx, rotation, side, input)) return null
        ins[0].writeFloat(input)
        m.run(ins, outs)
        val h = outs.map { it.readFloat() }
        if (d.modelAnswer(h[0], h[1], h[2], h[3], h[4], h[5], grid) < 0) return null
        val ns = System.nanoTime() - t
        hinted(ns)
        return ns / 1e6f
    }

    /**
     * ADPF: the keyframe's time told to Android against its budget, for its threads (this one and
     * LiteRT's), so the clocks are up when it comes. At 5 a second they'd fall between keyframes
     * otherwise: measured 1.4 to 3 times slower paced than back to back.
     */
    private fun hinted(ns: Long) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        if (hint == null) hint = runCatching { Hint(app, (threads() - before + Process.myTid()).toIntArray()) }.getOrNull()
        hint?.report(ns)
    }

    /** ADPF's hint session for the keyframes' threads (Android 12 on). */
    @RequiresApi(Build.VERSION_CODES.S)
    private class Hint(context: Context, tids: IntArray) : Closeable {
        private val s = context.getSystemService(PerformanceHintManager::class.java)?.createHintSession(tids, BUDGET_NS)

        fun report(ns: Long) {
            s?.reportActualWorkDuration(ns)
        }

        override fun close() {
            s?.close()
        }
    }

    override fun close() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) hint?.close()
        ins.forEach { it.close() }
        outs.forEach { it.close() }
        m.close()
    }

    companion object {
        private const val TAG = "page-model"
        private const val THREADS = 4
        private const val BUDGET_NS = 25_000_000L
        private const val ASSET = "scan/page.tflite"

        /** The model in the app's files (put there by hand, to try one), which comes before one packed into the build. */
        private fun file(c: Context) = File(c.filesDir, ASSET)

        private fun bundled(c: Context) = runCatching { c.assets.list("scan")?.contains("page.tflite") == true }.getOrDefault(false)

        /** Whether there's a model to run (and so the switch). */
        fun available(c: Context): Boolean = file(c).isFile || bundled(c)

        /** The model, loaded; null when there's none, or it can't run or doesn't give the heads the core reads (logged). */
        fun open(c: Context): PageModel? = runCatching {
            val f = file(c)
            val p = if (f.isFile) PageModel(c) { CompiledModel.create(f.path, it) } else PageModel(c) { CompiledModel.create(c.assets, ASSET, it) }
            if (p.fits) p else null.also { Log.w(TAG, "the model's outputs aren't the heads the core reads: ${p.sizes}"); p.close() }
        }.onFailure { Log.w(TAG, "the page model can't run", it) }.getOrNull()

        private fun threads(): Set<Int> = File("/proc/self/task").list()?.mapNotNull { it.toIntOrNull() }?.toSet().orEmpty()
    }
}
