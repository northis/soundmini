package io.github.northis.soundmini.player

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Handler
import io.github.northis.soundmini.MainActivity
import io.github.northis.soundmini.R
import io.github.northis.soundmini.api.Track

/** What the lock screen, the notification and a headset show and send. */
internal class PlayerControls(private val context: Context, commands: MediaSession.Callback, handler: Handler) {
    private val session = MediaSession(context, "soundmini")

    init {
        val name = context.getString(R.string.playback_channel)
        val channel = NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW)
        channel.setShowBadge(false)
        context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        session.setCallback(commands, handler)
        wakeByMediaButton()
    }

    /** Show the state. [state] is a constant of [PlaybackState]. */
    fun show(track: Track?, state: Int, position: Int, duration: Int?, cover: Bitmap?) {
        val metadata = MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, title(track))
            .putString(MediaMetadata.METADATA_KEY_ARTIST, track?.artist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, track?.album)
            .putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, duration?.toLong() ?: -1)
            .build()
        val speed = if (state == PlaybackState.STATE_PLAYING) 1f else 0f
        val playback = PlaybackState.Builder()
            .setActions(ACTIONS)
            .setState(state, position.toLong(), speed)
            .build()
        session.setMetadata(metadata)
        session.setPlaybackState(playback)
        session.isActive = true
    }

    fun notification(track: Track?, wanted: Boolean): Notification {
        val toggle = if (wanted) {
            action(R.drawable.ic_pause, R.string.pause, PlaybackService.ACTION_TOGGLE)
        } else {
            action(R.drawable.ic_play, R.string.play, PlaybackService.ACTION_TOGGLE)
        }
        val open = Intent(context, MainActivity::class.java)
        val style = Notification.MediaStyle()
            .setMediaSession(session.sessionToken)
            .setShowActionsInCompactView(0, 1, 2)
        return Notification.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_clef)
            .setContentTitle(title(track))
            .setContentText(track?.artist)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(action(R.drawable.ic_previous, R.string.previous, PlaybackService.ACTION_PREVIOUS))
            .addAction(toggle)
            .addAction(action(R.drawable.ic_next, R.string.next, PlaybackService.ACTION_NEXT))
            .setStyle(style)
            .build()
    }

    fun release() = session.release()

    /** The system remembers the receiver and calls it when the session is gone. */
    private fun wakeByMediaButton() {
        val receiver = ComponentName(context, MediaButtonReceiver::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            session.setMediaButtonBroadcastReceiver(receiver)
        } else {
            val intent = Intent(Intent.ACTION_MEDIA_BUTTON).setComponent(receiver)
            // Mutable: the system adds the key to it.
            session.setMediaButtonReceiver(
                PendingIntent.getBroadcast(context, 0, intent, mutableFlag),
            )
        }
    }

    // Before API 31 every PendingIntent without FLAG_IMMUTABLE is mutable.
    private val mutableFlag = PendingIntent.FLAG_UPDATE_CURRENT

    private fun title(track: Track?) = track?.title ?: context.getString(R.string.loading)

    private fun action(icon: Int, title: Int, action: String): Notification.Action {
        val intent = Intent(context, PlaybackService::class.java).setAction(action)
        val pending = PendingIntent.getForegroundService(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        return Notification.Action.Builder(
            Icon.createWithResource(context, icon),
            context.getString(title),
            pending,
        ).build()
    }

    private companion object {
        const val CHANNEL = "playback"
        const val ACTIONS = PlaybackState.ACTION_PLAY or
            PlaybackState.ACTION_PAUSE or
            PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_STOP or
            PlaybackState.ACTION_SKIP_TO_NEXT or
            PlaybackState.ACTION_SKIP_TO_PREVIOUS or
            PlaybackState.ACTION_SEEK_TO
    }
}
