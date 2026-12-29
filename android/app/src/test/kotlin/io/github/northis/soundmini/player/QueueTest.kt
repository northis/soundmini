package io.github.northis.soundmini.player

import io.github.northis.soundmini.api.Track
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class QueueTest {
    private val tracks = (1L..4L).map { Track(it, "T$it", "A", "/$it") }

    @Test
    fun `the list wraps in both directions`() {
        val queue = Queue(tracks, start = 4)
        queue.moveNext(shuffle = false)
        assertEquals(1, queue.current.id)
        queue.movePrevious()
        assertEquals(4, queue.current.id)
    }

    @Test
    fun `an unknown start is the first track`() {
        assertEquals(1, Queue(tracks, start = 99).current.id)
        assertEquals(1, Queue(tracks, start = null).current.id)
    }

    @Test
    fun `the end of a track follows the repeat mode`() {
        val last = Queue(tracks, start = 4)
        assertNull(last.afterEnd(Repeat.OFF, shuffle = false))
        assertEquals(1L, last.afterEnd(Repeat.ALL, shuffle = false)?.id)
        assertEquals(4L, last.afterEnd(Repeat.ONE, shuffle = true)?.id)
        assertEquals(3L, Queue(tracks, start = 2).afterEnd(Repeat.OFF, shuffle = false)?.id)
    }

    // Catches: one random track downloaded ahead and another one played.
    @Test
    fun `the random track that was announced is the one that plays`() {
        val queue = Queue(tracks, start = 1)
        val seen = mutableSetOf<Long>()
        repeat(200) {
            val before = queue.current.id
            val announced = queue.next(shuffle = true).id
            assertTrue(announced != before)
            assertEquals(announced, queue.next(shuffle = true).id)
            queue.moveNext(shuffle = true)
            assertEquals(announced, queue.current.id)
            seen += announced
        }
        assertEquals(4, seen.size)
    }

    @Test
    fun `one track is its own next`() {
        val queue = Queue(tracks.take(1), start = 1)
        assertEquals(1, queue.next(shuffle = true).id)
        assertEquals(1, queue.next(shuffle = false).id)
    }
}
