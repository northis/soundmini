package io.github.northis.soundmini.cover

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.os.Handler
import android.os.Looper
import android.util.LruCache
import android.widget.ImageView
import io.github.northis.soundmini.R
import io.github.northis.soundmini.api.Api
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.Executors

/**
 * Track covers, scaled on background threads. Only thumbnails go to the disk:
 * the originals can be megabytes each.
 */
class Covers(private val dir: File, private val api: () -> Api?) {
    enum class Size(val pixels: Int) { THUMB(192), FULL(1024) }

    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newFixedThreadPool(LOADS)
    private val memory = object : LruCache<String, Bitmap>((Runtime.getRuntime().maxMemory() / 8).toInt()) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount
    }

    /** Put a cover into [view] now or when it comes. The view must always use one [size]. */
    fun show(view: ImageView, url: String?, size: Size) {
        if (url != null && view.tag == url) return
        view.tag = url
        view.clipToOutline = true
        val ready = url?.let { memory[key(it, size)] }
        val thumb = url?.let { memory[key(it, Size.THUMB)] }
        (ready ?: thumb)?.let(view::setImageBitmap) ?: view.setImageResource(R.drawable.no_cover)
        // Rows that were scrolled past are not loaded.
        if (url != null && ready == null) {
            load(url, size, { view.tag == url }) { if (view.tag == url) view.setImageBitmap(it) }
        }
    }

    /** Give the cover to [done] on the main thread. Nothing comes when it cannot be loaded. */
    fun load(url: String, size: Size, needed: () -> Boolean = { true }, done: (Bitmap) -> Unit) {
        memory[key(url, size)]?.let { return done(it) }
        val api = api() ?: return
        worker.execute {
            if (!needed()) return@execute
            val cover = try {
                read(api, url, size)
            } catch (_: IOException) {
                null
            } ?: return@execute
            memory.put(key(url, size), cover)
            main.post { done(cover) }
        }
    }

    /** Size of the saved covers in bytes. */
    fun size(): Long = dir.listFiles().orEmpty().sumOf { it.length() }

    fun clear() {
        memory.evictAll()
        dir.deleteRecursively()
    }

    private fun read(api: Api, url: String, size: Size): Bitmap {
        // The URL names the track and the version of its cover.
        val file = dir.resolve(url.replace(Regex("[^A-Za-z0-9]"), "_").trim('_') + ".jpg")
        if (size == Size.THUMB && file.isFile) return decode(ImageDecoder.createSource(file), size)
        val bytes = try {
            api.cover(url)
        } catch (error: IOException) {
            // Without a network a small cover is better than none.
            if (file.isFile) return decode(ImageDecoder.createSource(file), size)
            throw error
        }
        val cover = decode(ImageDecoder.createSource(ByteBuffer.wrap(bytes)), size)
        if (size == Size.THUMB) save(cover, file)
        return cover
    }

    private fun decode(source: ImageDecoder.Source, size: Size): Bitmap =
        ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            // The media session sends the pixels to the system.
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val (width, height) = info.size.width to info.size.height
            val side = minOf(width, height)
            if (side > size.pixels) {
                decoder.setTargetSize(width * size.pixels / side, height * size.pixels / side)
            }
        }

    private fun save(cover: Bitmap, file: File) {
        // A full disk must not hide the cover.
        runCatching {
            dir.mkdirs()
            val part = File.createTempFile("cover", ".part", dir)
            part.outputStream().use { cover.compress(Bitmap.CompressFormat.JPEG, 90, it) }
            if (!part.renameTo(file)) part.delete()
        }
    }

    private fun key(url: String, size: Size) = "$size $url"

    private companion object {
        const val LOADS = 4
    }
}
