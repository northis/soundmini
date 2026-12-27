//! Soundmini web server: JSON API, audio streaming, covers and the PWA shell.

use anyhow::Result;
use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{middleware, Json, Router};
use serde_json::{json, Value};
use soundmini_core::config::Config;
use soundmini_core::covers::{CoverCache, CoverResult, COVER_CACHE_VERSION};
use soundmini_core::db::{LibraryStore, PlaylistRow, TrackRow};
use soundmini_core::library::{LibraryScanner, ScanReport};
use soundmini_core::settings::WebSettings;
use soundmini_core::sync::{run_sync, SyncProgress};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct AppState {
    settings: WebSettings,
    store: Arc<LibraryStore>,
    scanner: Arc<LibraryScanner>,
    covers: Arc<CoverCache>,
    config: Config,
    sync_available: bool,
    jobs: Arc<Mutex<HashMap<i64, SyncJob>>>,
    running: Arc<Mutex<Option<i64>>>,
}

#[derive(Debug, Clone)]
struct SyncJob {
    playlist_id: i64,
    state: String,
    phase: String,
    total: usize,
    completed: usize,
    current_artist: String,
    current_title: String,
    added: usize,
    failed: usize,
    limit_reached: bool,
    error: Option<String>,
    started_at: String,
    finished_at: Option<String>,
}

fn playlist_json(p: &PlaylistRow, sync_available: bool) -> Value {
    json!({
        "id": p.id,
        "name": p.name,
        "folder_name": p.folder_name,
        "syncable": p.syncable,
        "readonly": !p.syncable,
        "track_count": p.track_count,
        "last_scanned_at": p.last_scanned_at,
        "last_scan_error": p.last_scan_error,
        "last_synced_at": p.last_synced_at,
        "last_sync_status": p.last_sync_status,
        "last_sync_error": p.last_sync_error,
        "sync_available": sync_available,
    })
}

fn track_json(playlist_id: i64, t: &TrackRow) -> Value {
    let version = urlencoding::encode(&t.etag);
    // One URL per picture: the clients cache by URL, so an album loads it once.
    let cover_url = match &t.cover_hash {
        _ if !t.has_cover => None,
        Some(hash) => Some(format!("/api/covers/{hash}?v={COVER_CACHE_VERSION}")),
        None => Some(format!(
            "/api/playlists/{playlist_id}/tracks/{}/cover?v={COVER_CACHE_VERSION}-{version}",
            t.id
        )),
    };
    json!({
        "id": t.id,
        "number": t.number,
        "position": t.position,
        "title": t.title,
        "artists": t.artists,
        "artist": t.artists.join(", "),
        "album": t.album,
        "year": t.year,
        "duration_s": t.duration_s,
        "format": t.format,
        "bitrate_kbps": t.bitrate_kbps,
        "sample_rate_hz": t.sample_rate_hz,
        "size_bytes": t.size_bytes,
        "etag": t.etag,
        "has_cover": t.has_cover,
        "cover_url": cover_url,
        "audio_url": format!("/api/playlists/{playlist_id}/tracks/{}/audio?v={version}", t.id),
    })
}

fn report_json(r: &ScanReport) -> Value {
    json!({
        "playlists": r.playlists,
        "tracks": r.tracks,
        "added": r.added,
        "updated": r.updated,
        "removed": r.removed,
        "unchanged": r.unchanged,
        "covers": r.covers,
        "warnings": r.warnings,
        "elapsed_s": r.elapsed_s,
    })
}

fn json_no_store(value: Value) -> Response {
    let mut response = Json(value).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn error_response(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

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

async fn require_write_middleware(request: Request, next: middleware::Next) -> Response {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        if let Err(response) = check_write(request.headers()) {
            return response;
        }
    }
    next.run(request).await
}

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

async fn index(State(state): State<Arc<AppState>>) -> Response {
    let _ = &state;
    file_response(
        &static_dir().join("index.html"),
        "text/html; charset=utf-8",
        "no-cache",
    )
}

async fn login() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    response
        .headers_mut()
        .insert(header::LOCATION, HeaderValue::from_static("/"));
    response
}

