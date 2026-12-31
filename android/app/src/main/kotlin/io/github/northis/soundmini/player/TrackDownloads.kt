package io.github.northis.soundmini.player

import android.os.Handler
import io.github.northis.soundmini.App
import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.cache.NotNeededException
import io.github.northis.soundmini.log.EventLog
import java.io.File
import java.io.IOException
import java.util.concurrent.Executor

/** Gets the current track and the one after it. Downloads of all others stop. */
internal class TrackDownloads(
    private val app: App,
    private val worker: Executor,
    private val main: Handler,
    private val onStored: () -> Unit,
) {
    @Volatile
    var api: Api? = null

    @Volatile
    private var needed = emptyList<Track>()
    private var prefetching = false

    /** Only [track] is needed now, or nothing. */
    fun need(track: Track?) {
        needed = listOfNotNull(track)
    }

    /** The file of a needed track. Blocks until it is on the disk. */
    fun fetch(track: Track): File {
        val api = api ?: throw IOException("no server")
        return app.cache.fetch(track) { file ->
            api.downloadAudio(track.audioUrl, file) { loaded ->
                if (track !in needed) throw NotNeededException()
                app.cache.report(track, loaded)
            }
        }
    }

    /** Download the [next] track while the [current] one plays. */
    fun prefetch(current: Track, next: Track) {
        val keep = listOf(current, next)
        needed = keep
        if (prefetching) return
        prefetching = true
        worker.execute {
            val result = runCatching {
                val cached = app.cache.find(next) != null
                fetch(next)
                app.cache.trim(app.settings.cacheLimit, keep)
                if (!cached) EventLog.write("track ${next.id}: cached for later")
            }
            result.onFailure { EventLog.write("track ${next.id}: prefetch failed: $it") }
            main.post {
                prefetching = false
                onStored()
                // The user chose another track or mode meanwhile. A single track is not ready yet.
                val now = needed
                if (next !in now && now.size == 2) prefetch(now[0], now[1])
            }
        }
    }
}
