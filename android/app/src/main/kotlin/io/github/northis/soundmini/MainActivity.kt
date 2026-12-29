package io.github.northis.soundmini

import android.annotation.SuppressLint
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.view.View
import android.view.WindowInsets
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.ListView
import android.widget.TextView
import io.github.northis.soundmini.api.Playlist
import io.github.northis.soundmini.api.ServerAddress
import io.github.northis.soundmini.api.ServerException
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.login.tokenFromCallback
import io.github.northis.soundmini.player.PlaybackService
import io.github.northis.soundmini.player.Repeat
import java.io.IOException
import java.util.concurrent.Executors

/** Trial screen of stages 0-2: connect, log in and start a playlist. Stage 3 replaces it. */
class MainActivity : Activity() {
    private val app get() = application as App
    private val worker = Executors.newSingleThreadExecutor()
    private var playlists = emptyList<Playlist>()

    private lateinit var address: EditText
    private lateinit var status: TextView
    private lateinit var list: ListView
    private lateinit var background: Button
    private lateinit var repeat: Button

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.activity_main)
        address = findViewById(R.id.address)
        status = findViewById(R.id.status)
        list = findViewById(R.id.playlists)
        background = findViewById(R.id.background)
        repeat = findViewById(R.id.repeat)
        keepClearOfSystemBars(findViewById(R.id.root))
        address.setText(app.settings.address)
        findViewById<Button>(R.id.connect).setOnClickListener { connect() }
        findViewById<Button>(R.id.log_out).setOnClickListener { logOut() }
        background.setOnClickListener { askForBackground() }
        list.setOnItemClickListener { _, _, row, _ ->
            startForegroundService(PlaybackService.play(this, playlists[row].id))
        }
        setUpModes(findViewById(R.id.shuffle))
        if (!takeCallback(intent) && app.settings.address.isNotEmpty()) load(openLogin = false)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        takeCallback(intent)
    }

    override fun onResume() {
        super.onResume()
        val allowed = getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)
        background.visibility = if (allowed) View.GONE else View.VISIBLE
    }

    override fun onDestroy() {
        worker.shutdown()
        super.onDestroy()
    }

    private fun setUpModes(shuffle: CheckBox) {
        shuffle.isChecked = app.settings.shuffle
        shuffle.setOnCheckedChangeListener { _, checked ->
            app.settings.shuffle = checked
            startForegroundService(PlaybackService.modeChanged(this))
        }
        showRepeat()
        repeat.setOnClickListener {
            app.settings.repeat = Repeat.entries[(app.settings.repeat.ordinal + 1) % Repeat.entries.size]
            showRepeat()
            startForegroundService(PlaybackService.modeChanged(this))
        }
    }

    private fun showRepeat() = repeat.setText(
        when (app.settings.repeat) {
            Repeat.OFF -> R.string.repeat_off
            Repeat.ALL -> R.string.repeat_all
            Repeat.ONE -> R.string.repeat_one
        },
    )

    private fun connect() {
        val typed = address.text.toString()
        val baseUrl = ServerAddress.baseUrl(typed)
        if (baseUrl == null) {
            status.setText(R.string.address_empty)
            return
        }
        // The token and the lists belong to another server.
        val changed = baseUrl != ServerAddress.baseUrl(app.settings.address)
        app.settings.address = typed
        if (changed) forgetServer()
        load(openLogin = true)
    }

    private fun logOut() {
        EventLog.write("login: logged out")
        forgetServer()
        show(emptyList())
        status.setText(R.string.logged_out)
    }

    private fun forgetServer() {
        stopService(Intent(this, PlaybackService::class.java))
        worker.execute { app.forgetServer() }
    }

    /** Fetch the playlists. A [newToken] is saved when the server takes it. */
    private fun load(newToken: String? = null, openLogin: Boolean) {
        val api = (if (newToken == null) app.api() else app.api { newToken }) ?: return
        status.setText(R.string.loading)
        worker.execute {
            try {
                val found = app.library(api).playlists()
                if (newToken != null) app.tokens.save(newToken)
                EventLog.write("library: ${found.size} playlists")
                onScreen { show(found) }
            } catch (_: UnauthorizedException) {
                EventLog.write("library: a login is needed")
                app.tokens.clear()
                onScreen { needLogin(openLogin) }
            } catch (error: ServerException) {
                EventLog.write("library: ${error.message}")
                onScreen { status.setText(R.string.not_soundmini) }
            } catch (error: IOException) {
                EventLog.write("library: no connection: $error")
                onScreen { status.text = getString(R.string.no_connection, error.message) }
            }
        }
    }

    private fun onScreen(action: () -> Unit) = runOnUiThread { if (!isDestroyed) action() }

    private fun show(found: List<Playlist>) {
        playlists = found
        status.setText(R.string.connected)
        val rows = found.map { getString(R.string.playlist_row, it.name, it.trackCount) }
        list.adapter = ArrayAdapter(this, android.R.layout.simple_list_item_1, rows)
    }

    private fun needLogin(open: Boolean) {
        if (!open) {
            status.setText(R.string.login_needed)
            return
        }
        val baseUrl = ServerAddress.baseUrl(app.settings.address)
        // The token must not travel without HTTPS.
        if (baseUrl?.startsWith("https://") != true) {
            status.setText(R.string.not_soundmini)
            return
        }
        // The extra makes it a Custom Tab where the browser has them.
        val tab = Intent(Intent.ACTION_VIEW, Uri.parse("$baseUrl/api/app-login"))
            .putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
        try {
            app.settings.loginStarted = true
            startActivity(tab)
            status.setText(R.string.login_waiting)
            EventLog.write("login: opened the browser")
        } catch (_: ActivityNotFoundException) {
            status.setText(R.string.no_browser)
        }
    }

    /** Take the token only when this app started the login. */
    private fun takeCallback(intent: Intent): Boolean {
        val link = intent.data ?: return false
        intent.data = null
        val token = tokenFromCallback(link.toString())
        if (token == null || !app.settings.loginStarted) {
            EventLog.write("login: ignored a callback")
            return false
        }
        EventLog.write("login: the browser returned a token")
        app.settings.loginStarted = false
        load(token, openLogin = false)
        return true
    }

    // Google Play limits this request. The app is not published there.
    @SuppressLint("BatteryLife")
    private fun askForBackground() {
        val uri = Uri.parse("package:$packageName")
        startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, uri))
    }

    private fun keepClearOfSystemBars(root: View) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val padding = root.paddingLeft
        root.setOnApplyWindowInsetsListener { view, insets ->
            val types = WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime()
            val bars = insets.getInsets(types)
            view.setPadding(padding + bars.left, padding + bars.top, padding + bars.right, padding + bars.bottom)
            WindowInsets.CONSUMED
        }
    }
}
