package io.github.northis.soundmini.update

import org.json.JSONException
import org.json.JSONObject
import java.io.IOException

/** The name that the release workflow gives to the app. */
internal const val ASSET = "soundmini-player-android.apk"

data class Release(val version: String, val url: String, val size: Long, val sha256: String)

/**
 * The app in an answer of GitHub, or null when the release has none. [api] is the
 * address of the answer: the file must come from there or over HTTPS.
 */
internal fun parseRelease(body: String, api: String): Release? = try {
    val release = JSONObject(body)
    val assets = release.getJSONArray("assets")
    // Only the exact name: another asset is another program.
    (0 until assets.length()).map(assets::getJSONObject).find { it.getString("name") == ASSET }?.let {
        val url = it.getString("browser_download_url")
        val digest = it.getString("digest")
        if (!url.startsWith("https://") && !url.startsWith("$api/")) throw IOException("unexpected address")
        if (!digest.startsWith(SHA256)) throw IOException("unexpected digest")
        Release(release.getString("tag_name").removePrefix("v"), url, it.getLong("size"), digest.removePrefix(SHA256))
    }
} catch (error: JSONException) {
    throw IOException("bad release: ${error.message}")
}

/** Compares versions as numbers, like `version.rs`. */
internal fun isNewer(candidate: String, current: String): Boolean {
    val (new, old) = parts(candidate) to parts(current)
    val difference = (0 until maxOf(new.size, old.size))
        .map { new.getOrElse(it) { 0 } to old.getOrElse(it) { 0 } }
        .firstOrNull { (a, b) -> a != b } ?: return false
    return difference.first > difference.second
}

private fun parts(version: String) = version.removePrefix("v").split('.', '-', '+').map { it.toLongOrNull() ?: 0 }

private const val SHA256 = "sha256:"
