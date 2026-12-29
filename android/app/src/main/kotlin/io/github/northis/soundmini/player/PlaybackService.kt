package io.github.northis.soundmini.player

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.media.MediaPlayer
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import io.github.northis.soundmini.App
import io.github.northis.soundmini.R
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.cover.Covers
import io.github.northis.soundmini.library.sorted
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.settings.Position
import io.github.northis.soundmini.settings.look
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.util.concurrent.Executors

/**
 * Plays a playlist with the screen off. The next track is downloaded while the
 * current one plays, so a short loss of the network is not heard.
 */
class PlaybackService : Service() {
    private val app get() = application as App
    private val main = Handler(Looper.getMainLooper())

    // Two threads: a track that the user waits for does not queue behind the next one.
    private val worker = Executors.newFixedThreadPool(2)

    private lateinit var controls: PlayerControls
    private lateinit var hold: AudioHold
    private lateinit var downloads: TrackDownloads

    private var playlist = 0L
    private var queue: Queue? = null
    private var player: MediaPlayer? = null

    /** The user wants music, even while a track is loading. */
    private var wanted = false
    private var pausedByFocus = false
    private var failures = 0

    /** Text resource of the reason why the music stopped. */
    private var error: Int? = null
    private var cover: Bitmap? = null
    private var silentSince = 0L

    /** Grows with each new track, so that late results are dropped. */
    private var request = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun attachBaseContext(base: Context) {
        val look = (base.applicationContext as App).settings.look()
        super.attachBaseContext(base.createConfigurationContext(look))
    }

    override fun onCreate() {
        super.onCreate()
        controls = PlayerControls(this, commands, main)
        hold = AudioHold(this, main, audioEvents)
        // The list shows what is on the disk.
        downloads = TrackDownloads(app, worker, main) { app.playback.value = app.playback.value }
        worker.execute { app.cache.deleteLeftovers() }
        EventLog.write("service: created")
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        goForeground()
        when (intent?.action) {
            PlaybackCommands.PLAY -> openPlaylist(
                intent.getLongExtra(PlaybackCommands.EXTRA_PLAYLIST, 0),
                intent.getLongExtra(PlaybackCommands.EXTRA_TRACK, -1).takeIf { it >= 0 },
            )
            PlaybackCommands.RESUME -> resumeLast()
            PlaybackCommands.TOGGLE -> if (wanted) pause("button") else resumeLast()
            PlaybackCommands.NEXT -> choose(1)
            PlaybackCommands.PREVIOUS -> choose(-1)
            PlaybackCommands.SEEK -> commands.onSeekTo(intent.getIntExtra(PlaybackCommands.EXTRA_POSITION, 0).toLong())
            PlaybackCommands.MODE -> if (player != null) prefetch()
            PlaybackCommands.LIST -> reorder()
        }
        // Nothing to do, for example a button of an old notification.
        if (queue == null && !wanted) stopSelf()
        // After a kill the system would start us without the user: silent on Android 17.
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        EventLog.write("service: the task was removed, wanted=$wanted")
        if (!wanted) stopSelf()
    }

    override fun onDestroy() {
        EventLog.write("service: destroyed, wanted=$wanted")
        savePosition()
        request++
        downloads.need(null)
        main.removeCallbacksAndMessages(null)
        worker.shutdownNow()
        releasePlayer()
        hold.close()
        controls.release()
        app.playback.value = app.playback.value?.copy(wanted = false, loading = false, active = false)
        super.onDestroy()
    }

    /** Go on, also after the process was restarted. */
    private fun resumeLast() {
        if (queue != null) {
            resume()
        } else {
            app.settings.playlist?.let { openPlaylist(it) }
        }
    }

    /** Play [track] of a playlist, or go on where it stopped, moved by [step] tracks. */
    private fun openPlaylist(id: Long, track: Long? = null, step: Int = 0) {
        savePosition()
        releasePlayer()
        queue = null
        playlist = id
        app.settings.playlist = id
        downloads.api = app.api()
        if (downloads.api != null && wantMusic()) loadTracks(track, step)
    }

    /** The screen saves the list before it starts the music. A headset can come without a list. */
    private fun loadTracks(track: Long?, step: Int) {
        val id = playlist
        val library = app.library(downloads.api ?: return)
        val current = ++request
        controls.show(null, PlaybackState.STATE_BUFFERING, 0, null, null)
        worker.execute {
            val result = runCatching { library.savedTracks(id) ?: library.tracks(id) }
            main.post {
                if (current != request) return@post
                result.onSuccess { opened(it, track, step) }
                    .onFailure { failed("playlist $id", it) { loadTracks(track, step) } }
            }
        }
    }

