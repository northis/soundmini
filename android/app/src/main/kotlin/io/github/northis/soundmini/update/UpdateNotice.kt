package io.github.northis.soundmini.update

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import io.github.northis.soundmini.App
import io.github.northis.soundmini.MainActivity
import io.github.northis.soundmini.R
import io.github.northis.soundmini.settings.look

/** Quiet notifications about versions. The launcher shows a dot on the icon only for an available one. */
internal object UpdateNotice {
    private const val AVAILABLE = 2
    private const val UPDATED = 3

    /** Once for each version. */
    fun available(app: App, version: String) {
        val manager = app.getSystemService(NotificationManager::class.java)
        if (app.settings.noticedVersion == version || !manager.areNotificationsEnabled()) return
        app.settings.noticedVersion = version
        show(app, AVAILABLE, R.string.update_available, version, playOn = false)
    }

    fun updated(app: App, version: String, playOn: Boolean) {
        app.getSystemService(NotificationManager::class.java).cancel(AVAILABLE)
        show(app, UPDATED, if (playOn) R.string.updated_play else R.string.updated, version, playOn)
    }

    /** The user opened the new version: there is nothing more to say about it. */
    fun opened(app: App) = app.getSystemService(NotificationManager::class.java).cancel(UPDATED)

    private fun show(app: App, id: Int, text: Int, version: String, playOn: Boolean) {
        val context: Context = app.createConfigurationContext(app.settings.look())
        val manager = app.getSystemService(NotificationManager::class.java)
        // The dot belongs to a channel, and the app cannot change it later.
        val hasDot = id == AVAILABLE
        val name = context.getString(if (hasDot) R.string.updates else R.string.updated_channel)
        val channel = NotificationChannel(if (hasDot) "updates" else "updated", name, NotificationManager.IMPORTANCE_LOW)
        channel.setShowBadge(hasDot)
        manager.createNotificationChannel(channel)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val open = PendingIntent.getActivity(app, id, MainActivity.intent(app, playOn), flags)
        val notification = Notification.Builder(context, channel.id)
            .setSmallIcon(R.drawable.ic_clef)
            .setContentTitle(context.getString(R.string.app_name))
            .setContentText(context.getString(text, version))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        manager.notify(id, notification)
    }
}
