//! Soundmini web server: JSON API, audio streaming, covers and the PWA shell.

mod app_login;
mod audio;
mod covers;
mod library;
mod request_log;
mod response;
mod service;
mod state;
mod sync;
mod web_app;
mod write_guard;

#[cfg(test)]
mod api_tests;

use crate::response::error_response;
use crate::state::AppState;
use anyhow::Result;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{middleware, Router};
use soundmini_core::config::Config;
use soundmini_core::covers::CoverCache;
use soundmini_core::db::LibraryStore;
use soundmini_core::library::LibraryScanner;
use soundmini_core::settings::WebSettings;
use soundmini_platform::os_error::english;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

async fn fallback() -> Response {
    error_response(StatusCode::NOT_FOUND, "Not found")
}

fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(web_app::index))
        .route("/login", get(web_app::login))
        .route("/favicon.ico", get(web_app::favicon_ico))
        .route("/favicon.svg", get(web_app::favicon_svg))
        .route("/manifest.webmanifest", get(web_app::manifest))
        .route("/sw.js", get(web_app::service_worker))
        .route("/static/*path", get(web_app::static_file))
        .route("/api/health", get(service::health))
        .route("/api/version", get(service::version))
        .route("/api/app-login", get(app_login::app_login))
        .route("/api/playlists", get(library::playlists))
        .route("/api/diag", post(service::diag))
        .route("/api/refresh", post(library::refresh))
        .route(
            "/api/playlists/:id/refresh",
            post(library::refresh_playlist),
        )
        .route("/api/playlists/:id/tracks", get(library::tracks))
        .route(
            "/api/playlists/:id/tracks/:track_id/cover",
            get(covers::cover),
        )
        .route("/api/covers/:hash", get(covers::shared_cover))
        .route(
            "/api/playlists/:id/tracks/:track_id/audio",
            get(audio::audio).head(audio::audio),
        )
        .route(
            "/api/playlists/:id/sync",
            post(sync::start_sync).get(sync::sync_status),
        )
        .layer(middleware::from_fn(write_guard::require_write_middleware))
        .fallback(fallback)
        // The last layer is the outer one: it also sees refused and unknown requests.
        .layer(middleware::from_fn(request_log::log_request))
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<()> {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        service::print_version();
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
    library::log_report(&report);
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
    if state.store.expire_old_tags()? {
        // After the port is open: `soundmini update` rolls back a slow start.
        eprintln!("Reading the tags of all tracks again in the background");
        let scanner = state.scanner.clone();
        tokio::task::spawn_blocking(move || match scanner.reconcile(false, false) {
            Ok(report) => library::log_report(&report),
            Err(err) => eprintln!("Library scan failed: {}", english(err.as_ref())),
        });
    }
    axum::serve(listener, router(state)).await?;
    Ok(())
}
