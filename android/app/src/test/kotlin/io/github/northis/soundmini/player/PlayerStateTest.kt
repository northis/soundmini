package io.github.northis.soundmini.player

import io.github.northis.soundmini.api.Track
import org.junit.Assert.assertEquals
import org.junit.Test

class PlayerStateTest {
    private val state = PlayerState(1, Track(1, "T", "A", "/1"), position = 1_000, at = 50, duration = 5_000)

    @Test
    fun `the position moves only while the music plays`() {
        assertEquals(1_000, state.positionAt(2_050))
        assertEquals(1_000, state.copy(wanted = true, loading = true).positionAt(2_050))
        assertEquals(3_000, state.copy(wanted = true).positionAt(2_050))
        assertEquals(5_000, state.copy(wanted = true).positionAt(90_000))
    }

    @Test
    fun `times are short`() {
        assertEquals(listOf("0:05", "3:42", "1:03:07"), listOf(5_900, 222_000, 3_787_000).map(::clock))
    }
}
