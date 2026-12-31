package io.github.northis.soundmini.api

import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

/** The session ended or the server wants a login. */
class UnauthorizedException : IOException("UNAUTHORIZED")

/** Something answered, but not a Soundmini server that let us in. */
class ServerException(message: String) : IOException(message)

/**
 * Client of one Soundmini server. Blocks, so do not call it on the main thread.
 * [token] is asked for each request: the user can log in again meanwhile.
 */
class Api(private val baseUrl: String, private val token: () -> String?) {

    /** JSON for [parsePlaylists]. */
    fun playlists(): String = text("/api/playlists")

    /** JSON for [parseTracks]. */
    fun tracks(playlistId: Long): String = text("/api/playlists/$playlistId/tracks")

    fun version(): ServerVersion = parseVersion(text("/api/version"))

    fun cover(coverUrl: String): ByteArray = open(coverUrl) { it.inputStream.readBytes() }

    /** Ask the server to load the new tracks of a playlist. */
    fun startSync(playlistId: Long): SyncJob = parseSync(text("/api/playlists/$playlistId/sync", "POST"))

    fun syncStatus(playlistId: Long): SyncJob = parseSync(text("/api/playlists/$playlistId/sync"))

    /** Write the whole track to [target]. [checkpoint] gets the loaded part (0..1) and can stop it with an exception. */
    fun downloadAudio(audioUrl: String, target: File, checkpoint: (Float) -> Unit) {
        val separator = if ('?' in audioUrl) '&' else '?'
        open("$audioUrl${separator}download=1") { connection ->
            if (connection.contentType?.startsWith("audio/") != true) {
                throw ServerException("unexpected content type: ${connection.contentType}")
            }
            val expected = connection.contentLengthLong
            var size = 0L
            target.outputStream().use { output ->
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    checkpoint(if (expected > 0) size.toFloat() / expected else 0f)
                    val count = connection.inputStream.read(buffer)
                    if (count < 0) break
                    output.write(buffer, 0, count)
                    size += count
                }
            }
            if (expected >= 0 && size != expected) throw IOException("got $size of $expected bytes")
        }
    }

    private fun text(path: String, method: String = "GET"): String =
        open(path, method) { it.inputStream.bufferedReader().readText() }

    private fun <T> open(path: String, method: String = "GET", read: (HttpURLConnection) -> T): T {
        // A path from the server must not lead the token to another host.
        if (!path.startsWith("/")) throw ServerException("unexpected path")
        val connection = URL(baseUrl + path).openConnection() as HttpURLConnection
        try {
            connection.requestMethod = method
            // The server takes a write only with this header.
            if (method != "GET") connection.setRequestProperty("X-Soundsave-Request", "1")
            connection.connectTimeout = 10_000
            connection.readTimeout = 30_000
            connection.instanceFollowRedirects = false
            connection.setRequestProperty("User-Agent", "soundmini-android")
            // Without it Cloudflare Access redirects to its login page instead of 401.
            connection.setRequestProperty("X-Requested-With", "XMLHttpRequest")
            // The token must not travel without encryption.
            if (baseUrl.startsWith("https://")) {
                token()?.let { connection.setRequestProperty("Cookie", "CF_Authorization=$it") }
            }
            return when (val code = connection.responseCode) {
                HttpURLConnection.HTTP_OK, HttpURLConnection.HTTP_ACCEPTED -> read(connection)
                HttpURLConnection.HTTP_UNAUTHORIZED -> throw UnauthorizedException()
                else -> throw ServerException(refusal(connection, code))
            }
        } finally {
            connection.disconnect()
        }
    }

    private fun refusal(connection: HttpURLConnection, code: Int): String {
        val body = connection.errorStream?.bufferedReader()?.readText().orEmpty()
        return listOfNotNull("HTTP $code", parseDetail(body)).joinToString(": ")
    }
}
