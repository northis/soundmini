//! Cloudflare Access token handling: dialog URL, callback parsing, JWT payload.

/// The URI scheme the installer registers; Access returns to `soundmini://callback`.
pub const SCHEME: &str = "soundmini";

/// Browser URL that starts the login: Access asks the user to log in, then the
/// server answers with a redirect to `soundmini://callback?token=...`.
pub fn login_url(domain: &str) -> String {
    format!("https://{}/api/app-login", domain.trim_end_matches('/'))
}

/// Open *url* in a private window of the default browser. A browser whose switch
/// is unknown, or which does not start, gets the page in an ordinary window.
pub fn open_login(url: &str) {
    let private = default_browser().and_then(|exe| {
        let switch = private_switch(&exe)?;
        let mut browser = std::process::Command::new(exe);
        browser.arg(switch).arg(url).spawn().ok()
    });
    if private.is_some() {
        return;
    }
    let url = windows::core::HSTRING::from(url);
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            &url,
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

/// The program Windows starts for https links.
fn default_browser() -> Option<String> {
    use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE};
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let found = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_EXECUTABLE,
            windows::core::w!("https"),
            None,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    found.ok().ok()?;
    let end = buf.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// The switch that opens a private window. Windows has no common way to ask for
/// one, so each browser family is listed.
fn private_switch(exe: &str) -> Option<&'static str> {
    let path = exe.to_lowercase();
    match path.rsplit('\\').next()? {
        "chrome.exe" | "chromium.exe" | "brave.exe" | "vivaldi.exe" => Some("--incognito"),
        // These two have common file names, so the folder must match too.
        "browser.exe" if path.contains("\\yandex") => Some("--incognito"),
        "launcher.exe" if path.contains("\\opera") => Some("--private"),
        "opera.exe" => Some("--private"),
        "msedge.exe" => Some("--inprivate"),
        "firefox.exe" | "librewolf.exe" | "waterfox.exe" => Some("-private-window"),
        _ => None,
    }
}

/// Pull `token` out of a `soundmini://callback?token=...` URI.
/// Returning None means the URI is not ours (Windows also hands us other files).
pub fn parse_callback(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix(&format!("{SCHEME}://"))?;
    let (path, query) = rest.split_once('?')?;
    // Windows hands the URI over as `callback/?token=...`.
    if !path.trim_end_matches('/').eq_ignore_ascii_case("callback") {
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
    fn callback_with_the_slash_windows_adds() {
        let uri = "soundmini://callback/?token=a.b-_.c";
        assert_eq!(parse_callback(uri).as_deref(), Some("a.b-_.c"));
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
    fn private_switch_follows_the_browser() {
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        assert_eq!(private_switch(chrome), Some("--incognito"));
        let yandex = r"C:\Users\me\AppData\Local\Yandex\YandexBrowser\Application\browser.exe";
        assert_eq!(private_switch(yandex), Some("--incognito"));
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\MSEDGE.EXE";
        assert_eq!(private_switch(edge), Some("--inprivate"));
        // An unknown program must not get a switch it may misread.
        assert_eq!(private_switch(r"C:\Tools\browser.exe"), None);
    }
}
