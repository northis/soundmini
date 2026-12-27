//! Settings stored as one JSON file under `%APPDATA%\Soundmini Player`.
//! The Access token is kept DPAPI-encrypted (`dpapi:<base64>`), never plain.

use crate::paths;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Domain of the service part, e.g. `sound.ups.baby` (no scheme).
    pub domain: String,
    /// `dpapi:<base64>` of the CF_Authorization JWT.
    pub token: Option<String>,
    pub theme: String,
    pub auto_cache: bool,
    pub cache_limit_mb: u64,
    pub volume: f32,
    pub muted: bool,
    pub repeat: String,
    pub shuffle: bool,
    pub sort: String,
    pub sort_dir: String,
    pub last_playlist: Option<i64>,
    /// Current track / position per playlist, like `soundsave:current:<id>`.
    pub positions: std::collections::HashMap<String, PlaybackState>,
    /// The last update check outcome, for the corner button.
    pub pending_update: Option<String>,
    /// Write the main events to the log files.
    pub logs: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            domain: String::new(),
            token: None,
            theme: "system".to_string(),
            auto_cache: true,
            cache_limit_mb: 2048,
            volume: 1.0,
            muted: false,
            repeat: "off".to_string(),
            shuffle: false,
            sort: "number".to_string(),
            sort_dir: "asc".to_string(),
            last_playlist: None,
            positions: Default::default(),
            pending_update: None,
            logs: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct PlaybackState {
    pub track_id: i64,
    pub position_s: f64,
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(mut config) => {
                    config.normalize(); // accept older files that lack new fields
                    Ok(config)
                }
                Err(_) => Ok(Config::default()),
            },
            Err(_) => Ok(Config::default()),
        }
    }

    pub fn load_default() -> Config {
        paths::config_file()
            .ok()
            .and_then(|p| Config::load(&p).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = paths::config_file()?;
        paths::write_text_atomic(&path, &serde_json::to_string_pretty(self)?)
    }

    fn normalize(&mut self) {
        if self.cache_limit_mb == 0 {
            self.cache_limit_mb = 2048;
        }
        if self.volume.is_nan() {
            self.volume = 1.0;
        }
        self.volume = self.volume.clamp(0.0, 1.0);
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = "system".to_string();
        }
        if !matches!(self.repeat.as_str(), "off" | "all" | "one") {
            self.repeat = "off".to_string();
        }
        if !matches!(self.sort.as_str(), "number" | "title" | "artist") {
            self.sort = "number".to_string();
        }
        if !matches!(self.sort_dir.as_str(), "asc" | "desc") {
            self.sort_dir = "asc".to_string();
        }
    }

    pub fn set_token(&mut self, token: &str) -> Result<()> {
        let protected = soundmini_core::dpapi::protect_b64(token, false)?;
        self.token = Some(format!("dpapi:{protected}"));
        Ok(())
    }

    /// Plain token, or None when absent / not decryptable for this user.
    pub fn plain_token(&self) -> Option<String> {
        let raw = self.token.as_deref()?;
        if let Some(rest) = raw.strip_prefix("dpapi:") {
            soundmini_core::dpapi::unprotect_b64(rest).ok()
        } else {
            Some(raw.to_string())
        }
    }

    pub fn clear_token(&mut self) {
        self.token = None;
    }

    /// Pick up a token the `--uri` callback stored while the app was running.
    /// Returns true when the token changed.
    pub fn reload_token(&mut self) -> bool {
        let on_disk = Config::load_default();
        if on_disk.token != self.token && on_disk.token.is_some() {
            self.token = on_disk.token;
            return true;
        }
        false
    }

    pub fn base_url(&self) -> String {
        format!("https://{}", self.domain.trim().trim_end_matches('/'))
    }

    pub fn playback(&self, playlist_id: i64) -> Option<&PlaybackState> {
        self.positions.get(&playlist_id.to_string())
    }

    pub fn remember_playback(&mut self, playlist_id: i64, track_id: i64, position_s: f64) {
        self.positions.insert(
            playlist_id.to_string(),
            PlaybackState {
                track_id,
                position_s: position_s.max(0.0),
            },
        );
    }
}

/// Full local path for an API URL from the server (`/api/...`).
pub fn absolute(config: &Config, api_url: &str) -> String {
    format!("{}{}", config.base_url(), api_url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_and_reject_bad_values() {
        let mut config = Config::default();
        assert_eq!(config.theme, "system");
        config.theme = "purple".into();
        config.cache_limit_mb = 0;
        let path = std::env::temp_dir().join(format!("smp-config-{}.json", std::process::id()));
        crate::paths::write_text_atomic(&path, &serde_json::to_string(&config).unwrap()).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.theme, "system");
        assert_eq!(loaded.cache_limit_mb, 2048);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn playback_is_remembered_per_playlist() {
        let mut config = Config::default();
        config.remember_playback(1, 42, 12.5);
        assert_eq!(
            config.playback(1),
            Some(&PlaybackState {
                track_id: 42,
                position_s: 12.5
            })
        );
        assert!(config.playback(2).is_none());
    }
}
