//! Login of the native clients through Cloudflare Access.

use crate::response::error_response;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

/// Last step of the desktop client login: hand the Access session over to the
/// app through its URI scheme. The request reaches this handler only after
/// Access let it through; the target scheme is fixed, so the token cannot be
/// sent anywhere else.
pub(crate) async fn app_login(headers: HeaderMap) -> Response {
    let Some(token) = access_token(&headers) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "No Cloudflare Access session in the request",
        );
    };
    let location = format!("soundmini://callback?token={token}");
    (
        StatusCode::FOUND,
        [
            (header::LOCATION, location.as_str()),
            (header::CACHE_CONTROL, "no-store"),
        ],
    )
        .into_response()
}

/// The Access JWT: the cookie of the browser, else the header Access adds.
fn access_token(headers: &HeaderMap) -> Option<&str> {
    let cookie = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix("CF_Authorization="));
    let assertion = || headers.get("cf-access-jwt-assertion")?.to_str().ok();
    let is_jwt = |token: &&str| {
        token.split('.').count() == 3
            && token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.=".contains(&b))
    };
    cookie.filter(is_jwt).or_else(|| assertion().filter(is_jwt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn app_login_hands_the_access_token_to_the_app() {
        let mut headers = HeaderMap::new();
        assert_eq!(
            app_login(headers.clone()).await.status(),
            StatusCode::BAD_REQUEST
        );
        headers.insert("cf-access-jwt-assertion", "h.h.h".parse().unwrap());
        assert_eq!(access_token(&headers), Some("h.h.h"));
        headers.insert("cookie", "a=1; CF_Authorization=x&y".parse().unwrap());
        assert_eq!(access_token(&headers), Some("h.h.h"));
        headers.insert("cookie", "a=1; CF_Authorization=c.c-_.c".parse().unwrap());
        let response = app_login(headers).await;
        assert_eq!(response.status(), StatusCode::FOUND);
        assert_eq!(
            response.headers()[header::LOCATION],
            "soundmini://callback?token=c.c-_.c"
        );
    }
}
