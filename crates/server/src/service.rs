//! The service itself: health, version and client diagnostics.

use crate::state::AppState;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::sync::Arc;

pub const VERSION: &str = env!("CARGO_PKG_SVERSION");

pub const COMMIT: &str = env!("CARGO_PKG_COMMIT");

pub(crate) async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

pub(crate) async fn version() -> Json<Value> {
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

pub(crate) fn print_version() {
    let version = env_or_builtin("SOUNDSAVE_VERSION", VERSION);
    let commit = env_or_builtin("SOUNDSAVE_COMMIT", COMMIT);
    println!("soundmini-server {version} ({commit})");
    println!("description: Soundmini web player and API for a local music library");
    println!("source: https://github.com/{}", env!("CARGO_PKG_REPO"));
}

pub(crate) async fn diag(State(_state): State<Arc<AppState>>, body: String) -> Response {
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
