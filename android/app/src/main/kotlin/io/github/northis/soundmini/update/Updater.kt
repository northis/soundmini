package io.github.northis.soundmini.update

import android.app.Activity
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.widget.Toast
import io.github.northis.soundmini.App
import io.github.northis.soundmini.BuildConfig
import io.github.northis.soundmini.Observed
import io.github.northis.soundmini.R
import io.github.northis.soundmini.log.EventLog
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.Executors

data class UpdateState(
    /** The newer version, or null. */
    val available: Release? = null,
    val step: Step = Step.IDLE,
    /** Text resource of the last failure, or null. */
    val error: Int? = null,
    /** The last check got an answer. */
    val checked: Boolean = false,
) {
    enum class Step { IDLE, CHECKING, DOWNLOADING, CONFIRMING }
}

/** Finds a newer version on GitHub and gives it to the system installer. */
class Updater(private val app: App) {
    val state = Observed(UpdateState())
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private var checkedAt: Long? = null

    /** The question of the system that waits for the user. */
    private var question: Intent? = null

    /** Check once an hour. */
    fun checkIfDue() {
        val last = checkedAt
        val due = last == null || SystemClock.elapsedRealtime() - last >= INTERVAL
        if (isEnabled && due && state.value.available == null) check()
    }

    fun check(done: () -> Unit = {}) {
        if (state.value.step != UpdateState.Step.IDLE) return done()
        checkedAt = SystemClock.elapsedRealtime()
        state.value = state.value.copy(step = UpdateState.Step.CHECKING, error = null)
        worker.execute {
            val result = runCatching(::newerRelease)
            main.post {
                result.onSuccess {
                    state.value = UpdateState(available = it, checked = true)
                    if (it != null) UpdateNotice.available(app, it.version)
                }.onFailure {
                    EventLog.write("update: cannot check: $it")
                    state.value = state.value.copy(step = UpdateState.Step.IDLE, error = R.string.update_check_failed)
                }
                done()
            }
        }
    }

    /** Download the new version and let the system ask the user. The music plays on. */
    fun install(screen: Activity) {
        val release = state.value.available ?: return
        question?.let { return screen.startActivity(it) }
        if (state.value.step != UpdateState.Step.IDLE) return
        if (!app.packageManager.canRequestPackageInstalls()) {
            Toast.makeText(screen, R.string.update_allow, Toast.LENGTH_LONG).show()
            val app = Uri.parse("package:${screen.packageName}")
            screen.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, app))
            return
        }
        state.value = state.value.copy(step = UpdateState.Step.DOWNLOADING, error = null)
        EventLog.write("update: downloading ${release.version}")
        worker.execute {
            val result = runCatching { download(release) }
            result.onFailure {
                EventLog.write("update: cannot download: $it")
                main.post { finished(R.string.update_download_failed) }
            }
        }
    }

    /** The system wants to ask the user. The question can be shown only over a screen of the app. */
    internal fun ask(question: Intent) {
        this.question = question
        state.value = state.value.copy(step = UpdateState.Step.CONFIRMING)
        // The new version offers to go on with the music.
        app.settings.playedBeforeUpdate = app.playback.value?.wanted == true
        if (app.hasVisibleScreen) app.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** The installation ended without a new version. [error] is null when the user refused it. */
    internal fun finished(error: Int?) {
        question = null
        state.value = state.value.copy(step = UpdateState.Step.IDLE, error = error)
    }

    private fun newerRelease(): Release? {
        val address = "${BuildConfig.UPDATE_API}/repos/${BuildConfig.REPO}/releases/latest"
        val body = open(address) { it.inputStream.bufferedReader().readText() }
        val release = parseRelease(body, BuildConfig.UPDATE_API) ?: return null
        return release.takeIf { isNewer(it.version, BuildConfig.VERSION_NAME) }
    }

    private fun download(release: Release) {
        val installer = app.packageManager.packageInstaller
        // What a killed process left.
        installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(app.packageName)
        params.setSize(release.size)
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            try {
                write(release, session)
                session.commit(answer(id).intentSender)
            } catch (error: IOException) {
                session.abandon()
                throw error
            }
        }
    }

    private fun write(release: Release, session: PackageInstaller.Session) = open(release.url) { connection ->
        val digest = MessageDigest.getInstance("SHA-256")
        var size = 0L
        session.openWrite(ASSET, 0, release.size).use { output ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val count = connection.inputStream.read(buffer)
                if (count < 0) break
                size += count
                if (size > release.size) throw IOException("the file is too long")
                output.write(buffer, 0, count)
                digest.update(buffer, 0, count)
            }
            session.fsync(output)
        }
        val sum = digest.digest().joinToString("") { "%02x".format(it) }
        if (size != release.size || sum != release.sha256) throw IOException("the file is damaged")
    }

    private fun answer(id: Int): PendingIntent {
        val intent = Intent(app, UpdateReceiver::class.java).setAction(UpdateReceiver.INSTALLER)
        // Mutable: the system adds its answer. Before API 31 this is the default.
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        return PendingIntent.getBroadcast(app, id, intent, PendingIntent.FLAG_UPDATE_CURRENT or mutable)
    }

    private fun <T> open(url: String, read: (HttpURLConnection) -> T): T {
        // Redirects between HTTPS and HTTP are not followed.
        val connection = URL(url).openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = 10_000
            connection.readTimeout = 30_000
            connection.setRequestProperty("User-Agent", "soundmini-android")
            if (connection.responseCode != HttpURLConnection.HTTP_OK) {
                throw IOException("HTTP ${connection.responseCode}")
            }
            return read(connection)
        } finally {
            connection.disconnect()
        }
    }

    companion object {
        private const val INTERVAL = 60 * 60_000L

        /** A debug build has another id and key, so no release fits it. */
        val isEnabled = !BuildConfig.DEBUG
    }
}
