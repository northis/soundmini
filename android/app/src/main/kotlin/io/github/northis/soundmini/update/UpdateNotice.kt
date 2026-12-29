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

/** Quiet notifications about versions. The launcher shows a dot on the icon for them. */
internal object UpdateNotice {
    private const val CHANNEL = "updates"
    private const val NOTIFICATION = 2

    /** Once for each version. */
    fun available(app: App, version: String) {
        val manager = app.getSystemService(NotificationManager::class.java)
        if (app.settings.noticedVersion == version || !manager.areNotificationsEnabled()) return
        app.settings.noticedVersion = version
        show(app, R.string.update_available, version, playOn = false)
    }

    fun updated(app: App, version: String, playOn: Boolean) =
        show(app, if (playOn) R.string.updated_play else R.string.updated, version, playOn)

    private fun show(app: App, text: Int, version: String, playOn: Boolean) {
        val context: Context = app.createConfigurationContext(app.settings.look())
        val manager = app.getSystemService(NotificationManager::class.java)
        val name = context.getString(R.string.updates)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW))
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val open = PendingIntent.getActivity(app, NOTIFICATION, MainActivity.intent(app, playOn), flags)
        val notification = Notification.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_clef)
            .setContentTitle(context.getString(R.string.app_name))
            .setContentText(context.getString(text, version))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        manager.notify(NOTIFICATION, notification)
    }
}
