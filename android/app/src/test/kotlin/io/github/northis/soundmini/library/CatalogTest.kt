package io.github.northis.soundmini.library

import io.github.northis.soundmini.api.Playlist
import io.github.northis.soundmini.api.Track
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CatalogTest {
    // The same example as in catalog.rs.
    @Test
    fun `tracks sort by the chosen key and keep the order of equal ones`() {
        val tracks = listOf(track(3, "весна", "B"), track(1, "Arc", "a"), track(2, "Бор", "b"))
        fun order(by: SortBy, descending: Boolean) = sorted(tracks, by, descending).map(tracks::indexOf)
        assertEquals(listOf(1, 2, 0), order(SortBy.NUMBER, false))
        assertEquals(listOf(0, 2, 1), order(SortBy.NUMBER, true))
        assertEquals(listOf(1, 2, 0), order(SortBy.TITLE, false))
        assertEquals(listOf(1, 0, 2), order(SortBy.ARTIST, false))
        assertEquals(listOf(0, 2, 1), order(SortBy.ARTIST, true))
    }

    @Test
    fun `a missing playlist is replaced by the synced or the first one`() {
        val (plain, synced) = Playlist(3, "A") to Playlist(4, "B", synced = true)
        assertEquals(plain, choosePlaylist(listOf(plain, synced), 3))
        assertEquals(synced, choosePlaylist(listOf(plain, synced), 9))
        assertEquals(plain, choosePlaylist(listOf(plain), null))
        assertNull(choosePlaylist(emptyList(), 3))
    }

    private fun track(number: Int, title: String, artist: String) =
        Track(number.toLong(), title, artist, "/$number", number = number)
}
