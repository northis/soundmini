//! Home folder, Windows path forms and safe file writes.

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

/// The home folder: `USERPROFILE` on Windows, `HOME` on Linux.
pub fn home_dir() -> Option<PathBuf> {
    ["USERPROFILE", "HOME"]
        .into_iter()
        .find_map(|name| std::env::var_os(name).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// Replace a leading `~/` with the home folder.
pub fn expand_user(path: &str) -> PathBuf {
    let rest = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"));
    match (rest, home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

/// Create a folder and its parents. On Linux only the owner can open the new ones.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Write *text* into the same file. On Linux only the owner can read it.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    // The mode above is for a new file only.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    std::io::Write::write_all(&mut file, text.as_bytes())
}

/// Write a file in one step, so that a crash never leaves a half-written one.
/// The callers store settings, so on Linux only the owner can read the file.
pub fn write_text_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    write_private(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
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
    fn only_a_leading_tilde_means_the_home_folder() {
        let home = home_dir().expect("the test host has a home folder");
        assert_eq!(expand_user("~/music"), home.join("music"));
        assert_eq!(expand_user("/srv/~/music"), Path::new("/srv/~/music"));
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(file.parent().unwrap()), 0o700);
            // An old file that everyone could read is closed too.
            std::fs::set_permissions(&file, PermissionsExt::from_mode(0o644)).unwrap();
            write_private(&file, "three").unwrap();
            assert_eq!(mode(&file), 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
