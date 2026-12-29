package io.github.northis.soundmini.player

import java.io.EOFException
import java.io.RandomAccessFile

private const val WAVE_FORMAT_MPEGLAYER3 = 0x55
private const val TAG_HEADER = 10

/**
 * Start of the sound in an MP3 that is packed into a WAV container, after an
 * optional ID3v2 tag, or null for all other files. The platform does not promise
 * to play such files. The same rule is in `audio.rs` of the Windows player.
 */
internal fun mp3InWav(file: RandomAccessFile): Long? = try {
    file.seek(0)
    var at = id3Size(ByteArray(TAG_HEADER).also(file::readFully))
    file.seek(at)
    val riff = ByteArray(12).also(file::readFully)
    if (riff.text(0) == "RIFF" && riff.text(8) == "WAVE") {
        at += riff.size
        findMp3Data(file, at)
    } else {
        null
    }
} catch (_: EOFException) {
    null
}

private fun findMp3Data(file: RandomAccessFile, firstChunk: Long): Long? {
    var at = firstChunk
    var mp3 = false
    while (true) {
        file.seek(at)
        val header = ByteArray(8).also(file::readFully)
        at += header.size
        when (header.text(0)) {
            "fmt " -> mp3 = file.read() or (file.read() shl 8) == WAVE_FORMAT_MPEGLAYER3
            "data" -> return at.takeIf { mp3 }
        }
        val size = (0..3).sumOf { header.unsigned(4 + it) shl (8 * it) }
        // Chunks start at even offsets.
        at += size + size % 2
    }
}

/** Size of the ID3v2 tag at the start of a file, 0 without a tag. */
private fun id3Size(header: ByteArray): Long {
    if (String(header, 0, 3, Charsets.ISO_8859_1) != "ID3") return 0
    val size = (6..9).fold(0L) { size, i -> (size shl 7) or (header.unsigned(i) and 0x7f) }
    val footer = if (header[5].toInt() and 0x10 != 0) TAG_HEADER else 0
    return TAG_HEADER + size + footer
}

private fun ByteArray.text(at: Int) = String(this, at, 4, Charsets.ISO_8859_1)

private fun ByteArray.unsigned(at: Int): Long = this[at].toLong() and 0xff
