package io.github.northis.soundmini

import android.app.ActivityManager
import android.app.Application
import android.os.Build
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.login.TokenStore

/** Owns what the activity and the playback service share. */
class App : Application() {
    val settings by lazy { getSharedPreferences("settings", MODE_PRIVATE) }
    val tokens by lazy { TokenStore(settings) }

    override fun onCreate() {
        super.onCreate()
        EventLog.start(noBackupFilesDir.resolve("logs"))
        EventLog.write("start: ${BuildConfig.VERSION_NAME}, Android ${Build.VERSION.RELEASE}, ${Build.MODEL}")
        logLastExit()
        val system = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            EventLog.write("crash: ${error.stackTraceToString()}")
            EventLog.flush()
            system?.uncaughtException(thread, error)
        }
    }

    private fun logLastExit() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val exit = getSystemService(ActivityManager::class.java)
            .getHistoricalProcessExitReasons(packageName, 0, 1)
            .firstOrNull() ?: return
        EventLog.write("last exit: reason ${exit.reason}, importance ${exit.importance}, ${exit.description}")
    }
}
