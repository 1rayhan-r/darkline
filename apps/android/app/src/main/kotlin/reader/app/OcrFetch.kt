package reader.app

import android.util.Log
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import reader.engine.OcrModels

/**
 * Text recognition's models (PP-OCR's files, the core's list: where each goes, where it comes
 * from, its SHA-256), fetched the first time a scan needs them into the app's own folder, each
 * checked before it's used. Never on the camera's way: pages are taken while they come.
 */
object OcrFetch {
    private val lock = Mutex()
    private var ready = false

    private val _percent = MutableStateFlow<Int?>(null)
    /** How much has come while they're being fetched (the camera's pill), else null. */
    val percent: StateFlow<Int?> = _percent

    /** Whether the models are in use, fetching what's missing first (on a worker thread). */
    suspend fun ready(files: File): Boolean = lock.withLock {
        if (ready) return true
        val dir = File(files, "ocr-models")
        val models = OcrModels.list()
        if (models.isEmpty()) return false
        val missing = models.filter { m -> File(dir, m.path).let { !it.exists() || !OcrModels.check(m, it.path) } }
        if (missing.isNotEmpty()) {
            _percent.value = 0
            try {
                // Each file's share of the whole by its order; within one, by its bytes as they come.
                for ((k, m) in missing.withIndex()) {
                    if (!fetch(m.url, File(dir, m.path)) { f -> _percent.value = ((k + f) * 100 / missing.size).toInt() }) return false
                    if (!OcrModels.check(m, File(dir, m.path).path)) {
                        Log.w(TAG, m.path + " arrived damaged")
                        File(dir, m.path).delete()
                        return false
                    }
                }
            } finally {
                _percent.value = null
            }
        }
        ready = OcrModels.use(dir.path)
        ready
    }

    /** [url] (HTTPS) to [to], through a temporary file, at most [LIMIT] bytes; [progress] hears 0..1. */
    private fun fetch(url: String, to: File, progress: (Float) -> Unit): Boolean {
        if (!url.startsWith("https://")) return false
        to.parentFile?.mkdirs()
        val part = File(to.path + ".part")
        return runCatching {
            val c = URL(url).openConnection() as HttpURLConnection
            c.connectTimeout = TIMEOUT
            c.readTimeout = TIMEOUT
            try {
                if (c.responseCode != HttpURLConnection.HTTP_OK) return false
                val length = c.contentLengthLong
                if (length > LIMIT) return false
                var total = 0L
                c.inputStream.use { input ->
                    part.outputStream().use { out ->
                        val buf = ByteArray(1 shl 16)
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            total += n
                            if (total > LIMIT) return false
                            out.write(buf, 0, n)
                            if (length > 0) progress(total.toFloat() / length)
                        }
                        out.fd.sync()
                    }
                }
            } finally {
                c.disconnect()
            }
            part.renameTo(to)
        }.onFailure { Log.w(TAG, "fetching a model: " + it.message) }.getOrDefault(false).also { if (!it) part.delete() }
    }

    private const val TAG = "scan"
    private const val TIMEOUT = 30_000
    private const val LIMIT = 64L shl 20
}
