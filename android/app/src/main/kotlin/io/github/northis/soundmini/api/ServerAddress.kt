package io.github.northis.soundmini.api

/** The server address by the rules of `config.rs` in the Windows player. */
object ServerAddress {
    private const val OCTET = """(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)"""
    private val ipv4 = Regex("""$OCTET(\.$OCTET){3}""")
    private val localSuffixes = listOf(".local", ".lan", ".home", ".internal", ".home.arpa")

    /**
     * The base URL for an [input] as the user typed it, or null without a host.
     * `http://` stays only where it can be meant: a public name without a port
     * is served by HTTPS.
     */
    fun baseUrl(input: String): String? {
        val text = input.trim()
        val scheme = text.substringBefore("://", "").lowercase()
        val host = text.substringAfter("://").split('/', '?', '#').first()
        // '@' would make the real host differ from the one the user sees.
        if (host.isEmpty() || host.any { it.isWhitespace() || it == '@' || it == '\\' }) return null
        val http = when (scheme) {
            "http" -> isLocal(host) || ':' in host
            "https" -> false
            else -> isLocal(host)
        }
        return if (http) "http://$host" else "https://$host"
    }

    /** An IP address or a name that only a local network knows. */
    private fun isLocal(address: String): Boolean {
        if (address.startsWith("[")) return true
        val host = address.substringBefore(':').lowercase()
        return ipv4.matches(host) || '.' !in host || localSuffixes.any { host.endsWith(it) }
    }
}
