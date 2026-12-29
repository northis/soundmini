package io.github.northis.soundmini.log

import android.util.Log
import java.io.File
import java.io.OutputStream
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.util.Locale
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Main events, one file a day, in English. Never write a token or a callback link. */
object EventLog {
    private const val KEEP_DAYS = 7L
    private val TIME = DateTimeFormatter.ofPattern("HH:mm:ss", Locale.ROOT)
    private val writer = Executors.newSingleThreadExecutor()

    @Volatile
    private var dir: File? = null

    /** Off: nothing goes to the file. The old files stay until they expire. */
    @Volatile
    var enabled = true

    fun start(dir: File) {
        this.dir = dir
        writer.execute {
            val oldest = System.currentTimeMillis() - TimeUnit.DAYS.toMillis(KEEP_DAYS)
            dir.listFiles()?.filter { it.lastModified() < oldest }?.forEach { it.delete() }
        }
    }

    fun write(message: String) {
        val day = LocalDate.now()
        val time = LocalTime.now().format(TIME)
        Log.i("soundmini", message)
        val dir = dir?.takeIf { enabled } ?: return
        writer.execute {
            // A full disk must not stop the music.
            runCatching {
                dir.mkdirs()
                dir.resolve("player-$day.log").appendText("$time $message\n")
            }
        }
    }

    /** Copy all days, the oldest first. Blocks. */
    fun copyTo(output: OutputStream) {
        flush()
        dir?.listFiles().orEmpty().sortedBy { it.name }.forEach { file -> file.inputStream().use { it.copyTo(output) } }
    }

    /** Wait for the queued lines before the process ends. */
    fun flush() {
        runCatching { writer.submit {}.get(1, TimeUnit.SECONDS) }
    }
}