/// Last step of the desktop client login: hand the Access session over to the
/// app through its URI scheme. The request reaches this handler only after
/// Access let it through; the target scheme is fixed, so the token cannot be
/// sent anywhere else.
async fn app_login(headers: HeaderMap) -> Response {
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

async fn favicon_ico() -> Response {
    file_response(
        &static_dir().join("icons").join("apple-touch-icon-180.png"),
        "image/png",
        "public, max-age=86400",
    )
}

async fn favicon_svg() -> Response {
    file_response(
        &static_dir().join("favicon.svg"),
        "image/svg+xml",
        "public, max-age=86400",
    )
}

async fn manifest() -> Response {
    file_response(
        &static_dir().join("manifest.webmanifest"),
        "application/manifest+json",
        "no-cache",
    )
}

async fn service_worker() -> Response {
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

async fn static_file(axum::extract::Path(path): axum::extract::Path<String>) -> Response {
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

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn version() -> Json<Value> {
    // SOUNDSAVE_VERSION is set from the release tag (`v0.1.18`); keep the bare
    // number so `tag`/`version` never come out as `vv0.1.18`.
    let version = env_or_builtin("SOUNDSAVE_VERSION", env!("CARGO_PKG_VERSION"));
    let version = version.trim_start_matches('v').to_string();
    let commit = env_or_builtin("SOUNDSAVE_COMMIT", env!("CARGO_PKG_COMMIT"));
    let short: String = commit.chars().take(7).collect();
    // The repo baked in at build time is the fork that built this binary.
    let repo_url = std::env::var("SOUNDSAVE_REPO_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| format!("https://github.com/{}", env!("CARGO_PKG_REPO")));
    let repo_url = repo_url.trim_end_matches('/').to_string();
    Json(json!({
        "version": version,
        "commit": commit.clone(),
        "short": short,
        "commit_url": if commit.is_empty() { String::new() } else { format!("{repo_url}/commit/{commit}") },
        "commit_date": std::env::var("SOUNDSAVE_COMMIT_DATE").unwrap_or_default(),
        "dirty": false,
        "repo_url": repo_url,
        "tag": format!("v{version}"),
        "tag_url": format!("{repo_url}/releases/tag/v{version}"),
        "created": std::env::var("SOUNDSAVE_CREATED").unwrap_or_default(),
    }))
}

fn env_or_builtin(name: &str, fallback: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

async fn playlists(State(state): State<Arc<AppState>>) -> Response {
    let rows = match state.store.list_playlists(false) {
        Ok(rows) => rows,
        Err(err) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    json_no_store(json!({
        "playlists": rows.iter().map(|p| playlist_json(p, state.sync_available)).collect::<Vec<_>>(),
        "main_playlist": state.settings.import.then(|| state.settings.main_playlist_name()),
        "sync_available": state.sync_available,
    }))
}

async fn diag(State(_state): State<Arc<AppState>>, body: String) -> Response {
    let text: String = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("text")
                .and_then(|t| t.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();
    eprintln!(
        "Client diagnostics:\n{}",
        text.chars().take(200_000).collect::<String>()
    );
    Json(json!({ "ok": true })).into_response()
}

async fn refresh(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let force = q
        .get("force")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let covers = q
        .get("covers")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let scanner = state.scanner.clone();
    match tokio::task::spawn_blocking(move || scanner.reconcile(force, covers)).await {
        Ok(Ok(report)) => {
            Json(json!({ "ok": true, "report": report_json(&report) })).into_response()
        }
        Ok(Err(err)) => error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

fn playlist_or_404(state: &AppState, id: i64) -> Result<PlaylistRow, Response> {
    match state.store.get_playlist(id) {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(error_response(StatusCode::NOT_FOUND, "Playlist not found")),
        Err(err) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            err.to_string(),
        )),
    }
}

fn track_or_404(state: &AppState, playlist_id: i64, track_id: i64) -> Result<TrackRow, Response> {
    match state.store.get_track(playlist_id, track_id) {
        Ok(Some(t)) => Ok(t),
        Ok(None) => Err(error_response(StatusCode::NOT_FOUND, "Track not found")),
        Err(err) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            err.to_string(),
        )),
    }
}

async fn refresh_playlist(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let playlist = match playlist_or_404(&state, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let force = q
        .get("force")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let covers = q
        .get("covers")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let scanner = state.scanner.clone();
    let folder = playlist.folder_name.clone();
    match tokio::task::spawn_blocking(move || scanner.reconcile_playlist(&folder, force, covers))
        .await
    {
        Ok(Ok(report)) => {
            Json(json!({ "ok": true, "report": report_json(&report) })).into_response()
        }
        Ok(Err(err)) => error_response(StatusCode::NOT_FOUND, err.to_string()),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

async fn tracks(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let playlist = match playlist_or_404(&state, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let rows = match state.store.tracks_for_playlist(id) {
        Ok(rows) => rows,
        Err(err) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    let total = rows.len();
    let offset: usize = q.get("offset").and_then(|v| v.parse().ok()).unwrap_or(0);
    let limit: Option<usize> = q
        .get("limit")
        .and_then(|v| v.parse().ok())
        .map(|l: usize| l.clamp(1, 10_000));
    let page: Vec<&TrackRow> = rows
        .iter()
        .skip(offset)
        .take(limit.unwrap_or(usize::MAX))
        .collect();
    json_no_store(json!({
        "playlist": playlist_json(&playlist, state.sync_available),
        "tracks": page.iter().map(|t| track_json(id, t)).collect::<Vec<_>>(),
        "total": total,
        "offset": offset,
    }))
}

async fn cover(
    State(state): State<Arc<AppState>>,
    axum::extract::Path((playlist_id, track_id)): axum::extract::Path<(i64, i64)>,
) -> Response {
    let playlist = match playlist_or_404(&state, playlist_id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let track = match track_or_404(&state, playlist_id, track_id) {
        Ok(t) => t,
        Err(r) => return r,
    };
    if !track.has_cover {
        return error_response(StatusCode::NOT_FOUND, "No embedded cover");
    }
    let path = match state.scanner.track_path(&playlist, &track) {
        Ok(p) => p,
        Err(err) => return error_response(StatusCode::NOT_FOUND, err.to_string()),
    };
    let covers = state.covers.clone();
    let folder = playlist.folder_name.clone();
    let old_hash = track.cover_hash.clone();
    let result =
        tokio::task::spawn_blocking(move || covers.get(&path, &folder, old_hash.as_deref()))
            .await
            .ok()
            .flatten();
    let Some(result) = result else {
        return error_response(StatusCode::NOT_FOUND, "No embedded cover");
    };
    if track.cover_hash.as_deref() != Some(result.cover_hash.as_str()) {
        let _ = state.store.set_cover_hash(track.id, &result.cover_hash);
    }
    cover_response(&result)
}

/// The cover shared by all tracks with this hash.
async fn shared_cover(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(hash): axum::extract::Path<String>,
) -> Response {
    let find = move || {
        let tracks = state.store.tracks_with_cover(&hash).ok()?;
        tracks.iter().find_map(|track| {
            let playlist = state.store.get_playlist(track.playlist_id).ok()??;
            let path = state.scanner.track_path(&playlist, track).ok()?;
            let result = state
                .covers
                .get(&path, &playlist.folder_name, Some(&hash))?;
            // The file may have got another cover since the scan.
            (result.cover_hash == hash).then_some(result)
        })
    };
    match tokio::task::spawn_blocking(find).await.ok().flatten() {
        Some(result) => cover_response(&result),
        None => error_response(StatusCode::NOT_FOUND, "Cover not found"),
    }
}

fn cover_response(result: &CoverResult) -> Response {
    let bytes = match std::fs::read(&result.path) {
        Ok(b) => b,
        Err(_) => return error_response(StatusCode::NOT_FOUND, "No embedded cover"),
    };
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&result.media_type)
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    if let Ok(etag) = HeaderValue::from_str(&format!("\"{}\"", result.cover_hash)) {
        response.headers_mut().insert(header::ETAG, etag);
    }
    response
}

fn parse_range(header_value: Option<&str>, size: i64) -> Result<Option<(i64, i64)>, ()> {
    let Some(value) = header_value else {
        return Ok(None);
    };
    let lower = value.to_lowercase();
    if !lower.starts_with("bytes=") {
        return Ok(None);
    }
    let spec = value[6..].trim();
    if spec.is_empty() || spec.contains(',') {
        return Err(());
    }
    let (start_raw, end_raw) = spec.split_once('-').ok_or(())?;
    if start_raw.is_empty() {
        let suffix: i64 = end_raw.parse().map_err(|_| ())?;
        if suffix <= 0 || size <= 0 {
            return Err(());
        }
        let start = (size - suffix).max(0);
        return Ok(Some((start, size - 1)));
    }
    let start: i64 = start_raw.parse().map_err(|_| ())?;
    let end: i64 = if end_raw.is_empty() {
        size - 1
    } else {
        end_raw.parse().map_err(|_| ())?
    };
    if size <= 0 || start < 0 || start >= size || end < start {
        return Err(());
    }
    Ok(Some((start, end.min(size - 1))))
}

fn format_http_date(time: std::time::SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Utc> = time.into();
    dt.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

async fn audio(
    State(state): State<Arc<AppState>>,
    axum::extract::Path((playlist_id, track_id)): axum::extract::Path<(i64, i64)>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    method: Method,
) -> Response {
    let playlist = match playlist_or_404(&state, playlist_id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let track = match track_or_404(&state, playlist_id, track_id) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let path = match state.scanner.track_path(&playlist, &track) {
        Ok(p) => p,
        Err(err) => return error_response(StatusCode::NOT_FOUND, err.to_string()),
    };
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return error_response(StatusCode::NOT_FOUND, "Track is missing on disk"),
    };
    let size = meta.len() as i64;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0);
    let etag = format!(
        "\"{}\"",
        soundmini_core::metadata::etag_for_stat(size, mtime_ns)
    );
    let last_modified = meta.modified().map(format_http_date).unwrap_or_default();
    let media_type = soundmini_core::metadata::mime_for_path(&path);
    let download = q.get("download").map(|v| v == "1").unwrap_or(false);

    let mut base = HeaderMap::new();
    base.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&etag) {
        base.insert(header::ETAG, v);
    }
    if let Ok(v) = HeaderValue::from_str(&last_modified) {
        base.insert(header::LAST_MODIFIED, v);
    }
    base.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    base.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );

    if let Some(inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        let matched = inm.trim() == "*" || inm.split(',').any(|part| part.trim() == etag);
        if matched {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            for (k, v) in base.iter() {
                response.headers_mut().insert(k.clone(), v.clone());
            }
            return response;
        }
    }

    let mut range_header: Option<String> = if download {
        None
    } else {
        headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
    };
    if range_header.is_some() {
        if let Some(if_range) = headers.get(header::IF_RANGE).and_then(|v| v.to_str().ok()) {
            if if_range.trim() != etag && if_range.trim() != last_modified {
                range_header = None;
            }
        }
    }
    let requested = match parse_range(range_header.as_deref(), size) {
        Ok(r) => r,
        Err(()) => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            for (k, v) in base.iter() {
                response.headers_mut().insert(k.clone(), v.clone());
            }
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
            return response;
        }
    };
    let (start, end) = requested.unwrap_or((0, size - 1));
    let length = if size > 0 {
        (end - start + 1).max(0)
    } else {
        0
    };
    let status = if requested.is_some() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    for (k, v) in base.iter() {
        response.headers_mut().insert(k.clone(), v.clone());
    }
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
    h.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&length.to_string()).unwrap(),
    );
    if requested.is_some() {
        h.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")).unwrap(),
        );
    }
    if download {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let encoded = urlencoding::encode(&name);
        h.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&format!("attachment; filename*=UTF-8''{encoded}")).unwrap(),
        );
    }
    if method == Method::HEAD || length == 0 {
        return response;
    }
    use tokio::io::AsyncSeekExt;
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(_) => return error_response(StatusCode::NOT_FOUND, "Track is missing on disk"),
    };
    if file
        .seek(std::io::SeekFrom::Start(start as u64))
        .await
        .is_err()
    {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "seek failed");
    }
    let stream = async_stream(file, length);
    *response.body_mut() = Body::from_stream(stream);
    response
}

