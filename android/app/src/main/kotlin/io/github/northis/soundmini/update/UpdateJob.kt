package io.github.northis.soundmini.update

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import io.github.northis.soundmini.App
import java.util.concurrent.TimeUnit

/** Looks for a new version while the app is closed. The system chooses the time. */
class UpdateJob : JobService() {
    override fun onStartJob(job: JobParameters): Boolean {
        (application as App).updater.check { jobFinished(job, false) }
        return true
    }

    /** Try again next time. */
    override fun onStopJob(job: JobParameters) = false

    companion object {
        private const val ID = 1

        fun schedule(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            if (!Updater.isEnabled || scheduler.getPendingJob(ID) != null) return
            val job = JobInfo.Builder(ID, ComponentName(context, UpdateJob::class.java))
                .setPeriodic(TimeUnit.HOURS.toMillis(12))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setPersisted(true)
                .build()
            scheduler.schedule(job)
        }
    }
}
