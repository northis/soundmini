package io.github.northis.soundmini.settings

import android.annotation.SuppressLint
import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import io.github.northis.soundmini.R
import android.provider.Settings as SystemSettings

/** What the system lets the app do with the screen off. */
enum class Background {
    ALLOWED,

    /** The usual battery saving: the music can stop. */
    OPTIMIZED,

    /** The user forbade the work in the background in the system settings. */
    RESTRICTED,
}

fun Context.background(): Background = when {
    getSystemService(ActivityManager::class.java).isBackgroundRestricted -> Background.RESTRICTED
    getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName) -> Background.ALLOWED
    else -> Background.OPTIMIZED
}

/** Open the system screen that lifts the limit. */
// Google Play limits this request. The app is not published there.
@SuppressLint("BatteryLife")
fun Activity.allowBackground() {
    val action = if (background() == Background.RESTRICTED) {
        SystemSettings.ACTION_APPLICATION_DETAILS_SETTINGS
    } else {
        SystemSettings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS
    }
    startActivity(Intent(action, Uri.parse("package:$packageName")))
}

/** Say why it is needed and offer to allow it. */
fun Activity.explainBackground() {
    AlertDialog.Builder(this)
        .setTitle(R.string.background_title)
        .setMessage(R.string.background_why)
        .setPositiveButton(R.string.background_allow) { _, _ -> allowBackground() }
        .setNegativeButton(R.string.not_now, null)
        .show()
}

/** Phones of these makers close apps by rules of their own, see dontkillmyapp.com. */
internal fun closesApps(maker: String = Build.MANUFACTURER): Boolean = maker.lowercase() in strictMakers

private val strictMakers = setOf(
    "asus", "blackview", "honor", "huawei", "infinix", "itel", "lenovo", "meizu", "oneplus", "oppo", "poco",
    "realme", "redmi", "samsung", "sony", "tecno", "ulefone", "vivo", "wiko", "xiaomi",
)
