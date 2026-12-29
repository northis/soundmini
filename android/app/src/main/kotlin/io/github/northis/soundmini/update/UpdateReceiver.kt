package io.github.northis.soundmini.update

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import io.github.northis.soundmini.App
import io.github.northis.soundmini.BuildConfig
import io.github.northis.soundmini.R
import io.github.northis.soundmini.log.EventLog

/** Answers of the system installer, and the first start of a new version. */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as App
        when (intent.action) {
            INSTALLER -> installerAnswered(app, intent)
            Intent.ACTION_MY_PACKAGE_REPLACED -> {
                EventLog.write("update: ${BuildConfig.VERSION_NAME} is installed")
                if (Updater.isEnabled) {
                    UpdateNotice.updated(app, BuildConfig.VERSION_NAME, app.settings.playedBeforeUpdate)
                }
                app.settings.playedBeforeUpdate = false
            }
        }
    }

    private fun installerAnswered(app: App, intent: Intent) {
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        // The typed variant is new in API 33.
        @Suppress("DEPRECATION")
        val question = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
        when {
            status == PackageInstaller.STATUS_PENDING_USER_ACTION && question != null -> app.updater.ask(question)
            status == PackageInstaller.STATUS_SUCCESS -> app.updater.finished(null)
            status == PackageInstaller.STATUS_FAILURE_ABORTED -> {
                EventLog.write("update: the user refused it")
                app.updater.finished(null)
            }
            else -> {
                val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
                EventLog.write("update: cannot install: $status $message")
                app.updater.finished(R.string.update_install_failed)
            }
        }
    }

    internal companion object {
        const val INSTALLER = "installer"
    }
}
