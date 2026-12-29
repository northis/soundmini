package io.github.northis.soundmini.library

import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.Playlist
import io.github.northis.soundmini.api.ServerException
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.api.parsePlaylists
import io.github.northis.soundmini.api.parseTracks
import java.io.File
import java.io.IOException

/**
 * Playlists and tracks from the server. The last answers stay on the disk, so
 * that the cached music can be opened without a network.
 */
class Library(private val api: Api, private val dir: File) {

    /** The playlists. Without a connection these are the saved ones. */
    fun playlists(): List<Playlist> = try {
        parsePlaylists(api.playlists().also { save(PLAYLISTS, it) })
    } catch (error: UnauthorizedException) {
        throw error
    } catch (error: ServerException) {
        throw error
    } catch (error: IOException) {
        parsePlaylists(saved(PLAYLISTS) ?: throw error)
    }

    /** The tracks. After any failure these are the saved ones: the music goes on. */
    fun tracks(playlistId: Long): List<Track> = try {
        parseTracks(api.tracks(playlistId).also { save("tracks-$playlistId", it) })
    } catch (error: IOException) {
        savedTracks(playlistId) ?: throw error
    }

    fun savedTracks(playlistId: Long): List<Track>? = saved("tracks-$playlistId")?.let(::parseTracks)

    private fun saved(name: String): String? =
        dir.resolve("$name.json").takeIf { it.isFile }?.readText()

    private fun save(name: String, body: String) {
        dir.mkdirs()
        // A full disk must not hide the answer. The rename keeps the old file whole.
        runCatching {
            val part = File.createTempFile(name, ".part", dir)
            part.writeText(body)
            if (!part.renameTo(dir.resolve("$name.json"))) part.delete()
        }
    }

    private companion object {
        const val PLAYLISTS = "playlists"
    }
}
