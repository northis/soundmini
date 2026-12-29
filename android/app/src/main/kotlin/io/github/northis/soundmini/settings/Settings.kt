package io.github.northis.soundmini.settings

import android.content.SharedPreferences
import io.github.northis.soundmini.library.SortBy
import io.github.northis.soundmini.player.Repeat

enum class Theme { SYSTEM, LIGHT, DARK }

/** Everything the app remembers, except the token. */
class Settings(private val store: SharedPreferences) {
    /** The server address as the user typed it. */
    var address: String
        get() = store.getString("address", "").orEmpty()
        set(value) = store.edit().putString("address", value).apply()

    /** The app opened the browser and waits for its answer. */
    var loginStarted: Boolean
        get() = store.getBoolean("login_started", false)
        set(value) = store.edit().putBoolean("login_started", value).apply()

    var shuffle: Boolean
        get() = store.getBoolean("shuffle", false)
        set(value) = store.edit().putBoolean("shuffle", value).apply()

    var repeat: Repeat
        get() = Repeat.entries.find { it.name == store.getString("repeat", null) } ?: Repeat.OFF
        set(value) = store.edit().putString("repeat", value.name).apply()

    var sortBy: SortBy
        get() = SortBy.entries.find { it.name == store.getString("sort", null) } ?: SortBy.NUMBER
        set(value) = store.edit().putString("sort", value.name).apply()

    var descending: Boolean
        get() = store.getBoolean("descending", false)
        set(value) = store.edit().putBoolean("descending", value).apply()

    var theme: Theme
        get() = Theme.entries.find { it.name == store.getString("theme", null) } ?: Theme.SYSTEM
        set(value) = store.edit().putString("theme", value.name).apply()

    /** Code of the language, or null for that of the system. */
    var language: String?
        get() = store.getString("language", null)
        set(value) = store.edit().putString("language", value).apply()

    /** Id of the playlist to go on with, or null. */
    var playlist: Long?
        get() = store.getLong("playlist", -1).takeIf { it >= 0 }
        set(value) = store.edit().putLong("playlist", value ?: -1).apply()

    /** Bytes. */
    var cacheLimit: Long
        get() = store.getLong("cache_limit_mb", 2048) * MB
        set(value) = store.edit().putLong("cache_limit_mb", value / MB).apply()

    var keepLog: Boolean
        get() = store.getBoolean("keep_log", true)
        set(value) = store.edit().putBoolean("keep_log", value).apply()

    /** The app explained once why it wants to work in the background. */
    var backgroundExplained: Boolean
        get() = store.getBoolean("background_explained", false)
        set(value) = store.edit().putBoolean("background_explained", value).apply()

    /** Where a playlist stopped, or null. */
    fun position(playlist: Long): Position? {
        val (track, ms) = store.getString("position:$playlist", null)?.split(':') ?: return null
        return Position(track.toLong(), ms.toInt())
    }

    fun savePosition(playlist: Long, position: Position) = store.edit()
        .putString("position:$playlist", "${position.track}:${position.ms}")
        .apply()

    /** The version that a notification was about, or null. */
    var noticedVersion: String?
        get() = store.getString("noticed_version", null)
        set(value) = store.edit().putString("noticed_version", value).apply()

    /** Music played when the update began. */
    var playedBeforeUpdate: Boolean
        get() = store.getBoolean("played_before_update", false)
        set(value) = store.edit().putBoolean("played_before_update", value).apply()

    /** The app asked once for notifications. */
    var notificationsAsked: Boolean
        get() = store.getBoolean("notifications_asked", false)
        set(value) = store.edit().putBoolean("notifications_asked", value).apply()

    private companion object {
        const val MB = 1024 * 1024L
    }
}

data class Position(val track: Long, val ms: Int)
