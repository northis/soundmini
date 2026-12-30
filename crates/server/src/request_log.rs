//! One log line for each request: who asked for what, the answer and the time.

use crate::response::ErrorDetail;
use axum::extract::Request;
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::Response;
use std::fmt::Write;
use std::time::{Duration, Instant};

pub(crate) async fn log_request(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let (method, uri) = (request.method().clone(), request.uri().clone());
    let headers = request.headers().clone();
    let response = next.run(request).await;
    let detail = response.extensions().get::<ErrorDetail>();
    let status = response.status();
    if let Some(line) = line(&method, &uri, &headers, status, detail, started.elapsed()) {
        eprintln!("{line}");
    }
    response
}

/// The query, the cookies and the other headers can hold tokens: they stay out.
fn line(
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    status: StatusCode,
    detail: Option<&ErrorDetail>,
    elapsed: Duration,
) -> Option<String> {
    // Docker asks every 30 seconds.
    if uri.path() == "/api/health" && status.is_success() {
        return None;
    }
    let header = |name| headers.get(name).and_then(|v| v.to_str().ok());
    let mut line = format!(
        "{method} {} {} {}ms",
        uri.path(),
        status.as_u16(),
        elapsed.as_millis()
    );
    if let Some(range) = header(header::RANGE) {
        let _ = write!(line, " range={range:?}");
    }
    let client = header(header::USER_AGENT).unwrap_or("unknown");
    let _ = write!(line, " client={client:?}");
    if let Some(ErrorDetail(detail)) = detail {
        let _ = write!(line, " error={detail:?}");
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches: a token in the log, a lost reason and a log full of health checks.
    #[test]
    fn a_line_has_the_client_and_the_reason_but_no_secrets() {
        let mut headers = HeaderMap::new();
        headers.insert("user-agent", "Player/1".parse().unwrap());
        headers.insert("range", "bytes=0-9".parse().unwrap());
        headers.insert("cookie", "CF_Authorization=secret".parse().unwrap());
        let log = |uri: &'static str, status, detail: Option<&str>| {
            let detail = detail.map(|text| ErrorDetail(text.into()));
            line(
                &Method::GET,
                &Uri::from_static(uri),
                &headers,
                status,
                detail.as_ref(),
                Duration::from_millis(12),
            )
        };
        assert_eq!(
            log("/api/x?token=secret", StatusCode::NOT_FOUND, Some("a\nb")).unwrap(),
            r#"GET /api/x 404 12ms range="bytes=0-9" client="Player/1" error="a\nb""#
        );
        assert_eq!(log("/api/health", StatusCode::OK, None), None);
        assert!(log("/api/health", StatusCode::FORBIDDEN, None).is_some());
    }
}
