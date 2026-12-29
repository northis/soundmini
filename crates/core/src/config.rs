//! Application configuration loaded from environment variables and `.env`.

use anyhow::{bail, Result};
use soundmini_platform::paths::expand_user;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Config {
    pub yandex_token: Option<String>,
    pub playlist_url: Option<String>,
    pub target_dir: PathBuf,
    pub music_dir: PathBuf,
    pub main_playlist: Option<String>,
    pub music_dir_configured: bool,
    pub data_dir: Option<PathBuf>,
    pub backup_dir: PathBuf,
    pub web_host: String,
    pub web_port: u16,
    pub max_downloads: usize,
    pub min_score: f64,
    pub duration_tolerance: f64,
    pub delay: f64,
    pub discogs_token: Option<String>,
    pub discogs_delay: f64,
    pub yt_base: String,
    pub ytdlp_cookies: Option<String>,
    pub ytdlp_cookies_bundle: Option<String>,
    pub ytdlp_cookies_from_browser: Option<String>,
}

pub fn env_file_path(env_file: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = env_file {
        return Some(path.to_path_buf());
    }
    let cwd = std::env::current_dir().ok()?.join(".env");
    if cwd.is_file() {
        return Some(cwd);
    }
    // Look next to the executable as well (the server runs from a container or target dir).
    let beside = std::env::current_exe().ok()?.parent()?.join(".env");
    if beside.is_file() {
        return Some(beside);
    }
    let parent = std::env::current_exe()
        .ok()?
        .parent()?
        .parent()?
        .join(".env");
    if parent.is_file() {
        return Some(parent);
    }
    None
}

pub fn load_env(env_file: Option<&Path>) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    if let Some(path) = env_file_path(env_file) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            for (key, value) in parse_env_text(&text) {
                map.insert(key, value);
            }
        }
    }
    for (k, v) in std::env::vars() {
        map.entry(k).or_insert(v);
    }
    map
}

/// Tolerant `.env` parser: unlike dotenvy it does not reject a quoted Windows path
/// with backslashes (`MUSIC_DIR="E:\!sound"`), which made the whole file unreadable.
pub fn parse_env_text(text: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let value = parse_env_value(value);
        entries.push((key.to_string(), value));
    }
    entries
}

/// Parse one `.env` value: strip an optional pair of quotes, keep the rest literally.
fn parse_env_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 {
        let first = trimmed.chars().next().unwrap();
        let last = trimmed.chars().last().unwrap();
        if (first == '"' && last == '"') || (first == '\'' && last == '\'') {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
    }
    trimmed.to_string()
}

/// Normalise a raw `.env` value: trim spaces and surrounding quotes, unescape a
/// quoted Windows path (`\"C:\\Music\"` -> `C:\Music`). A value given without quotes
/// that still has spaces keeps them (a path like `E:\My Music`).
pub fn normalize_value(raw: &str) -> String {
    let trimmed = raw.trim();
    let unquoted = if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        let inner = &trimmed[1..trimmed.len() - 1];
        // Only the quote escape is undone; backslashes stay literal so Windows paths survive.
        inner.replace("\\\"", "\"")
    } else {
        // A stray leading/trailing quote from an unbalanced edit: drop only the quote marks.
        trimmed.trim_matches(|c| c == '"' || c == '\'').to_string()
    };
    unquoted.trim().to_string()
}

fn get(map: &HashMap<String, String>, name: &str) -> Option<String> {
    map.get(name)
        .map(|v| normalize_value(v))
        .filter(|v| !v.is_empty())
}

/// Read a value that may be stored as ``dpapi:<base64>``; plain values pass through.
pub fn reveal(value: &str) -> Option<String> {
    let Some(encoded) = value.strip_prefix("dpapi:") else {
        return Some(value.to_string());
    };
    match soundmini_platform::dpapi::unprotect_b64(encoded) {
        Ok(plain) => Some(plain),
        Err(err) => {
            eprintln!("warning: cannot decrypt {encoded:.12}...: {err}");
            None
        }
    }
}

fn get_secret(map: &HashMap<String, String>, name: &str) -> Option<String> {
    // A Docker secret comes as a file: the container has no DPAPI key, so the host
    // decrypts the `dpapi:` value and mounts the plaintext at /run/secrets/<name>.
    if let Some(value) = secret_file(name) {
        return Some(value);
    }
    let raw = get(map, name)?;
    reveal(&raw)
}

