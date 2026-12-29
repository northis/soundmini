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
import android.widget.EditText
import android.widget.ListView
import android.widget.TextView
import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.Playlist
import io.github.northis.soundmini.api.ServerAddress
import io.github.northis.soundmini.api.ServerException
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.login.tokenFromCallback
import io.github.northis.soundmini.player.PlaybackService
import java.io.IOException
import java.util.concurrent.Executors

/** Trial screen of stage 0: connect, log in and start a playlist. */
class MainActivity : Activity() {
    private val app get() = application as App
    private val worker = Executors.newSingleThreadExecutor()
    private var playlists = emptyList<Playlist>()

    private lateinit var address: EditText
    private lateinit var status: TextView
    private lateinit var list: ListView
    private lateinit var background: Button

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.activity_main)
        address = findViewById(R.id.address)
        status = findViewById(R.id.status)
        list = findViewById(R.id.playlists)
        background = findViewById(R.id.background)
        keepClearOfSystemBars(findViewById(R.id.root))
        address.setText(app.settings.getString(ADDRESS, ""))
        findViewById<Button>(R.id.connect).setOnClickListener { connect() }
        background.setOnClickListener { askForBackground() }
        list.setOnItemClickListener { _, _, row, _ ->
            startForegroundService(PlaybackService.play(this, playlists[row].id))
        }
        if (!takeCallback(intent) && address.text.isNotEmpty()) load(app.tokens.load(), openLogin = false)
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
        worker.shutdownNow()
        super.onDestroy()
    }

    private fun connect() {
        val typed = address.text.toString()
        if (ServerAddress.baseUrl(typed) == null) {
            status.setText(R.string.address_empty)
            return
        }
        // An old token may belong to another server.
        if (typed != app.settings.getString(ADDRESS, null)) app.tokens.clear()
        app.settings.edit().putString(ADDRESS, typed).apply()
        load(app.tokens.load(), openLogin = true)
    }

    /** Fetch the playlists. A [token] that the server takes is saved. */
    private fun load(token: String?, openLogin: Boolean) {
        val baseUrl = ServerAddress.baseUrl(app.settings.getString(ADDRESS, "").orEmpty()) ?: return
        status.setText(R.string.loading)
        worker.execute {
            try {
                val found = Api(baseUrl, token).playlists()
                if (token != null) app.tokens.save(token)
                EventLog.write("library: ${found.size} playlists")
                runOnUiThread { show(found) }
            } catch (_: UnauthorizedException) {
                EventLog.write("library: a login is needed")
                runOnUiThread { needLogin(baseUrl, openLogin) }
            } catch (error: ServerException) {
                EventLog.write("library: ${error.message}")
                runOnUiThread { status.setText(R.string.not_soundmini) }
            } catch (error: IOException) {
                EventLog.write("library: no connection: $error")
                runOnUiThread { status.text = getString(R.string.no_connection, error.message) }
            }
        }
    }

    private fun show(found: List<Playlist>) {
        playlists = found
        status.setText(R.string.connected)
        val rows = found.map { getString(R.string.playlist_row, it.name, it.trackCount) }
        list.adapter = ArrayAdapter(this, android.R.layout.simple_list_item_1, rows)
    }

    private fun needLogin(baseUrl: String, open: Boolean) {
        if (!open) {
            status.setText(R.string.login_needed)
            return
        }
        // The token must not travel without HTTPS.
        if (!baseUrl.startsWith("https://")) {
            status.setText(R.string.not_soundmini)
            return
        }
        // The extra makes it a Custom Tab where the browser has them.
        val tab = Intent(Intent.ACTION_VIEW, Uri.parse("$baseUrl/api/app-login"))
            .putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
        try {
            app.settings.edit().putBoolean(LOGIN_STARTED, true).apply()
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
        if (token == null || !app.settings.getBoolean(LOGIN_STARTED, false)) {
            EventLog.write("login: ignored a callback")
            return false
        }
        EventLog.write("login: the browser returned a token")
        app.settings.edit().remove(LOGIN_STARTED).apply()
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

    companion object {
        const val ADDRESS = "address"
        private const val LOGIN_STARTED = "login_started"
    }
}
