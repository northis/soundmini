package io.github.northis.soundmini.player

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.view.KeyEvent
import io.github.northis.soundmini.log.EventLog

/** Starts the music from a headset after the service ended. Until then the session takes the buttons. */
class MediaButtonReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MEDIA_BUTTON) return
        // The typed variant is new in API 33.
        @Suppress("DEPRECATION")
        val key = intent.getParcelableExtra<KeyEvent>(Intent.EXTRA_KEY_EVENT) ?: return
        if (key.action != KeyEvent.ACTION_DOWN || key.keyCode !in playKeys) return
        try {
            context.startForegroundService(PlaybackCommands.resume(context))
        } catch (error: IllegalStateException) {
            EventLog.write("media button: the system refused the service: $error")
        }
    }

    private companion object {
        val playKeys = setOf(
            KeyEvent.KEYCODE_MEDIA_PLAY,
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
            KeyEvent.KEYCODE_HEADSETHOOK,
        )
    }
}
