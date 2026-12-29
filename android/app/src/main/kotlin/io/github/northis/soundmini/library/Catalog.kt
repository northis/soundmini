package io.github.northis.soundmini.library

import io.github.northis.soundmini.api.Playlist
import io.github.northis.soundmini.api.Track

enum class SortBy { NUMBER, TITLE, ARTIST }

/** The order of the list and of the playback, as in `catalog.rs`. Equal tracks keep their places. */
fun sorted(tracks: List<Track>, by: SortBy, descending: Boolean): List<Track> {
    val order: Comparator<Track> = when (by) {
        SortBy.NUMBER -> compareBy { it.number }
        SortBy.TITLE -> compareBy { it.title.lowercase() }
        SortBy.ARTIST -> compareBy { it.artist.lowercase() }
    }
    return tracks.sortedWith(if (descending) order.reversed() else order)
}

/** The playlist to open: the [wanted] one, else the synced one or the first one. */
fun choosePlaylist(playlists: List<Playlist>, wanted: Long?): Playlist? =
    playlists.find { it.id == wanted } ?: playlists.find { it.synced } ?: playlists.firstOrNull()
