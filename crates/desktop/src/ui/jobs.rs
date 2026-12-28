//! Results of the background threads and the timer that applies them.

use super::self_update::UpdateState;
use super::{App, Screen};
use crate::api::{Playlist, ServerVersion, SyncJob, Track};
use crate::config::Config;
use crate::covers::{CoverImage, Kind};
use crate::update;
use anyhow::Result;
use soundmini_platform::version::is_newer;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

/// What the background job hands back to the UI thread.
pub(super) enum Job {
    Playlists(Vec<Playlist>, bool, Option<String>),
    Tracks(i64, Vec<Track>),
    TracksFailed(String),
    TokenChanged,
    /// Does the server at this address open without a login?
    ServerOpen(String, Result<bool>),
    UpdateCheck(Option<update::Release>),
    UpdateError(String),
    UpdateDownloaded,
    UpdateFailed(String),
    CacheDone(Track, Result<u64>),
    /// The audio file is on disk now; the UI starts playback on its own thread.
    TrackReady(PathBuf, f64),
    /// The files are in place; holds the installed exe.
    Installed(Result<PathBuf>),
    Cover(String, Kind, Option<CoverImage>),
    /// The sync started, moved on or ended.
    Sync(Result<SyncJob>),
    ServerVersion(ServerVersion),
}

/// Jobs from background threads; drained by the UI timer.
static JOB_QUEUE: std::sync::LazyLock<(
    std::sync::mpsc::Sender<Job>,
    std::sync::Mutex<std::sync::mpsc::Receiver<Job>>,
)> = std::sync::LazyLock::new(|| {
    let (tx, rx) = std::sync::mpsc::channel();
    (tx, std::sync::Mutex::new(rx))
});

pub(super) fn send_job(_target: isize, job: Job) {
    let _ = JOB_QUEUE.0.send(job);
}

impl App {
    pub(super) fn on_timer(&mut self) {
        self.drain_jobs();
        self.poll_auth_callback();
        let finished = &self.audio.shared.finished;
        if self.playing && finished.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.track_finished();
        }
        // Keep drawing alive while the player bar updates.
        self.invalidate();
    }

    fn drain_jobs(&mut self) {
        let mut jobs = Vec::new();
        if let Ok(receiver) = JOB_QUEUE.1.lock() {
            while let Ok(job) = receiver.try_recv() {
                jobs.push(job);
            }
        }
        let mut need_reload = false;
        for job in jobs {
            match job {
                Job::Playlists(list, _sync, err) => {
                    self.loading = false;
                    if err.as_deref().is_some_and(|m| m.contains("UNAUTHORIZED")) {
                        self.require_login();
                        continue;
                    }
                    if let Some(err) = &err {
                        crate::log::write(&format!("library: playlists failed: {err}"));
                    }
                    self.error = err;
                    self.playlists = list;
                    self.covers.retry_failed();
                    if !self.playlists.is_empty() {
                        let exists = self.playlists.iter().any(|p| p.id == self.playlist_id);
                        if !exists {
                            let fallback = self
                                .playlists
                                .iter()
                                .find(|p| p.syncable)
                                .or_else(|| self.playlists.first())
                                .map(|p| p.id)
                                .unwrap_or(0);
                            self.playlist_id = fallback;
                        }
                        need_reload = true;
                    } else {
                        self.loaded = true;
                        self.tracks.clear();
                        self.sorted.clear();
                    }
                }
                Job::Tracks(id, tracks) => {
                    self.loading = false;
                    self.loaded = true;
                    self.error = None;
                    crate::log::write(&format!(
                        "library: playlist {id} has {} tracks",
                        tracks.len()
                    ));
                    if id == self.playlist_id {
                        self.tracks = tracks;
                        self.rebuild_sorted();
                        self.restore_position();
                    }
                }
                Job::TracksFailed(message) => {
                    self.loading = false;
                    crate::log::write(&format!("library: tracks failed: {message}"));
                    if message.contains("UNAUTHORIZED") {
                        self.require_login();
                    } else {
                        self.error = Some(message);
                    }
                }
                Job::Cover(url, kind, image) => {
                    if self.covers.finish(url, kind, image) {
                        self.paint.drop_bitmaps();
                    }
                }
                Job::Sync(job) => self.sync_progress(job),
                Job::ServerVersion(version) => self.server_version = Some(version),
                Job::ServerOpen(domain, open) => self.server_answered(&domain, open),
                Job::TokenChanged => {
                    crate::log::write("login: done");
                    self.config = Config::load_default();
                    self.api.apply(&self.config);
                    self.after_install_or_login();
                }
                Job::UpdateCheck(release) => {
                    self.update_state = UpdateState::Idle;
                    self.update_checked = true;
                    self.last_update_check = std::time::Instant::now();
                    match release {
                        Some(release) if is_newer(&release.version, update::current_version()) => {
                            crate::log::write(&format!("update: {} is available", release.tag));
                            self.update_available = Some(release);
                        }
                        _ => self.update_available = None,
                    }
                }
                Job::UpdateError(message) => {
                    self.update_state = UpdateState::Idle;
                    self.update_checked = false;
                    // Else the timer repeats the failed check every second.
                    self.last_update_check = std::time::Instant::now();
                    crate::log::write(&format!("update: check failed: {message}"));
                    self.toast(format!("Не удалось проверить обновления: {message}"));
                }
                Job::UpdateDownloaded => {
                    self.update_state = UpdateState::Idle;
                    self.restart_into_update();
                }
                Job::UpdateFailed(message) => {
                    self.update_state = UpdateState::Idle;
                    crate::log::write(&format!("update: download failed: {message}"));
                    self.toast(format!("Не удалось скачать обновление: {message}"));
                }
                Job::CacheDone(track, result) => {
                    self.cache_busy = None;
                    if let Err(err) = result {
                        crate::log::write(&format!("track {}: download failed: {err}", track.id));
                        self.toast(format!("Не удалось сохранить трек: {err}"));
                    }
                }
                Job::Installed(Ok(exe)) => {
                    // The installed copy waits until this process is gone.
                    let _ = std::process::Command::new(&exe).spawn();
                    self.on_close();
                    unsafe { PostQuitMessage(0) };
                }
                Job::Installed(Err(err)) => {
                    self.installing = false;
                    self.install_error = Some(err.to_string());
                }
                Job::TrackReady(path, start_s) => {
                    // Another track may be chosen, or pause pressed, meanwhile.
                    let wanted = self.current().map(|track| self.cache_path_for(&track));
                    if self.playing && wanted.as_ref() == Some(&path) {
                        self.audio.play(path, start_s);
                    }
                }
            }
        }
        if need_reload {
            self.load_tracks();
        }
    }

    fn poll_auth_callback(&mut self) {
        if self.last_reload.elapsed().as_secs() < 1 {
            return;
        }
        self.last_reload = std::time::Instant::now();
        if self.config.reload_token() {
            self.api.apply(&self.config);
            if self.screen == Screen::Login && !self.config.domain.trim().is_empty() {
                self.after_install_or_login();
            }
        }
        // Hourly update check, plus a pending poll soon after start.
        if self.update_available.is_none()
            && self.update_state == UpdateState::Idle
            && self.last_update_check.elapsed().as_secs() >= 3600
        {
            self.start_update_check();
        }
    }
}
