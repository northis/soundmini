package io.github.northis.soundmini.cache

import io.github.northis.soundmini.api.Track
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap

/** The download was dropped because the user chose another track. */
class NotNeededException : IOException("not needed any more")

/** Tracks on the disk. The least recently played ones go when the limit is reached. */
class TrackCache(private val dir: File) {
    private val locks = ConcurrentHashMap<String, Any>()

    /** Loaded part (0..1) of the files that this process has seen, for the main thread. */
    private val loaded = ConcurrentHashMap<String, Float>()

    /** Delete what a killed process did not finish. Call it before any download. */
    fun deleteLeftovers() {
        dir.listFiles { file -> file.name.endsWith(PART) }?.forEach { it.delete() }
    }

    /** The file of [track], or null when it is not on the disk. */
    fun find(track: Track): File? {
        val file = file(track)
        if (file.isFile) {
            loaded[file.name] = 1f
            return file
        }
        loaded.remove(file.name, 1f)
        return null
    }

    /** Loaded part (0..1) of [track], or null when nothing is known. Does not use the disk. */
    fun loaded(track: Track): Float? = loaded[file(track).name]

    /** A running download of [track] has this [part] (0..1). */
    fun report(track: Track, part: Float) {
        // The whole file counts only after its rename.
        loaded[file(track).name] = part.coerceAtMost(0.99f)
    }

    /**
     * The file of [track], after [download] when it is not on the disk yet. Two
     * calls for one track download it once. [download] writes to the given file.
     */
    fun fetch(track: Track, download: (File) -> Unit): File {
        val file = file(track)
        synchronized(locks.computeIfAbsent(file.name) { Any() }) {
            if (file.isFile) {
                file.setLastModified(System.currentTimeMillis())
                loaded[file.name] = 1f
                return file
            }
            dir.mkdirs()
            val part = dir.resolve(file.name + PART)
            try {
                download(part)
                if (!part.renameTo(file)) throw IOException("cannot store the track")
                loaded[file.name] = 1f
            } catch (error: Throwable) {
                loaded.remove(file.name)
                throw error
            } finally {
                part.delete()
            }
            return file
        }
    }

    /** Size of all files in bytes. */
    fun size(): Long = dir.listFiles().orEmpty().sumOf { it.length() }

    /** Delete all tracks. A running download goes on. */
    fun clear() = trim(0, emptyList())

    /** Delete old files until the rest fits [limit] bytes. The tracks to [keep] stay. */
    fun trim(limit: Long, keep: List<Track>) {
        val names = keep.map { file(it).name }.toSet()
        val files = dir.listFiles { file -> !file.name.endsWith(PART) }.orEmpty()
            .map { CachedFile(it.name, it.length(), it.lastModified()) }
        surplus(files, limit, names).forEach {
            dir.resolve(it).delete()
            loaded.remove(it)
        }
    }

    /** The URL names the playlist, the track and the version of its file, as in `api.rs`. */
    private fun file(track: Track): File =
        dir.resolve(track.audioUrl.replace(Regex("[^A-Za-z0-9]"), "_").trim('_') + ".audio")

    private companion object {
        const val PART = ".part"
    }
}

internal data class CachedFile(val name: String, val size: Long, val used: Long)

/** Names of the files to delete, the oldest first, so that the rest fits [limit]. */
internal fun surplus(files: List<CachedFile>, limit: Long, keep: Set<String>): List<String> {
    var total = files.sumOf { it.size }
    return files.filter { it.name !in keep }
        .sortedBy { it.used }
        .takeWhile { file -> (total > limit).also { total -= file.size } }
        .map { it.name }
}
