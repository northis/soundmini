package io.github.northis.soundmini.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException

class ReleaseTest {
    private val api = "https://api.github.com"

    private fun release(name: String = ASSET, url: String = "https://e.com/a", digest: String = "sha256:ab") =
        """{"tag_name":"v1.2.3","assets":[
            {"name":"soundmini-player-installer.exe","size":1,"digest":"sha256:ff","browser_download_url":"https://e.com/x"},
            {"name":"$name","size":9,"digest":"$digest","browser_download_url":"$url"}]}"""

    @Test
    fun `only the app of the release is taken`() {
        assertEquals(Release("1.2.3", "https://e.com/a", 9, "ab"), parseRelease(release(), api))
        assertNull(parseRelease(release(name = "other.apk"), api))
    }

    @Test
    fun `a file that cannot be checked is refused`() {
        listOf(
            release(url = "http://e.com/a"),
            release(url = "https:evil"),
            release(digest = "md5:ab"),
            release(digest = "sha256:ab").replace("\"digest\"", "\"other\""),
            "<html>",
        ).forEach { assertThrows(it, IOException::class.java) { parseRelease(it, api) } }
    }

    // The same examples as in version.rs.
    @Test
    fun `versions are compared as numbers`() {
        assertTrue(isNewer("v0.1.10", "0.1.9"))
        assertTrue(isNewer("1.0", "0.9.9"))
        listOf("0.1.0" to "v0.1.1", "v0.1.1" to "0.1.1", "0.2" to "0.2.0")
            .forEach { (a, b) -> assertTrue("$a $b", !isNewer(a, b)) }
    }

    @Test
    fun `the release workflow publishes the name that the app looks for`() {
        assertTrue(ASSET in File("../../.github/workflows/release.yml").readText())
    }
}
