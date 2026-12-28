//! Product paths and names. The names differ from "Soundmini" so nothing
//! collides with the host utility `Soundmini`.

use anyhow::{Context, Result};
use std::path::PathBuf;

pub const PRODUCT: &str = "Soundmini Player";
/// Name of the program folder.
pub const INSTALL_DIR_NAME: &str = "SoundminiPlayer";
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

/// Thumbnails of the track covers.
pub fn covers_dir() -> Result<PathBuf> {
    Ok(cache_dir()?.join("covers"))
}

pub fn logs_dir() -> Result<PathBuf> {
    Ok(local_appdata()?.join("logs"))
}

pub fn config_file() -> Result<PathBuf> {
    Ok(appdata()?.join("config.json"))
}

/// The installed copy: `%LOCALAPPDATA%\Programs\SoundminiPlayer`.
pub fn default_install_dir() -> Result<PathBuf> {
    Ok(env_path("LOCALAPPDATA", ".")
        .join("Programs")
        .join(INSTALL_DIR_NAME))
}

/// Install folder inside a folder the user picked: the program gets its own
/// subfolder unless the picked folder already has that name.
pub fn install_dir_in(picked: PathBuf) -> PathBuf {
    let own = picked
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(INSTALL_DIR_NAME));
    if own {
        picked
    } else {
        picked.join(INSTALL_DIR_NAME)
    }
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
        return match rest.strip_prefix("UNC\\") {
            Some(share) => PathBuf::from(format!("\\\\{share}")),
            None => PathBuf::from(rest),
        };
    }
    canonical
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_folder_is_added_once() {
        let add = |path: &str| install_dir_in(PathBuf::from(path));
        assert_eq!(add("D:\\Apps"), PathBuf::from("D:\\Apps\\SoundminiPlayer"));
        assert_eq!(add("D:\\"), PathBuf::from("D:\\SoundminiPlayer"));
        assert_eq!(
            add("D:\\soundminiplayer\\"),
            PathBuf::from("D:\\soundminiplayer")
        );
    }

    #[test]
    fn a_network_path_keeps_its_leading_backslashes() {
        let path = std::path::Path::new(r"\\?\UNC\localhost\soundmini-none\a");
        assert_eq!(
            plain_path(path),
            std::path::Path::new(r"\\localhost\soundmini-none\a")
        );
    }
}