    private fun opened(tracks: List<Track>, track: Long?, step: Int) {
        EventLog.write("playlist $playlist: ${tracks.size} tracks")
        if (tracks.isEmpty()) {
            pause("empty playlist")
            return
        }
        val saved = if (track == null) app.settings.position(playlist) else null
        val opened = Queue(inOrder(tracks), track ?: saved?.track)
        queue = opened
        if (step != 0) skip(step) else start(saved?.takeIf { it.track == opened.current.id }?.ms ?: 0)
    }

    private fun inOrder(tracks: List<Track>) = sorted(tracks, app.settings.sortBy, app.settings.descending)

    /** The list got another order or other tracks. The current track goes on. */
    private fun reorder() {
        val id = playlist
        val library = app.library(downloads.api ?: return)
        worker.execute {
            val tracks = library.savedTracks(id) ?: return@execute
            main.post {
                val current = queue?.current?.id
                if (id != playlist || tracks.none { it.id == current }) return@post
                queue = Queue(inOrder(tracks), current)
                if (player != null) prefetch()
            }
        }
    }

    /** Play the current track from [position] ms, from the cache or after its download. */
    private fun start(position: Int = 0) {
        val track = queue?.current ?: return
        val current = ++request
        releasePlayer()
        downloads.need(track)
        loadCover(track)
        app.settings.savePosition(playlist, Position(track.id, position))
        publish()
        worker.execute {
            val result = runCatching { downloads.fetch(track) }
            main.post {
                if (current != request) return@post
                result.onSuccess { play(track, it, position) }
                    .onFailure { failed("track ${track.id}", it) { start(position) } }
            }
        }
    }

    private fun play(track: Track, file: File, position: Int) {
        val next = MediaPlayer()
        next.setAudioAttributes(hold.attributes)
        next.setOnCompletionListener { ended() }
        next.setOnErrorListener { _, what, extra ->
            releasePlayer()
            broken(track, "error $what/$extra")
            true
        }
        try {
            RandomAccessFile(file, "r").use { source ->
                val sound = mp3InWav(source) ?: 0
                next.setDataSource(source.fd, sound, source.length() - sound)
            }
            next.prepare()
        } catch (error: IOException) {
            next.release()
            broken(track, error.toString())
            return
        }
        player = next
        failures = 0
        silentSince = 0
        error = null
        EventLog.write("track ${track.id}: ready, ${next.duration / 1000} s")
        if (position > 0) next.seekTo(position)
        if (wanted) next.start()
        publish()
        prefetch()
    }

    private fun ended() {
        val queue = queue ?: return
        when (queue.afterEnd(app.settings.repeat, app.settings.shuffle)) {
            null -> {
                start()
                pause("end of the playlist")
            }
            queue.current -> start()
            else -> skip(1)
        }
    }

    /** The file does not play: skip it, but do not run through a list of such files. */
    private fun broken(track: Track, reason: String) {
        EventLog.write("track ${track.id}: does not play: $reason")
        val tracks = queue?.tracks?.size ?: 0
        if (++failures >= tracks.coerceAtMost(MAX_BROKEN)) stop("tracks do not play", R.string.track_broken) else skip(1)
    }

    /** Download the track that will play after the current one. */
    private fun prefetch() {
        val queue = queue ?: return
        val track = queue.afterEnd(app.settings.repeat, app.settings.shuffle) ?: queue.next(app.settings.shuffle)
        downloads.prefetch(queue.current, track)
    }

    private fun failed(what: String, error: Throwable, again: () -> Unit) {
        EventLog.write("$what: download failed: $error")
        val now = SystemClock.elapsedRealtime()
        if (silentSince == 0L) silentSince = now
        val delay = if (error is UnauthorizedException) null else retryDelay(++failures, now - silentSince)
        if (delay == null || !wanted) {
            val reason = if (error is UnauthorizedException) R.string.login_expired else R.string.track_failed
            stop("nothing to play", reason)
            return
        }
        val current = request
        main.postDelayed({ if (current == request && wanted) again() }, delay)
    }

    /** The user asks for another track: play it also after a pause. */
    private fun choose(step: Int) {
        if (queue == null) {
            app.settings.playlist?.let { openPlaylist(it, step = step) }
        } else if (wantMusic()) {
            skip(step)
        }
    }

    private fun skip(step: Int) {
        val queue = queue ?: return
        if (step > 0) queue.moveNext(app.settings.shuffle) else queue.movePrevious()
        start()
    }

    private fun resume() {
        if (!wantMusic()) return
        player?.start() ?: start(savedPosition())
        publish()
    }

