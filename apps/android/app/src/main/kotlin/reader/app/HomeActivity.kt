package reader.app

import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.format.DateUtils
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
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FloatingActionButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import reader.app.ui.LocalTokens
import reader.app.ui.Menu
import reader.app.ui.ReaderTheme
import reader.app.ui.mainButtonColors

/** The documents read lately, and the system's picker for another. */
class HomeActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        setContent { ReaderTheme { Home() } }
    }
}

@Composable
private fun Home() {
    val context = LocalContext.current
    val t = LocalTokens.current
    val recents = remember { Recents(context.applicationContext) }
    val scope = rememberCoroutineScope()
    var list by remember { mutableStateOf<List<Recent>?>(null) }
    var thumbs by remember { mutableStateOf<Map<Uri, ImageBitmap>>(emptyMap()) }
    val scans = remember { ScanDrafts(context.filesDir) }
    // Scans closed before their pages went anywhere, newest first, each with its first page's look.
    var drafts by remember { mutableStateOf<List<Pair<ScanDraft, ImageBitmap?>>>(emptyList()) }

    // Read again whenever the list shows: reading a document moves it to the top.
    LifecycleResumeEffect(Unit) {
        val job = scope.launch {
            val l = withContext(Recents.IO) { recents.list() }
            drafts = withContext(Dispatchers.IO) {
                scans.list().map { d -> d to runCatching { scans.look(d, DRAFT_THUMB)?.asImageBitmap() }.getOrNull() }
            }
            list = l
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

    // The recent just removed and where it was, while its pill can put it back.
    var removed by remember { mutableStateOf<Pair<Recent, Int>?>(null) }
    val undo = {
        removed?.let { (r, i) ->
            removed = null
            list = list.orEmpty().toMutableList().apply { add(i.coerceIn(0, size), r) }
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

    Box(Modifier.fillMaxSize().background(t.bgBase)) {
        Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.statusBars)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.app_name), Modifier.weight(1f).padding(start = 20.dp, top = 20.dp, bottom = 12.dp), style = MaterialTheme.typography.titleLarge, color = t.text)
                IconButton(onClick = scan, modifier = Modifier.padding(top = 8.dp)) { Icon(painterResource(R.drawable.ic_scan), stringResource(R.string.scan_document), tint = t.icon) }
                // The app's own language is the system's setting (Android 13 and up, from locales_config).
                if (Build.VERSION.SDK_INT >= 33) {
                    var menu by remember { mutableStateOf(false) }
                    Box(Modifier.padding(top = 8.dp, end = 8.dp)) {
                        IconButton(onClick = { menu = true }) { Icon(painterResource(R.drawable.ic_more), stringResource(R.string.more), tint = t.icon) }
                        Menu(menu, onDismissRequest = { menu = false }) {
                            DropdownMenuItem(text = { Text(stringResource(R.string.language)) }, onClick = {
                                menu = false
                                context.startActivity(Intent(Settings.ACTION_APP_LOCALE_SETTINGS, Uri.fromParts("package", context.packageName, null)))
                            })
                        }
                    }
                }
            }
            val l = list
            when {
                l == null -> Unit
                l.isEmpty() && drafts.isEmpty() -> Empty(open, scan)
                else -> LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 96.dp)) {
                    items(drafts, key = { "scan:" + it.first.id }) { (d, thumb) ->
                        DraftRow(d, thumb, onResume = { context.startActivity(ScanActivity.resume(context, d.id)) }, onDiscard = {
                            drafts = drafts.filterNot { it.first.id == d.id }
                            scope.launch(Dispatchers.IO) { scans.delete(d) }
                        })
                    }
                    items(l, key = { it.uri.toString() }) { r ->
                        Row(r, thumbs[r.uri], onOpen = { read(r.uri) }, onShare = shareable(r.uri)?.let { u -> { share(u) } }, onRemove = {
                            // Out of the list at once; its thumbnail and copy stay while the pill's Undo can bring it back.
                            removed?.let { gone -> scope.launch(Dispatchers.IO) { recents.forgetHidden(gone.first.uri) } }
                            removed = r to l.indexOf(r)
                            list = l - r
                            scope.launch(Dispatchers.IO) { recents.hide(r.uri) }
                        })
                    }
                }
            }
        }
        // Over the list, above the open button.
        removed?.let { RemovedPill(Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.navigationBars).padding(bottom = 88.dp), undo) }
        if (!list.isNullOrEmpty() || drafts.isNotEmpty()) {
            Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.navigationBars).padding(20.dp), contentAlignment = Alignment.BottomEnd) {
                ExtendedFloatingActionButton(
                    onClick = open,
                    // Its name comes from the icon: Material hides the text from accessibility.
                    icon = { Icon(painterResource(R.drawable.ic_plus), stringResource(R.string.open_file), Modifier.size(22.dp)) },
                    text = { Text(stringResource(R.string.open_file)) },
                    containerColor = t.contrast,
                    contentColor = t.onContrast,
                    shape = MaterialTheme.shapes.medium,
                    // Flat, as every surface here: no shadow.
                    elevation = FloatingActionButtonDefaults.elevation(0.dp, 0.dp, 0.dp, 0.dp),
                )
            }
        }
    }
}

