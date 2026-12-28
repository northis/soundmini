//! Playback: the current track, position, volume and the next track.

use super::jobs::{send_job, Job};
use super::App;
use crate::api::Track;
use crate::{paths, win};
use std::path::PathBuf;

/// Place in the list of the track to play after *current*. *shuffle* is a random
/// number: with it the next track is any one but the current. *len* is not 0.
fn next_index(current: Option<usize>, len: usize, direction: i32, shuffle: Option<i32>) -> usize {
    let len = len as i32;
    let next = match (current, shuffle) {
        (Some(index), Some(random)) if direction > 0 && len > 1 => {
            (index as i32 + 1 + random % (len - 1)) % len
        }
        (Some(index), _) => (index as i32 + direction + len) % len,
        (None, _) => 0,
    };
    next as usize
}

impl App {
    pub(super) fn is_muted(&self) -> bool {
        self.config.muted || self.config.volume <= 0.001
    }

    /// Length of the current track in seconds.
    pub(super) fn duration(&self) -> f64 {
        self.current().map_or(0.0, |track| {
            track
                .duration_s
                .unwrap_or_else(|| self.audio.shared.duration_s())
        })
    }

    /// Has the audio worker got the current track? Not after a restart: the
    /// track is remembered, but nothing is loaded yet.
    fn audio_loaded(&self) -> bool {
        let started = &self.audio.shared.started;
        started.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Play position in seconds, or the remembered one before the first play.
    pub(super) fn position(&self) -> f64 {
        if self.audio_loaded() {
            return self.audio.shared.position_s();
        }
        let saved = self.config.playback(self.playlist_id);
        saved
            .filter(|saved| Some(saved.track_id) == self.current_track)
            .map_or(0.0, |saved| saved.position_s)
    }

    pub(super) fn seek_to(&mut self, at: f64) {
        let Some(track) = self.current() else { return };
        let at = at.clamp(0.0, self.duration());
        if self.audio_loaded() {
            self.audio.seek(self.cache_path_for(&track), at);
        } else {
            self.play_track(track.id, at);
        }
    }

    /// The track played to its end: go on as repeat and shuffle say.
    pub(super) fn track_finished(&mut self) {
        let last = self.sorted.last().map(|&i| self.tracks[i].id);
        match self.current_track {
            Some(id) if self.config.repeat == "one" => self.play_track(id, 0.0),
            Some(id) if self.config.repeat == "off" && !self.config.shuffle && last == Some(id) => {
                self.playing = false;
                self.audio.stop();
                self.config.remember_playback(self.playlist_id, id, 0.0);
            }
            _ => self.next_track(1),
        }
    }

    pub(super) fn set_volume(&mut self, ratio: f32) {
        let volume = ratio.clamp(0.0, 1.0);
        self.config.volume = volume;
        self.config.muted = volume <= 0.001;
        self.audio.set_volume(volume);
    }

    pub(super) fn current(&self) -> Option<Track> {
        self.current_track
            .and_then(|id| self.tracks.iter().find(|t| t.id == id).cloned())
    }

    pub(super) fn cache_path_for(&self, track: &Track) -> PathBuf {
        crate::api::cache_path(track).unwrap_or_else(|_| PathBuf::from("."))
    }

    pub(super) fn play_track(&mut self, track_id: i64, start_s: f64) {
        let Some(track) = self.tracks.iter().find(|t| t.id == track_id).cloned() else {
            return;
        };
        self.current_track = Some(track_id);
        self.selected = Some(track_id);
        self.playing = true;
        crate::log::write(&format!("track {track_id}: play ({})", track.format));
        let cached = self.cache_path_for(&track);
        if cached.is_file() {
            self.audio.play(cached, start_s);
            self.config
                .remember_playback(self.playlist_id, track_id, start_s);
            let _ = self.config.save();
            return;
        }
        // Not cached yet: download into the cache, then the worker reports
        // TrackReady and playback starts from there.
        self.audio.stop();
        self.cache_and_play(track, start_s);
    }

    fn cache_and_play(&mut self, track: Track, start_s: f64) {
        if self.cache_busy == Some(track.id) {
            return;
        }
        self.cache_busy = Some(track.id);
        self.toast("Загрузка трека…".to_string());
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
        if self.playing {
            self.playing = false;
            self.audio.pause();
        } else {
            self.playing = true;
            if let Some(id) = self.current_track {
                if self.audio_loaded() {
                    self.audio.resume();
                } else {
                    self.play_track(id, self.position());
                }
            } else if let Some(&first) = self.sorted.first() {
                let id = self.tracks[first].id;
                self.play_track(id, 0.0);
            }
        }
        self.persist_playback();
    }

    pub(super) fn next_track(&mut self, direction: i32) {
        if self.sorted.is_empty() {
            return;
        }
        let current_index = self
            .current_track
            .and_then(|id| self.sorted.iter().position(|&i| self.tracks[i].id == id));
        // The clock is random enough for shuffle.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let ticks = now.map_or(0, |d| d.subsec_nanos() / 100) as i32;
        let shuffle = self.config.shuffle.then_some(ticks);
        let next = next_index(current_index, self.sorted.len(), direction, shuffle);
        let id = self.tracks[self.sorted[next]].id;
        self.play_track(id, 0.0);
    }

    pub(super) fn persist_playback(&mut self) {
        if let Some(track_id) = self.current_track {
            let position = self.position();
            self.config
                .remember_playback(self.playlist_id, track_id, position);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_track_wraps_and_shuffle_never_repeats_the_current_one() {
        assert_eq!(next_index(None, 3, -1, None), 0);
        assert_eq!(next_index(Some(2), 3, 1, None), 0);
        assert_eq!(next_index(Some(0), 3, -1, None), 2);
        for random in 0..10 {
            assert_ne!(next_index(Some(1), 3, 1, Some(random)), 1);
            // Back goes back also in shuffle.
            assert_eq!(next_index(Some(1), 3, -1, Some(random)), 0);
            assert_eq!(next_index(Some(0), 1, 1, Some(random)), 0);
        }
    }
}
