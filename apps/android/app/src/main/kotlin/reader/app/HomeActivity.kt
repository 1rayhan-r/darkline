package reader.app

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Bundle
import android.text.format.DateUtils
import android.view.HapticFeedbackConstants
import android.view.accessibility.AccessibilityManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.core.content.edit
import androidx.lifecycle.compose.LifecycleResumeEffect
import java.io.File
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import reader.app.ui.LocalTokens
import reader.app.ui.MainButton
import reader.app.ui.Menu
import reader.app.ui.NeutralButton
import reader.app.ui.ReaderTheme
import reader.app.ui.tabularDigits

/**
 * Home: what was read lately and where it stopped, a scan in progress, the Scans folder, and Open
 * and Scan (direction A, "Quiet": Rune's look, the one main action in the contrast fill). With
 * nothing yet, it says so and offers Open a PDF, Scan a document and Try a sample.
 */
class HomeActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        Feedback.warm(this)
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        setContent { ReaderTheme { Home() } }
    }
}

/** What Home shows once read (off the main thread). */
private class Shown(
    val recents: List<Recent>,
    val drafts: List<Pair<ScanDraft, ImageBitmap?>>,
    val scans: List<File>,
    /** Whether to offer making the app the one that opens PDFs: not when it already is, or the line was closed. */
    val offerDefault: Boolean,
)

