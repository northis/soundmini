//! Audio streaming with ranges, validators and downloads.

use crate::library::{playlist_or_404, track_or_404};
use crate::response::error_response;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use soundmini_platform::os_error::english;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

pub(crate) async fn audio(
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
        Err(err) => {
            log_file_error(&path, &err);
            return error_response(StatusCode::NOT_FOUND, "Track is missing on disk");
        }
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
        Err(err) => {
            log_file_error(&path, &err);
            return error_response(StatusCode::NOT_FOUND, "Track is missing on disk");
        }
    };
    if let Err(err) = file.seek(std::io::SeekFrom::Start(start as u64)).await {
        log_file_error(&path, &err);
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "seek failed");
    }
    let stream = async_stream(file, length, path);
    *response.body_mut() = Body::from_stream(stream);
    response
}

fn log_file_error(path: &Path, err: &std::io::Error) {
    eprintln!("Cannot read {}: {}", path.display(), english(err));
}

fn async_stream(
    file: tokio::fs::File,
    length: i64,
    path: PathBuf,
) -> impl futures_core::Stream<Item = Result<bytes::Bytes, std::io::Error>> {
    let initial = Some((file, length, path));
    futures_util::stream::unfold(initial, |state| async move {
        let (mut file, remaining, path) = state?;
        if remaining <= 0 {
            return None;
        }
        let mut buf = vec![0u8; remaining.min(64 * 1024) as usize];
        use tokio::io::AsyncReadExt;
        match file.read(&mut buf).await {
            Ok(0) => {
                eprintln!("{} ended {remaining} bytes too early", path.display());
                None
            }
            Ok(n) => {
                buf.truncate(n);
                Some((
                    Ok(bytes::Bytes::from(buf)),
                    Some((file, remaining - n as i64, path)),
                ))
            }
            Err(err) => {
                log_file_error(&path, &err);
                Some((Err(err), None))
            }
        }
    })
}
