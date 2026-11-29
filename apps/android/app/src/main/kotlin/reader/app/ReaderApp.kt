package reader.app

import android.app.Application
import android.content.pm.ApplicationInfo
import android.os.StrictMode

class ReaderApp : Application() {
    override fun onCreate() {
        super.onCreate()
        // Debug builds stop at disk or network work on the main thread (JNI calls into the core
        // read the file, so they'd show up here too).
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
            StrictMode.setThreadPolicy(StrictMode.ThreadPolicy.Builder().detectDiskReads().detectDiskWrites().detectNetwork().penaltyLog().build())
            StrictMode.setVmPolicy(StrictMode.VmPolicy.Builder().detectLeakedClosableObjects().detectActivityLeaks().penaltyLog().build())
        }
    }
}
