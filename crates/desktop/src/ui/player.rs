//! What plays now: the current track, its state and the audio engine.

use crate::audio::AudioEngine;
use crate::config::PlaybackState;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

pub(super) struct Player {
    audio: AudioEngine,
    track: Option<i64>,
    playing: bool,
    /// The track that is on its way to the cache.
    downloading: Option<i64>,
}

impl Player {
    pub(super) fn new(volume: f32) -> Player {
        let audio = AudioEngine::new();
        audio.set_volume(volume);
        Player {
            audio,
            track: None,
            playing: false,
            downloading: None,
        }
    }

    /// Id of the current track.
    pub(super) fn track(&self) -> Option<i64> {
        self.track
    }

    /// Is a track playing, or will it play when its download ends?
    pub(super) fn is_playing(&self) -> bool {
        self.playing
    }

    /// Has the audio worker got the current track? Not after a restart: the
    /// track is remembered, but nothing is loaded yet.
    pub(super) fn is_loaded(&self) -> bool {
        self.audio.shared.started.load(Ordering::Relaxed)
    }

    /// Play position in seconds, or the *saved* one before the first play.
    pub(super) fn position(&self, saved: Option<&PlaybackState>) -> f64 {
        if self.is_loaded() {
            return self.audio.shared.position_s();
        }
        saved
            .filter(|saved| Some(saved.track_id) == self.track)
            .map_or(0.0, |saved| saved.position_s)
    }

    /// Length of the loaded file in seconds.
    pub(super) fn file_duration(&self) -> f64 {
        self.audio.shared.duration_s()
    }

    /// Make a track current without playing it.
    pub(super) fn select(&mut self, track: i64) {
        self.track = Some(track);
    }

    /// Make a track current and play its *file*. Without a file it is silent
    /// until `play_file`.
    pub(super) fn play(&mut self, track: i64, file: Option<PathBuf>, start_s: f64) {
        self.track = Some(track);
        self.playing = true;
        match file {
            Some(file) => self.play_file(file, start_s),
            None => self.audio.stop(),
        }
    }

    pub(super) fn play_file(&self, file: PathBuf, start_s: f64) {
        self.audio.play(file, start_s);
    }

    pub(super) fn pause(&mut self) {
        self.playing = false;
        self.audio.pause();
    }

    /// Go on after a pause. False when nothing is loaded and a track must be
    /// started instead.
    pub(super) fn resume(&mut self) -> bool {
        let loaded = self.is_loaded();
        if loaded {
            self.playing = true;
            self.audio.resume();
        }
        loaded
    }

    /// Stop the sound. The track stays current.
    pub(super) fn stop(&mut self) {
        self.playing = false;
        self.audio.stop();
    }

    /// Stop and forget the track.
    pub(super) fn clear(&mut self) {
        self.stop();
        self.track = None;
    }

    pub(super) fn seek(&self, file: PathBuf, at_s: f64) {
        self.audio.seek(file, at_s);
    }

    pub(super) fn set_volume(&self, volume: f32) {
        self.audio.set_volume(volume);
    }

    /// Did the track play to its end? True once.
    pub(super) fn take_finished(&self) -> bool {
        self.playing && self.audio.shared.finished.swap(false, Ordering::Relaxed)
    }

    /// False when this track is already downloading.
    pub(super) fn begin_download(&mut self, track: i64) -> bool {
        self.downloading.replace(track) != Some(track)
    }

    pub(super) fn is_downloading(&self, track: i64) -> bool {
        self.downloading == Some(track)
    }

    /// A download of another track can still run.
    pub(super) fn end_download(&mut self, track: i64) {
        if self.is_downloading(track) {
            self.downloading = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches: the position of one track applied to another after a restart.
    #[test]
    fn the_saved_position_belongs_only_to_its_track() {
        let saved = PlaybackState {
            track_id: 7,
            position_s: 12.5,
        };
        let mut player = Player::new(0.0);
        assert_eq!(player.position(Some(&saved)), 0.0);
        player.select(7);
        assert_eq!(player.position(Some(&saved)), 12.5);
        assert_eq!(player.position(None), 0.0);
        player.select(8);
        assert_eq!(player.position(Some(&saved)), 0.0);
    }

    #[test]
    fn a_track_without_a_file_waits_and_stop_keeps_it_current() {
        let mut player = Player::new(0.0);
        player.play(7, None, 0.0);
        assert!(player.is_playing() && !player.is_loaded());
        player.pause();
        assert!(!player.is_playing());
        // Nothing is loaded: the caller must start the track. Without one, as in
        // an empty library, the player must not say that it plays.
        assert!(!player.resume() && !player.is_playing());
        player.stop();
        assert_eq!((player.is_playing(), player.track()), (false, Some(7)));
        player.clear();
        assert_eq!(player.track(), None);
    }

    #[test]
    fn one_track_is_not_downloaded_twice_at_once() {
        let mut player = Player::new(0.0);
        assert!(player.begin_download(7));
        assert!(!player.begin_download(7));
        assert!(player.begin_download(8));
        // The first download ends later than the second one starts.
        player.end_download(7);
        assert!(player.is_downloading(8));
        player.end_download(8);
        assert!(player.begin_download(8));
    }
}
