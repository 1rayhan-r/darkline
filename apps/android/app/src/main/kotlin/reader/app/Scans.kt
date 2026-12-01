package reader.app

import android.app.RecoverableSecurityException
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.IntentSender
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.core.content.FileProvider
import java.io.File

/** A scan made with no document open: its name, when, and how the reader opens it. */
internal class ScanEntry(val name: String, val modified: Long, val uri: Uri)

/**
 * Where scans made with no document open are kept: Documents/<app name> through MediaStore, where the
 * Files app shows them (the app's own files there, no permission needed); the ones made before that,
 * in the app's own Scans folder, stay there.
 */
internal object Scans {
    private val files get() = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)

    /** Its folder, as MediaStore writes it ("Documents/<app name>/"). */
    fun folder(context: Context) = Environment.DIRECTORY_DOCUMENTS + "/" + context.getString(R.string.app_name) + "/"

    /** The app's scans, newest first: Documents' and the old Scans folder's. Off the main thread. */
    fun list(context: Context): List<ScanEntry> {
        val shared = runCatching {
            context.contentResolver.query(
                files,
                arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.DATE_MODIFIED),
                "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.MIME_TYPE} = ?",
                arrayOf(folder(context), PDF),
                null,
            )?.use { c ->
                buildList { while (c.moveToNext()) add(ScanEntry(c.getString(1), c.getLong(2) * 1000, ContentUris.withAppendedId(files, c.getLong(0)))) }
            }
        }.getOrNull().orEmpty()
        val old = File(context.filesDir, SCANS).listFiles { f -> f.name.endsWith(".pdf") }.orEmpty().map {
            ScanEntry(it.name, it.lastModified(), FileProvider.getUriForFile(context, context.packageName + SCANS_AUTHORITY, it))
        }
        return (shared + old).sortedByDescending { it.modified }
    }

    /** The app's scan in Documents named [name], if there is one. */
    fun find(context: Context, name: String): Uri? = runCatching {
        context.contentResolver.query(
            files,
            arrayOf(MediaStore.MediaColumns._ID),
            "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.DISPLAY_NAME} = ?",
            arrayOf(folder(context), name),
            null,
        )?.use { c -> if (c.moveToFirst()) ContentUris.withAppendedId(files, c.getLong(0)) else null }
    }.getOrNull()

    /** The name MediaStore gave [uri] (it numbers a name another app's file there already has). */
    fun nameOf(context: Context, uri: Uri): String? = runCatching {
        context.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
    }.getOrNull()

    /** [base] or, once it's taken in Documents, "[base] 2", "[base] 3"... */
    fun unused(context: Context, base: String): String {
        var name = base
        var n = 2
        while (find(context, FileNames.pdf(name)) != null) name = "$base ${n++}"
        return name
    }

    /**
     * [file] (written whole) put in Documents as [name], and then gone from where it was: its URI there, or null
     * (the file left where it is) when MediaStore wouldn't take it.
     */
    fun publish(context: Context, file: File, name: String): Uri? {
        val r = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, FileNames.pdf(name))
            put(MediaStore.MediaColumns.MIME_TYPE, PDF)
            put(MediaStore.MediaColumns.RELATIVE_PATH, folder(context))
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = runCatching { r.insert(files, values) }.getOrNull() ?: return null
        val copied = runCatching { r.openOutputStream(uri, "w")?.use { out -> file.inputStream().use { it.copyTo(out) } } != null }.getOrDefault(false)
        if (!copied) {
            runCatching { r.delete(uri, null, null) }
            return null
        }
        r.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        file.delete()
        return uri
    }

    private const val PDF = "application/pdf"
}

/** How deleting a scan went: done, Android asking the person first (another install's file), or not. */
internal sealed interface ScanDeleted {
    data object Done : ScanDeleted
    class Ask(val sender: IntentSender) : ScanDeleted
    data object Failed : ScanDeleted
}

/** Deletes the scan behind [uri]: in Documents through MediaStore, an older one in the app's own Scans folder directly. Off the main thread. */
internal fun deleteScan(context: Context, uri: Uri): ScanDeleted = runCatching {
    if (uri.authority == context.packageName + SCANS_AUTHORITY) {
        val segs = uri.pathSegments
        return@runCatching if (segs.size == 2 && segs[0] == "scans" && File(File(context.filesDir, SCANS), segs[1]).delete()) ScanDeleted.Done else ScanDeleted.Failed
    }
    try {
        if (context.contentResolver.delete(uri, null, null) > 0) ScanDeleted.Done else ScanDeleted.Failed
    } catch (e: SecurityException) {
        // Not the app's own any more (written by an earlier install): Android asks the person.
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R -> ScanDeleted.Ask(MediaStore.createDeleteRequest(context.contentResolver, listOf(uri)).intentSender)
            e is RecoverableSecurityException -> ScanDeleted.Ask(e.userAction.actionIntent.intentSender)
            else -> ScanDeleted.Failed
        }
    }
}.getOrDefault(ScanDeleted.Failed)

/** Whether [a] and [b] are the same file: MediaStore names one file both through its external and external_primary volumes. */
internal fun sameFile(a: Uri, b: Uri) = a == b || (a.authority == MediaStore.AUTHORITY && b.authority == MediaStore.AUTHORITY && a.lastPathSegment == b.lastPathSegment && a.pathSegments.getOrNull(1) == "file" && b.pathSegments.getOrNull(1) == "file")
