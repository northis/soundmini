package io.github.northis.soundmini.api

import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

/** The session ended or the server wants a login. */
class UnauthorizedException : IOException("UNAUTHORIZED")

/** Something answered, but not a Soundmini server that let us in. */
class ServerException(message: String) : IOException(message)

/** Client of one Soundmini server. Blocks, so do not call it on the main thread. */
class Api(private val baseUrl: String, token: String?) {
    // The token must not travel without encryption.
    private val token = token?.takeIf { baseUrl.startsWith("https://") }

    fun playlists(): List<Playlist> = parsePlaylists(text("/api/playlists"))

    fun tracks(playlistId: Long): List<Track> = parseTracks(text("/api/playlists/$playlistId/tracks"))

    /** Save the whole track to [target]. A broken download leaves no file. */
    fun downloadAudio(audioUrl: String, target: File) {
        val separator = if ('?' in audioUrl) '&' else '?'
        open("$audioUrl${separator}download=1") { connection ->
            if (connection.contentType?.startsWith("audio/") != true) {
                throw ServerException("unexpected content type: ${connection.contentType}")
            }
            val dir = target.absoluteFile.parentFile ?: throw IOException("no directory for the track")
            dir.mkdirs()
            val part = File.createTempFile("track", ".part", dir)
            try {
                val size = part.outputStream().use { connection.inputStream.copyTo(it) }
                val expected = connection.contentLengthLong
                if (expected >= 0 && size != expected) throw IOException("got $size of $expected bytes")
                if (!part.renameTo(target)) throw IOException("cannot store the track")
            } finally {
                part.delete()
            }
        }
    }

    private fun text(path: String): String = open(path) { it.inputStream.bufferedReader().readText() }

    private fun <T> open(path: String, read: (HttpURLConnection) -> T): T {
        // A path from the server must not lead the token to another host.
        if (!path.startsWith("/")) throw ServerException("unexpected path")
        val connection = URL(baseUrl + path).openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = 10_000
            connection.readTimeout = 30_000
            connection.instanceFollowRedirects = false
            connection.setRequestProperty("User-Agent", "soundmini-android")
            // Without it Cloudflare Access redirects to its login page instead of 401.
            connection.setRequestProperty("X-Requested-With", "XMLHttpRequest")
            token?.let { connection.setRequestProperty("Cookie", "CF_Authorization=$it") }
            return when (val code = connection.responseCode) {
                HttpURLConnection.HTTP_OK -> read(connection)
                HttpURLConnection.HTTP_UNAUTHORIZED -> throw UnauthorizedException()
                else -> throw ServerException("HTTP $code")
            }
        } finally {
            connection.disconnect()
        }
    }
}
