package io.github.northis.soundmini.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.RandomAccessFile

class Mp3InWavTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun find(bytes: ByteArray): Long? {
        val file = temp.newFile().apply { writeBytes(bytes) }
        return RandomAccessFile(file, "r").use(::mp3InWav)
    }

    private fun wav(format: Int): ByteArray =
        "RIFF----WAVEfmt ".toByteArray() + byteArrayOf(4, 0, 0, 0, format.toByte(), 0, 0, 0) +
            // An odd chunk is padded to an even size.
            "LIST".toByteArray() + byteArrayOf(3, 0, 0, 0, 1, 2, 3, 0) +
            "data".toByteArray() + byteArrayOf(2, 0, 0, 0, 9, 9)

    @Test
    fun `the sound starts after the data header, also behind a tag`() {
        assertEquals(44L, find(wav(0x55)))
        val tag = "ID3".toByteArray() + byteArrayOf(4, 0, 0, 0, 0, 1, 2) + ByteArray(130)
        assertEquals(184L, find(tag + wav(0x55)))
    }

    @Test
    fun `other files are left alone`() {
        assertNull(find(wav(1)))
        assertNull(find(ByteArray(64) { 0x7f }))
        assertNull(find("RIFF".toByteArray()))
    }
}
