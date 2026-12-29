package io.github.northis.soundmini.player

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.MediaPlayer
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import io.github.northis.soundmini.App
import io.github.northis.soundmini.MainActivity
import io.github.northis.soundmini.R
import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.ServerAddress
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.log.EventLog
import java.io.File
import java.io.IOException
import java.util.concurrent.Executors

/**
 * Plays a playlist with the screen off. The next track is downloaded while the
 * current one plays, so a short loss of the network is not heard.
 */
class PlaybackService : Service() {
    private val main = Handler(Looper.getMainLooper())

    // Two threads: a track that the user waits for does not queue behind the next one.
    private val worker = Executors.newFixedThreadPool(2)
    private val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
        .build()

    private lateinit var session: MediaSession
    private lateinit var wakeLock: PowerManager.WakeLock
    private lateinit var focus: AudioFocusRequest
    private lateinit var api: Api

    private var tracks = emptyList<Track>()
    private var index = 0
    private var player: MediaPlayer? = null

    /** The user wants music, even while a track is loading. */
    private var wanted = false
    private var pausedByFocus = false
    private var failures = 0
    private var silentSince = 0L

    /** Grows with each new track, so that late results are dropped. */
    private var request = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val name = getString(R.string.playback_channel)
        val channel = NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW)
        channel.setShowBadge(false)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "soundmini:playback")
        wakeLock.setReferenceCounted(false)
        focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attributes)
            .setOnAudioFocusChangeListener(::focusChanged, main)
            .build()
        session = MediaSession(this, "soundmini")
        session.setCallback(controls, main)
        registerReceiver(headphonesUnplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        EventLog.write("service: created")
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        goForeground()
        val action = intent?.action
        when {
            action == ACTION_PLAY -> openPlaylist(intent.getLongExtra(EXTRA_PLAYLIST, 0))
            tracks.isEmpty() -> stopSelf()
            action == ACTION_TOGGLE -> if (wanted) pause("button") else resume()
            action == ACTION_NEXT -> skip(1)
            action == ACTION_PREVIOUS -> skip(-1)
        }
        // After a kill the system would start us without the user: silent on Android 17.
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        EventLog.write("service: the task was removed, wanted=$wanted")
        if (!wanted) stopSelf()
    }

    override fun onDestroy() {
        EventLog.write("service: destroyed, wanted=$wanted")
        request++
        main.removeCallbacksAndMessages(null)
        worker.shutdownNow()
        releasePlayer()
        unregisterReceiver(headphonesUnplugged)
        getSystemService(AudioManager::class.java).abandonAudioFocusRequest(focus)
        session.release()
        wakeLock.release()
        super.onDestroy()
    }

    private fun openPlaylist(id: Long) {
        val app = application as App
        val baseUrl = ServerAddress.baseUrl(app.settings.getString(MainActivity.ADDRESS, "").orEmpty())
        if (baseUrl == null) {
            stopSelf()
            return
        }
        api = Api(baseUrl, app.tokens.load())
        tracks = emptyList()
        index = 0
        releasePlayer()
        if (wantMusic()) loadTracks(id)
    }

    private fun loadTracks(playlistId: Long) {
        val current = ++request
        worker.execute {
            val result = runCatching { api.tracks(playlistId) }
            main.post {
                if (current != request) return@post
                result.onSuccess {
                    EventLog.write("playlist $playlistId: ${it.size} tracks")
                    tracks = it
                    if (it.isEmpty()) pause("empty playlist") else start(0)
                }.onFailure { failed("playlist $playlistId", it) { loadTracks(playlistId) } }
            }
        }
    }

    /** Play the track at [row], from the cache or after its download. */
    private fun start(row: Int) {
        index = row
        val track = tracks[row]
        val current = ++request
        releasePlayer()
        publish()
        worker.execute {
            val result = runCatching { fetch(track) }
            main.post {
                if (current != request) return@post
                result.onSuccess { play(track, it) }
                    .onFailure { failed("track ${track.id}", it) { start(row) } }
            }
        }
    }

    private fun play(track: Track, file: File) {
        val next = MediaPlayer()
        next.setAudioAttributes(attributes)
        next.setOnCompletionListener { skip(1) }
        next.setOnErrorListener { _, what, extra ->
            broken(track, "error $what/$extra")
            true
        }
        try {
            next.setDataSource(file.path)
            next.prepare()
        } catch (error: IOException) {
            next.release()
            broken(track, error.toString())
            return
        }
        player = next
        failures = 0
        silentSince = 0
        EventLog.write("track ${track.id}: ready, ${next.duration / 1000} s")
        if (wanted) next.start()
        publish()
        prefetch()
    }

    /** The file does not play: skip it, but do not run through a list of such files. */
    private fun broken(track: Track, reason: String) {
        EventLog.write("track ${track.id}: does not play: $reason")
        if (++failures >= tracks.size.coerceAtMost(MAX_BROKEN)) pause("tracks do not play") else skip(1)
    }

    private fun prefetch() {
        val track = tracks[(index + 1) % tracks.size]
        worker.execute {
            runCatching { fetch(track) }
                .onSuccess { EventLog.write("track ${track.id}: cached for later") }
                .onFailure { EventLog.write("track ${track.id}: prefetch failed: $it") }
        }
    }

    // shortcut: no size limit, only the system clears cacheDir; stage 2 adds the limit.
    private fun fetch(track: Track): File {
        val name = track.audioUrl.replace(Regex("[^A-Za-z0-9]"), "_").trim('_')
        val file = cacheDir.resolve("audio").resolve("$name.audio")
        if (!file.isFile) api.downloadAudio(track.audioUrl, file)
        return file
    }

    private fun failed(what: String, error: Throwable, again: () -> Unit) {
        EventLog.write("$what: download failed: $error")
        val now = SystemClock.elapsedRealtime()
        if (silentSince == 0L) silentSince = now
        val delay = if (error is UnauthorizedException) null else retryDelay(++failures, now - silentSince)
        if (delay == null || !wanted) {
            pause("nothing to play")
            return
        }
        val current = request
        main.postDelayed({ if (current == request && wanted) again() }, delay)
    }

    private fun skip(step: Int) {
        if (tracks.isNotEmpty()) start((index + step).mod(tracks.size))
    }

    private fun resume() {
        if (tracks.isEmpty() || !wantMusic()) return
        val ready = player
        if (ready == null) start(index) else ready.start()
        publish()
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
        silentSince = 0
        failures = 0
        main.removeCallbacks(stopIdle)
        main.removeCallbacks(heartbeat)
        main.postDelayed(heartbeat, HEARTBEAT)
        wakeLock.acquire()
        return true
    }

    private fun pause(reason: String) {
        EventLog.write("pause: $reason")
        wanted = false
        pausedByFocus = false
        player?.takeIf { it.isPlaying }?.pause()
        publish()
        wakeLock.release()
        main.removeCallbacks(heartbeat)
        main.removeCallbacks(stopIdle)
        main.postDelayed(stopIdle, IDLE_STOP)
    }

    private val stopIdle = Runnable {
        EventLog.write("service: idle")
        stopSelf()
    }

    private val heartbeat = object : Runnable {
        override fun run() {
            val power = getSystemService(PowerManager::class.java)
            EventLog.write(
                "alive: playing=${player?.isPlaying}, position=${position() / 1000} s, " +
                    "screen=${power.isInteractive}, doze=${power.isDeviceIdleMode}, saver=${power.isPowerSaveMode}",
            )
            main.postDelayed(this, HEARTBEAT)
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

    private val controls = object : MediaSession.Callback() {
        override fun onPlay() = resume()
        override fun onPause() = pause("media button")
        override fun onStop() = pause("stop")
        override fun onSkipToNext() = skip(1)
        override fun onSkipToPrevious() = skip(-1)
        override fun onSeekTo(pos: Long) {
            player?.seekTo(pos, MediaPlayer.SEEK_CLOSEST)
            publish()
        }
    }

    private fun position(): Int = player?.currentPosition ?: 0

    private fun releasePlayer() {
        player?.release()
        player = null
    }

    /** Show the state on the lock screen, in the notification and on a headset. */
    private fun publish() {
        val track = tracks.getOrNull(index)
        val state = when {
            !wanted -> PlaybackState.STATE_PAUSED
            player == null -> PlaybackState.STATE_BUFFERING
            else -> PlaybackState.STATE_PLAYING
        }
        val metadata = MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, track?.title ?: getString(R.string.loading))
            .putString(MediaMetadata.METADATA_KEY_ARTIST, track?.artist)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, player?.duration?.toLong() ?: -1)
            .build()
        val speed = if (state == PlaybackState.STATE_PLAYING) 1f else 0f
        val playback = PlaybackState.Builder()
            .setActions(SESSION_ACTIONS)
            .setState(state, position().toLong(), speed)
            .build()
        session.setMetadata(metadata)
        session.setPlaybackState(playback)
        session.isActive = true
        goForeground()
    }

    private fun goForeground() =
        startForeground(NOTIFICATION, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)

    private fun notification(): Notification {
        val track = tracks.getOrNull(index)
        val toggle = if (wanted) {
            action(android.R.drawable.ic_media_pause, R.string.pause, ACTION_TOGGLE)
        } else {
            action(android.R.drawable.ic_media_play, R.string.play, ACTION_TOGGLE)
        }
        val open = Intent(this, MainActivity::class.java)
        val style = Notification.MediaStyle()
            .setMediaSession(session.sessionToken)
            .setShowActionsInCompactView(0, 1, 2)
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_clef)
            .setContentTitle(track?.title ?: getString(R.string.loading))
            .setContentText(track?.artist)
            .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE))
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(action(android.R.drawable.ic_media_previous, R.string.previous, ACTION_PREVIOUS))
            .addAction(toggle)
            .addAction(action(android.R.drawable.ic_media_next, R.string.next, ACTION_NEXT))
            .setStyle(style)
            .build()
    }

    private fun action(icon: Int, title: Int, action: String): Notification.Action {
        val intent = Intent(this, PlaybackService::class.java).setAction(action)
        val pending = PendingIntent.getForegroundService(this, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        return Notification.Action.Builder(Icon.createWithResource(this, icon), getString(title), pending).build()
    }

    companion object {
        private const val CHANNEL = "playback"
        private const val NOTIFICATION = 1
        private const val HEARTBEAT = 60_000L
        private const val IDLE_STOP = 10 * 60_000L
        private const val MAX_BROKEN = 5
        private const val EXTRA_PLAYLIST = "playlist"
        private const val ACTION_PLAY = "play"
        private const val ACTION_TOGGLE = "toggle"
        private const val ACTION_NEXT = "next"
        private const val ACTION_PREVIOUS = "previous"
        private const val SESSION_ACTIONS = PlaybackState.ACTION_PLAY or
            PlaybackState.ACTION_PAUSE or
            PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_STOP or
            PlaybackState.ACTION_SKIP_TO_NEXT or
            PlaybackState.ACTION_SKIP_TO_PREVIOUS or
            PlaybackState.ACTION_SEEK_TO

        /** Starts the service with a playlist. Use it from a visible activity only. */
        fun play(context: Context, playlistId: Long): Intent = Intent(context, PlaybackService::class.java)
            .setAction(ACTION_PLAY)
            .putExtra(EXTRA_PLAYLIST, playlistId)
    }
}
