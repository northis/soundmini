//! Playback: the current track, position, volume and the next track.

use super::jobs::{send_job, Job};
use super::App;
use crate::api::Track;
use crate::i18n::t;
use crate::{paths, win};
use std::path::PathBuf;

impl App {
    pub(super) fn is_muted(&self) -> bool {
        self.config.muted || self.config.volume <= 0.001
    }

    /// Length of the current track in seconds.
    pub(super) fn duration(&self) -> f64 {
        self.current().map_or(0.0, |track| {
            track
                .duration_s
                .unwrap_or_else(|| self.player.file_duration())
        })
    }

    /// Play position in seconds, or the remembered one before the first play.
    pub(super) fn position(&self) -> f64 {
        self.player
            .position(self.config.playback(self.catalog.playlist_id()))
    }

    /// How much (0..1) of the current track is on the disk.
    pub(super) fn loaded_ratio(&self) -> f32 {
        let Some(track) = self.current() else {
            return 0.0;
        };
        let file = self.cache_path_for(&track);
        if file.is_file() {
            1.0
        } else if self.player.is_downloading(track.id) {
            crate::api::downloaded_ratio(&file, track.size_bytes)
        } else {
            0.0
        }
    }

    pub(super) fn seek_to(&mut self, at: f64) {
        let Some(track) = self.current() else { return };
        let at = at.clamp(0.0, self.duration());
        let cached = self.cache_path_for(&track);
        // The cache was cleared, or the server has a new version of the file.
        if self.player.is_loaded() && cached.is_file() {
            self.player.seek(cached, at);
        } else {
            self.play_track(track.id, at);
        }
    }

    /// The track played to its end: go on as repeat and shuffle say.
    pub(super) fn track_finished(&mut self) {
        match self.player.track() {
            Some(id) if self.config.repeat == "one" => self.play_track(id, 0.0),
            Some(id)
                if self.config.repeat == "off"
                    && !self.config.shuffle
                    && self.catalog.is_last(id) =>
            {
                self.player.stop();
                self.config
                    .remember_playback(self.catalog.playlist_id(), id, 0.0);
            }
            _ => self.next_track(1),
        }
    }

    pub(super) fn set_volume(&mut self, ratio: f32) {
        let volume = ratio.clamp(0.0, 1.0);
        self.config.volume = volume;
        self.config.muted = volume <= 0.001;
        self.player.set_volume(volume);
    }

    pub(super) fn current(&self) -> Option<Track> {
        self.player
            .track()
            .and_then(|id| self.catalog.track(id).cloned())
    }

    pub(super) fn cache_path_for(&self, track: &Track) -> PathBuf {
        crate::api::cache_path(track).unwrap_or_else(|_| PathBuf::from("."))
    }

    pub(super) fn play_track(&mut self, track_id: i64, start_s: f64) {
        let Some(track) = self.catalog.track(track_id).cloned() else {
            return;
        };
        self.catalog.selected = Some(track_id);
        crate::log::write(&format!("track {track_id}: play ({})", track.format));
        let cached = self.cache_path_for(&track);
        if cached.is_file() {
            self.player.play(track_id, Some(cached), start_s);
            self.config
                .remember_playback(self.catalog.playlist_id(), track_id, start_s);
            let _ = self.config.save();
            return;
        }
        // Not cached yet: download into the cache, then the worker reports
        // TrackReady and playback starts from there.
        self.player.play(track_id, None, start_s);
        self.cache_and_play(track, start_s);
    }

    fn cache_and_play(&mut self, track: Track, start_s: f64) {
        if !self.player.begin_download(track.id) {
            return;
        }
        self.toast(t("player.loading_track").to_string());
        let api = self.api.clone();
        let config = self.config.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let dest = crate::api::cache_path(&track).unwrap_or_else(|_| PathBuf::from("."));
            let result = api.download_audio(&config, &track, &dest);
            if result.is_ok() {
                if let Ok(dir) = paths::cache_dir() {
                    let _ = crate::api::enforce_cache_limit(&dir, config.cache_limit_mb);
                }
            }
            let ready = result.is_ok();
            send_job(hwnd, Job::CacheDone(track, result));
            if ready {
                send_job(hwnd, Job::TrackReady(dest, start_s));
            }
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    pub(super) fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.player.pause();
        } else if !self.player.resume() {
            if let Some(id) = self.player.track() {
                self.play_track(id, self.position());
            } else if let Some(first) = self.catalog.row(0) {
                self.play_track(first.id, 0.0);
            }
        }
        self.persist_playback();
    }

    pub(super) fn next_track(&mut self, direction: i32) {
        // The clock is random enough for shuffle.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let ticks = now.map_or(0, |d| d.subsec_nanos() / 100) as i32;
        let shuffle = self.config.shuffle.then_some(ticks);
        let next = self.catalog.next(self.player.track(), direction, shuffle);
        if let Some(id) = next {
            self.play_track(id, 0.0);
        }
    }

    pub(super) fn persist_playback(&mut self) {
        if let Some(track_id) = self.player.track() {
            let position = self.position();
            self.config
                .remember_playback(self.catalog.playlist_id(), track_id, position);
        }
    }
}
