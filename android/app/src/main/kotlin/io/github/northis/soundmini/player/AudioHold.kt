package io.github.northis.soundmini.player

import android.annotation.SuppressLint
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.PowerManager
import io.github.northis.soundmini.log.EventLog

/** The audio focus and the wake lock while music is wanted, and the news from the headphones. */
internal class AudioHold(private val context: Context, handler: Handler, private val events: Events) {
    interface Events {
        /** Another app plays now. After a short sound, such as a call, [onFocusBack] comes. */
        fun onFocusLost(forGood: Boolean)

        fun onFocusBack()

        fun onHeadphonesUnplugged()
    }

    val attributes: AudioAttributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
        .build()
    private val audio = context.getSystemService(AudioManager::class.java)
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(attributes)
        .setOnAudioFocusChangeListener(::focusChanged, handler)
        .build()
    private val wakeLock = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "soundmini:playback")
        .apply { setReferenceCounted(false) }

    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = events.onHeadphonesUnplugged()
    }

    init {
        context.registerReceiver(unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
    }

    /** False when the system refuses the focus. */
    // Released in sleep() and close(): a playlist can be longer than any timeout.
    @SuppressLint("WakelockTimeout")
    fun take(): Boolean {
        val answer = audio.requestAudioFocus(focus)
        if (answer != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            EventLog.write("audio focus: refused ($answer)")
            return false
        }
        wakeLock.acquire()
        return true
    }

    /** Let the processor sleep. The focus stays: it can come back after a call. */
    fun sleep() = wakeLock.release()

    fun close() {
        context.unregisterReceiver(unplugged)
        audio.abandonAudioFocusRequest(focus)
        wakeLock.release()
    }

    private fun focusChanged(change: Int) {
        EventLog.write("audio focus: $change")
        when (change) {
            AudioManager.AUDIOFOCUS_GAIN -> events.onFocusBack()
            AudioManager.AUDIOFOCUS_LOSS -> events.onFocusLost(forGood = true)
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> events.onFocusLost(forGood = false)
            // Nothing to do for AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK: the system lowers the volume.
        }
    }
}
