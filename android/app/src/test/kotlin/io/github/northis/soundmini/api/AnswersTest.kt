package io.github.northis.soundmini.api

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class AnswersTest {
    @Test
    fun `tracks of the server are read`() {
        val body = """{"tracks":[{"id":7,"title":"T","artist":"A","album":null,
            "audio_url":"/api/playlists/1/tracks/7/audio?v=1f-abc"}],"total":1}"""
        val track = Track(7, "T", "A", "/api/playlists/1/tracks/7/audio?v=1f-abc")
        assertEquals(listOf(track), parseTracks(body))
    }

    @Test
    fun `a page that is not JSON is a server error`() {
        assertThrows(ServerException::class.java) { parsePlaylists("<html>") }
    }
}
