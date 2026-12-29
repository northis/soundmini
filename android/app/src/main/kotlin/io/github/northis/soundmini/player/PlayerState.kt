package io.github.northis.soundmini.player

import io.github.northis.soundmini.api.Track

/** What the screens show about the playback. */
data class PlayerState(
    val playlist: Long,
    val track: Track,
    /** Where the track is, in ms, at the time [at] of `SystemClock.elapsedRealtime`. */
    val position: Int,
    val at: Long = 0,
    val duration: Int = track.durationMs ?: 0,
    /** The user wants music, even while a track is loading. */
    val wanted: Boolean = false,
    val loading: Boolean = false,
    /** Text resource of the reason why the music stopped, or null. */
    val error: Int? = null,
    /** The service has this queue. If not, Play starts the service. */
    val active: Boolean = false,
) {
    fun positionAt(now: Long): Int {
        val moved = if (wanted && !loading) now - at else 0
        return (position + moved).coerceIn(0, maxOf(duration, position).toLong()).toInt()
    }
}

/** 3:42 or 1:03:42. */
internal fun clock(ms: Int): String {
    val seconds = ms / 1000
    val (hours, minutes) = seconds / 3600 to seconds / 60 % 60
    val tail = "${seconds % 60}".padStart(2, '0')
    return if (hours > 0) "$hours:${"$minutes".padStart(2, '0')}:$tail" else "$minutes:$tail"
}
