package io.github.northis.soundmini.settings

import android.content.SharedPreferences
import io.github.northis.soundmini.player.Repeat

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

    /** Id of the playlist that played last, or null. */
    val playlist: Long?
        get() = store.getLong("playlist", -1).takeIf { it >= 0 }

    val cacheLimit: Long
        get() = store.getLong("cache_limit_mb", 2048) * 1024 * 1024

    /** Where a playlist stopped, or null. */
    fun position(playlist: Long): Position? {
        val (track, ms) = store.getString("position:$playlist", null)?.split(':') ?: return null
        return Position(track.toLong(), ms.toInt())
    }

    fun savePosition(playlist: Long, position: Position) = store.edit()
        .putLong("playlist", playlist)
        .putString("position:$playlist", "${position.track}:${position.ms}")
        .apply()
}

data class Position(val track: Long, val ms: Int)
