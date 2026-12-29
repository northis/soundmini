package io.github.northis.soundmini.library

import android.content.res.Resources
import android.view.View
import android.widget.ProgressBar
import android.widget.TextView
import io.github.northis.soundmini.R
import io.github.northis.soundmini.api.SyncJob

/** The line over the list: a running sync, or a list from the disk. */
internal class Banner(private val view: View, onClose: () -> Unit) {
    private val text = view.findViewById<TextView>(R.id.banner_text)
    private val progress = view.findViewById<ProgressBar>(R.id.banner_progress)

    init {
        view.findViewById<View>(R.id.banner_close).setOnClickListener { onClose() }
    }

    fun hide() {
        view.visibility = View.GONE
    }

    fun show(message: Int) = show(view.resources.getString(message))

    fun show(job: SyncJob) {
        show(describe(job, view.resources))
        progress.visibility = if (job.error == null) View.VISIBLE else View.GONE
        progress.isIndeterminate = job.running && job.total == 0
        progress.max = maxOf(job.total, 1)
        progress.progress = if (job.running) job.completed else progress.max
    }

    private fun show(message: String) {
        view.visibility = View.VISIBLE
        progress.visibility = View.GONE
        text.text = message
    }

    private fun describe(job: SyncJob, texts: Resources): String = when {
        job.error != null -> texts.getString(R.string.sync_failed, job.error)
        job.running && job.track.isEmpty() -> texts.getString(R.string.sync_running)
        job.running -> texts.getString(R.string.sync_progress, job.completed, job.total, job.track)
        job.limitReached -> texts.getString(R.string.sync_limit, job.added)
        else -> texts.getString(R.string.sync_done, job.added)
    }
}
