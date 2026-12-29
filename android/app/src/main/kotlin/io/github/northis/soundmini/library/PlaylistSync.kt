package io.github.northis.soundmini.library

import android.os.Handler
import android.os.Looper
import io.github.northis.soundmini.Observed
import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.SyncJob
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.log.EventLog
import java.io.IOException
import java.util.concurrent.Executors

data class SyncState(val playlist: Long, val job: SyncJob, val unauthorized: Boolean = false)

/** Starts a sync on the server and follows it, also while no screen is open. */
class PlaylistSync {
    /** The running or the last sync. Null: there is nothing to show. */
    val state = Observed<SyncState?>(null)
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()

    fun start(api: Api, playlist: Long) {
        if (state.value?.job?.running == true) return
        EventLog.write("sync: started for playlist $playlist")
        state.value = SyncState(playlist, SyncJob(running = true))
        worker.execute {
            var next = step(playlist) { api.startSync(playlist) }
            while (next.job.running) {
                show(next)
                Thread.sleep(POLL)
                next = step(playlist) { api.syncStatus(playlist) }
            }
            EventLog.write(next.job.error?.let { "sync: failed: $it" } ?: "sync: finished, ${next.job.added} added")
            show(next)
        }
    }

    private fun show(next: SyncState) {
        main.post { state.value = next }
    }

    private fun step(playlist: Long, call: () -> SyncJob): SyncState = try {
        SyncState(playlist, call())
    } catch (error: IOException) {
        val job = SyncJob(running = false, error = error.message ?: error.toString())
        SyncState(playlist, job, unauthorized = error is UnauthorizedException)
    }

    private companion object {
        const val POLL = 900L
    }
}
