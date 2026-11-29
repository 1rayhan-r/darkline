package reader.app

import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.os.Bundle
import android.text.format.DateUtils
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FloatingActionButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import reader.app.ui.LocalTokens
import reader.app.ui.ReaderTheme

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

    // Read again whenever the list shows: reading a document moves it to the top.
    LifecycleResumeEffect(Unit) {
        val job = scope.launch {
            val l = withContext(Dispatchers.IO) { recents.list() }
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
            runCatching { context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            read(uri)
        }
    }
    val open = { pick.launch(arrayOf("application/pdf")) }

    Box(Modifier.fillMaxSize().background(t.bgBase)) {
        Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.statusBars)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.app_name), Modifier.weight(1f).padding(start = 20.dp, top = 20.dp, bottom = 12.dp), style = MaterialTheme.typography.titleLarge, color = t.text)
                // The app's own language is the system's setting (Android 13 and up, from locales_config).
                if (Build.VERSION.SDK_INT >= 33) {
                    var menu by remember { mutableStateOf(false) }
                    Box(Modifier.padding(top = 8.dp, end = 8.dp)) {
                        IconButton(onClick = { menu = true }) { Icon(painterResource(R.drawable.ic_more), stringResource(R.string.more), tint = t.icon) }
                        DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = t.bgBase) {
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
                l.isEmpty() -> Empty(open)
                else -> LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 96.dp)) {
                    items(l, key = { it.uri.toString() }) { r ->
                        Row(r, thumbs[r.uri], onOpen = { read(r.uri) }, onRemove = {
                            list = l - r
                            scope.launch(Dispatchers.IO) { recents.remove(r.uri) }
                        })
                    }
                }
            }
        }
        if (!list.isNullOrEmpty()) {
            Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.navigationBars).padding(20.dp), contentAlignment = Alignment.BottomEnd) {
                ExtendedFloatingActionButton(
                    onClick = open,
                    icon = { Icon(painterResource(R.drawable.ic_plus), null, Modifier.size(22.dp)) },
                    text = { Text(stringResource(R.string.open_file)) },
                    containerColor = t.accent,
                    contentColor = Color.White,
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
private fun Empty(open: () -> Unit) {
    val t = LocalTokens.current
    Column(Modifier.fillMaxSize().padding(horizontal = 24.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.Start) {
        Text(stringResource(R.string.empty_title), style = MaterialTheme.typography.titleMedium, color = t.text)
        Spacer(Modifier.height(8.dp))
        Text(stringResource(R.string.empty_body), style = MaterialTheme.typography.bodyLarge, color = t.textMuted)
        Spacer(Modifier.height(24.dp))
        Button(onClick = open, shape = MaterialTheme.shapes.small) {
            Icon(painterResource(R.drawable.ic_plus), null, Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.open_file))
        }
    }
}

@Composable
private fun Row(r: Recent, thumb: ImageBitmap?, onOpen: () -> Unit, onRemove: () -> Unit) {
    val t = LocalTokens.current
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clickable(onClick = onOpen).padding(start = 20.dp, end = 8.dp, top = 10.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(width = 44.dp, height = 58.dp).background(Color.White).border(1.dp, t.border), contentAlignment = Alignment.Center) {
            if (thumb != null) {
                Image(thumb, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
            } else {
                Icon(painterResource(R.drawable.ic_document), null, Modifier.size(20.dp), tint = Color(0xFF808080))
            }
        }
        Column(Modifier.weight(1f).padding(horizontal = 16.dp)) {
            Text(r.name, style = MaterialTheme.typography.bodyLarge, color = t.text, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            val now = System.currentTimeMillis()
            val ago = if (now - r.opened < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now) else DateUtils.getRelativeTimeSpanString(r.opened, now, DateUtils.MINUTE_IN_MILLIS)
            // No page count yet (an encrypted file shared with others, not opened): when, alone.
            Text(if (r.pages > 0) stringResource(R.string.recent_meta, r.page + 1, r.pages) + " · " + ago else ago.toString(), style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"), color = t.textMuted, maxLines = 1)
        }
        Box {
            IconButton(onClick = { menu = true }) { Icon(painterResource(R.drawable.ic_more), stringResource(R.string.more), Modifier.size(22.dp), tint = t.icon) }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }, containerColor = t.bgBase, border = BorderStroke(1.dp, t.border), shape = MaterialTheme.shapes.medium) {
                DropdownMenuItem(text = { Text(stringResource(R.string.remove_recent)) }, onClick = {
                    menu = false
                    onRemove()
                })
            }
        }
    }
}
