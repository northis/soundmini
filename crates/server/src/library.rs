//! Playlists and tracks: lists, lookup and rescan.

use crate::response::{error_response, json_no_store};
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use soundmini_core::covers::COVER_CACHE_VERSION;
use soundmini_core::db::{PlaylistRow, TrackRow};
use soundmini_core::library::ScanReport;
use std::collections::HashMap;
use std::sync::Arc;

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

/// Write the result of a scan and all its warnings to the log.
pub(crate) fn log_report(r: &ScanReport) {
    eprintln!(
        "Library reconciled: {} playlists, {} tracks (+{} ~{} -{} ={}) in {:.2}s",
        r.playlists, r.tracks, r.added, r.updated, r.removed, r.unchanged, r.elapsed_s
    );
    for warning in &r.warnings {
        eprintln!("Library scan warning: {warning}");
    }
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

pub(crate) fn playlist_or_404(state: &AppState, id: i64) -> Result<PlaylistRow, Response> {
    match state.store.get_playlist(id) {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(error_response(StatusCode::NOT_FOUND, "Playlist not found")),
        Err(err) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            err.to_string(),
        )),
    }
}

pub(crate) fn track_or_404(
    state: &AppState,
    playlist_id: i64,
    track_id: i64,
) -> Result<TrackRow, Response> {
    match state.store.get_track(playlist_id, track_id) {
        Ok(Some(t)) => Ok(t),
        Ok(None) => Err(error_response(StatusCode::NOT_FOUND, "Track not found")),
        Err(err) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            err.to_string(),
        )),
    }
}

pub(crate) async fn playlists(State(state): State<Arc<AppState>>) -> Response {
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

pub(crate) async fn tracks(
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

pub(crate) async fn refresh(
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
            log_report(&report);
            Json(json!({ "ok": true, "report": report_json(&report) })).into_response()
        }
        Ok(Err(err)) => error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

pub(crate) async fn refresh_playlist(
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
            log_report(&report);
            Json(json!({ "ok": true, "report": report_json(&report) })).into_response()
        }
        Ok(Err(err)) => error_response(StatusCode::NOT_FOUND, err.to_string()),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}
