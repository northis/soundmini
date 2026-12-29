package io.github.northis.soundmini

import android.app.ActivityManager
import android.app.Application
import android.content.Intent
import android.os.Build
import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.ServerAddress
import io.github.northis.soundmini.cache.TrackCache
import io.github.northis.soundmini.cover.Covers
import io.github.northis.soundmini.library.Library
import io.github.northis.soundmini.library.PlaylistSync
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.login.TokenStore
import io.github.northis.soundmini.player.PlaybackService
import io.github.northis.soundmini.player.PlayerState
import io.github.northis.soundmini.settings.Settings
import io.github.northis.soundmini.update.UpdateJob
import io.github.northis.soundmini.update.Updater

/** Owns what the activity and the playback service share. */
class App : Application() {
    private val store by lazy { getSharedPreferences("settings", MODE_PRIVATE) }
    val settings by lazy { Settings(store) }
    val tokens by lazy { TokenStore(store) }
    val cache by lazy { TrackCache(noBackupFilesDir.resolve("cache")) }
    val covers by lazy { Covers(noBackupFilesDir.resolve("covers"), ::api) }
    val sync by lazy { PlaylistSync() }
    val updater by lazy { Updater(this) }

    /** Screens between onStart and onStop. */
    var visibleScreens = 0
    val hasVisibleScreen get() = visibleScreens > 0

    /** What plays or can go on. Null: there is nothing yet. */
    val playback = Observed<PlayerState?>(null)

    /** Client of the saved server, or null without an address. */
    fun api(): Api? = api(tokens::load)

    fun api(token: () -> String?): Api? = ServerAddress.baseUrl(settings.address)?.let { Api(it, token) }

    fun library(api: Api) = Library(api, libraryDir)

    /** Forget the login and the lists of the server. The music stays in the cache. */
    fun forgetServer() {
        playback.value = null
        sync.state.value = null
        stopService(Intent(this, PlaybackService::class.java))
        tokens.clear()
        libraryDir.deleteRecursively()
    }

    private val libraryDir get() = noBackupFilesDir.resolve("library")

    override fun onCreate() {
        super.onCreate()
        EventLog.enabled = settings.keepLog
        EventLog.start(noBackupFilesDir.resolve("logs"))
        EventLog.write("start: ${BuildConfig.VERSION_NAME}, Android ${Build.VERSION.RELEASE}, ${Build.MODEL}")
        logLastExit()
        UpdateJob.schedule(this)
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
