package reader.app

import android.content.Context

/** The camera's photos, always, in a release build (a debug build can read a feed of photos instead). */
internal object ScanFeed {
    @Suppress("UNUSED_PARAMETER")
    fun source(context: Context, detector: PageDetector, onSeen: (Seen) -> Unit): ScanSource? = null
}
