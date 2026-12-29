package io.github.northis.soundmini.login

private val jwt = Regex("""[A-Za-z0-9_=-]+\.[A-Za-z0-9_=-]+\.[A-Za-z0-9_=-]+""")

/**
 * The token from `soundmini://callback?token=…`, or null. Any app or page can
 * open such a link, so only a well-formed token is taken.
 */
internal fun tokenFromCallback(link: String): String? {
    if (link.substringBefore('?').trimEnd('/').lowercase() != "soundmini://callback") return null
    return link.substringAfter('?', "").substringBefore('#').split('&')
        .firstOrNull { it.startsWith("token=") }
        ?.removePrefix("token=")
        ?.takeIf(jwt::matches)
}
