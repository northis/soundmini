package io.github.northis.soundmini.cache

import io.github.northis.soundmini.api.Track
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.IOException

class TrackCacheTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun track(version: String) = Track(7, "T", "A", "/api/playlists/1/tracks/7/audio?v=$version")

    @Test
    fun `the oldest files go until the rest fits`() {
        val files = listOf(CachedFile("new", 40, 3), CachedFile("old", 40, 1), CachedFile("mid", 40, 2))
        assertEquals(emptyList<String>(), surplus(files, limit = 120, keep = emptySet()))
        assertEquals(listOf("old"), surplus(files, limit = 119, keep = emptySet()))
        assertEquals(listOf("mid", "new"), surplus(files, limit = 0, keep = setOf("old")))
    }

    @Test
    fun `a track is downloaded once for each version of its file`() {
        val cache = TrackCache(temp.root)
        var downloads = 0
        val get = { version: String -> cache.fetch(track(version)) { it.writeText(version).also { downloads++ } } }
        assertEquals("a", get("a").readText())
        assertEquals(get("a"), cache.find(track("a")))
        assertNotEquals(get("a"), get("b"))
        assertEquals(2, downloads)
    }

    @Test
    fun `clearing keeps a running download`() {
        val cache = TrackCache(temp.root)
        cache.fetch(track("a")) { it.writeText("12345") }
        val second = cache.fetch(track("b")) {
            it.writeText("new")
            cache.clear()
        }
        assertEquals("new", second.readText())
        assertNull(cache.find(track("a")))
        assertEquals(3, cache.size())
    }

    // Catches: a bar that stays half full, or full after the file is gone.
    @Test
    fun `the loaded part follows the download and the file`() {
        val cache = TrackCache(temp.root)
        val track = track("a")
        assertNull(cache.loaded(track))
        cache.fetch(track) {
            it.writeText("half")
            cache.report(track, 0.5f)
            assertNull(cache.find(track))
            assertEquals(0.5f, cache.loaded(track))
        }
        assertEquals(1f, cache.loaded(track))
        cache.clear()
        assertNull(cache.loaded(track))
        assertThrows(IOException::class.java) {
            cache.fetch(track) {
                cache.report(track, 0.5f)
                throw IOException("lost")
            }
        }
        assertNull(cache.loaded(track))
        // A new process finds the file of the old one.
        cache.fetch(track) { it.writeText("whole") }
        val restarted = TrackCache(temp.root)
        restarted.find(track)
        assertEquals(1f, restarted.loaded(track))
    }

    // Catches: half a track taken for a whole one after a broken connection.
    @Test
    fun `a broken download leaves nothing`() {
        val cache = TrackCache(temp.root)
        assertThrows(IOException::class.java) {
            cache.fetch(track("a")) {
                it.writeText("half")
                throw IOException("lost")
            }
        }
        assertNull(cache.find(track("a")))
        assertEquals(0, temp.root.list()?.size)
    }
}
