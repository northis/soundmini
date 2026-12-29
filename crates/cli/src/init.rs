//! `soundmini init`: interactive and non-interactive configuration.

use crate::console::read_plain_line;
use crate::install::Mode;
use crate::win;
use anyhow::{bail, Result};
use soundmini_platform::dpapi;
use soundmini_platform::paths::expand_user;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const KNOWN_KEYS: &[&str] = &[
    "YANDEX_TOKEN",
    "PLAYLIST_URL",
    "MUSIC_DIR",
    "MAIN_PLAYLIST",
    "DATA_DIR",
    "BACKUP_DIR",
    "DISCOGS_TOKEN",
    "YTDLP_COOKIES",
    "YTDLP_COOKIES_BUNDLE",
    "YTDLP_COOKIES_FROM_BROWSER",
    "MAX_DOWNLOADS",
    "SOUNDSAVE_DELAY",
    "SOUNDSAVE_PORT",
    "SOUNDSAVE_BIND_ADDR",
    "SOUNDSAVE_HOST",
];

#[allow(dead_code)]
pub fn secret_keys() -> &'static [&'static str] {
    &[
        "YANDEX_TOKEN",
        "API_KEY",
        "DISCOGS_TOKEN",
        "YTDLP_COOKIES_BUNDLE",
    ]
}

#[allow(dead_code)]
pub fn is_secret(key: &str) -> bool {
    secret_keys().contains(&key)
}

/// Read a .env file into a map, keeping comments out.
pub fn read_env_file(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(text) = std::fs::read_to_string(path) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                map.insert(
                    key.trim().to_string(),
                    soundmini_core::config::normalize_value(value),
                );
            }
        }
    }
    map
}

/// Write a map back to .env, sorted, preserving the comment header for the known keys is not needed.
pub fn write_env_file(path: &Path, map: &BTreeMap<String, String>) -> Result<()> {
    let mut text = String::from("# Soundmini configuration. Written by `soundmini init`.\n");
    for key in KNOWN_KEYS {
        if let Some(value) = map.get(*key) {
            if !value.is_empty() {
                let value = value.trim();
                // Always quote values that would be read differently by dotenv: spaces,
                // a leading quote, a sharp character, or a Windows path (backslashes).
                let quote = value.contains(' ')
                    || value.contains('#')
                    || value.contains('"')
                    || value.contains('\\')
                    || value.starts_with('\'');
                if quote {
                    // Forward slashes in paths: dotenv and YAML treat backslashes as escapes.
                    let safe: String = if key.ends_with("_DIR") || *key == "YTDLP_COOKIES" {
                        value.replace('\\', "/")
                    } else {
                        value.to_string()
                    };
                    text.push_str(&format!("{key}=\"{}\"\n", safe.replace('"', "\\\"")));
                } else {
                    text.push_str(&format!("{key}={value}\n"));
                }
            }
        }
    }
    for (key, value) in map {
        if !KNOWN_KEYS.contains(&key.as_str()) && !value.is_empty() {
            text.push_str(&format!("{key}={value}\n"));
        }
    }
    soundmini_platform::paths::write_text_atomic(path, &text)?;
    Ok(())
}

/// Encrypt a plaintext secret for storage in .env. `mode` picks the DPAPI scope.
/// Linux has no DPAPI: there the secret stays as it is, in a file with mode 0600.
pub fn protect_secret(value: &str, mode: &Mode) -> Result<String> {
    if value.starts_with("dpapi:") {
        return Ok(value.to_string());
    }
    if cfg!(not(windows)) {
        return Ok(value.to_string());
    }
    let secret = dpapi::protect_b64(value, matches!(mode, Mode::AllUsers))?;
    Ok(format!("dpapi:{secret}"))
}

/// Decrypt a `dpapi:` secret; plain values pass through unchanged.
#[allow(dead_code)]
pub fn reveal_secret(value: &str) -> Result<String> {
    let Some(encoded) = value.strip_prefix("dpapi:") else {
        return Ok(value.to_string());
    };
    dpapi::unprotect_b64(encoded)
}