    private fun savedPosition(): Int =
        app.settings.position(playlist)?.takeIf { it.track == queue?.current?.id }?.ms ?: 0

    private fun savePosition() {
        val track = queue?.current ?: return
        val player = player ?: return
        app.settings.savePosition(playlist, Position(track.id, player.currentPosition))
    }

    /** Take the audio focus and the wake lock. False when the focus is refused. */
    private fun wantMusic(): Boolean {
        if (!hold.take()) {
            pause("audio focus refused")
            return false
        }
        wanted = true
        pausedByFocus = false
        error = null
        silentSince = 0
        failures = 0
        main.removeCallbacks(stopIdle)
        main.removeCallbacks(tick)
        main.postDelayed(tick, TICK)
        return true
    }

    private fun stop(reason: String, text: Int) {
        error = text
        pause(reason)
    }

    private fun pause(reason: String) {
        EventLog.write("pause: $reason")
        wanted = false
        pausedByFocus = false
        player?.takeIf { it.isPlaying }?.pause()
        savePosition()
        publish()
        hold.sleep()
        main.removeCallbacks(tick)
        main.removeCallbacks(stopIdle)
        main.postDelayed(stopIdle, IDLE_STOP)
    }

    private val stopIdle = Runnable {
        EventLog.write("service: idle")
        stopSelf()
    }

    /** While music is wanted: remember the place, and try again to get the next track. */
    private val tick = object : Runnable {
        private var ticks = 0

        override fun run() {
            savePosition()
            if (++ticks % TICKS_IN_MINUTE == 0) {
                val power = getSystemService(PowerManager::class.java)
                EventLog.write(
                    "alive: playing=${player?.isPlaying}, screen=${power.isInteractive}, doze=${power.isDeviceIdleMode}",
                )
                if (player != null) prefetch()
                app.updater.checkIfDue()
            }
            main.postDelayed(this, TICK)
        }
    }

    private val audioEvents = object : AudioHold.Events {
        override fun onFocusLost(forGood: Boolean) {
            if (forGood) {
                pause("focus lost")
            } else if (wanted) {
                pause("focus lost for a while")
                pausedByFocus = true
            }
        }

        override fun onFocusBack() {
            if (pausedByFocus) resume()
        }

        override fun onHeadphonesUnplugged() {
            if (wanted) pause("headphones unplugged")
        }
    }
    private val commands = object : MediaSession.Callback() {
        override fun onPlay() = resumeLast()
        override fun onPause() = pause("media button")
        override fun onStop() = pause("stop")
        override fun onSkipToNext() = choose(1)
        override fun onSkipToPrevious() = choose(-1)
        override fun onSeekTo(pos: Long) {
            val track = queue?.current ?: return
            player?.seekTo(pos, MediaPlayer.SEEK_CLOSEST)
            app.settings.savePosition(playlist, Position(track.id, pos.toInt()))
            if (player == null && wanted) start(pos.toInt()) else publish(pos.toInt())
        }
    }

    private fun releasePlayer() {
        player?.release()
        player = null
    }

    private fun loadCover(track: Track) {
        cover = null
        track.coverUrl?.let { url ->
            app.covers.load(url, Covers.Size.FULL) {
                if (queue?.current?.id == track.id) {
                    cover = it
                    publish()
                }
            }
        }
    }

    /** Show the state in the system and on the screens. A seek is not over yet, so it gives its [position]. */
    private fun publish(position: Int = player?.currentPosition ?: savedPosition()) {
        val state = when {
            !wanted -> PlaybackState.STATE_PAUSED
            player == null -> PlaybackState.STATE_BUFFERING
            else -> PlaybackState.STATE_PLAYING
        }
        val track = queue?.current
        val duration = player?.duration ?: track?.durationMs
        controls.show(track, state, position, duration, cover)
        goForeground()
        app.playback.value = if (track == null) {
            app.playback.value?.copy(wanted = wanted, loading = false, error = error)
        } else {
            PlayerState(
                playlist = playlist,
                track = track,
                position = position,
                at = SystemClock.elapsedRealtime(),
                duration = duration ?: 0,
                wanted = wanted,
                loading = wanted && player == null,
                error = error,
                active = true,
            )
        }
    }

    private fun goForeground() = startForeground(
        NOTIFICATION,
        controls.notification(queue?.current, wanted),
        ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
    )

    private companion object {
        const val NOTIFICATION = 1
        const val TICK = 10_000L
        const val TICKS_IN_MINUTE = 6
        const val IDLE_STOP = 10 * 60_000L
        const val MAX_BROKEN = 5
    }
}
