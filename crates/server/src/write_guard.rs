//! Protection of the requests that change something.

use crate::response::error_response;
use axum::extract::Request;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware;
use axum::response::Response;

/// Reject cross-site writes even though Cloudflare Access is the outer gate.
fn check_write(headers: &HeaderMap) -> Result<(), Response> {
    let marker = headers
        .get("x-soundsave-request")
        .and_then(|v| v.to_str().ok());
    if marker != Some("1") {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "Missing X-Soundsave-Request header",
        ));
    }
    if let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) {
        let host = headers
            .get("host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let netloc = origin
            .split_once("://")
            .map(|(_, rest)| rest)
            .unwrap_or(origin);
        if netloc != host {
            return Err(error_response(
                StatusCode::FORBIDDEN,
                "Cross-origin request rejected",
            ));
        }
    }
    Ok(())
}

pub(crate) async fn require_write_middleware(request: Request, next: middleware::Next) -> Response {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        if let Err(response) = check_write(request.headers()) {
            return response;
        }
    }
    next.run(request).await
}
