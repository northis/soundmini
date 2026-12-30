//! Cover images of tracks.

use crate::library::{playlist_or_404, track_or_404};
use crate::response::error_response;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use soundmini_core::covers::CoverResult;
use soundmini_platform::os_error::english;
use std::sync::Arc;

pub(crate) async fn cover(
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
            .inspect_err(|err| eprintln!("Cover task failed: {err}"))
            .ok()
            .flatten();
    let Some(result) = result else {
        return error_response(StatusCode::NOT_FOUND, "No embedded cover");
    };
    if track.cover_hash.as_deref() != Some(result.cover_hash.as_str()) {
        if let Err(err) = state.store.set_cover_hash(track.id, &result.cover_hash) {
            eprintln!("Cannot save the cover hash of track {}: {err}", track.id);
        }
    }
    cover_response(&result)
}

/// The cover shared by all tracks with this hash.
pub(crate) async fn shared_cover(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(hash): axum::extract::Path<String>,
) -> Response {
    let find = move || {
        let log = |err: &dyn std::fmt::Display| eprintln!("Cover {hash}: {err}");
        let tracks = state.store.tracks_with_cover(&hash);
        let tracks = tracks.inspect_err(|err| log(err)).ok()?;
        tracks.iter().find_map(|track| {
            let playlist = state.store.get_playlist(track.playlist_id);
            let playlist = playlist.inspect_err(|err| log(err)).ok()??;
            let path = state.scanner.track_path(&playlist, track);
            let path = path.inspect_err(|err| log(err)).ok()?;
            let result = state
                .covers
                .get(&path, &playlist.folder_name, Some(&hash))?;
            // The file may have got another cover since the scan.
            if result.cover_hash != hash {
                log(&format!("{} has another cover now", track.filename));
                return None;
            }
            Some(result)
        })
    };
    match tokio::task::spawn_blocking(find).await {
        Ok(Some(result)) => cover_response(&result),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        Ok(None) => error_response(StatusCode::NOT_FOUND, "Cover not found"),
    }
}

fn cover_response(result: &CoverResult) -> Response {
    let bytes = match std::fs::read(&result.path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("Cannot read {}: {}", result.path.display(), english(&err));
            return error_response(StatusCode::NOT_FOUND, "No embedded cover");
        }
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
