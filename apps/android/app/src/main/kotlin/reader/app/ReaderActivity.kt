package reader.app

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Process
import android.os.SystemClock
import android.view.KeyEvent
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import kotlin.concurrent.thread
import reader.app.ui.ReaderTheme
import reader.engine.Document

/** A document. Opened from the recent list, or by another app (VIEW or SEND of a PDF). */
class ReaderActivity : ComponentActivity() {
    private val model: ReaderModel by viewModels()
    private var drawn = false
    private val keys = Keys()

    override fun onCreate(savedInstanceState: Bundle?) {
        // The core's library loads beside the window's first frame and the file's opening.
        thread(name = "load core") { Document.preload() }
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val uris = documents(intent)
        if (uris.isEmpty()) {
            finish()
            return
        }
        model.open(uris.first())
        model.queue(uris.drop(1))
        setContent {
            ReaderTheme {
                ReaderScreen(
                    model = model,
                    onBack = ::finish,
                    onSharp = ::fullyDrawn,
                    onUri = ::openLink,
                    onOpen = { open(it) },
                    onShare = ::share,
                    window = window,
                    keys = keys,
                )
            }
        }
    }

    /**
     * Another document handed to the reader already showing (singleTop: a share into it doesn't stack
     * a second reader): it shows that one instead, the rest of a share going to the recent list.
     */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val uris = documents(intent)
        if (uris.isEmpty()) return
        setIntent(intent)
        model.switchTo(uris.first())
        model.queue(uris.drop(1))
    }

    /** The PDFs an intent hands over: VIEW's data, SEND's stream, SEND_MULTIPLE's streams (or its clip data). */
    private fun documents(intent: Intent): List<Uri> {
        intent.data?.let { return listOf(it) }
        if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
            val list = IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            if (list.isNotEmpty()) return list
        }
        IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)?.let { return listOf(it) }
        // Some senders put their files only in the clip data.
        val clip = intent.clipData ?: return emptyList()
        return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
    }

    /** The first time every page on screen is sharp: "Fully drawn" in the log, timed from the process's start. */
    private fun fullyDrawn() {
        if (drawn) return
        drawn = true
        reportFullyDrawn()
        // The pages cover the window from here on: its background would be drawn under them for nothing.
        window.setBackgroundDrawable(null)
        Log.i("reader", "first page sharp ${SystemClock.uptimeMillis() - Process.getStartUptimeMillis()} ms after the process started")
    }

    /** A link in the document: the web or mail only (linkAllowed); any other is left alone. */
    private fun openLink(uri: String) {
        if (!linkAllowed(uri)) return
        try {
            startActivity(Intent(Intent.ACTION_VIEW, uri.toUri()).addCategory(Intent.CATEGORY_BROWSABLE))
        } catch (_: ActivityNotFoundException) {
        } catch (_: SecurityException) {
        }
    }

    private fun open(uri: Uri) {
        // Picked here: kept across restarts, so the recent list can open it again (as Home's picks are).
        keepAccess(contentResolver, uri)
        startActivity(Intent(this, ReaderActivity::class.java).setData(uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        finish()
    }

    private fun share() {
        val uri = model.uri ?: return
        val send = Intent(Intent.ACTION_SEND).setType("application/pdf").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        startActivity(Intent.createChooser(send, null))
    }

    // The screen sees keys before the focused view, so Ctrl+F works wherever focus is and the arrows
    // read rather than move Compose's focus. This overrides the platform's public
    // Activity.dispatchKeyEvent; androidx's own override, which super reaches, is what lint flags.
    @SuppressLint("RestrictedApi")
    override fun dispatchKeyEvent(event: KeyEvent): Boolean = keys.handler?.invoke(event) == true || super.dispatchKeyEvent(event)

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        model.trim(level)
    }

    override fun onStop() {
        super.onStop()
        model.savePosition()
        // Edits are saved where the file is when it can be written there; else the journal keeps them.
        model.saveOnLeave()
    }
}
