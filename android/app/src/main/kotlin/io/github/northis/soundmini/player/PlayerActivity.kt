package io.github.northis.soundmini.player

import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.view.View
import android.widget.ImageButton
import android.widget.SeekBar
import android.widget.TextView
import io.github.northis.soundmini.R
import io.github.northis.soundmini.Screen
import io.github.northis.soundmini.cover.Covers
import io.github.northis.soundmini.settings.Position

/** The current track with a large cover and all controls. */
class PlayerActivity : Screen() {
    private lateinit var seek: SeekBar
    private lateinit var position: TextView
    private lateinit var shuffle: ImageButton
    private lateinit var repeat: ImageButton
    private var state: PlayerState? = null
    private var dragged = false

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        setContentView(R.layout.activity_player)
        seek = findViewById(R.id.seek)
        position = findViewById(R.id.position)
        shuffle = findViewById(R.id.shuffle)
        repeat = findViewById(R.id.repeat)
        findViewById<View>(R.id.close).setOnClickListener { finish() }
        findViewById<View>(R.id.play).setOnClickListener { send(PlaybackCommands.toggle(this)) }
        findViewById<View>(R.id.next).setOnClickListener { send(PlaybackCommands.next(this)) }
        findViewById<View>(R.id.previous).setOnClickListener { send(PlaybackCommands.previous(this)) }
        shuffle.setOnClickListener {
            app.settings.shuffle = !app.settings.shuffle
            modeChanged()
        }
        repeat.setOnClickListener {
            app.settings.repeat = Repeat.entries[(app.settings.repeat.ordinal + 1) % Repeat.entries.size]
            modeChanged()
        }
        seek.setOnSeekBarChangeListener(dragging)
        showModes()
    }

    override fun onStart() {
        super.onStart()
        app.playback.observe(show)
    }

    override fun onStop() {
        app.playback.remove(show)
        seek.removeCallbacks(tick)
        super.onStop()
    }

    private val show: (PlayerState?) -> Unit = { state ->
        this.state = state
        if (state == null) finish() else show(state)
    }

    private fun show(state: PlayerState) {
        val track = state.track
        findViewById<TextView>(R.id.title).text = track.title
        findViewById<TextView>(R.id.details)
            .showDetails(state, listOfNotNull(track.artist, track.album, track.year).joinToString(" · "))
        val bitrate = track.bitrate?.let { getString(R.string.bitrate, it) }
        findViewById<TextView>(R.id.format).text = listOfNotNull(track.format, bitrate).joinToString(" · ")
        findViewById<TextView>(R.id.duration).text = clock(state.duration)
        findViewById<ImageButton>(R.id.play).showPlay(state.wanted)
        app.covers.show(findViewById(R.id.cover), track.coverUrl, Covers.Size.FULL)
        seek.max = maxOf(state.duration, 1)
        tick.run()
    }

    private val tick = object : Runnable {
        override fun run() {
            seek.removeCallbacks(this)
            val state = state ?: return
            if (!dragged) seek.progress = state.positionAt(SystemClock.elapsedRealtime())
            val loading = seek.showLoaded(app.cache.loaded(state.track))
            if (state.wanted || loading) seek.postDelayed(this, TICK)
        }
    }

    private val dragging = object : SeekBar.OnSeekBarChangeListener {
        override fun onStartTrackingTouch(bar: SeekBar) {
            dragged = true
        }

        override fun onProgressChanged(bar: SeekBar, progress: Int, fromUser: Boolean) {
            position.text = clock(progress)
            // Keys and TalkBack move it without a touch.
            if (fromUser && !dragged) seekTo(progress)
        }

        override fun onStopTrackingTouch(bar: SeekBar) {
            dragged = false
            seekTo(bar.progress)
        }
    }

    private fun seekTo(ms: Int) {
        val state = state ?: return
        if (state.active) {
            send(PlaybackCommands.seek(this, ms))
        } else {
            // Play will start from here.
            app.settings.savePosition(state.playlist, Position(state.track.id, ms))
            app.playback.value = state.copy(position = ms)
        }
    }

    private fun modeChanged() {
        showModes()
        if (state?.active == true) send(PlaybackCommands.modeChanged(this))
    }

    private fun showModes() {
        val shuffled = app.settings.shuffle
        shuffle.show(R.drawable.ic_shuffle, shuffled, if (shuffled) R.string.shuffle_on else R.string.shuffle_off)
        when (app.settings.repeat) {
            Repeat.OFF -> repeat.show(R.drawable.ic_repeat, false, R.string.repeat_off)
            Repeat.ALL -> repeat.show(R.drawable.ic_repeat, true, R.string.repeat_all)
            Repeat.ONE -> repeat.show(R.drawable.ic_repeat_one, true, R.string.repeat_one)
        }
    }

    private fun ImageButton.show(icon: Int, on: Boolean, text: Int) {
        setImageResource(icon)
        setColorFilter(getColor(if (on) R.color.accent else R.color.muted))
        contentDescription = getString(text)
    }

    private fun send(command: Intent) {
        startForegroundService(command)
    }
}
