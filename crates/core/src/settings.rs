//! Filesystem layout for the web library.

use crate::config::Config;
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct WebSettings {
    pub music_dir: PathBuf,
    pub target_dir: PathBuf,
    pub data_dir: PathBuf,
    pub host: String,
    pub port: u16,
    pub main_playlist: Option<String>,
    /// Tracks are imported from a Yandex Music playlist into `target_dir`.
    /// Without it every folder of `music_dir` is an ordinary playlist.
    pub import: bool,
}

/// Canonicalize, stripping the Windows `\\?\` verbatim prefix so paths compare and join predictably.
/// A folder that does not exist yet gets the real path of its parent.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    match (path.canonicalize(), path.parent(), path.file_name()) {
        (Ok(resolved), _, _) => strip_verbatim(&resolved),
        (Err(_), Some(parent), Some(name)) => resolve(parent).join(name),
        _ => path.to_path_buf(),
    }
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        return match rest.strip_prefix("UNC\\") {
            Some(share) => PathBuf::from(format!("\\\\{share}")),
            None => PathBuf::from(rest),
        };
    }
    path.to_path_buf()
}

impl WebSettings {
    pub fn from_config(config: &Config) -> Result<WebSettings> {
        let music_dir = resolve(&config.music_dir);
        let target_dir = resolve(&config.target_dir);
        let import = config.playlist_url.is_some();
        let data_dir =
            resolve(&config.data_dir.clone().unwrap_or_else(|| {
                if import { &target_dir } else { &music_dir }.join(".soundsave")
            }));
        // The target folder may not exist yet; compare the resolved parent then.
        let music_check = music_dir
            .canonicalize()
            .unwrap_or_else(|_| music_dir.clone());
        let target_check = target_dir
            .canonicalize()
            .unwrap_or_else(|_| target_dir.clone());
        if target_check != music_check && !target_check.starts_with(&music_check) {
            // When the target does not exist yet, its nearest existing parent must be inside MUSIC_DIR.
            let mut probe = target_check.clone();
            while !probe.exists() {
                match probe.parent() {
                    Some(parent) => probe = parent.to_path_buf(),
                    None => break,
                }
            }
            let probe = probe.canonicalize().unwrap_or(probe);
            if probe != music_check && !probe.starts_with(&music_check) {
                bail!("TARGET_DIR must be inside MUSIC_DIR");
            }
        }
        Ok(WebSettings {
            music_dir,
            target_dir,
            data_dir,
            host: config.web_host.clone(),
            port: config.web_port,
            main_playlist: config.main_playlist.clone(),
            import,
        })
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("library.sqlite3")
    }

    pub fn covers_dir(&self) -> PathBuf {
        self.data_dir.join("covers")
    }

    pub fn is_multi_playlist(&self) -> bool {
        !self.import || self.target_dir != self.music_dir
    }

    pub fn main_playlist_name(&self) -> String {
        if let Some(name) = &self.main_playlist {
            if !name.is_empty() {
                return name.clone();
            }
        }
        self.target_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Main".to_string())
    }

    pub fn ensure(&self) -> Result<()> {
        if !self.music_dir.exists() {
            bail!("MUSIC_DIR does not exist: {}", self.music_dir.display());
        }
        if !self.music_dir.is_dir() {
            bail!("MUSIC_DIR is not a directory: {}", self.music_dir.display());
        }
        if self.import && self.target_dir != self.music_dir {
            if self.target_dir.parent() != Some(self.music_dir.as_path()) {
                bail!("TARGET_DIR must be an immediate subfolder of MUSIC_DIR");
            }
            std::fs::create_dir_all(&self.target_dir)?;
        }
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(self.covers_dir())?;
        Ok(())
    }

    pub fn playlist_path(&self, folder_name: &str) -> Result<PathBuf, String> {
        if folder_name == "." {
            return Ok(self.music_dir.clone());
        }
        let bad = folder_name.is_empty()
            || folder_name.contains('/')
            || folder_name.contains('\\')
            || folder_name == "..";
        if bad {
            return Err(format!("Invalid playlist folder: {folder_name:?}"));
        }
        let path = resolve(&self.music_dir.join(folder_name));
        if !path.starts_with(&self.music_dir) {
            return Err(format!("Playlist escapes MUSIC_DIR: {folder_name:?}"));
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verbatim_prefix_is_removed_from_local_and_network_paths() {
        let strip = |path: &str| strip_verbatim(Path::new(path));
        assert_eq!(strip(r"\\?\E:\music"), Path::new(r"E:\music"));
        assert_eq!(strip(r"\\?\UNC\nas\music"), Path::new(r"\\nas\music"));
        assert_eq!(strip(r"\\nas\music"), Path::new(r"\\nas\music"));
    }
}
