//! Files of the PWA.

use crate::response::error_response;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

fn static_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SOUNDSAVE_STATIC_DIR") {
        return PathBuf::from(dir);
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_default();
    let beside = exe_dir.join("static");
    if beside.is_dir() {
        return beside;
    }
    let cwd = std::env::current_dir().unwrap_or_default().join("static");
    if cwd.is_dir() {
        return cwd;
    }
    beside
}

fn file_response(path: &FsPath, media_type: &str, cache_control: &str) -> Response {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut response = Response::new(Body::from(bytes));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_str(media_type)
                    .unwrap_or(HeaderValue::from_static("application/octet-stream")),
            );
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_str(cache_control)
                    .unwrap_or(HeaderValue::from_static("no-cache")),
            );
            response
        }
        Err(_) => error_response(StatusCode::NOT_FOUND, "Not found"),
    }
}

fn mime_for_static(path: &FsPath) -> &'static str {
    match path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("webmanifest") => "application/manifest+json",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

pub(crate) async fn index(State(state): State<Arc<AppState>>) -> Response {
    let _ = &state;
    file_response(
        &static_dir().join("index.html"),
        "text/html; charset=utf-8",
        "no-cache",
    )
}

pub(crate) async fn login() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    response
        .headers_mut()
        .insert(header::LOCATION, HeaderValue::from_static("/"));
    response
}

pub(crate) async fn favicon_ico() -> Response {
    file_response(
        &static_dir().join("icons").join("apple-touch-icon-180.png"),
        "image/png",
        "public, max-age=86400",
    )
}

pub(crate) async fn favicon_svg() -> Response {
    file_response(
        &static_dir().join("favicon.svg"),
        "image/svg+xml",
        "public, max-age=86400",
    )
}

pub(crate) async fn manifest() -> Response {
    file_response(
        &static_dir().join("manifest.webmanifest"),
        "application/manifest+json",
        "no-cache",
    )
}

pub(crate) async fn service_worker() -> Response {
    let mut response = file_response(
        &static_dir().join("sw.js"),
        "application/javascript",
        "no-cache",
    );
    response
        .headers_mut()
        .insert("Service-Worker-Allowed", HeaderValue::from_static("/"));
    response
}

pub(crate) async fn static_file(
    axum::extract::Path(path): axum::extract::Path<String>,
) -> Response {
    let base = static_dir();
    let mut resolved = base.clone();
    for part in path.split('/') {
        if part == ".." || part.is_empty() {
            return error_response(StatusCode::NOT_FOUND, "Not found");
        }
        resolved.push(part);
    }
    if !resolved.starts_with(&base) || !resolved.is_file() {
        return error_response(StatusCode::NOT_FOUND, "Not found");
    }
    let media = mime_for_static(&resolved);
    file_response(&resolved, media, "no-cache")
}
