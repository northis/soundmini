package io.github.northis.soundmini.login

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LoginCallbackTest {
    @Test
    fun `the token of the server is taken`() {
        assertEquals("c.c-_.c", tokenFromCallback("soundmini://callback?token=c.c-_.c"))
        assertEquals("c.c.c", tokenFromCallback("soundmini://callback/?a=1&token=c.c.c#x"))
    }

    @Test
    fun `other links and broken tokens are ignored`() {
        listOf(
            "soundmini://callback",
            "soundmini://callback?token=",
            "soundmini://callback?token=a.b",
            "soundmini://callback?token=a.b.c;x=1",
            "soundmini://other?token=a.b.c",
            "https://callback?token=a.b.c",
        ).forEach { assertNull(it, tokenFromCallback(it)) }
    }
}