/** An empty list says what goes there and offers the one action that fills it. */
@Composable
private fun Empty(open: () -> Unit, scan: () -> Unit) {
    val t = LocalTokens.current
    Column(Modifier.fillMaxSize().padding(horizontal = 24.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.Start) {
        Text(stringResource(R.string.empty_title), style = MaterialTheme.typography.titleMedium, color = t.text)
        Spacer(Modifier.height(8.dp))
        Text(stringResource(R.string.empty_body), style = MaterialTheme.typography.bodyLarge, color = t.textMuted)
        Spacer(Modifier.height(24.dp))
        Button(onClick = open, shape = MaterialTheme.shapes.small, colors = mainButtonColors()) {
            Icon(painterResource(R.drawable.ic_plus), null, Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.open_file))
        }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(onClick = scan, shape = MaterialTheme.shapes.small) {
            Icon(painterResource(R.drawable.ic_scan), null, Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.scan_document))
        }
    }
}

/** A scan closed before its pages went anywhere: its first page, what it's for, Resume scan, and Discard in its menu. */
@Composable
private fun DraftRow(d: ScanDraft, thumb: ImageBitmap?, onResume: () -> Unit, onDiscard: () -> Unit) {
    val t = LocalTokens.current
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clickable(onClick = onResume).padding(start = 20.dp, end = 8.dp, top = 10.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(width = 44.dp, height = 58.dp).background(Color.White).border(1.dp, t.border), contentAlignment = Alignment.Center) {
            if (thumb != null) Image(thumb, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        }
        Column(Modifier.weight(1f).padding(horizontal = 16.dp)) {
            Text(stringResource(R.string.unfinished_scan), style = MaterialTheme.typography.bodyLarge, color = t.text, maxLines = 1)
            val n = d.pages
            val what = d.target?.let { pluralStringResource(R.plurals.scan_for, n, n, it.name) } ?: pluralStringResource(R.plurals.page_count, n, n)
            val now = System.currentTimeMillis()
            val ago = if (now - d.created < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now) else DateUtils.getRelativeTimeSpanString(d.created, now, DateUtils.MINUTE_IN_MILLIS).toString()
            Text("$what · $ago", style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"), color = t.textMuted, maxLines = 2, overflow = TextOverflow.MiddleEllipsis)
        }
        OutlinedButton(onClick = onResume, shape = MaterialTheme.shapes.small, modifier = Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.resume_scan)) }
        Box {
            IconButton(onClick = { menu = true }) { Icon(painterResource(R.drawable.ic_more), stringResource(R.string.more), Modifier.size(22.dp), tint = t.icon) }
            Menu(menu, onDismissRequest = { menu = false }) {
                DropdownMenuItem(text = { Text(stringResource(R.string.discard)) }, onClick = {
                    menu = false
                    onDiscard()
                })
            }
        }
    }
}

/** A draft's first page on Home, at the row's size. */
private const val DRAFT_THUMB = 160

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
    val haptics = LocalHapticFeedback.current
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
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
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
                }
                Column(Modifier.weight(1f).padding(start = 16.dp)) {
                    Text(r.name, style = MaterialTheme.typography.bodyLarge, color = t.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                    val now = System.currentTimeMillis()
                    val ago = if (now - r.opened < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now) else DateUtils.getRelativeTimeSpanString(r.opened, now, DateUtils.MINUTE_IN_MILLIS)
                    // No page count yet (an encrypted file shared with others, not opened): when, alone.
                    Text(if (r.pages > 0) stringResource(R.string.recent_meta, r.page + 1, r.pages) + " · " + ago else ago.toString(), style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"), color = t.textMuted, maxLines = 1)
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
