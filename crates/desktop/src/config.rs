//! Settings stored as one JSON file under `%APPDATA%\Soundmini Player`.
//! The Access token is kept DPAPI-encrypted (`dpapi:<base64>`), never plain.

use crate::paths;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Address of the server: `sound.example.com`, `192.168.0.1:8765` or a URL.
    pub domain: String,
    /// `dpapi:<base64>` of the CF_Authorization JWT.
    pub token: Option<String>,
    pub theme: String,
    /// `system` or the code of a language in `i18n::LANGUAGES`.
    pub language: String,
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
            language: crate::i18n::SYSTEM.to_string(),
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
        soundmini_platform::paths::write_text_atomic(&path, &serde_json::to_string_pretty(self)?)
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
        if !crate::i18n::is_known(&self.language) {
            self.language = crate::i18n::SYSTEM.to_string();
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
        let protected = soundmini_platform::dpapi::protect_b64(token, false)?;
        self.token = Some(format!("dpapi:{protected}"));
        Ok(())
    }

    /// Plain token, or None when absent / not decryptable for this user.
    pub fn plain_token(&self) -> Option<String> {
        let raw = self.token.as_deref()?;
        if let Some(rest) = raw.strip_prefix("dpapi:") {
            soundmini_platform::dpapi::unprotect_b64(rest).ok()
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
        let address = self.domain.trim().trim_end_matches('/');
        if address.contains("://") {
            return address.to_string();
        }
        let scheme = if is_local(address) { "http" } else { "https" };
        format!("{scheme}://{address}")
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

/// An address as the user typed or pasted it, without the path. `http://` stays
/// only where it can be meant: a public name without a port is served by HTTPS.
pub fn server_address(input: &str) -> String {
    let input = input.trim();
    let (scheme, rest) = match input.split_once("://") {
        Some((scheme, rest)) => (scheme.to_lowercase(), rest),
        None => (String::new(), input),
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let keep = match scheme.as_str() {
        "http" => is_local(host) || host.contains(':'),
        "https" => is_local(host),
        _ => false,
    };
    if keep && !host.is_empty() {
        format!("{scheme}://{host}")
    } else {
        host.to_string()
    }
}

/// An IP address or a name that only a local network knows: no HTTPS there.
fn is_local(address: &str) -> bool {
    if address.starts_with('[') {
        return true;
    }
    let host = address.split(':').next().unwrap_or_default().to_lowercase();
    let suffixes = [".local", ".lan", ".home", ".internal", ".home.arpa"];
    host.parse::<std::net::Ipv4Addr>().is_ok()
        || !host.contains('.')
        || suffixes.iter().any(|suffix| host.ends_with(suffix))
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
        config.language = "xx".into();
        config.cache_limit_mb = 0;
        let path = std::env::temp_dir().join(format!("smp-config-{}.json", std::process::id()));
        soundmini_platform::paths::write_text_atomic(
            &path,
            &serde_json::to_string(&config).unwrap(),
        )
        .unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.theme, "system");
        assert_eq!(loaded.language, "system");
        assert_eq!(loaded.cache_limit_mb, 2048);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_scheme_follows_the_address() {
        let url = |input: &str| {
            let domain = server_address(input);
            let config = Config {
                domain,
                ..Default::default()
            };
            config.base_url()
        };
        assert_eq!(url("192.168.0.1:8080"), "http://192.168.0.1:8080");
        assert_eq!(url("nas:8765"), "http://nas:8765");
        assert_eq!(url("[fd00::1]:8765"), "http://[fd00::1]:8765");
        assert_eq!(
            url(" HTTP://10.0.0.2:8765/?track=1 "),
            "http://10.0.0.2:8765"
        );
        assert_eq!(url("https://10.0.0.2"), "https://10.0.0.2");
        assert_eq!(url("sound.example.com/"), "https://sound.example.com");
        assert_eq!(url("http://sound.example.com"), "https://sound.example.com");
        assert_eq!(
            url("sound.example.com:444"),
            "https://sound.example.com:444"
        );
        assert_eq!(url("http://a.example.com:80"), "http://a.example.com:80");
        assert_eq!(server_address("https://"), "");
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
