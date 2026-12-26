//! Cloudflare Access token handling: dialog URL, callback parsing, JWT payload.

/// The URI scheme the installer registers; Access returns to `soundmini://callback`.
pub const SCHEME: &str = "soundmini";

/// Browser URL that starts the Access login and brings the token back:
/// sitehub answers `/__app/callback?redirect=soundmini://callback?...` with a
/// 302 to `soundmini://callback?token=<CF_Authorization>` (Traefik keeps the
/// other query parameters of the request).
pub fn login_url(domain: &str, state: &str) -> String {
    format!(
        "https://{}/__app/callback?redirect={}://callback&state={}",
        domain.trim_end_matches('/'),
        SCHEME,
        state
    )
}

/// Pull `token` out of a `soundmini://callback?token=...` URI.
/// Returning None means the URI is not ours (Windows also hands us other files).
pub fn parse_callback(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix(&format!("{SCHEME}://"))?;
    let (path, query) = rest.split_once('?')?;
    if !path.eq_ignore_ascii_case("callback") {
        return None;
    }
    for pair in query.split('&') {
        if let Some(token) = pair.strip_prefix("token=") {
            let decoded = url_decode(token);
            if !decoded.is_empty() {
                return Some(decoded);
            }
        }
    }
    None
}

fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(value) => {
                        out.push(value);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
        continue;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Claims of a `CF_Authorization` JWT we display. The signature is not checked:
/// the panel only shows who logged in, the gate validates the cookie.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TokenClaims {
    pub email: Option<String>,
    pub exp: Option<i64>,
    pub state: Option<String>,
}

pub fn decode_claims(token: &str) -> Option<TokenClaims> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64url_decode(payload)?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(TokenClaims {
        email: value
            .get("email")
            .and_then(|e| e.as_str())
            .map(|s| s.to_string()),
        exp: value.get("exp").and_then(|e| e.as_i64()),
        state: value
            .get("state")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string()),
    })
}

fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let mut padded = text.to_string();
    while !padded.len().is_multiple_of(4) {
        padded.push('=');
    }
    let swapped: String = padded
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    soundmini_core::dpapi::decode_b64(&swapped).ok()
}

/// `now` is unix seconds; None when the token carries no expiry.
pub fn is_expired(claims: &TokenClaims, now: i64) -> bool {
    matches!(claims.exp, Some(exp) if exp <= now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(payload: &str) -> String {
        let b64 = soundmini_core::dpapi::encode_b64(payload.as_bytes());
        let b64 = b64
            .replace('+', "-")
            .replace('/', "_")
            .trim_end_matches('=')
            .to_string();
        format!("header.{b64}.sig")
    }

    #[test]
    fn callback_token_and_claims() {
        let token = jwt(r#"{"email":"me@example.com","exp":4102444800}"#);
        let uri = format!("soundmini://callback?token={token}");
        let parsed = parse_callback(&uri).expect("token");
        assert_eq!(parsed, token);
        let claims = decode_claims(&parsed).unwrap();
        assert_eq!(claims.email.as_deref(), Some("me@example.com"));
        assert!(!is_expired(&claims, 1_800_000_000));
        assert!(is_expired(&claims, 4_102_444_801));
    }

    #[test]
    fn foreign_uris_are_ignored() {
        assert!(parse_callback("https://example.com/?token=x").is_none());
        assert!(parse_callback("soundmini://login?token=x").is_none());
        assert!(parse_callback("soundmini://callback").is_none());
        assert_eq!(
            parse_callback("soundmini://callback?token=a%2Bb").as_deref(),
            Some("a+b")
        );
    }

    #[test]
    fn login_url_points_at_the_sitehub_callback() {
        let url = login_url("sound.ups.baby", "http://127.0.0.1:47632");
        assert!(
            url.starts_with("https://sound.ups.baby/__app/callback?redirect=soundmini://callback")
        );
    }
}