fn async_stream(
    file: tokio::fs::File,
    length: i64,
) -> impl futures_core::Stream<Item = Result<bytes::Bytes, std::io::Error>> {
    let initial = Some((file, length));
    futures_util::stream::unfold(initial, |state| async move {
        let (mut file, remaining) = state?;
        if remaining <= 0 {
            return None;
        }
        let mut buf = vec![0u8; remaining.min(64 * 1024) as usize];
        use tokio::io::AsyncReadExt;
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((
                    Ok(bytes::Bytes::from(buf)),
                    Some((file, remaining - n as i64)),
                ))
            }
            Err(err) => Some((Err(err), None)),
        }
    })
}

async fn start_sync(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Response {
    let playlist = match playlist_or_404(&state, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    if !playlist.syncable {
        return error_response(StatusCode::FORBIDDEN, "This playlist is read-only");
    }
    if !state.sync_available {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "YANDEX_TOKEN and PLAYLIST_URL are required for sync",
        );
    }
    {
        let mut running = state.running.lock().unwrap();
        if running.is_some() {
            return error_response(StatusCode::CONFLICT, "Another sync is already running");
        }
        *running = Some(id);
    }
    let job = SyncJob {
        playlist_id: id,
        state: "running".into(),
        phase: "fetching".into(),
        total: 0,
        completed: 0,
        current_artist: String::new(),
        current_title: String::new(),
        added: 0,
        failed: 0,
        limit_reached: false,
        error: None,
        started_at: soundmini_core::db::now_iso(),
        finished_at: None,
    };
    state.jobs.lock().unwrap().insert(id, job.clone());
    let state_clone = state.clone();
    tokio::spawn(async move {
        let jobs = state_clone.jobs.clone();
        let progress_job = job.clone();
        let progress = Arc::new(move |p: SyncProgress| {
            if let Some(entry) = jobs.lock().unwrap().get_mut(&progress_job.playlist_id) {
                entry.phase = p.phase;
                entry.total = p.total;
                entry.completed = p.completed;
                entry.current_artist = p.current_artist;
                entry.current_title = p.current_title;
                entry.added = p.added;
                entry.failed = p.failed;
                entry.limit_reached = p.limit_reached;
            }
        });
        let mut config = state_clone.config.clone();
        if let Ok(Some(main)) = state_clone.store.get_playlist(id) {
            if let Ok(path) = state_clone.settings.playlist_path(&main.folder_name) {
                config.target_dir = path;
            }
        }
        let outcome = run_sync(&config, false, None, Some(progress)).await;
        match outcome {
            Ok(result) => {
                let _ = state_clone.store.record_sync(id, "ok", None);
                let scanner = state_clone.scanner.clone();
                let _ = tokio::task::spawn_blocking(move || scanner.reconcile(false, false)).await;
                if let Some(entry) = state_clone.jobs.lock().unwrap().get_mut(&id) {
                    entry.state = "done".into();
                    entry.phase = "done".into();
                    entry.total = result.total_new;
                    entry.added = result.added;
                    entry.failed = result.failed;
                    entry.limit_reached = result.limit_reached;
                    entry.finished_at = Some(soundmini_core::db::now_iso());
                }
            }
            Err(err) => {
                let _ = state_clone
                    .store
                    .record_sync(id, "error", Some(&err.to_string()));
                if let Some(entry) = state_clone.jobs.lock().unwrap().get_mut(&id) {
                    entry.state = "error".into();
                    entry.phase = "error".into();
                    entry.error = Some(err.to_string());
                    entry.finished_at = Some(soundmini_core::db::now_iso());
                }
            }
        }
        *state_clone.running.lock().unwrap() = None;
    });
    let mut response = Json(job_value(
        &state.jobs.lock().unwrap().get(&id).cloned().unwrap(),
    ))
    .into_response();
    *response.status_mut() = StatusCode::ACCEPTED;
    response
}

fn job_value(job: &SyncJob) -> Value {
    json!({
        "playlist_id": job.playlist_id,
        "state": job.state,
        "phase": job.phase,
        "total": job.total,
        "completed": job.completed,
        "current_artist": job.current_artist,
        "current_title": job.current_title,
        "added": job.added,
        "failed": job.failed,
        "limit_reached": job.limit_reached,
        "error": job.error,
        "started_at": job.started_at,
        "finished_at": job.finished_at,
    })
}

async fn sync_status(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Response {
    if let Some(job) = state.jobs.lock().unwrap().get(&id) {
        return json_no_store(job_value(job));
    }
    let playlist = match playlist_or_404(&state, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    json_no_store(json!({
        "playlist_id": id,
        "state": playlist.last_sync_status.clone().unwrap_or_else(|| "idle".into()),
        "phase": "idle",
        "total": 0,
        "completed": 0,
        "current_artist": "",
        "current_title": "",
        "added": 0,
        "failed": 0,
        "limit_reached": false,
        "error": playlist.last_sync_error,
        "started_at": "",
        "finished_at": playlist.last_synced_at,
    }))
}

async fn fallback() -> Response {
    error_response(StatusCode::NOT_FOUND, "Not found")
}

pub const VERSION: &str = env!("CARGO_PKG_SVERSION");
pub const COMMIT: &str = env!("CARGO_PKG_COMMIT");

pub fn print_version() {
    let version = env_or_builtin("SOUNDSAVE_VERSION", VERSION);
    let commit = env_or_builtin("SOUNDSAVE_COMMIT", COMMIT);
    println!("soundmini-server {version} ({commit})");
    println!("description: Soundmini web player and API for a local music library");
    println!("source: https://github.com/{}", env!("CARGO_PKG_REPO"));
}

fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/login", get(login))
        .route("/favicon.ico", get(favicon_ico))
        .route("/favicon.svg", get(favicon_svg))
        .route("/manifest.webmanifest", get(manifest))
        .route("/sw.js", get(service_worker))
        .route("/static/*path", get(static_file))
        .route("/api/health", get(health))
        .route("/api/version", get(version))
        .route("/api/app-login", get(app_login))
        .route("/api/playlists", get(playlists))
        .route("/api/diag", post(diag))
        .route("/api/refresh", post(refresh))
        .route("/api/playlists/:id/refresh", post(refresh_playlist))
        .route("/api/playlists/:id/tracks", get(tracks))
        .route("/api/playlists/:id/tracks/:track_id/cover", get(cover))
        .route("/api/covers/:hash", get(shared_cover))
        .route(
            "/api/playlists/:id/tracks/:track_id/audio",
            get(audio).head(audio),
        )
        .route("/api/playlists/:id/sync", post(start_sync).get(sync_status))
        .layer(middleware::from_fn(require_write_middleware))
        .fallback(fallback)
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<()> {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        print_version();
        return Ok(());
    }
    if std::env::args().any(|a| a == "--healthcheck") {
        let port = Config::load(None, false)
            .map(|c| c.web_port)
            .unwrap_or(8765);
        let url = format!("http://127.0.0.1:{port}/api/health");
        let ok = reqwest::get(&url)
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        std::process::exit(if ok { 0 } else { 1 });
    }
    let config = Config::load(None, true)?;
    let settings = WebSettings::from_config(&config)?;
    settings.ensure()?;
    let store = LibraryStore::new(settings.db_path());
    store.init()?;
    let scanner = Arc::new(LibraryScanner::new(
        settings.clone(),
        LibraryStore::new(settings.db_path()),
    ));
    let covers = Arc::new(CoverCache::new(settings.covers_dir())?);
    let removed = covers.cleanup_legacy();
    if removed > 0 {
        eprintln!("Removed {removed} obsolete cover cache files");
    }
    let scan_scanner = scanner.clone();
    let report =
        tokio::task::spawn_blocking(move || scan_scanner.reconcile(false, false)).await??;
    eprintln!(
        "Web library: music={}, import from Yandex Music: {}",
        settings.music_dir.display(),
        match (settings.import, config.yandex_token.is_some()) {
            (false, _) => "off".to_string(),
            (true, true) => format!("into {:?}", settings.main_playlist_name()),
            (true, false) => "YANDEX_TOKEN is not set".to_string(),
        }
    );
    eprintln!(
        "Library reconciled: {} playlists, {} tracks (+{} ~{} -{} ={}) in {:.2}s",
        report.playlists,
        report.tracks,
        report.added,
        report.updated,
        report.removed,
        report.unchanged,
        report.elapsed_s
    );
    let sync_available = config.yandex_token.is_some() && config.playlist_url.is_some();
    let state = Arc::new(AppState {
        settings: settings.clone(),
        store: Arc::new(store),
        scanner,
        covers,
        config,
        sync_available,
        jobs: Arc::new(Mutex::new(HashMap::new())),
        running: Arc::new(Mutex::new(None)),
    });

    let addr: SocketAddr = format!("{}:{}", settings.host, settings.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("Listening on http://{addr}");
    axum::serve(listener, router(state)).await?;
    Ok(())
}

#[cfg(test)]
mod api_tests;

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
