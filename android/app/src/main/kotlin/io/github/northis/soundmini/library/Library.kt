package io.github.northis.soundmini.library

import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.Playlist
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.api.parsePlaylists
import io.github.northis.soundmini.api.parseTracks
import java.io.File

/**
 * Playlists and tracks from the server. The last answers stay on the disk, so
 * that the cached music can be opened without a network.
 */
class Library(private val api: Api, private val dir: File) {

    fun playlists(): List<Playlist> {
        val body = api.playlists()
        return parsePlaylists(body).also { save(PLAYLISTS, body) }
    }

    fun tracks(playlistId: Long): List<Track> {
        val body = api.tracks(playlistId)
        return parseTracks(body).also { save("tracks-$playlistId", body) }
    }

    /** The last playlists of the server, or null. */
    fun savedPlaylists(): List<Playlist>? = saved(PLAYLISTS, ::parsePlaylists)

    /** The last tracks of a playlist, or null when it was never opened. */
    fun savedTracks(playlistId: Long): List<Track>? = saved("tracks-$playlistId", ::parseTracks)

    private fun <T> saved(name: String, parse: (String) -> T): T? =
        runCatching { parse(dir.resolve("$name.json").readText()) }.getOrNull()

    private fun save(name: String, body: String) {
        // A full disk must not hide the answer. The rename keeps the old file whole.
        runCatching {
            dir.mkdirs()
            val part = File.createTempFile(name, ".part", dir)
            part.writeText(body)
            if (!part.renameTo(dir.resolve("$name.json"))) part.delete()
        }
    }

    private companion object {
        const val PLAYLISTS = "playlists"
    }
}
