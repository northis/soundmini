package io.github.northis.soundmini.settings

import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.view.View
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import io.github.northis.soundmini.BuildConfig
import io.github.northis.soundmini.R
import io.github.northis.soundmini.Screen
import io.github.northis.soundmini.api.ServerVersion
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.login.LoginActivity
import io.github.northis.soundmini.login.emailOf
import io.github.northis.soundmini.update.UpdateState
import io.github.northis.soundmini.update.Updater
import io.github.northis.soundmini.update.describe
import java.io.IOException
import java.time.LocalDate
import java.util.concurrent.Executors

/** The settings, one row for each. */
class SettingsActivity : Screen() {
    private val worker = Executors.newSingleThreadExecutor()

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.activity_settings)
        findViewById<View>(R.id.back).setOnClickListener { finish() }
        row(R.id.server, getString(R.string.settings_server, app.settings.address)) {
            startActivity(LoginActivity.intent(this))
        }
        row(R.id.log_out, getString(R.string.log_out), ::logOut)
        row(R.id.language, getString(R.string.language, languageName()), ::chooseLanguage)
        val themes = listOf(R.string.theme_system, R.string.theme_light_name, R.string.theme_dark_name)
        val theme = app.settings.theme.ordinal
        row(R.id.theme, getString(R.string.theme, getString(themes[theme]))) {
            choose(themes.map(::getString), theme) { app.settings.theme = Theme.entries[it] }
        }
        row(R.id.background_help, getString(R.string.background_help)) { browse(BACKGROUND_HELP) }
        findViewById<View>(R.id.background_help).visibility = if (closesApps()) View.VISIBLE else View.GONE
        setUpCache()
        setUpLog()
        val build = listOf("v${BuildConfig.VERSION_NAME}", BuildConfig.COMMIT).joinToString(" · ")
        row(R.id.app_version, getString(R.string.app_version, build)) {
            browse("https://github.com/${BuildConfig.REPO}/releases")
        }
        showServerVersion(null)
        showLogin()
    }

    override fun onStart() {
        super.onStart()
        app.updater.state.observe(showUpdate)
    }

    override fun onStop() {
        app.updater.state.remove(showUpdate)
        super.onStop()
    }

    private val showUpdate: (UpdateState) -> Unit = { state ->
        row(R.id.updates, describe(state, this)) {
            if (state.available == null) app.updater.check() else app.updater.install(this)
        }
        findViewById<View>(R.id.updates).visibility = if (Updater.isEnabled) View.VISIBLE else View.GONE
    }

    override fun onResume() {
        super.onResume()
        // The user can come back from the system settings.
        val background = background()
        val text = when (background) {
            Background.ALLOWED -> R.string.background_allowed
            Background.OPTIMIZED -> R.string.background_limited
            Background.RESTRICTED -> R.string.background_restricted
        }
        row(R.id.background, getString(text), ::allowBackground)
        findViewById<View>(R.id.background).isClickable = background != Background.ALLOWED
    }

    override fun onDestroy() {
        // A log that is being saved is finished.
        worker.shutdown()
        super.onDestroy()
    }

    private fun row(id: Int, text: String, action: () -> Unit) {
        val row = findViewById<TextView>(id)
        row.text = text
        row.setOnClickListener { action() }
    }

    private fun inBackground(work: () -> Unit) = worker.execute(work)

    private fun onScreen(action: () -> Unit) = runOnUiThread { if (!isDestroyed) action() }

    /** Who is logged in, and the version of the server. */
    private fun showLogin() {
        findViewById<View>(R.id.log_out).visibility = View.GONE
        val api = app.api()
        inBackground {
            val token = app.tokens.load()
            val email = token?.let(::emailOf)
            onScreen {
                val login = when {
                    email != null -> getString(R.string.logged_in_as, email)
                    token != null -> getString(R.string.logged_in)
                    else -> getString(R.string.no_login)
                }
                val server = getString(R.string.settings_server, app.settings.address)
                findViewById<TextView>(R.id.server).text = listOf(server, login).joinToString("\n")
                findViewById<View>(R.id.log_out).visibility = if (token != null) View.VISIBLE else View.GONE
            }
            val version = try {
                api?.version()
            } catch (error: IOException) {
                EventLog.write("settings: no server version: $error")
                null
            }
            onScreen { showServerVersion(version) }
        }
    }

    private fun showServerVersion(version: ServerVersion?) {
        val build = version?.let { listOfNotNull(it.tag, it.commit).joinToString(" · ") }
        row(R.id.server_version, getString(R.string.server_version, build ?: getString(R.string.no_data))) {
            version?.url?.let(::browse)
        }
        findViewById<View>(R.id.server_version).isClickable = version?.url != null
    }

    private fun logOut() {
        EventLog.write("login: logged out")
        app.forgetServer()
        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK
        startActivity(LoginActivity.intent(this).addFlags(flags))
    }

    private fun setUpCache() {
        val limits = listOf(512L, 1024L, 2048L, 4096L, 8192L).map { it * 1024 * 1024 }
        val limit = app.settings.cacheLimit
        row(R.id.cache_limit, getString(R.string.cache_limit, fileSize(limit))) {
            choose(limits.map(::fileSize), limits.indexOf(limit)) {
                app.settings.cacheLimit = limits[it]
                val playing = listOfNotNull(app.playback.value?.track)
                inBackground { app.cache.trim(limits[it], playing) }
            }
        }
        row(R.id.cache_clear, getString(R.string.loading), ::clearCache)
        showCacheSize()
    }

    private fun showCacheSize() = inBackground {
        val size = app.cache.size() + app.covers.size()
        onScreen { findViewById<TextView>(R.id.cache_clear).text = getString(R.string.cache_clear, fileSize(size)) }
    }

    private fun clearCache() {
        AlertDialog.Builder(this)
            .setMessage(R.string.cache_clear_question)
            .setPositiveButton(R.string.clear) { _, _ ->
                inBackground {
                    app.cache.clear()
                    app.covers.clear()
                    EventLog.write("cache: cleared")
                }
                showCacheSize()
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    private fun fileSize(bytes: Long): String {
        val mb = bytes / (1024.0 * 1024)
        return if (mb < 1024) getString(R.string.size_mb, mb) else getString(R.string.size_gb, mb / 1024)
    }

    private fun setUpLog() {
        val log = findViewById<Switch>(R.id.log)
        log.isChecked = app.settings.keepLog
        log.setOnCheckedChangeListener { _, checked ->
            app.settings.keepLog = checked
            EventLog.enabled = checked
        }
        row(R.id.log_save, getString(R.string.log_save)) {
            val file = Intent(Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("text/plain")
                .putExtra(Intent.EXTRA_TITLE, "soundmini-${LocalDate.now()}.txt")
            try {
                startActivityForResult(file, SAVE_LOG)
            } catch (_: ActivityNotFoundException) {
                say(R.string.log_not_saved)
            }
        }
    }

    override fun onActivityResult(request: Int, result: Int, answer: Intent?) {
        val target = answer?.data
        if (request != SAVE_LOG || result != RESULT_OK || target == null) return
        inBackground {
            val saved = runCatching {
                val output = contentResolver.openOutputStream(target) ?: throw IOException("no file")
                output.use(EventLog::copyTo)
            }
            saved.onFailure { EventLog.write("log: cannot save: $it") }
            onScreen { say(if (saved.isSuccess) R.string.log_saved else R.string.log_not_saved) }
        }
    }

    private fun browse(url: String) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        } catch (_: ActivityNotFoundException) {
            say(R.string.no_browser)
        }
    }

    private fun say(text: Int) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    private companion object {
        const val SAVE_LOG = 1
        const val BACKGROUND_HELP = "https://dontkillmyapp.com/"
    }
}
