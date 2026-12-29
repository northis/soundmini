package io.github.northis.soundmini.login

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import io.github.northis.soundmini.MainActivity
import io.github.northis.soundmini.R
import io.github.northis.soundmini.Screen
import io.github.northis.soundmini.api.ServerAddress
import io.github.northis.soundmini.api.ServerException
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.log.EventLog
import java.io.IOException
import java.util.concurrent.Executors

/** Asks for the server address, and for a login in the browser when the server wants it. */
class LoginActivity : Screen() {
    private val worker = Executors.newSingleThreadExecutor()
    private lateinit var address: EditText
    private lateinit var connect: Button
    private lateinit var status: TextView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.activity_login)
        address = findViewById(R.id.address)
        connect = findViewById(R.id.connect)
        status = findViewById(R.id.status)
        if (state == null) address.setText(app.settings.address)
        connect.setOnClickListener { connect() }
        address.setOnEditorActionListener { _, _, _ ->
            connect()
            true
        }
        val language = findViewById<Button>(R.id.language)
        language.text = getString(R.string.language, languageName())
        language.setOnClickListener { chooseLanguage() }
        if (intent.getBooleanExtra(EXTRA_EXPIRED, false)) status.setText(R.string.login_expired)
        takeCallback(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        takeCallback(intent)
    }

    override fun onDestroy() {
        worker.shutdown()
        super.onDestroy()
    }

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
        worker.execute { if (changed) app.forgetServer() }
        check(newToken = null)
    }

    /** Ask the server to let us in. A [newToken] is saved when the server takes it. */
    private fun check(newToken: String?) {
        val api = (if (newToken == null) app.api() else app.api { newToken }) ?: return
        status.setText(R.string.connecting)
        connect.isEnabled = false
        worker.execute {
            try {
                app.library(api).playlists()
                if (newToken != null) app.tokens.save(newToken)
                EventLog.write("login: the server let us in")
                onScreen { openLibrary() }
            } catch (_: UnauthorizedException) {
                EventLog.write("login: the server wants a login")
                app.tokens.clear()
                // A new token that is refused must not open the browser again and again.
                onScreen { if (newToken == null) openBrowser() else status.setText(R.string.login_expired) }
            } catch (error: ServerException) {
                EventLog.write("login: ${error.message}")
                onScreen { status.setText(R.string.not_soundmini) }
            } catch (error: IOException) {
                EventLog.write("login: no connection: $error")
                onScreen { status.text = getString(R.string.no_connection, error.message.orEmpty()) }
            }
        }
    }

    private fun onScreen(action: () -> Unit) = runOnUiThread {
        if (!isDestroyed) {
            connect.isEnabled = true
            action()
        }
    }

    private fun openLibrary() {
        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK
        startActivity(Intent(this, MainActivity::class.java).addFlags(flags))
    }

    private fun openBrowser() {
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
    private fun takeCallback(intent: Intent) {
        val link = intent.data ?: return
        intent.data = null
        val token = tokenFromCallback(link.toString())
        if (token == null || !app.settings.loginStarted) {
            EventLog.write("login: ignored a callback")
            return
        }
        EventLog.write("login: the browser returned a token")
        app.settings.loginStarted = false
        check(token)
    }

    companion object {
        private const val EXTRA_EXPIRED = "expired"

        fun intent(context: Context, expired: Boolean = false): Intent =
            Intent(context, LoginActivity::class.java).putExtra(EXTRA_EXPIRED, expired)
    }
}
