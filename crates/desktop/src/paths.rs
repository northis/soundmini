//! Product paths and names. Every name here is "Soundmini Player" so nothing
//! collides with the host utility `Soundmini`.

use anyhow::{Context, Result};
use std::path::PathBuf;

pub const PRODUCT: &str = "Soundmini Player";
pub const EXE_NAME: &str = "soundmini-player.exe";
pub const MARKER_NAME: &str = ".soundmini-player-install.json";
pub const REG_KEY: &str = "Software\\Soundmini Player";
pub const UNINSTALL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Soundmini Player";
pub const SHORTCUT_NAME: &str = "Soundmini Player.lnk";
pub const UNINSTALL_SHORTCUT_NAME: &str = "Uninstall Soundmini Player.lnk";
pub const URI_SCHEME: &str = "soundmini";

fn env_path(key: &str, fallback: &str) -> PathBuf {
    std::env::var_os(key)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(fallback))
}

pub fn appdata() -> Result<PathBuf> {
    Ok(env_path("APPDATA", ".").join(PRODUCT))
}

pub fn local_appdata() -> Result<PathBuf> {
    Ok(env_path("LOCALAPPDATA", ".").join(PRODUCT))
}

/// Music cache: user-local, not roaming.
pub fn cache_dir() -> Result<PathBuf> {
    Ok(local_appdata()?.join("cache"))
}

pub fn config_file() -> Result<PathBuf> {
    Ok(appdata()?.join("config.json"))
}

/// The installed copy: `%LOCALAPPDATA%\\Programs\\Soundmini Player`.
pub fn default_install_dir() -> Result<PathBuf> {
    Ok(env_path("LOCALAPPDATA", ".").join("Programs").join(PRODUCT))
}

pub fn start_menu_dir() -> Result<PathBuf> {
    Ok(env_path("APPDATA", ".")
        .join("Microsoft\\Windows\\Start Menu\\Programs")
        .join(PRODUCT))
}

/// Desktop folder itself: the shortcut lives directly on it, no subfolder.
pub fn desktop_dir() -> Result<PathBuf> {
    Ok(env_path("USERPROFILE", ".").join("Desktop"))
}

pub fn exe_path() -> Result<PathBuf> {
    Ok(std::env::current_exe()?)
}

/// `<dir>/<exe name>.new` next to *exe* — the downloaded update waiting to be swapped in.
pub fn new_next_to(exe: &std::path::Path) -> PathBuf {
    sibling(exe, "new")
}

/// `<dir>/<exe name>.old` — the replaced exe, removed on the next start.
pub fn old_next_to(exe: &std::path::Path) -> PathBuf {
    sibling(exe, "old")
}

fn sibling(exe: &std::path::Path, ext: &str) -> PathBuf {
    exe.with_file_name(format!(
        "{}.{ext}",
        exe.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| EXE_NAME.to_string())
    ))
}

/// Canonicalize without the `\\?\` prefix: the shell rejects that form in the
/// command line it builds from the uninstall registry entry.
pub fn plain_path(path: &std::path::Path) -> PathBuf {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = canonical.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        return PathBuf::from(rest.strip_prefix("UNC\\").unwrap_or(rest));
    }
    canonical
}

/// Resolve a path from the config file, tolerating quotes and `~`.
pub fn tidy_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"');
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Ok(home) = std::env::var("USERPROFILE") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Write a file in one step so a crash never leaves a half-written config.
pub fn write_text_atomic(path: &std::path::Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}