/// Read a Docker secret from `/run/secrets/<name>` (or `SOUNDMINI_SECRETS_DIR`),
/// file name in lower case (`yandex_token`), as the host writes it.
fn secret_file(name: &str) -> Option<String> {
    let dir = std::env::var_os("SOUNDMINI_SECRETS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/run/secrets"));
    let path = dir.join(name.to_lowercase());
    if !path.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let value = normalize_value(text.trim());
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn parse_int(name: &str, raw: Option<String>, default: i64, minimum: i64) -> Result<i64> {
    let Some(raw) = raw else { return Ok(default) };
    let value: i64 = raw
        .parse()
        .map_err(|_| anyhow::anyhow!("{name} must be an integer, got {raw:?}"))?;
    if value < minimum {
        bail!("{name} must be >= {minimum}, got {value}");
    }
    Ok(value)
}

fn parse_float(name: &str, raw: Option<String>, default: f64, minimum: f64) -> Result<f64> {
    let Some(raw) = raw else { return Ok(default) };
    let value: f64 = raw
        .parse()
        .map_err(|_| anyhow::anyhow!("{name} must be a number, got {raw:?}"))?;
    if value < minimum {
        bail!("{name} must be >= {minimum}, got {value}");
    }
    Ok(value)
}

impl Config {
    pub fn load(env_file: Option<&Path>, validate_target: bool) -> Result<Config> {
        let map = load_env(env_file);
        let music_raw = get(&map, "MUSIC_DIR");
        let target_raw = get(&map, "TARGET_DIR");
        let main_playlist = get(&map, "MAIN_PLAYLIST");

        if let Some(name) = &main_playlist {
            let bad = name.contains(['/', '\\']) || name == "." || name == "..";
            if bad {
                bail!("MAIN_PLAYLIST must be a single folder name, got {name:?}");
            }
        }

        let music_dir = music_raw.as_deref().map(expand_user);
        // TARGET_DIR is created next to MUSIC_DIR when needed, so resolve it first.
        let target_dir = if let Some(raw) = &target_raw {
            expand_user(raw)
        } else if let Some(music) = &music_dir {
            match &main_playlist {
                Some(name) => music.join(name),
                None => music.clone(),
            }
        } else {
            bail!("TARGET_DIR or MUSIC_DIR is not set");
        };
        let music_dir = music_dir.unwrap_or_else(|| target_dir.clone());
        if validate_target
            && music_raw.is_some()
            && target_raw.is_some()
            && !target_dir.exists()
            && music_dir.exists()
        {
            // Different normalization (relative vs absolute, \?\ prefix) must not fail here.
            let music = music_dir
                .canonicalize()
                .unwrap_or_else(|_| music_dir.clone());
            let parent = target_dir
                .parent()
                .unwrap_or(&target_dir)
                .canonicalize()
                .unwrap_or_else(|_| target_dir.clone());
            if !parent.starts_with(&music) && parent != music {
                bail!(
                    "TARGET_DIR must be inside MUSIC_DIR: {} is not under {}",
                    target_dir.display(),
                    music_dir.display()
                );
            }
        }

        if validate_target && music_raw.is_some() && target_raw.is_some() && target_dir.exists() {
            let music = music_dir
                .canonicalize()
                .unwrap_or_else(|_| music_dir.clone());
            let target = target_dir
                .canonicalize()
                .unwrap_or_else(|_| target_dir.clone());
            if !target.starts_with(&music) {
                bail!(
                    "TARGET_DIR must be inside MUSIC_DIR: {} is not under {}",
                    target_dir.display(),
                    music_dir.display()
                );
            }
        }

        let data_dir = get(&map, "DATA_DIR").map(|raw| expand_user(&raw));
        // BACKUP_DIR is optional here: only `backup` needs it and it checks the value
        // itself. The container reads the host .env through env_file, so the host path
        // must not fail the server.
        let backup_dir = get(&map, "BACKUP_DIR")
            .map(|raw| expand_user(&raw))
            .unwrap_or_default();

        let web_port = parse_int("SOUNDSAVE_PORT", get(&map, "SOUNDSAVE_PORT"), 8765, 1)? as u16;
        let max_downloads = parse_int(
            "MAX_DOWNLOADS",
            get(&map, "MAX_DOWNLOADS").or_else(|| get(&map, "SOUNDSAVE_MAX_DOWNLOADS")),
            20,
            1,
        )? as usize;
        let min_score = parse_float(
            "SOUNDSAVE_MIN_SCORE",
            get(&map, "SOUNDSAVE_MIN_SCORE"),
            0.85,
            0.0,
        )?;
        if min_score > 1.0 {
            bail!("SOUNDSAVE_MIN_SCORE must be <= 1.0, got {min_score}");
        }
        let duration_tolerance = parse_float(
            "SOUNDSAVE_DURATION_TOLERANCE",
            get(&map, "SOUNDSAVE_DURATION_TOLERANCE"),
            5.0,
            0.1,
        )?;
        let delay = parse_float("SOUNDSAVE_DELAY", get(&map, "SOUNDSAVE_DELAY"), 1.0, 0.0)?;
        let discogs_delay = parse_float("DISCOGS_DELAY", get(&map, "DISCOGS_DELAY"), 2.0, 1.0)?;

        let yandex_token = get_secret(&map, "YANDEX_TOKEN").or_else(|| get_secret(&map, "API_KEY"));
        let web_host = get(&map, "SOUNDSAVE_HOST").unwrap_or_else(|| "127.0.0.1".to_string());
        let yt_base = get(&map, "SOUNDSAVE_YT_BASE")
            .unwrap_or_else(|| "https://music.youtube.com".to_string());
        let ytdlp_cookies = get(&map, "YTDLP_COOKIES");
        let ytdlp_cookies_bundle = get_secret(&map, "YTDLP_COOKIES_BUNDLE");
        let ytdlp_cookies_from_browser = get(&map, "YTDLP_COOKIES_FROM_BROWSER");

        Ok(Config {
            yandex_token,
            playlist_url: get(&map, "PLAYLIST_URL"),
            target_dir,
            music_dir,
            main_playlist,
            music_dir_configured: music_raw.is_some(),
            data_dir,
            backup_dir,
            web_host,
            web_port,
            max_downloads,
            min_score,
            duration_tolerance,
            delay,
            discogs_token: get_secret(&map, "DISCOGS_TOKEN"),
            discogs_delay,
            yt_base,
            ytdlp_cookies,
            ytdlp_cookies_bundle,
            ytdlp_cookies_from_browser,
        })
    }

