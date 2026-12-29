package io.github.northis.soundmini.api

import org.json.JSONException
import org.json.JSONObject

data class Playlist(
    val id: Long,
    val name: String,
    val trackCount: Int = 0,
    /** Bound to an online playlist. */
    val synced: Boolean = false,
    /** The server can load new tracks for it now. */
    val canSync: Boolean = false,
)

data class Track(
    val id: Long,
    val title: String,
    val artist: String,
    val audioUrl: String,
    val number: Int = 0,
    val album: String? = null,
    val year: Int? = null,
    val durationMs: Int? = null,
    val format: String = "",
    val bitrate: Int? = null,
    val coverUrl: String? = null,
)

/** Progress of a playlist sync on the server. */
data class SyncJob(
    val running: Boolean,
    val total: Int = 0,
    val completed: Int = 0,
    val track: String = "",
    val added: Int = 0,
    val limitReached: Boolean = false,
    /** Not null when the sync failed. */
    val error: String? = null,
)

/** Build of the server. */
data class ServerVersion(val tag: String, val commit: String?, val url: String?)

internal fun parseVersion(body: String): ServerVersion = parse(body) {
    // The link goes to the browser, so it must not start another app.
    val url = it.text("tag_url")?.takeIf { url -> url.startsWith("https://") }
    ServerVersion(it.getString("tag"), it.text("short"), url)
}

internal fun parsePlaylists(body: String): List<Playlist> = parseList(body, "playlists") {
    val synced = it.optBoolean("syncable")
    Playlist(
        id = it.getLong("id"),
        name = it.getString("name"),
        trackCount = it.optInt("track_count"),
        synced = synced,
        canSync = synced && it.optBoolean("sync_available"),
    )
}

internal fun parseTracks(body: String): List<Track> = parseList(body, "tracks") {
    Track(
        id = it.getLong("id"),
        title = it.text("title").orEmpty(),
        artist = it.text("artist").orEmpty(),
        audioUrl = it.getString("audio_url"),
        number = it.optInt("number"),
        album = it.text("album"),
        year = it.optInt("year").takeIf { year -> year > 0 },
        durationMs = it.optDouble("duration_s").takeIf { s -> s > 0 }?.let { s -> (s * 1000).toInt() },
        format = it.text("format").orEmpty(),
        bitrate = it.optInt("bitrate_kbps").takeIf { kbps -> kbps > 0 },
        coverUrl = it.text("cover_url"),
    )
}

internal fun parseSync(body: String): SyncJob = parse(body) {
    val state = it.getString("state")
    SyncJob(
        running = state == "running",
        total = it.optInt("total"),
        completed = it.optInt("completed"),
        track = listOfNotNull(it.text("current_artist"), it.text("current_title")).joinToString(" — "),
        added = it.optInt("added"),
        limitReached = it.optBoolean("limit_reached"),
        error = if (state == "error") it.text("error").orEmpty() else null,
    )
}

/** What the server says about a refusal, or null. */
internal fun parseDetail(body: String): String? = runCatching { JSONObject(body).text("detail") }.getOrNull()

private fun <T> parseList(body: String, list: String, item: (JSONObject) -> T): List<T> = parse(body) {
    val array = it.getJSONArray(list)
    List(array.length()) { index -> item(array.getJSONObject(index)) }
}

private fun <T> parse(body: String, read: (JSONObject) -> T): T = try {
    read(JSONObject(body))
} catch (error: JSONException) {
    throw ServerException("bad JSON: ${error.message}")
}

/** Text without the "null" that `optString` makes of a JSON null on Android. */
private fun JSONObject.text(name: String): String? =
    if (isNull(name)) null else optString(name).trim().ifEmpty { null }
