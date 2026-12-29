package io.github.northis.soundmini.login

import org.json.JSONObject
import java.util.Base64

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

/** Who is logged in, for the settings only: the server checks the token, the app does not. */
internal fun emailOf(token: String): String? = runCatching {
    val claims = String(Base64.getUrlDecoder().decode(token.split('.')[1]))
    JSONObject(claims).getString("email").ifEmpty { null }
}.getOrNull()
