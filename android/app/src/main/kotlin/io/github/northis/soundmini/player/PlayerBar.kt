package io.github.northis.soundmini.player

import android.content.Intent
import android.os.SystemClock
import android.view.View
import android.widget.ImageButton
import android.widget.ProgressBar
import android.widget.TextView
import io.github.northis.soundmini.App
import io.github.northis.soundmini.R
import io.github.northis.soundmini.cover.Covers

/** The bar under the track list. A press on it opens the player screen. */
internal class PlayerBar(private val view: View, private val app: App) {
    private val title = view.findViewById<TextView>(R.id.bar_title)
    private val details = view.findViewById<TextView>(R.id.bar_details)
    private val play = view.findViewById<ImageButton>(R.id.bar_play)
    private val progress = view.findViewById<ProgressBar>(R.id.bar_progress)
    private var state: PlayerState? = null

    init {
        val context = view.context
        view.setOnClickListener { context.startActivity(Intent(context, PlayerActivity::class.java)) }
        play.setOnClickListener { context.startForegroundService(PlaybackCommands.toggle(context)) }
        view.findViewById<View>(R.id.bar_next)
            .setOnClickListener { context.startForegroundService(PlaybackCommands.next(context)) }
        view.findViewById<View>(R.id.bar_previous)
            .setOnClickListener { context.startForegroundService(PlaybackCommands.previous(context)) }
    }

    fun show(state: PlayerState?) {
        this.state = state
        view.visibility = if (state == null) View.GONE else View.VISIBLE
        if (state == null) return
        title.text = state.track.title
        details.showDetails(state, state.track.artist)
        play.showPlay(state.wanted)
        app.covers.show(view.findViewById(R.id.bar_cover), state.track.coverUrl, Covers.Size.THUMB)
        progress.max = maxOf(state.duration, 1)
        tick.run()
    }

    /** The disk was read after [show]. */
    fun refresh() {
        state?.let { progress.showLoaded(app.cache.loaded(it.track)) }
    }

    fun stop() {
        view.removeCallbacks(tick)
    }

    private val tick = object : Runnable {
        override fun run() {
            view.removeCallbacks(this)
            val state = state ?: return
            progress.progress = state.positionAt(SystemClock.elapsedRealtime())
            val loading = progress.showLoaded(app.cache.loaded(state.track))
            if (state.wanted || loading) view.postDelayed(this, TICK)
        }
    }
}

internal const val TICK = 500L

/** Mark the loaded [part] (0..1) of the track. True while it can still grow. */
internal fun ProgressBar.showLoaded(part: Float?): Boolean {
    secondaryProgress = (max * (part ?: 0f)).toInt()
    return part != null && part < 1f
}

internal fun ImageButton.showPlay(wanted: Boolean) {
    setImageResource(if (wanted) R.drawable.ic_pause else R.drawable.ic_play)
    contentDescription = context.getString(if (wanted) R.string.pause else R.string.play)
}

/** The [usual] line, or what is wrong with the track. */
internal fun TextView.showDetails(state: PlayerState, usual: String) {
    text = when {
        state.error != null -> context.getString(state.error)
        state.loading -> context.getString(R.string.loading_track)
        else -> usual
    }
    setTextColor(context.getColor(if (state.error != null) R.color.danger else R.color.muted))
}
