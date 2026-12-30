//! Import from Yandex Music: start and progress.

use crate::library::{log_report, playlist_or_404};
use crate::response::{error_response, json_no_store};
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use soundmini_core::sync::{run_sync, SyncProgress};
use soundmini_platform::os_error::english;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub(crate) struct SyncJob {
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

pub(crate) async fn start_sync(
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
    eprintln!("Sync of playlist {:?} started", playlist.name);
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
                eprintln!(
                    "Sync of playlist {:?} done: new {}, added {}, failed {}, limit reached: {}",
                    playlist.name,
                    result.total_new,
                    result.added,
                    result.failed,
                    result.limit_reached
                );
                if let Err(err) = state_clone.store.record_sync(id, "ok", None) {
                    eprintln!("Cannot save the sync status: {err}");
                }
                let scanner = state_clone.scanner.clone();
                match tokio::task::spawn_blocking(move || scanner.reconcile(false, false)).await {
                    Ok(Ok(report)) => log_report(&report),
                    Ok(Err(err)) => eprintln!("Library scan failed: {}", english(err.as_ref())),
                    Err(err) => eprintln!("Library scan failed: {err}"),
                }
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
                let text = english(err.as_ref());
                eprintln!("Sync of playlist {:?} failed: {text}", playlist.name);
                let saved = state_clone
                    .store
                    .record_sync(id, "error", Some(&err.to_string()));
                if let Err(err) = saved {
                    eprintln!("Cannot save the sync status: {err}");
                }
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

pub(crate) async fn sync_status(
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
