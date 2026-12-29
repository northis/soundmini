package io.github.northis.soundmini.api

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class AnswersTest {
    @Test
    fun `tracks of the server are read`() {
        val body = """{"tracks":[
            {"id":7,"number":3,"title":"T","artist":"A","album":null,"year":null,"duration_s":null,
             "format":"MP3","bitrate_kbps":null,"cover_url":null,"audio_url":"/a?v=1f-abc"},
            {"id":8,"number":4,"title":"U","artist":"B","album":"C","year":2004,"duration_s":222.5,
             "format":"FLAC","bitrate_kbps":900,"cover_url":"/c","audio_url":"/b"}],"total":2}"""
        val bare = Track(7, "T", "A", "/a?v=1f-abc", number = 3, format = "MP3")
        val full = Track(8, "U", "B", "/b", 4, "C", 2004, 222_500, "FLAC", 900, "/c")
        assertEquals(listOf(bare, full), parseTracks(body))
    }

    @Test
    fun `only a synced playlist can sync, and only when the server is able to`() {
        val body = """{"playlists":[
            {"id":1,"name":"A","track_count":2,"syncable":true,"sync_available":true},
            {"id":2,"name":"B","syncable":true,"sync_available":false},
            {"id":3,"name":"C","syncable":false,"sync_available":true}]}"""
        assertEquals(listOf(true, false, false), parsePlaylists(body).map { it.canSync })
    }

    @Test
    fun `the sync job is read`() {
        val running = parseSync(
            """{"state":"running","total":9,"completed":2,"current_artist":"A","current_title":"T","error":null}""",
        )
        assertEquals(SyncJob(running = true, total = 9, completed = 2, track = "A — T"), running)
        val done = parseSync("""{"state":"done","added":3,"limit_reached":true,"error":null}""")
        assertTrue(!done.running && done.limitReached && done.added == 3)
        assertNull(done.error)
        assertEquals("no yt-dlp", parseSync("""{"state":"error","error":"no yt-dlp"}""").error)
        assertFalse(parseSync("""{"state":"error"}""").running)
    }

    @Test
    fun `the version keeps only a web link`() {
        val body = """{"tag":"v1.2.3","tag_url":"https://e.com/t","short":"abc1234","commit_url":""}"""
        assertEquals(ServerVersion("v1.2.3", "abc1234", "https://e.com/t"), parseVersion(body))
        assertNull(parseVersion(body.replace("https:", "intent:")).url)
    }

    @Test
    fun `a page that is not JSON is a server error`() {
        assertThrows(ServerException::class.java) { parsePlaylists("<html>") }
    }
}