@Composable
private fun Home() {
    val context = LocalContext.current
    val t = LocalTokens.current
    val recents = remember { Recents(context.applicationContext) }
    val drafts = remember { ScanDrafts(context.filesDir) }
    val scope = rememberCoroutineScope()
    var shown by remember { mutableStateOf<Shown?>(null) }
    var thumbs by remember { mutableStateOf<Map<Uri, ImageBitmap>>(emptyMap()) }

    // Read again whenever Home shows: reading a document moves it to the top, a scan adds one.
    LifecycleResumeEffect(Unit) {
        val job = scope.launch {
            val l = withContext(Recents.IO) { recents.list() }
            val s = withContext(Dispatchers.IO) {
                val d = drafts.list().map { d -> d to runCatching { drafts.look(d, DRAFT_THUMB)?.asImageBitmap() }.getOrNull() }
                val scans = File(context.filesDir, SCANS).listFiles { f -> f.name.endsWith(".pdf") }.orEmpty().sortedByDescending { it.lastModified() }
                val closed = Prefs.prefs(context, Prefs.APP).getBoolean(Prefs.DEFAULT_OFFER_CLOSED, false)
                Shown(l, d, scans, !closed && PdfReader.now(context) != PdfReader.This)
            }
            shown = s
            thumbs = withContext(Dispatchers.IO) {
                l.mapNotNull { r -> recents.thumbnail(r.uri).takeIf { it.exists() }?.let { f -> BitmapFactory.decodeFile(f.path)?.let { r.uri to it.asImageBitmap() } } }.toMap()
            }
        }
        onPauseOrDispose { job.cancel() }
    }

    fun read(uri: Uri) {
        val intent = Intent(context, ReaderActivity::class.java).setData(uri)
        // Passing on a grant we no longer hold (another app's, gone with its activity) throws; the
        // reader then opens the copy it kept.
        val held = context.checkCallingOrSelfUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) == PackageManager.PERMISSION_GRANTED
        if (held) intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(intent)
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            // Kept across restarts, so the recent list can open it again.
            keepAccess(context.contentResolver, uri)
            read(uri)
        }
    }
    val open = { pick.launch(arrayOf("application/pdf")) }
    val scan = { context.startActivity(ScanActivity.intent(context)) }
    val settings = { context.startActivity(Intent(context, SettingsActivity::class.java)) }
    val sample: () -> Unit = { scope.launch { read(withContext(Dispatchers.IO) { sampleCopy(context) }) } }

    // The recent just removed and where it was, while its pill can put it back.
    var removed by remember { mutableStateOf<Pair<Recent, Int>?>(null) }
    val undo = {
        removed?.let { (r, i) ->
            removed = null
            shown = shown?.let { s -> Shown(s.recents.toMutableList().apply { add(i.coerceIn(0, size), r) }, s.drafts, s.scans, s.offerDefault) }
            scope.launch(Dispatchers.IO) { recents.restore(r, i) }
        }
        Unit
    }
    removed?.let { (r, _) ->
        // Long enough to read and reach (longer when an accessibility service asks for it).
        val wait = remember(r) { context.getSystemService(AccessibilityManager::class.java)?.getRecommendedTimeoutMillis(PILL_MS, AccessibilityManager.FLAG_CONTENT_TEXT or AccessibilityManager.FLAG_CONTENT_CONTROLS) ?: PILL_MS }
        LaunchedEffect(r) {
            delay(wait.toLong())
            removed = null
            withContext(Dispatchers.IO) { recents.forgetHidden(r.uri) }
        }
    }

    /** [uri] to hand to another app while the app may read it; else null (nothing to share). */
    fun shareable(uri: Uri): Uri? = uri.takeIf { context.checkCallingOrSelfUriPermission(it, Intent.FLAG_GRANT_READ_URI_PERMISSION) == PackageManager.PERMISSION_GRANTED }

    fun share(uri: Uri) {
        val send = Intent(Intent.ACTION_SEND).setType("application/pdf").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(Intent.createChooser(send, null))
    }

    val s = shown
    val any = s != null && (s.recents.isNotEmpty() || s.drafts.isNotEmpty() || s.scans.isNotEmpty())
    // A tablet (or a phone on its side, 600 dp and wider): a readable column, Open and Scan in the top bar.
    val wide = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() } >= 600.dp
    // Large text puts the bottom bar's buttons one above the other: the list keeps clear of it.
    val stacked = LocalDensity.current.fontScale > 1.3f
    val clear = if (wide) 24.dp else if (stacked) 200.dp else 96.dp
    Box(Modifier.fillMaxSize().background(t.bgBase)) {
        Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.statusBars)) {
            Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.app_name), Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleLarge, color = t.text)
                if (wide && any) {
                    NeutralButton(stringResource(R.string.scan_document), scan, icon = R.drawable.ic_scan)
                    Spacer(Modifier.width(8.dp))
                    MainButton(stringResource(R.string.open_a_pdf), open, icon = R.drawable.ic_plus)
                    Spacer(Modifier.width(4.dp))
                }
                IconButton(onClick = settings) { Icon(painterResource(R.drawable.ic_settings), stringResource(R.string.settings), Modifier.size(22.dp), tint = t.icon) }
            }
            when {
                s == null -> Unit
                !any -> FirstRun(wide, s.offerDefault, open, scan, sample, onSetUp = settings, onCloseOffer = {
                    shown = Shown(s.recents, s.drafts, s.scans, false)
                    scope.launch(Dispatchers.IO) { Prefs.prefs(context, Prefs.APP).edit { putBoolean(Prefs.DEFAULT_OFFER_CLOSED, true) } }
                })
                else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
                    var scansOpen by remember { mutableStateOf(false) }
                    // A draft that wasn't there (a scan closed before its pages went anywhere): the list
                    // goes to the top, its card in full view. Left where it was, the list keeps its first
                    // row in place and the new card above it comes in half hidden or out of sight.
                    val list = rememberLazyListState()
                    val ids = s.drafts.map { it.first.id }.toSet()
                    var known by remember { mutableStateOf(ids) }
                    LaunchedEffect(ids) {
                        if ((ids - known).isNotEmpty()) list.scrollToItem(0)
                        known = ids
                    }
                    LazyColumn(Modifier.widthIn(max = COLUMN).fillMaxSize(), state = list, contentPadding = PaddingValues(bottom = clear)) {
                        items(s.drafts, key = { "scan:" + it.first.id }) { (d, thumb) ->
                            ResumeCard(d, thumb, wide, onResume = { context.startActivity(ScanActivity.resume(context, d.id)) }, onDiscard = {
                                shown = Shown(s.recents, s.drafts.filterNot { it.first.id == d.id }, s.scans, s.offerDefault)
                                scope.launch(Dispatchers.IO) { drafts.delete(d) }
                            })
                        }
                        if (s.recents.isNotEmpty()) item(key = "recent") { Header(stringResource(R.string.recent)) }
                        items(s.recents, key = { it.uri.toString() }) { r ->
                            Row(r, thumbs[r.uri], onOpen = { read(r.uri) }, onShare = shareable(r.uri)?.let { u -> { share(u) } }, onRemove = {
                                // Out of the list at once; its thumbnail and copy stay while the pill's Undo can bring it back.
                                removed?.let { gone -> scope.launch(Dispatchers.IO) { recents.forgetHidden(gone.first.uri) } }
                                removed = r to s.recents.indexOf(r)
                                shown = Shown(s.recents - r, s.drafts, s.scans, s.offerDefault)
                                scope.launch(Dispatchers.IO) { recents.hide(r.uri) }
                            })
                        }
                        if (s.scans.isNotEmpty()) {
                            item(key = "scans") { ScansRow(s.scans.size, scansOpen) { scansOpen = !scansOpen } }
                            if (scansOpen) items(s.scans, key = { "file:" + it.name }) { f -> ScanFile(f) { read(scanUri(context, f)) } }
                        }
                    }
                }
            }
        }
        // Over the list, above the bar.
        removed?.let { RemovedPill(Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.navigationBars).padding(bottom = clear - 8.dp), undo) }
        // Open and Scan within the thumb's reach, once there are documents (a phone).
        if (any && !wide) {
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(t.bgBase)) {
                Box(Modifier.fillMaxWidth().height(1.dp).background(t.borderMuted))
                // Side by side; one above the other once large text wouldn't fit them so.
                val bar = Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars).padding(horizontal = 16.dp, vertical = 12.dp)
                if (stacked) {
                    Column(bar, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        MainButton(stringResource(R.string.open_a_pdf), open, Modifier.fillMaxWidth(), icon = R.drawable.ic_plus)
                        NeutralButton(stringResource(R.string.scan_document), scan, Modifier.fillMaxWidth(), icon = R.drawable.ic_scan)
                    }
                } else {
                    Row(bar, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        MainButton(stringResource(R.string.open_a_pdf), open, Modifier.weight(1f), icon = R.drawable.ic_plus)
                        NeutralButton(stringResource(R.string.scan_document), scan, Modifier.weight(1f), icon = R.drawable.ic_scan)
                    }
                }
            }
        }
    }
}

