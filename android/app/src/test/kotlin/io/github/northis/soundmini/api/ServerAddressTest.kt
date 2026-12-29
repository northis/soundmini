package io.github.northis.soundmini.api

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ServerAddressTest {
    // The examples of `the_scheme_follows_the_address` in the Windows player.
    @Test
    fun `the scheme follows the address`() {
        val examples = mapOf(
            "192.168.0.1:8080" to "http://192.168.0.1:8080",
            "nas:8765" to "http://nas:8765",
            "[fd00::1]:8765" to "http://[fd00::1]:8765",
            " HTTP://10.0.0.2:8765/?track=1 " to "http://10.0.0.2:8765",
            "https://10.0.0.2" to "https://10.0.0.2",
            "sound.example.com/" to "https://sound.example.com",
            "http://sound.example.com" to "https://sound.example.com",
            "sound.example.com:444" to "https://sound.example.com:444",
            "http://a.example.com:80" to "http://a.example.com:80",
            "music.home.arpa" to "http://music.home.arpa",
        )
        examples.forEach { (input, url) -> assertEquals(input, url, ServerAddress.baseUrl(input)) }
    }

    @Test
    fun `an address without a clear host is refused`() {
        listOf("", "  ", "https://", "user@example.com", "a b").forEach {
            assertNull(it, ServerAddress.baseUrl(it))
        }
    }
}
