package io.github.northis.soundmini.library

import io.github.northis.soundmini.api.Api
import io.github.northis.soundmini.api.ServerException
import io.github.northis.soundmini.api.UnauthorizedException
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import kotlin.concurrent.thread

class LibraryTest {
    @get:Rule
    val temp = TemporaryFolder()

    private var code = 200
    private var body = """{"playlists":[{"id":1,"name":"Rock"}],
        "tracks":[{"id":7,"title":"T","artist":"A","audio_url":"/a"}]}"""
    private var request = emptyList<String>()
    private val cookies = mutableListOf<String?>()
    private val server = ServerSocket(0, 0, InetAddress.getByName("127.0.0.1"))
    private val api by lazy { Api("http://127.0.0.1:${server.localPort}") { "a.b.c" } }
    private val library by lazy {
        Library(api, temp.root.resolve("library"))
    }

    @Before
    fun serve() {
        thread(isDaemon = true) {
            while (!server.isClosed) runCatching { server.accept().use(::answer) }
        }
    }

    @After
    fun stop() = server.close()

    private fun answer(client: Socket) {
        val headers = client.inputStream.bufferedReader().lineSequence().takeWhile { it.isNotEmpty() }.toList()
        request = headers
        cookies += headers.find { it.startsWith("Cookie:") }
        val head = "HTTP/1.1 $code Test\r\nLocation: /elsewhere\r\nContent-Length: ${body.length}\r\nConnection: close"
        client.outputStream.write("$head\r\n\r\n$body".toByteArray())
    }

    @Test
    fun `the last answers are there without a network`() {
        val playlists = library.playlists()
        val tracks = library.tracks(1)
        server.close()
        assertEquals(playlists, library.savedPlaylists())
        assertEquals(tracks, library.savedTracks(1))
        assertThrows(IOException::class.java) { library.tracks(1) }
        assertNull(library.savedTracks(2))
    }

    @Test
    fun `an ended session asks for a login but keeps the tracks`() {
        val tracks = library.tracks(1)
        library.playlists()
        code = 401
        assertThrows(UnauthorizedException::class.java) { library.playlists() }
        assertEquals(tracks, library.savedTracks(1))
    }

    // Catches: a login page or a broken answer that replaces the good list on the disk.
    @Test
    fun `an answer that is not a list is not saved`() {
        val tracks = library.tracks(1)
        body = "<html>"
        assertThrows(ServerException::class.java) { library.tracks(1) }
        assertEquals(tracks, library.savedTracks(1))
    }

    // The server answers 202 and takes a write only with the header.
    @Test
    fun `a sync starts`() {
        code = 202
        body = """{"state":"running","total":0}"""
        assertTrue(api.startSync(5).running)
        assertEquals("POST /api/playlists/5/sync HTTP/1.1", request.first())
        assertTrue("X-Soundsave-Request: 1" in request)
    }

    @Test
    fun `a refusal is explained`() {
        code = 409
        body = """{"detail":"busy"}"""
        val error = assertThrows(ServerException::class.java) { library.playlists() }
        assertEquals("HTTP 409: busy", error.message)
    }

    @Test
    fun `a redirect is not followed`() {
        code = 302
        assertThrows(ServerException::class.java) { library.playlists() }
        assertEquals(1, cookies.size)
    }

    @Test
    fun `the token does not travel over HTTP`() {
        library.playlists()
        assertTrue(cookies.isNotEmpty() && cookies.all { it == null })
    }
}
