package io.github.northis.soundmini.player

import android.content.Context
import android.content.Intent

/**
 * What the screens and the notification can ask of [PlaybackService]. Start it
 * from a visible activity only: the system refuses a start from the background.
 */
object PlaybackCommands {
    internal const val PLAY = "play"
    internal const val RESUME = "resume"
    internal const val TOGGLE = "toggle"
    internal const val NEXT = "next"
    internal const val PREVIOUS = "previous"
    internal const val SEEK = "seek"
    internal const val MODE = "mode"
    internal const val LIST = "list"
    internal const val EXTRA_PLAYLIST = "playlist"
    internal const val EXTRA_TRACK = "track"
    internal const val EXTRA_POSITION = "position"

    fun play(context: Context, playlist: Long, track: Long): Intent = intent(context, PLAY)
        .putExtra(EXTRA_PLAYLIST, playlist)
        .putExtra(EXTRA_TRACK, track)

    /** Goes on with the last playlist. */
    fun resume(context: Context): Intent = intent(context, RESUME)

    fun toggle(context: Context): Intent = intent(context, TOGGLE)

    fun next(context: Context): Intent = intent(context, NEXT)

    fun previous(context: Context): Intent = intent(context, PREVIOUS)

    // Send the rest only to an active service, see PlayerState.active.

    fun seek(context: Context, position: Int): Intent = intent(context, SEEK).putExtra(EXTRA_POSITION, position)

    /** Shuffle or repeat changed: another track can be the next one. */
    fun modeChanged(context: Context): Intent = intent(context, MODE)

    /** The saved list or its order changed. */
    fun listChanged(context: Context): Intent = intent(context, LIST)

    internal fun intent(context: Context, action: String): Intent =
        Intent(context, PlaybackService::class.java).setAction(action)
}
