package io.github.northis.soundmini.settings

import android.annotation.SuppressLint
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.PowerManager
import android.view.View
import android.widget.TextView
import io.github.northis.soundmini.R
import io.github.northis.soundmini.Screen
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.login.LoginActivity
import android.provider.Settings as SystemSettings

/** The server, the language, the theme and the work in the background. */
class SettingsActivity : Screen() {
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
            choose(themes, theme) { app.settings.theme = Theme.entries[it] }
        }
    }

    override fun onResume() {
        super.onResume()
        // The user can come back from the system dialog.
        val allowed = getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)
        val text = if (allowed) R.string.background_allowed else R.string.background_limited
        row(R.id.background, getString(text), ::askForBackground)
        findViewById<View>(R.id.background).isClickable = !allowed
    }

    private fun row(id: Int, text: String, action: () -> Unit) {
        val row = findViewById<TextView>(id)
        row.text = text
        row.setOnClickListener { action() }
    }

    private fun logOut() {
        EventLog.write("login: logged out")
        app.forgetServer()
        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK
        startActivity(LoginActivity.intent(this).addFlags(flags))
    }

    // Google Play limits this request. The app is not published there.
    @SuppressLint("BatteryLife")
    private fun askForBackground() {
        val uri = Uri.parse("package:$packageName")
        startActivity(Intent(SystemSettings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, uri))
    }
}