/**
 * Nothing to read yet: what goes here, then Open a PDF (the contrast fill), Scan a document and Try
 * a sample, in the upper middle and left-aligned like the title (in a row on a tablet). Below, until
 * it's done or closed, the line offering to open PDFs from other apps (Android can't make the app
 * the default by itself: Set up leads to the steps).
 */
@Composable
private fun FirstRun(wide: Boolean, offerDefault: Boolean, open: () -> Unit, scan: () -> Unit, sample: () -> Unit, onSetUp: () -> Unit, onCloseOffer: () -> Unit) {
    val t = LocalTokens.current
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        val above = maxHeight * 0.14f
        Column(Modifier.widthIn(max = COLUMN).fillMaxSize().padding(horizontal = 24.dp)) {
            Spacer(Modifier.height(above))
            Text(stringResource(R.string.nothing_to_read), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge, color = t.text)
            Spacer(Modifier.height(8.dp))
            Text(stringResource(R.string.nothing_to_read_body_scan), style = MaterialTheme.typography.bodyLarge, color = t.textMuted)
            Spacer(Modifier.height(24.dp))
            if (wide) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    MainButton(stringResource(R.string.open_a_pdf), open, icon = R.drawable.ic_plus)
                    NeutralButton(stringResource(R.string.scan_document), scan, icon = R.drawable.ic_scan)
                    NeutralButton(stringResource(R.string.try_sample), sample, icon = R.drawable.ic_document)
                }
            } else {
                Column(Modifier.widthIn(max = 320.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    MainButton(stringResource(R.string.open_a_pdf), open, Modifier.fillMaxWidth(), icon = R.drawable.ic_plus)
                    NeutralButton(stringResource(R.string.scan_document), scan, Modifier.fillMaxWidth(), icon = R.drawable.ic_scan)
                    NeutralButton(stringResource(R.string.try_sample), sample, Modifier.fillMaxWidth(), icon = R.drawable.ic_document)
                }
            }
            Spacer(Modifier.weight(1f))
            if (offerDefault) {
                Row(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars).padding(bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.default_offer, stringResource(R.string.app_name)), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = t.textMuted)
                    TextButton(onClick = onSetUp, modifier = Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.set_up), style = MaterialTheme.typography.labelLarge, color = t.text) }
                    IconButton(onClick = onCloseOffer) { Icon(painterResource(R.drawable.ic_close), stringResource(R.string.close), Modifier.size(18.dp), tint = t.icon) }
                }
            }
        }
    }
}

