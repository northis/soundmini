package io.github.northis.soundmini.settings

import android.content.res.Configuration
import java.util.Locale

/** The chosen theme and language. The rest stays as the system has it. */
fun Settings.look(): Configuration = Configuration().also { look ->
    // The default 1 would override the font size of the system.
    look.fontScale = 0f
    when (theme) {
        Theme.SYSTEM -> Unit
        Theme.LIGHT -> look.uiMode = Configuration.UI_MODE_NIGHT_NO
        Theme.DARK -> look.uiMode = Configuration.UI_MODE_NIGHT_YES
    }
    language?.let { look.setLocale(Locale.forLanguageTag(it)) }
}
