package io.github.northis.soundmini.player

import io.github.northis.soundmini.api.Track
import kotlin.random.Random

enum class Repeat { OFF, ALL, ONE }

/**
 * The tracks of a playlist in the order of the list, and the current one. The
 * rules are those of `catalog.rs` and `playback.rs` in the Windows player, but
 * the next random track is chosen ahead, so that it can be downloaded.
 * [tracks] must not be empty.
 */
internal class Queue(val tracks: List<Track>, start: Long?, private val random: Random = Random) {
    private var index = tracks.indexOfFirst { it.id == start }.coerceAtLeast(0)
    private var shuffled = randomIndex()

    val current: Track get() = tracks[index]

    /** The track after the current one when the user asks for it. */
    fun next(shuffle: Boolean): Track = tracks[nextIndex(shuffle)]

    /** The track after the end of the current one, or null to stop. */
    fun afterEnd(repeat: Repeat, shuffle: Boolean): Track? = when {
        repeat == Repeat.ONE -> current
        repeat == Repeat.OFF && !shuffle && index == tracks.lastIndex -> null
        else -> next(shuffle)
    }

    fun moveNext(shuffle: Boolean) = moveTo(nextIndex(shuffle))

    fun movePrevious() = moveTo((index - 1).mod(tracks.size))

    private fun moveTo(target: Int) {
        index = target
        shuffled = randomIndex()
    }

    private fun nextIndex(shuffle: Boolean) = if (shuffle) shuffled else (index + 1) % tracks.size

    /** Any track but the current one. */
    private fun randomIndex(): Int =
        if (tracks.size < 2) index else (index + 1 + random.nextInt(tracks.size - 1)) % tracks.size
}
