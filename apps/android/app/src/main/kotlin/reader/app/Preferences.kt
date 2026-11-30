package reader.app

import android.app.UiModeManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Process
import android.provider.Settings
import androidx.core.content.edit
import java.io.File
import kotlin.concurrent.thread

/**
 * What Settings keeps, and where: the reader's defaults in "reader" (the keys the reader reads),
 * the sounds and haptics in "feedback" (a missing key is on), and the app's own in "app". Read
 * and written off the main thread.
 */
object Prefs {
    const val READER = "reader"
    const val DIM = "dim"
    const val FIT_PAGE = "fit_page"
    const val KEEP_ON = "keep_on"

    const val FEEDBACK = "feedback"
    const val SOUNDS = "sounds"
    const val SOUND_PAGE_ADDED = "sound-page-added"
    const val HAPTICS = "haptics"

    const val APP = "app"
    const val APPEARANCE = "appearance"
    const val DEBUG_LOGS = "debug_logs"
    /** Home's line offering to open PDFs from other apps, closed by the person. */
    const val DEFAULT_OFFER_CLOSED = "default_offer_closed"

    fun prefs(context: Context, name: String) = context.getSharedPreferences(name, Context.MODE_PRIVATE)
}

/** System, Light or Dark. */
enum class Appearance { SYSTEM, LIGHT, DARK }

/**
 * The app's appearance. From Android 12 the system keeps it for the app ([UiModeManager.setApplicationNightMode])
 * and applies it before the first frame, with nothing read at launch; before that it's kept here
 * and read once, the first time a screen needs it.
 */
object AppAppearance {
    fun get(context: Context): Appearance = runCatching { Appearance.valueOf(Prefs.prefs(context, Prefs.APP).getString(Prefs.APPEARANCE, null) ?: "SYSTEM") }.getOrDefault(Appearance.SYSTEM)

    fun set(context: Context, a: Appearance) {
        Prefs.prefs(context, Prefs.APP).edit { putString(Prefs.APPEARANCE, a.name) }
        legacy = a
        if (Build.VERSION.SDK_INT >= 31) {
            val mode = when (a) {
                Appearance.SYSTEM -> UiModeManager.MODE_NIGHT_AUTO
                Appearance.LIGHT -> UiModeManager.MODE_NIGHT_NO
                Appearance.DARK -> UiModeManager.MODE_NIGHT_YES
            }
            context.getSystemService(UiModeManager::class.java)?.setApplicationNightMode(mode)
        }
    }

    /** Before Android 12: the appearance chosen, read on first use (the system applies it from 12 on). */
    @Volatile private var legacy: Appearance? = null

    fun legacy(context: Context): Appearance = legacy ?: get(context).also { legacy = it }
}

/** Which app opens PDF files: this one, another, or none yet (Android asks). */
sealed interface PdfReader {
    data object This : PdfReader
    data object Asks : PdfReader
    data class Other(val pkg: String) : PdfReader

    companion object {
        /** Asked of the package manager (a call to another process): off the main thread. */
        fun now(context: Context): PdfReader {
            val view = Intent(Intent.ACTION_VIEW).setDataAndType(Uri.parse("content://reader.example/document.pdf"), "application/pdf")
            val found = context.packageManager.resolveActivity(view, PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo ?: return Asks
            return when {
                found.packageName == context.packageName -> This
                // The chooser: no default yet.
                found.packageName == "android" || found.name.endsWith("ResolverActivity") -> Asks
                else -> Other(found.packageName)
            }
        }

        /** The page where [pkg]'s defaults are cleared or set ("Open by default"), else its app info. */
        fun openDefaults(context: Context, pkg: String) {
            val uri = Uri.fromParts("package", pkg, null)
            val byDefault = if (Build.VERSION.SDK_INT >= 31) Intent(Settings.ACTION_APP_OPEN_BY_DEFAULT_SETTINGS, uri) else null
            try {
                context.startActivity(byDefault ?: Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, uri))
            } catch (_: ActivityNotFoundException) {
                context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, uri))
            }
        }
    }
}

/**
 * Debug logs: while on, the app's own process log (logcat for this process, every level) goes to
 * a file in the cache, two files of 1 MB at most, which Share log file sends. Started off the
 * main thread once the app runs, and when the switch turns on.
 */
object DebugLogs {
    private var collector: java.lang.Process? = null

    fun dir(context: Context) = File(context.cacheDir, "logs")

    fun file(context: Context) = File(dir(context), "app.log")

    /** Starts collecting if the switch is on (off the main thread). */
    fun resume(context: Context) {
        val app = context.applicationContext
        thread(name = "debug logs") { if (Prefs.prefs(app, Prefs.APP).getBoolean(Prefs.DEBUG_LOGS, false)) start(app) }
    }

    @Synchronized
    fun start(context: Context) {
        if (collector?.isAlive == true) return
        dir(context).mkdirs()
        collector = runCatching {
            Runtime.getRuntime().exec(arrayOf("logcat", "-f", file(context).path, "-r", "1024", "-n", "1", "-v", "threadtime", "--pid=" + Process.myPid(), "*:V"))
        }.getOrNull()
    }

    @Synchronized
    fun stop() {
        collector?.destroy()
        collector = null
    }
}
