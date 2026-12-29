package io.github.northis.soundmini.login

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.util.Base64

class LoginCallbackTest {
    @Test
    fun `the token of the server is taken`() {
        assertEquals("c.c-_.c", tokenFromCallback("soundmini://callback?token=c.c-_.c"))
        assertEquals("c.c.c", tokenFromCallback("soundmini://callback/?a=1&token=c.c.c#x"))
    }

    @Test
    fun `the email is read from the token`() {
        fun token(claims: String) = "a.${Base64.getUrlEncoder().withoutPadding().encodeToString(claims.toByteArray())}.c"
        assertEquals("me@example.com", emailOf(token("""{"email":"me@example.com","exp":1}""")))
        assertNull(emailOf(token("""{"sub":"1"}""")))
        assertNull(emailOf("a.b.c"))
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
