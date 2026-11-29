package reader.app

import android.content.Context
import android.content.Intent

/**
 * Where a scan's pages go when the review's main button is pressed. Into an open document, the
 * reader adds them (one step in its edit session) from the draft named in the result; into a new
 * document, they're made into a PDF in Scans here. Both need the core's scan calls
 * (mobile-scan-ffi); until they're in the library, the pages stay in the draft and the review says
 * so.
 */
object ScanSaving {
    fun finish(context: Context, model: ScanModel, target: ScanTarget?, added: (Intent) -> Unit, failed: () -> Unit) {
        failed()
    }
}
