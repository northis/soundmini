//! Windows path forms and safe file writes.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Drop the `\\?\` extended-length prefix: file APIs accept it, but the shell
/// cannot run such a path and shows a shortcut with it as having no Target.
pub fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path.to_path_buf();
    };
    match rest.strip_prefix(r"UNC\") {
        Some(share) => PathBuf::from(format!(r"\\{share}")),
        None => PathBuf::from(rest),
    }
}

/// The real path without the `\\?\` prefix. A path that does not exist stays as is.
pub fn canonical_path(path: &Path) -> PathBuf {
    plain_path(&path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
}

/// Write a file in one step, so that a crash never leaves a half-written one.
pub fn write_text_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verbatim_prefix_is_removed_from_local_and_network_paths() {
        let plain = |path: &str| plain_path(Path::new(path));
        assert_eq!(plain(r"\\?\E:\music"), Path::new(r"E:\music"));
        assert_eq!(plain(r"E:\music"), Path::new(r"E:\music"));
        assert_eq!(plain(r"\\?\UNC\nas\music"), Path::new(r"\\nas\music"));
        assert_eq!(plain(r"\\nas\music"), Path::new(r"\\nas\music"));
    }

    #[test]
    fn an_atomic_write_replaces_the_file_and_leaves_no_other() {
        let dir = std::env::temp_dir().join(format!("soundmini-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("new folder").join(".env");
        write_text_atomic(&file, "one").unwrap();
        write_text_atomic(&file, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(file.parent().unwrap().read_dir().unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
