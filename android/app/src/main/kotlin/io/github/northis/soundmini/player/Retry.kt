package io.github.northis.soundmini.player

private val firstDelays = listOf(1_000L, 5_000L, 15_000L)
private const val LATER_DELAY = 30_000L
private const val GIVE_UP_AFTER = 10 * 60_000L

/**
 * Pause in ms before the next try after [failures] failed ones, or null when
 * the music was away for [silent] ms and it is time to stop.
 */
internal fun retryDelay(failures: Int, silent: Long): Long? =
    if (silent >= GIVE_UP_AFTER) null else firstDelays.getOrElse(failures - 1) { LATER_DELAY }