/** A list's section title ("Recent"). */
@Composable
private fun Header(text: String) {
    val t = LocalTokens.current
    Text(text, Modifier.fillMaxWidth().semantics { heading() }.padding(start = 20.dp, end = 20.dp, top = 16.dp, bottom = 4.dp), style = MaterialTheme.typography.labelLarge, color = t.textMuted)
}

/**
 * A scan not saved yet: on top until it's saved or discarded. Its first page, how many pages,
 * Resume, and Discard in its menu. Resume sits beside the words on a tablet and under them on a
 * phone, where beside them it would squeeze them onto more lines.
 */
@Composable
private fun ResumeCard(d: ScanDraft, thumb: ImageBitmap?, wide: Boolean, onResume: () -> Unit, onDiscard: () -> Unit) {
    val t = LocalTokens.current
    var menu by remember { mutableStateOf(false) }
    val more: @Composable () -> Unit = {
        Box {
            IconButton(onClick = { menu = true }) { Icon(painterResource(R.drawable.ic_more), stringResource(R.string.more), Modifier.size(22.dp), tint = t.icon) }
            Menu(menu, onDismissRequest = { menu = false }) {
                DropdownMenuItem(text = { Text(stringResource(R.string.discard), color = t.danger) }, onClick = {
                    menu = false
                    onDiscard()
                })
            }
        }
    }
    Surface(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), shape = MaterialTheme.shapes.small, color = t.layer01, border = BorderStroke(1.dp, t.border)) {
        Column(Modifier.clickable(onClick = onResume).padding(start = 12.dp, top = 12.dp, bottom = 12.dp, end = 4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(width = 36.dp, height = 48.dp).background(Color.White).border(1.dp, t.border), contentAlignment = Alignment.Center) {
                if (thumb != null) Image(thumb, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
            }
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(stringResource(R.string.unfinished_scan), style = MaterialTheme.typography.titleSmall, color = t.text, maxLines = 1)
                val what = d.target?.let { pluralStringResource(R.plurals.scan_for, d.pages, d.pages, it.name) } ?: pluralStringResource(R.plurals.page_count, d.pages, d.pages)
                val now = System.currentTimeMillis()
                val ago = if (now - d.created < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now) else DateUtils.getRelativeTimeSpanString(d.created, now, DateUtils.MINUTE_IN_MILLIS).toString()
                Text(tabularDigits("$what · $ago"), style = MaterialTheme.typography.bodyMedium, color = t.textMuted, maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
            if (wide) NeutralButton(stringResource(R.string.resume_scan), onResume)
            more()
        }
        if (!wide) {
            Spacer(Modifier.height(8.dp))
            NeutralButton(stringResource(R.string.resume_scan), onResume, Modifier.padding(start = 48.dp, end = 8.dp))
        }
        }
    }
}

