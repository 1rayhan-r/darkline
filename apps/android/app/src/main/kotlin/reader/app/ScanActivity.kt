package reader.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.HapticFeedbackConstants
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import reader.app.ui.ReaderTheme

/**
 * The camera scanner: pages photographed into a draft, reviewed, then added after a page of an
 * open document (the reader adds them, as one step to undo) or saved as a new document in Scans.
 * Closing keeps the draft, to resume from Home.
 */
class ScanActivity : ComponentActivity() {
    private val model: ScanModel by viewModels()
    private lateinit var camera: ScanCamera

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // The preview is the screen: no status bar over it, as the system camera (a swipe shows it).
        WindowCompat.getInsetsController(window, window.decorView).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.statusBars())
        }
        val target = intent.getStringExtra(EXTRA_URI)?.let { ScanTarget(it, intent.getStringExtra(EXTRA_NAME).orEmpty(), intent.getIntExtra(EXTRA_AFTER, 0)) }
        model.begin(target, intent.getStringExtra(EXTRA_RESUME))
        camera = ScanCamera(this, this, { detector }, model::saw)
        setContent { ReaderTheme { Scan(model, camera, ::finish) { added(it) } } }
    }

    /** The pages are in a document: back to the reader, which shows them. */
    private fun added(result: Intent) {
        setResult(RESULT_OK, result)
        finish()
    }

    override fun onDestroy() {
        super.onDestroy()
        camera.close()
    }

    companion object {
        const val EXTRA_URI = "scan.uri"
        const val EXTRA_NAME = "scan.name"
        const val EXTRA_AFTER = "scan.after"
        const val EXTRA_RESUME = "scan.resume"

        /** The draft whose pages the reader is to add (a result). */
        const val RESULT_DRAFT = "scan.draft"

        /** The page finder: the core's, once it's in the library; until then the light meter. */
        @Volatile
        var detector: PageDetector = LightMeter

        /** Scanning into a new document in Scans. */
        fun intent(c: Context): Intent = Intent(c, ScanActivity::class.java)

        /** Scanning pages to add after page [after] (0-based) of the document at [uri]. */
        fun intent(c: Context, uri: Uri, name: String, after: Int): Intent =
            intent(c).putExtra(EXTRA_URI, uri.toString()).putExtra(EXTRA_NAME, name).putExtra(EXTRA_AFTER, after)

        /** Going on with a scan closed before its pages were added. */
        fun resume(c: Context, id: String): Intent = intent(c).putExtra(EXTRA_RESUME, id)
    }
}

@Composable
private fun Scan(model: ScanModel, camera: ScanCamera, close: () -> Unit, added: (Intent) -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val view = LocalView.current
    val pages by model.pages.collectAsStateWithLifecycle()
    val target by model.target.collectAsStateWithLifecycle()
    var allowed by remember { mutableStateOf(ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    var asked by rememberSaveable { mutableStateOf(false) }
    var started by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var review by rememberSaveable { mutableStateOf(false) }
    var crop by rememberSaveable { mutableStateOf<Int?>(null) }
    var error by remember { mutableStateOf<String?>(null) }

    // Asked as the scanner opens; denied, the preview says so and offers the app's settings.
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed = it }
    LaunchedEffect(Unit) {
        if (!allowed && !asked) {
            asked = true
            ask.launch(Manifest.permission.CAMERA)
        }
    }
    // Back from the settings with it turned on: the camera starts.
    LifecycleResumeEffect(Unit) {
        allowed = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
        onPauseOrDispose {}
    }
    LaunchedEffect(allowed) {
        if (allowed && !started) {
            started = true
            camera.start { failed = true }
        }
    }
    // The camera stays warm under the review and the corners; it only stops looking for pages.
    camera.looking = !review && crop == null

    val notSaved = pluralStringResource(R.plurals.scan_not_saved, pages.size.coerceAtLeast(1), pages.size)
    val take = {
        view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY)
        val quad = model.seen.value.quad
        val reviewAfter = model.retaking != null
        model.taking()
        camera.take({ bytes, rotation ->
            model.keep(bytes, rotation, quad) { view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS) }
            // A retake goes back to the review, on the page taken again.
            if (reviewAfter) review = true
        }, model::tookNothing)
    }
    val ui = CameraUi(camera, allowed, failed) {
        context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)))
    }
    val title = target?.let { stringResource(R.string.scan_after_page, it.after + 1, it.name) } ?: stringResource(R.string.scan_new_pdf)

    BackHandler(enabled = crop != null || review) {
        if (crop != null) crop = null else review = false
    }
    Box(Modifier.fillMaxSize()) {
        CameraDark { CameraScreen(model, ui, title, onClose = close, onTake = take, onReview = { if (pages.isNotEmpty()) review = true }) }
        if (review && pages.isNotEmpty() && crop == null) {
            val primary = target?.let { pluralStringResource(R.plurals.add_pages, pages.size, pages.size, it.name) } ?: stringResource(R.string.save_as_pdf)
            ReviewSheet(
                model, primary, error,
                onKeepScanning = { review = false },
                onCrop = { crop = it },
                onRetake = {
                    model.retaking = it
                    review = false
                },
                onPrimary = {
                    error = null
                    ScanSaving.finish(context, model, target, added) { error = notSaved }
                },
                onDismiss = { review = false },
            )
        }
        crop?.let { i -> CameraDark { CornerEditor(model, i) { crop = null } } }
    }
    // The last page deleted: back to the camera (a review of nothing doesn't exist).
    LaunchedEffect(pages.isEmpty()) { if (pages.isEmpty()) review = false }
}
