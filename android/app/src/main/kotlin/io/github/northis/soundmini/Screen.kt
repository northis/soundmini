package io.github.northis.soundmini

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.view.View
import android.view.WindowInsets
import io.github.northis.soundmini.settings.look

/** What all screens share: the chosen theme and language, and the place of the system bars. */
abstract class Screen : Activity() {
    protected val app get() = application as App
    private lateinit var look: Configuration

    protected val isDark: Boolean
        get() = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

    override fun attachBaseContext(base: Context) {
        super.attachBaseContext(base)
        look = (base.applicationContext as App).settings.look()
        applyOverrideConfiguration(look)
    }

    override fun onStart() {
        super.onStart()
        app.visibleScreens++
        // Another screen changed the theme or the language.
        if (look != app.settings.look()) recreate()
    }

    override fun onStop() {
        app.visibleScreens--
        super.onStop()
    }

    override fun setContentView(layout: Int) {
        super.setContentView(layout)
        // Before API 30 the system keeps the content clear of its bars.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        window.setDecorFitsSystemWindows(false)
        findViewById<View>(R.id.root).setOnApplyWindowInsetsListener { view, insets ->
            val types = WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime()
            val bars = insets.getInsets(types)
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            WindowInsets.CONSUMED
        }
    }

    protected fun chooseLanguage() {
        val codes = listOf(null, "en", "ru")
        val names = listOf(R.string.language_system, R.string.language_en, R.string.language_ru)
        choose(names.map(::getString), codes.indexOf(app.settings.language)) { app.settings.language = codes[it] }
    }

    protected fun languageName(): String = getString(
        when (app.settings.language) {
            "en" -> R.string.language_en
            "ru" -> R.string.language_ru
            else -> R.string.language_system
        },
    )

    /** A list of names. The screen is drawn anew after the choice. */
    protected fun choose(names: List<String>, selected: Int, save: (Int) -> Unit) {
        AlertDialog.Builder(this)
            .setSingleChoiceItems(names.toTypedArray(), selected) { dialog, index ->
                dialog.dismiss()
                save(index)
                recreate()
            }
            .show()
    }
}
