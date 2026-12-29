package io.github.northis.soundmini.player

import android.annotation.SuppressLint
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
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
import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.cache.NotNeededException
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
    private val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
        .build()

    private lateinit var controls: PlayerControls
    private lateinit var wakeLock: PowerManager.WakeLock
    private lateinit var focus: AudioFocusRequest

    private var api: Api? = null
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

    /** The track to play and the one after it. Downloads of all others stop. */
    @Volatile
    private var needed = emptyList<Track>()
    private var prefetching = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun attachBaseContext(base: Context) {
        val look = (base.applicationContext as App).settings.look()
        super.attachBaseContext(base.createConfigurationContext(look))
    }

    override fun onCreate() {
        super.onCreate()
        controls = PlayerControls(this, commands, main)
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "soundmini:playback")
        wakeLock.setReferenceCounted(false)
        focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attributes)
            .setOnAudioFocusChangeListener(::focusChanged, main)
            .build()
        registerReceiver(headphonesUnplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        worker.execute { app.cache.deleteLeftovers() }
        EventLog.write("service: created")
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        goForeground()
        when (intent?.action) {
            ACTION_PLAY -> openPlaylist(
                intent.getLongExtra(EXTRA_PLAYLIST, 0),
                intent.getLongExtra(EXTRA_TRACK, -1).takeIf { it >= 0 },
            )
            ACTION_RESUME -> resumeLast()
            ACTION_TOGGLE -> if (wanted) pause("button") else resumeLast()
            ACTION_NEXT -> choose(1)
            ACTION_PREVIOUS -> choose(-1)
            ACTION_SEEK -> commands.onSeekTo(intent.getIntExtra(EXTRA_POSITION, 0).toLong())
            ACTION_MODE -> if (player != null) prefetch()
            ACTION_LIST -> reorder()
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
        needed = emptyList()
        main.removeCallbacksAndMessages(null)
        worker.shutdownNow()
        releasePlayer()
        unregisterReceiver(headphonesUnplugged)
        getSystemService(AudioManager::class.java).abandonAudioFocusRequest(focus)
        controls.release()
        wakeLock.release()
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
        api = app.api()
        if (api != null && wantMusic()) loadTracks(track, step)
    }

    /** The screen saves the list before it starts the music. A headset can come without a list. */
    private fun loadTracks(track: Long?, step: Int) {
        val id = playlist
        val library = app.library(api ?: return)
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
        val library = app.library(api ?: return)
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
        needed = listOf(track)
        loadCover(track)
        app.settings.savePosition(playlist, Position(track.id, position))
        publish()
        worker.execute {
            val result = runCatching { fetch(track) }
            main.post {
                if (current != request) return@post
                result.onSuccess { play(track, it, position) }
                    .onFailure { failed("track ${track.id}", it) { start(position) } }
            }
        }
    }

    private fun play(track: Track, file: File, position: Int) {
        val next = MediaPlayer()
        next.setAudioAttributes(attributes)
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
        val keep = listOf(queue.current, track)
        needed = keep
        if (prefetching) return
        prefetching = true
        worker.execute {
            val result = runCatching {
                val cached = app.cache.find(track) != null
                fetch(track)
                app.cache.trim(app.settings.cacheLimit, keep)
                if (!cached) EventLog.write("track ${track.id}: cached for later")
            }
            result.onFailure { EventLog.write("track ${track.id}: prefetch failed: $it") }
            main.post {
                prefetching = false
                // The list shows what is on the disk.
                app.playback.value = app.playback.value
                // The user chose another track or mode meanwhile.
                if (track !in needed && player != null) prefetch()
            }
        }
    }

    private fun fetch(track: Track): File {
        val api = api ?: throw IOException("no server")
        return app.cache.fetch(track) { file ->
            api.downloadAudio(track.audioUrl, file) { if (track !in needed) throw NotNeededException() }
        }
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
    // Released in pause() and onDestroy(): a playlist can be longer than any timeout.
    @SuppressLint("WakelockTimeout")
    private fun wantMusic(): Boolean {
        val answer = getSystemService(AudioManager::class.java).requestAudioFocus(focus)
        if (answer != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            pause("audio focus refused ($answer)")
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
        wakeLock.acquire()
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
        wakeLock.release()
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
            }
            main.postDelayed(this, TICK)
        }
    }

    private fun focusChanged(change: Int) {
        EventLog.write("audio focus: $change")
        when (change) {
            AudioManager.AUDIOFOCUS_GAIN -> if (pausedByFocus) resume()
            AudioManager.AUDIOFOCUS_LOSS -> pause("focus lost")
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> if (wanted) {
                pause("focus lost for a while")
                pausedByFocus = true
            }
            // Nothing to do for AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK: the system lowers the volume.
        }
    }

    private val headphonesUnplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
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
            val player = player
            if (player != null) {
                player.seekTo(pos, MediaPlayer.SEEK_CLOSEST)
            }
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

    companion object {
        internal const val ACTION_TOGGLE = "toggle"
        internal const val ACTION_NEXT = "next"
        internal const val ACTION_PREVIOUS = "previous"
        private const val ACTION_PLAY = "play"
        private const val ACTION_RESUME = "resume"
        private const val ACTION_MODE = "mode"
        private const val ACTION_LIST = "list"
        private const val ACTION_SEEK = "seek"
        private const val EXTRA_PLAYLIST = "playlist"
        private const val EXTRA_TRACK = "track"
        private const val EXTRA_POSITION = "position"
        private const val NOTIFICATION = 1
        private const val TICK = 10_000L
        private const val TICKS_IN_MINUTE = 6
        private const val IDLE_STOP = 10 * 60_000L
        private const val MAX_BROKEN = 5

        // Use these from a visible activity only: the system refuses a start from the background.

        fun play(context: Context, playlist: Long, track: Long): Intent = intent(context, ACTION_PLAY)
            .putExtra(EXTRA_PLAYLIST, playlist)
            .putExtra(EXTRA_TRACK, track)

        /** Goes on with the last playlist. */
        fun resume(context: Context): Intent = intent(context, ACTION_RESUME)

        fun toggle(context: Context): Intent = intent(context, ACTION_TOGGLE)

        fun next(context: Context): Intent = intent(context, ACTION_NEXT)

        fun previous(context: Context): Intent = intent(context, ACTION_PREVIOUS)

        // Send the rest only to an active service, see PlayerState.active.

        fun seek(context: Context, position: Int): Intent = intent(context, ACTION_SEEK)
            .putExtra(EXTRA_POSITION, position)

        /** Shuffle or repeat changed: another track can be the next one. */
        fun modeChanged(context: Context): Intent = intent(context, ACTION_MODE)

        /** The saved list or its order changed. */
        fun listChanged(context: Context): Intent = intent(context, ACTION_LIST)
        private fun intent(context: Context, action: String) =
            Intent(context, PlaybackService::class.java).setAction(action)
    }
}
