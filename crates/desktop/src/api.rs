//! HTTP client for the Soundmini service: JSON API, audio stream and covers.
//! Every request carries `Cookie: CF_Authorization=<jwt>`; a 401 means the
//! Access session ended and the UI goes back to the login screen.

use crate::config::{absolute, Config};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub folder_name: Option<String>,
    #[serde(default)]
    pub syncable: bool,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub track_count: i64,
    #[serde(default)]
    pub sync_available: bool,
    #[serde(default)]
    pub last_sync_status: Option<String>,
    #[serde(default)]
    pub last_sync_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Track {
    pub id: i64,
    #[serde(default)]
    pub number: i64,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub duration_s: Option<f64>,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub bitrate_kbps: Option<i64>,
    #[serde(default)]
    pub sample_rate_hz: Option<i64>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub has_cover: bool,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub audio_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistsResponse {
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub main_playlist: Option<String>,
    #[serde(default)]
    pub sync_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TracksResponse {
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub playlist: Option<Playlist>,
}

/// Progress of a playlist sync on the server.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct SyncJob {
    pub state: String,
    pub total: u64,
    pub completed: u64,
    pub current_artist: String,
    pub current_title: String,
    pub added: u64,
    pub limit_reached: bool,
    pub error: Option<String>,
}

/// Build of the server, with the links to its repository.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ServerVersion {
    pub tag: String,
    pub tag_url: String,
    pub short: String,
    pub commit_url: String,
}

pub struct Api {
    client: reqwest::blocking::Client,
    cookie: Mutex<Option<String>>,
    base: Mutex<String>,
}

impl Api {
    pub fn new(config: &Config) -> Api {
        let client = reqwest::blocking::Client::builder()
            .user_agent("soundmini-player")
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Api {
            client,
            cookie: Mutex::new(config.plain_token()),
            base: Mutex::new(config.base_url()),
        }
    }

    /// Apply a saved config (domain/token changed in the settings screen).
    pub fn apply(&self, config: &Config) {
        *self.cookie.lock().unwrap() = config.plain_token();
        *self.base.lock().unwrap() = config.base_url();
    }

    fn cookie_header(&self) -> Option<String> {
        self.cookie
            .lock()
            .unwrap()
            .clone()
            .map(|token| format!("CF_Authorization={token}"))
    }

    fn request(&self, method: &str, url: &str) -> reqwest::blocking::RequestBuilder {
        let mut builder = match method {
            // The server takes a write only with this header.
            "POST" => self
                .client
                .post(url)
                .header("X-Soundsave-Request", "1")
                .header(reqwest::header::CONTENT_LENGTH, "0"),
            _ => self.client.get(url),
        };
        builder = builder.header("X-Requested-With", "XMLHttpRequest");
        if let Some(cookie) = self.cookie_header() {
            builder = builder.header(reqwest::header::COOKIE, cookie);
        }
        builder
    }

    fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.send_json("GET", path)
    }

    fn send_json<T: serde::de::DeserializeOwned>(&self, method: &str, path: &str) -> Result<T> {
        let base = self.base.lock().unwrap().clone();
        let url = format!("{base}{path}");
        let response = self
            .request(method, &url)
            .send()
            .map_err(|err| anyhow!("network: {err}"))?;
        if let Err(err) = check_status(&response) {
            // The server explains a refusal in `detail`.
            let body = response.json::<serde_json::Value>().unwrap_or_default();
            return Err(match body["detail"].as_str() {
                Some(detail) => anyhow!("{err}: {detail}"),
                None => err,
            });
        }
        response
            .json::<T>()
            .map_err(|err| anyhow!("bad JSON from {path}: {err}"))
    }

    pub fn playlists(&self) -> Result<PlaylistsResponse> {
        self.get_json("/api/playlists")
    }

    /// Does the server let this client in? An error means there is no connection.
    pub fn is_open(&self) -> Result<bool> {
        match self.playlists() {
            Ok(_) => Ok(true),
            Err(err) if err.to_string().starts_with("network:") => Err(err),
            Err(_) => Ok(false),
        }
    }

    pub fn tracks(&self, playlist_id: i64) -> Result<TracksResponse> {
        self.get_json(&format!("/api/playlists/{playlist_id}/tracks"))
    }

    pub fn start_sync(&self, playlist_id: i64) -> Result<SyncJob> {
        self.send_json("POST", &format!("/api/playlists/{playlist_id}/sync"))
    }

    pub fn sync_status(&self, playlist_id: i64) -> Result<SyncJob> {
        self.get_json(&format!("/api/playlists/{playlist_id}/sync"))
    }

    pub fn server_version(&self) -> Result<ServerVersion> {
        self.get_json("/api/version")
    }

    /// Stream a whole track to `dest` (the `?download=1` body).
    pub fn download_audio(&self, config: &Config, track: &Track, dest: &Path) -> Result<u64> {
        let url = absolute(config, &track.audio_url);
        let separator = if url.contains('?') { '&' } else { '?' };
        let mut response = self
            .request("GET", &format!("{url}{separator}download=1"))
            .send()
            .map_err(|err| anyhow!("network: {err}"))?;
        check_status(&response)?;
        let kind = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if !kind.starts_with("audio/") {
            bail!("unexpected content type: {kind:?}");
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = part_path(dest);
        let mut file = std::fs::File::create(&tmp)?;
        let mut buffer = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let read = response.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            use std::io::Write;
            file.write_all(&buffer[..read])?;
            total += read as u64;
        }
        std::fs::rename(&tmp, dest)?;
        Ok(total)
    }

    pub fn fetch_cover(&self, config: &Config, path: &str) -> Result<Vec<u8>> {
        let url = absolute(config, path);
        let response = self
            .request("GET", &url)
            .send()
            .map_err(|err| anyhow!("network: {err}"))?;
        check_status(&response)?;
        let bytes = response.bytes()?;
        Ok(bytes.to_vec())
    }
}