#[cfg(windows)]
pub fn detect_mode(env_file: &Path) -> Mode {
    if let Some((dir, mode, _)) = crate::install::find_install() {
        if dir.join(".env").canonicalize().ok() == env_file.canonicalize().ok() {
            return mode;
        }
    }
    Mode::User
}

#[cfg(not(windows))]
pub fn detect_mode(_env_file: &Path) -> Mode {
    Mode::User
}

/// Import a cookies file into the encrypted bundle, replacing whatever was there.
/// The source file can be deleted afterwards: the bundle is decrypted to a temp
/// file only while yt-dlp runs.
fn import_cookies(map: &mut BTreeMap<String, String>, mode: &Mode) -> Result<()> {
    let path = ask("Path to the cookies file to import", "")?;
    let path = resolve_abs(&path)?;
    import_cookies_from(map, mode, &path)
}

pub(crate) fn import_cookies_from(
    map: &mut BTreeMap<String, String>,
    mode: &Mode,
    path: &Path,
) -> Result<()> {
    if !path.is_file() {
        bail!("cookies file not found: {}", path.display());
    }
    let text = std::fs::read_to_string(path)?;
    if cfg!(not(windows)) {
        return store_cookies_file(map, &text, &own_cookies_file()?);
    }
    let bundle = protect_secret(&text, mode)?;
    // One source of truth: the bundle wins over a leftover path.
    map.remove("YTDLP_COOKIES");
    map.remove("YTDLP_COOKIES_BUNDLE");
    map.insert("YTDLP_COOKIES_BUNDLE".into(), bundle);
    Ok(())
}

/// The copy of the cookies on Linux: without DPAPI the text has many lines, and
/// `.env` cannot hold it.
fn own_cookies_file() -> Result<PathBuf> {
    Ok(crate::service::compose::compose_dir()?.join("cookies.txt"))
}

fn store_cookies_file(map: &mut BTreeMap<String, String>, text: &str, file: &Path) -> Result<()> {
    soundmini_platform::paths::write_text_atomic(file, text)?;
    map.remove("YTDLP_COOKIES_BUNDLE");
    map.insert("YTDLP_COOKIES".into(), file.to_string_lossy().to_string());
    Ok(())
}

fn ask(prompt: &str, default: &str) -> Result<String> {
    if default.is_empty() {
        print!("{prompt}: ");
    } else {
        print!("{prompt} [{default}]: ");
    }
    use std::io::Write;
    std::io::stdout().flush()?;
    let line = read_plain_line()?;
    let line = line.trim().to_string();
    Ok(if line.is_empty() {
        default.to_string()
    } else {
        line
    })
}

fn ask_secret(prompt: &str, has_value: bool) -> Result<String> {
    let hint = if has_value { " [set, Enter keeps]" } else { "" };
    print!("{prompt}{hint}: ");
    use std::io::Write;
    std::io::stdout().flush()?;
    win::read_secret_line()
}