    /// The YouTube Music search with the cookies from the settings.
    pub fn yt_search(&self) -> soundmini_ytmusic::YtSearch {
        soundmini_ytmusic::YtSearch {
            cookies: self.ytdlp_cookies.clone(),
            cookies_bundle: self.ytdlp_cookies_bundle.clone(),
            cookies_from_browser: self.ytdlp_cookies_from_browser.clone(),
        }
    }

    pub fn require_yandex(&self) -> Result<(String, String)> {
        let Some(token) = self.yandex_token.clone() else {
            bail!("YANDEX_TOKEN (or API_KEY) is not set");
        };
        let Some(url) = self.playlist_url.clone() else {
            bail!("PLAYLIST_URL is not set");
        };
        Ok((token, url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches: cookies saved by `soundmini init` that yt-dlp never gets.
    #[test]
    fn the_cookies_of_the_env_file_reach_the_search() {
        let dir = std::env::temp_dir().join(format!("soundmini-yt-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            "MUSIC_DIR=/music\nYTDLP_COOKIES=/keys/cookies.txt\nYTDLP_COOKIES_BUNDLE=text\nYTDLP_COOKIES_FROM_BROWSER=firefox\n",
        )
        .unwrap();
        let search = Config::load(Some(&env), false).unwrap().yt_search();
        assert_eq!(search.cookies.as_deref(), Some("/keys/cookies.txt"));
        assert_eq!(search.cookies_bundle.as_deref(), Some("text"));
        assert_eq!(search.cookies_from_browser.as_deref(), Some("firefox"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_file_is_found_by_lowercase_name() {
        // The host writes the secret as yandex_token; the config asks for
        // YANDEX_TOKEN. Without the lower-casing the container reported
        // "sync not configured" while the file was right there.
        let dir =
            std::env::temp_dir().join(format!("soundmini-secrets-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("yandex_token"), "tok-42\n").unwrap();
        std::env::set_var("SOUNDMINI_SECRETS_DIR", &dir);
        assert_eq!(secret_file("YANDEX_TOKEN").as_deref(), Some("tok-42"));
        assert_eq!(secret_file("API_KEY"), None);
        std::env::remove_var("SOUNDMINI_SECRETS_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