fn check_status(response: &reqwest::blocking::Response) -> Result<()> {
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        bail!("UNAUTHORIZED");
    }
    if !response.status().is_success() {
        bail!("HTTP {}", response.status());
    }
    Ok(())
}

/// Where the cached audio of a track lives on disk. The URL names the track and
/// the version of its file; the id alone repeats on another server.
pub fn cache_path(track: &Track) -> Result<PathBuf> {
    let name = url_file_name(&track.audio_url);
    Ok(crate::paths::cache_dir()?.join(format!("{name}.audio")))
}

/// Where a track is until its download ends.
fn part_path(dest: &Path) -> PathBuf {
    dest.with_extension("part")
}

/// How much (0..1) of a file of *size* bytes the running download to *dest* has.
pub fn downloaded_ratio(dest: &Path, size: u64) -> f32 {
    let done = std::fs::metadata(part_path(dest)).map_or(0, |meta| meta.len());
    (done as f64 / size.max(1) as f64).min(1.0) as f32
}

/// A server URL as a file name without an extension.
pub fn url_file_name(url: &str) -> String {
    let name: String = url
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    name.trim_matches('_').to_string()
}

/// Sum of file sizes under the cache directory, in bytes.
pub fn cache_usage(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
        .sum()
}

/// Remove oldest cached files until the directory fits `limit_mb`.
pub fn enforce_cache_limit(dir: &Path, limit_mb: u64) -> Result<()> {
    if limit_mb == 0 {
        return Ok(());
    }
    let limit = limit_mb * 1024 * 1024;
    let mut files: Vec<(std::time::SystemTime, PathBuf, u64)> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| {
                    let meta = entry.metadata().ok()?;
                    if !meta.is_file() {
                        return None;
                    }
                    Some((meta.modified().ok()?, entry.path(), meta.len()))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut total: u64 = files.iter().map(|(_, _, size)| *size).sum();
    if total <= limit {
        return Ok(());
    }
    files.sort_by_key(|(time, _, _)| *time);
    for (_, path, size) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
    Ok(())
}

/// Delete every cached file.
pub fn clear_cache(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_file() {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_synced_playlist_from_the_server_is_read() {
        // The server sends its timestamps as ISO text.
        let body = r#"{"playlists":[{"id":1,"name":"Main","folder_name":"Main","syncable":true,
            "readonly":false,"track_count":2,"last_scanned_at":"2026-12-27T01:00:00.000000+00:00",
            "last_scan_error":null,"last_synced_at":"2026-12-27T01:00:00.000000+00:00",
            "last_sync_status":"ok","last_sync_error":null,"sync_available":true}],
            "main_playlist":"Main","sync_available":true}"#;
        let response: PlaylistsResponse = serde_json::from_str(body).unwrap();
        assert_eq!(response.playlists[0].track_count, 2);
    }

    #[test]
    fn cache_limit_removes_oldest_files() {
        let dir = std::env::temp_dir().join(format!("smp-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("1.audio");
        let b = dir.join("2.audio");
        std::fs::write(&a, vec![0u8; 600 * 1024]).unwrap();
        std::fs::write(&b, vec![0u8; 600 * 1024]).unwrap();
        assert_eq!(cache_usage(&dir), 1200 * 1024);
        // 1 MB limit: one file has to go.
        enforce_cache_limit(&dir, 1).unwrap();
        assert!(cache_usage(&dir) <= 1024 * 1024);
        clear_cache(&dir).unwrap();
        assert_eq!(cache_usage(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_downloaded_part_grows_from_nothing_to_the_whole_file() {
        let name = format!("smp-part-{}.audio", std::process::id());
        let dest = std::env::temp_dir().join(name);
        assert_eq!(downloaded_ratio(&dest, 200), 0.0);
        std::fs::write(part_path(&dest), [0u8; 50]).unwrap();
        assert_eq!(downloaded_ratio(&dest, 200), 0.25);
        // The index can be older than the file, or without a size.
        assert_eq!(downloaded_ratio(&dest, 10), 1.0);
        assert_eq!(downloaded_ratio(&dest, 0), 1.0);
        std::fs::remove_file(part_path(&dest)).unwrap();
    }

    #[test]
    fn another_file_with_the_same_track_id_gets_another_cache_path() {
        let path = |version: &str| {
            let track = Track {
                id: 7,
                audio_url: format!("/api/playlists/1/tracks/7/audio?v={version}"),
                ..Default::default()
            };
            cache_path(&track).unwrap()
        };
        assert_ne!(path("1f-abc"), path("1f-abd"));
        assert!(path("1f-abc").ends_with("api_playlists_1_tracks_7_audio_v_1f_abc.audio"));
    }
}