#[allow(dead_code)]
fn yes(prompt: &str) -> Result<bool> {
    print!("{prompt} [Y/n]: ");
    use std::io::Write;
    std::io::stdout().flush()?;
    let line = read_plain_line()?;
    let line = line.trim().to_lowercase();
    Ok(line.is_empty() || line == "y" || line == "yes" || line == "д" || line == "да")
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ValueSpec {
    /// Interactive prompt (default when `--set` has no `--value`).
    Interactive,
    Set(String),
    Unset,
    Keep,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct InitOptions {
    pub set: Option<String>,
    pub value: Option<String>,
    pub unset: bool,
    pub quiet: bool,
    pub yes: bool,
}

/// The options every library needs, in the order the wizard asks them.
const LIBRARY_KEYS: [&str; 5] = [
    "music-dir",
    "data-dir",
    "backup-dir",
    "site-address",
    "site-port",
];

/// The options of the import from Yandex Music, asked only when it is wanted.
const IMPORT_KEYS: [&str; 6] = [
    "playlist",
    "token",
    "main-playlist",
    "max-downloads",
    "discogs",
    "cookies",
];

/// Options that a new version may expect but an older `.env` does not have yet.
pub fn missing_settings(map: &BTreeMap<String, String>) -> Vec<&'static str> {
    [
        ("MUSIC_DIR", "music-dir"),
        ("SOUNDSAVE_BIND_ADDR", "site-address"),
        ("SOUNDSAVE_PORT", "site-port"),
    ]
    .into_iter()
    .filter(|(key, _)| map.get(*key).map(|v| v.trim().is_empty()).unwrap_or(true))
    .map(|(_, name)| name)
    .collect()
}

/// Ask only the settings the `.env` is missing (after an update with new options).
pub fn prompt_missing(env_file: &Path) -> Result<usize> {
    let mode = detect_mode(env_file);
    let mut map = read_env_file(env_file);
    let missing = missing_settings(&map);
    if missing.is_empty() {
        return Ok(0);
    }
    for key in &missing {
        prompt_for(key, &mut map, &mode)?;
    }
    write_env_file(env_file, &map)?;
    eprintln!("Saved {}.", env_file.display());
    Ok(missing.len())
}

fn prompt_for(key: &str, map: &mut BTreeMap<String, String>, mode: &Mode) -> Result<()> {
    match key {
        "token" | "YANDEX_TOKEN" => {
            let current = map
                .get("YANDEX_TOKEN")
                .cloned()
                .or_else(|| map.get("API_KEY").cloned())
                .unwrap_or_default();
            let value = ask_secret("Yandex Music token (not shown)", !current.is_empty())?;
            if !value.is_empty() {
                map.remove("API_KEY");
                map.insert("YANDEX_TOKEN".into(), protect_secret(&value, mode)?);
            }
        }
        "playlist" | "PLAYLIST_URL" => {
            let default = map.get("PLAYLIST_URL").cloned().unwrap_or_default();
            let value = ask("Yandex Music playlist URL", &default)?;
            if !value.is_empty() {
                if !value.contains("music.yandex") || !value.contains("/playlists/") {
                    bail!("not a Yandex Music playlist URL: {value}");
                }
                map.insert("PLAYLIST_URL".into(), value);
            }
        }
        "discogs" | "DISCOGS_TOKEN" => {
            let current = map.get("DISCOGS_TOKEN").cloned().unwrap_or_default();
            let value = ask_secret("Discogs token (optional, not shown)", !current.is_empty())?;
            if !value.is_empty() {
                map.insert("DISCOGS_TOKEN".into(), protect_secret(&value, mode)?);
            }
        }
        "cookies" | "YTDLP_COOKIES" => {
            // The cookies file is imported into an encrypted bundle: the file itself
            // is not needed afterwards (it is decrypted to a temp file only while
            // yt-dlp runs). Pointing at a new file replaces the bundle.
            let default = if map.contains_key("YTDLP_COOKIES_BUNDLE") {
                "set, Enter keeps".to_string()
            } else {
                map.get("YTDLP_COOKIES").cloned().unwrap_or_default()
            };
            let value = ask("Path to yt-dlp cookies.txt", &default)?;
            let value = value.trim().to_string();
            if value.is_empty() || value == "set, Enter keeps" {
                // Keep what is there: an existing bundle or a path.
            } else if value == "bundle" {
                import_cookies(map, mode)?;
            } else {
                let path = resolve_abs(&value)?;
                if !path.is_file() {
                    bail!("cookies file not found: {}", path.display());
                }
                import_cookies_from(map, mode, &path)?;
            }
        }
        "music-dir" | "MUSIC_DIR" => {
            let default = map.get("MUSIC_DIR").cloned().unwrap_or_default();
            let value = ask(
                "Music directory (each folder in it is a playlist)",
                &default,
            )?;
            if !value.is_empty() {
                let path = resolve_abs(&value)?;
                map.insert("MUSIC_DIR".into(), path.to_string_lossy().to_string());
            }
        }
        "backup-dir" | "BACKUP_DIR" => {
            let default = map.get("BACKUP_DIR").cloned().unwrap_or_default();
            let value = ask("Backup directory (optional)", &default)?;
            if !value.is_empty() {
                let path = resolve_abs(&value)?;
                map.insert("BACKUP_DIR".into(), path.to_string_lossy().to_string());
            }
        }
        "data-dir" | "DATA_DIR" => {
            let default = map.get("DATA_DIR").cloned().unwrap_or_default();
            let value = ask("Data directory (database, covers; optional)", &default)?;
            if !value.is_empty() {
                let path = resolve_abs(&value)?;
                map.insert("DATA_DIR".into(), path.to_string_lossy().to_string());
            }
        }
        "main-playlist" | "MAIN_PLAYLIST" => {
            let default = map
                .get("MAIN_PLAYLIST")
                .cloned()
                .unwrap_or_else(|| "Main".to_string());
            let value = ask("Folder for the imported tracks", &default)?;
            if !value.is_empty() {
                map.insert("MAIN_PLAYLIST".into(), value);
            }
        }
        "max-downloads" | "MAX_DOWNLOADS" => {
            let default = map
                .get("MAX_DOWNLOADS")
                .cloned()
                .unwrap_or_else(|| "20".to_string());
            let value = ask("Max downloads per sync", &default)?;
            if value.parse::<usize>().is_err() {
                bail!("MAX_DOWNLOADS must be a number, got {value}");
            }
            map.insert("MAX_DOWNLOADS".into(), value);
        }
        "site-port" | "SOUNDSAVE_PORT" => {
            let default = map
                .get("SOUNDSAVE_PORT")
                .cloned()
                .unwrap_or_else(|| "8765".to_string());
            let value = ask("Service web port (SOUNDSAVE_PORT)", &default)?;
            let port: u16 = value.parse().map_err(|_| {
                anyhow::anyhow!("SOUNDSAVE_PORT must be a port number, got {value}")
            })?;
            if port == 0 {
                bail!("SOUNDSAVE_PORT must be >= 1");
            }
            map.insert("SOUNDSAVE_PORT".into(), port.to_string());
        }
        "site-address" | "SOUNDSAVE_BIND_ADDR" => {
            let default = map
                .get("SOUNDSAVE_BIND_ADDR")
                .cloned()
                .unwrap_or_else(|| "0.0.0.0".to_string());
            let value = ask("Service web address (SOUNDSAVE_BIND_ADDR)", &default)?;
            if value.is_empty() {
                bail!("SOUNDSAVE_BIND_ADDR must not be empty");
            }
            map.insert("SOUNDSAVE_BIND_ADDR".into(), value);
        }
        other => bail!("unknown option to set: {other}"),
    }
    Ok(())
}

pub fn resolve_abs(value: &str) -> Result<PathBuf> {
    let trimmed = value.trim().trim_matches('"');
    let expanded = expand_user(trimmed);
    if expanded.is_absolute() {
        Ok(expanded)
    } else {
        bail!("path must be absolute: {trimmed}");
    }
}

fn set_unattended(
    key: &str,
    value: &str,
    map: &mut BTreeMap<String, String>,
    mode: &Mode,
) -> Result<()> {
    match key {
        "token" | "YANDEX_TOKEN" => {
            map.remove("API_KEY");
            map.insert("YANDEX_TOKEN".into(), protect_secret(value, mode)?);
        }
        "discogs" | "DISCOGS_TOKEN" => {
            map.insert("DISCOGS_TOKEN".into(), protect_secret(value, mode)?);
        }
        "cookies" | "YTDLP_COOKIES" => {
            // A path is imported into the encrypted bundle: the file is not needed
            // after that.
            let path = resolve_abs(value)?;
            import_cookies_from(map, mode, &path)?;
        }
        "cookies-bundle" | "YTDLP_COOKIES_BUNDLE" => {
            let path = resolve_abs(value)?;
            import_cookies_from(map, mode, &path)?;
        }
        "playlist" | "PLAYLIST_URL" => {
            if !value.contains("music.yandex") || !value.contains("/playlists/") {
                bail!("not a Yandex Music playlist URL: {value}");
            }
            map.insert("PLAYLIST_URL".into(), value.to_string());
        }
        "music-dir" | "MUSIC_DIR" => {
            map.insert(
                "MUSIC_DIR".into(),
                resolve_abs(value)?.to_string_lossy().to_string(),
            );
        }
        "backup-dir" | "BACKUP_DIR" => {
            map.insert(
                "BACKUP_DIR".into(),
                resolve_abs(value)?.to_string_lossy().to_string(),
            );
        }
        "data-dir" | "DATA_DIR" => {
            map.insert(
                "DATA_DIR".into(),
                resolve_abs(value)?.to_string_lossy().to_string(),
            );
        }
        "main-playlist" | "MAIN_PLAYLIST" => {
            map.insert("MAIN_PLAYLIST".into(), value.to_string());
        }
        "max-downloads" | "MAX_DOWNLOADS" => {
            if value.parse::<usize>().is_err() {
                bail!("MAX_DOWNLOADS must be a number, got {value}");
            }
            map.insert("MAX_DOWNLOADS".into(), value.to_string());
        }
        "site-port" | "SOUNDSAVE_PORT" => {
            let port: u16 = value.parse().map_err(|_| {
                anyhow::anyhow!("SOUNDSAVE_PORT must be a port number, got {value}")
            })?;
            if port == 0 {
                bail!("SOUNDSAVE_PORT must be >= 1");
            }
            map.insert("SOUNDSAVE_PORT".into(), port.to_string());
        }
        "site-address" | "SOUNDSAVE_BIND_ADDR" => {
            if value.trim().is_empty() {
                bail!("SOUNDSAVE_BIND_ADDR must not be empty");
            }
            map.insert("SOUNDSAVE_BIND_ADDR".into(), value.to_string());
        }
        other => bail!("unknown option to set: {other}"),
    }
    Ok(())
}

fn unset_key(key: &str, map: &mut BTreeMap<String, String>) -> Result<()> {
    let actual = match key {
        "token" | "YANDEX_TOKEN" => "YANDEX_TOKEN",
        "discogs" | "DISCOGS_TOKEN" => "DISCOGS_TOKEN",
        "cookies" | "YTDLP_COOKIES" => "YTDLP_COOKIES",
        "cookies-bundle" | "YTDLP_COOKIES_BUNDLE" => "YTDLP_COOKIES_BUNDLE",
        "playlist" | "PLAYLIST_URL" => "PLAYLIST_URL",
        "music-dir" | "MUSIC_DIR" => "MUSIC_DIR",
        "backup-dir" | "BACKUP_DIR" => "BACKUP_DIR",
        "data-dir" | "DATA_DIR" => "DATA_DIR",
        "main-playlist" | "MAIN_PLAYLIST" => "MAIN_PLAYLIST",
        "max-downloads" | "MAX_DOWNLOADS" => "MAX_DOWNLOADS",
        "site-port" | "SOUNDSAVE_PORT" => "SOUNDSAVE_PORT",
        "site-address" | "SOUNDSAVE_BIND_ADDR" => "SOUNDSAVE_BIND_ADDR",
        other => bail!("unknown option to unset: {other}"),
    };
    map.remove(actual);
    if actual == "YANDEX_TOKEN" {
        map.remove("API_KEY");
    }
    if actual == "YTDLP_COOKIES" {
        map.remove("YTDLP_COOKIES_BUNDLE");
        if cfg!(not(windows)) {
            // Our copy, not the file of the user. It may not exist.
            let _ = std::fs::remove_file(own_cookies_file()?);
        }
    }
    Ok(())
}

pub fn run_init(env_file: &Path, options: InitOptions) -> Result<()> {
    let exists = env_file.is_file();
    let mode = detect_mode(env_file);
    let mut map = if exists {
        read_env_file(env_file)
    } else {
        BTreeMap::new()
    };

    if let Some(key) = &options.set {
        if options.unset {
            unset_key(key, &mut map)?;
        } else if let Some(value) = &options.value {
            if value.is_empty() {
                unset_key(key, &mut map)?;
            } else {
                set_unattended(key, value, &mut map, &mode)?;
            }
        } else {
            prompt_for(key, &mut map, &mode)?;
        }
        write_env_file(env_file, &map)?;
        eprintln!("Saved {}.", env_file.display());
        return Ok(());
    }

    if options.quiet {
        bail!("init without --set needs an interactive console");
    }
    if !exists {
        eprintln!(
            "No configuration found at {}. Let's create it.",
            env_file.display()
        );
    } else {
        eprintln!(
            "Editing {}. Press Enter to keep the current value.",
            env_file.display()
        );
    }
    for key in LIBRARY_KEYS {
        prompt_for(key, &mut map, &mode)?;
    }
    let imports = map.contains_key("PLAYLIST_URL");
    if crate::console::ask_yes("Import tracks from a Yandex Music playlist?", imports)? {
        for key in IMPORT_KEYS {
            prompt_for(key, &mut map, &mode)?;
        }
    } else {
        map.remove("PLAYLIST_URL");
    }
    write_env_file(env_file, &map)?;
    eprintln!("Configuration saved to {}.", env_file.display());
    let created = crate::install::ensure_config_dirs(env_file)?;
    for dir in &created {
        eprintln!("Created {}", dir.display());
    }
    // Offer to start the docker container if it is not running yet.
    offer_start(env_file, options.yes)?;
    Ok(())
}

/// Start the service container now? Skipped when Docker is missing or the container runs.
fn offer_start(env_file: &Path, yes: bool) -> Result<()> {
    if yes || !crate::console::interactive_ok() {
        return Ok(());
    }
    if crate::tools::find_in_path("docker").is_none() {
        eprintln!(
            "Docker was not found in PATH; start the container later with `soundmini start`."
        );
        return Ok(());
    }
    if crate::service::container::container_running() {
        return Ok(());
    }
    if crate::console::ask_yes("Start the service container now?", true)? {
        let env_file = env_file.to_path_buf();
        crate::service::container::run_start(&env_file, None, false)?;
    }
    Ok(())
}

/// Resolve the config path: explicit --env-file, then the installed config, then next to the exe.
/// On Linux the installed config is always in the settings folder.
pub fn resolve_env_file(explicit: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    #[cfg(windows)]
    if let Some((dir, mode, value)) = crate::install::find_install() {
        if let Some(env_file) = value.get("env_file").and_then(|v| v.as_str()) {
            let path = PathBuf::from(env_file);
            if path.is_file() {
                return path;
            }
        }
        let candidate = dir.join(".env");
        if candidate.is_file() {
            return candidate;
        }
        if let Ok(path) = crate::install::installed_config_path(&mode) {
            if path.is_file() {
                return path;
            }
        }
    }
    #[cfg(not(windows))]
    if let Ok(dir) = crate::service::compose::compose_dir() {
        return dir.join(".env");
    }
    crate::install::default_env_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches: a cookies text written into `.env`, where only its first line is read.
    #[test]
    fn cookies_go_into_their_own_file_and_env_keeps_the_path() {
        let dir = std::env::temp_dir().join(format!("soundmini-cookies-{}", std::process::id()));
        let file = dir.join("cookies.txt");
        let mut map = BTreeMap::from([("YTDLP_COOKIES_BUNDLE".to_string(), "old".to_string())]);
        store_cookies_file(&mut map, "# Netscape\nline two\n", &file).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "# Netscape\nline two\n"
        );
        assert_eq!(map["YTDLP_COOKIES"], file.to_string_lossy());
        assert!(!map.contains_key("YTDLP_COOKIES_BUNDLE"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
