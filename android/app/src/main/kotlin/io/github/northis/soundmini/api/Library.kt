package io.github.northis.soundmini.api

import org.json.JSONException
import org.json.JSONObject

data class Playlist(val id: Long, val name: String, val trackCount: Int)

data class Track(val id: Long, val title: String, val artist: String, val audioUrl: String)

internal fun parsePlaylists(body: String): List<Playlist> = parse(body, "playlists") {
    Playlist(it.getLong("id"), it.getString("name"), it.optInt("track_count"))
}

internal fun parseTracks(body: String): List<Track> = parse(body, "tracks") {
    Track(it.getLong("id"), it.optString("title"), it.optString("artist"), it.getString("audio_url"))
}

private fun <T> parse(body: String, list: String, item: (JSONObject) -> T): List<T> = try {
    val array = JSONObject(body).getJSONArray(list)
    List(array.length()) { item(array.getJSONObject(it)) }
} catch (error: JSONException) {
    throw ServerException("bad JSON: ${error.message}")
}
