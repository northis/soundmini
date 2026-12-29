package io.github.northis.soundmini.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RetryTest {
    @Test
    fun `tries get rarer and stop after ten minutes`() {
        assertEquals(listOf(1_000L, 5_000L, 15_000L, 30_000L, 30_000L), (1..5).map { retryDelay(it, 0) })
        assertEquals(30_000L, retryDelay(20, 599_999))
        assertNull(retryDelay(20, 600_000))
    }
}