/** The Scans folder (scans made with no document open): how many, and its files below while open. */
@Composable
private fun ScansRow(count: Int, open: Boolean, onToggle: () -> Unit) {
    val t = LocalTokens.current
    Row(Modifier.fillMaxWidth().clickable(onClick = onToggle).heightIn(min = 56.dp).padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(painterResource(R.drawable.ic_scan), null, Modifier.size(22.dp), tint = t.icon)
        Text(stringResource(R.string.scans), Modifier.weight(1f).padding(start = 16.dp), style = MaterialTheme.typography.bodyLarge, color = t.text)
        Text(count.toString(), style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"), color = t.textMuted)
        Icon(painterResource(if (open) R.drawable.ic_chevron_up else R.drawable.ic_chevron_down), null, Modifier.padding(start = 8.dp).size(18.dp), tint = t.textMuted)
    }
}

/** One of the Scans folder's files: its name and when it was made. */
@Composable
private fun ScanFile(f: File, onOpen: () -> Unit) {
    val t = LocalTokens.current
    Row(Modifier.fillMaxWidth().clickable(onClick = onOpen).heightIn(min = 52.dp).padding(start = 58.dp, end = 20.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(f.name.removeSuffix(".pdf"), style = MaterialTheme.typography.bodyLarge, color = t.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            Text(tabularDigits(DateUtils.getRelativeTimeSpanString(f.lastModified(), System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()), style = MaterialTheme.typography.bodyMedium, color = t.textMuted, maxLines = 1)
        }
    }
}

/** A file of the Scans folder as the reader opens it: through the app's own provider. */
private fun scanUri(context: Context, f: File): Uri = FileProvider.getUriForFile(context, context.packageName + SCANS_AUTHORITY, f)

/**
 * The built-in sample (apps/sample/Sample.pdf, in the assets), copied once into the app's files so it
 * opens, keeps its place and edits as any document, and goes from Recent like one. Off the main thread.
 */
private fun sampleCopy(context: Context): Uri {
    val f = File(context.filesDir, "sample/Sample.pdf")
    if (!f.exists()) {
        f.parentFile?.mkdirs()
        val tmp = File(f.path + ".part")
        context.assets.open("Sample.pdf").use { input -> tmp.outputStream().use { input.copyTo(it) } }
        tmp.renameTo(f)
    }
    return scanUri(context, f)
}

/** A draft's first page on Home, at the card's size. */
private const val DRAFT_THUMB = 160

/** The readable column on a tablet. */
private val COLUMN = 680.dp

/**
 * A recent document: a tap reads it. Swiped toward the start (following the finger) it shows
 * Remove from recents, and goes once past the threshold; a long press opens its menu where the
 * finger is (Remove from recents, and Share while the file can be read); a screen reader offers
 * both as actions of the row.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Row(r: Recent, thumb: ImageBitmap?, onOpen: () -> Unit, onShare: (() -> Unit)?, onRemove: () -> Unit) {
    val t = LocalTokens.current
    val view = LocalView.current
    var menu by remember { mutableStateOf(false) }
    var pressAt by remember { mutableStateOf(Offset.Zero) }
    val remove = stringResource(R.string.remove_recent)
    val share = stringResource(R.string.share)
    val swipe = rememberSwipeToDismissBoxState()
    SwipeToDismissBox(
        swipe,
        enableDismissFromStartToEnd = false,
        onDismiss = { onRemove() },
        backgroundContent = {
            // Uncovered by the row as the finger moves it: nothing here moves on its own.
            Row(Modifier.fillMaxSize().background(t.dangerBg).padding(horizontal = 24.dp), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
                Text(remove, style = MaterialTheme.typography.labelLarge, color = t.danger, maxLines = 1)
                Spacer(Modifier.width(12.dp))
                Icon(painterResource(R.drawable.ic_trash), null, Modifier.size(22.dp), tint = t.danger)
            }
        },
    ) {
        Box {
            Row(
                Modifier.fillMaxWidth().background(t.bgBase)
                    // Where the finger went down: a long press's menu opens there.
                    .pointerInput(Unit) { awaitEachGesture { pressAt = awaitFirstDown(requireUnconsumed = false).position } }
                    .combinedClickable(onClick = onOpen, onLongClickLabel = stringResource(R.string.more), onLongClick = {
                        Feedback.haptic(view, HapticFeedbackConstants.LONG_PRESS)
                        menu = true
                    })
                    .semantics {
                        customActions = listOfNotNull(
                            CustomAccessibilityAction(remove) { onRemove(); true },
                            onShare?.let { s -> CustomAccessibilityAction(share) { s(); true } },
                        )
                    }
                    .padding(horizontal = 20.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(width = 44.dp, height = 58.dp).background(Color.White).border(1.dp, t.border), contentAlignment = Alignment.Center) {
                    if (thumb != null) {
                        Image(thumb, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
                    } else {
                        Icon(painterResource(R.drawable.ic_document), null, Modifier.size(20.dp), tint = Color(0xFF808080))
                    }
                    // An encrypted file (its first page isn't kept): a lock on its corner.
                    if (r.locked) {
                        Box(Modifier.align(Alignment.BottomEnd).offset(4.dp, 4.dp).size(20.dp).background(t.bgBase, MaterialTheme.shapes.extraSmall).border(1.dp, t.border, MaterialTheme.shapes.extraSmall), contentAlignment = Alignment.Center) {
                            Icon(painterResource(R.drawable.ic_lock), stringResource(R.string.password_protected), Modifier.size(12.dp), tint = t.icon)
                        }
                    }
                }
                Column(Modifier.weight(1f).padding(start = 16.dp)) {
                    Text(r.name, style = MaterialTheme.typography.bodyLarge, color = t.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                    val now = System.currentTimeMillis()
                    val ago = if (now - r.opened < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now) else DateUtils.getRelativeTimeSpanString(r.opened, now, DateUtils.MINUTE_IN_MILLIS)
                    // No page count yet (an encrypted file shared with others, not opened): when, alone.
                    // Two lines at most: the page and when, whole at the largest text in any language.
                    Text(tabularDigits(if (r.pages > 0) stringResource(R.string.recent_meta, r.page + 1, r.pages) + " · " + ago else ago.toString()), style = MaterialTheme.typography.bodyMedium, color = t.textMuted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            // The menu's anchor: the point the finger pressed.
            Box(Modifier.offset { IntOffset(pressAt.x.roundToInt(), pressAt.y.roundToInt()) }.size(0.dp)) {
                Menu(menu, onDismissRequest = { menu = false }) {
                    if (onShare != null) {
                        DropdownMenuItem(text = { Text(share) }, onClick = {
                            menu = false
                            onShare()
                        })
                    }
                    DropdownMenuItem(text = { Text(remove) }, onClick = {
                        menu = false
                        onRemove()
                    })
                }
            }
        }
    }
}

/** After a recent was removed: saying so, and Undo. Complete on its first frame, as every pill. */
@Composable
private fun RemovedPill(modifier: Modifier, onUndo: () -> Unit) {
    val t = LocalTokens.current
    Surface(modifier.semantics { liveRegion = LiveRegionMode.Polite }, shape = MaterialTheme.shapes.medium, color = t.bgBase, border = BorderStroke(1.dp, t.border)) {
        Row(Modifier.padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.removed_recent), style = MaterialTheme.typography.labelLarge, color = t.text)
            TextButton(onClick = onUndo, modifier = Modifier.heightIn(min = 48.dp)) {
                Text(stringResource(R.string.undo), style = MaterialTheme.typography.labelLarge, color = t.text)
            }
        }
    }
}

/** How long the removed pill stays (unless an accessibility service asks for longer). */
private const val PILL_MS = 4000