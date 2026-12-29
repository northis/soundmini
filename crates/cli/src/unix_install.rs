//! The installation on Linux: paths, check and removal. `install.sh` puts the
//! program in place, so there is no install step here.

use crate::service::compose::compose_dir;
use anyhow::{bail, Context, Result};
use soundmini_platform::os_error::english;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Files of the settings folder that the utility writes.
const SETTINGS_FILES: [&str; 4] = [".env", "docker-compose.yml", "yandex_token", "cookies.txt"];

/// The installed program, when it is there.
pub(crate) fn installed_exe() -> Option<PathBuf> {
    soundmini_platform::paths::home_dir()
        .map(|home| home.join(".local/bin/soundmini"))
        .filter(|exe| exe.is_file())
}

pub(crate) fn install() -> Result<()> {
    bail!(
        "`soundmini install` is for Windows. On Linux run:\n  curl -fsSL https://github.com/{}/releases/latest/download/install.sh | sh",
        crate::release::repo()
    )
}

pub(crate) fn uninstall(all_users: bool, all_settings: bool, quiet: bool, yes: bool) -> Result<()> {
    if all_users {
        bail!("--allusers is for Windows: on Linux Soundmini is installed for one user");
    }
    let Some(exe) = installed_exe() else {
        if !quiet {
            eprintln!("Soundmini is not installed.");
        }
        return Ok(());
    };
    let mut remove_settings = all_settings;
    if !quiet && !yes && !all_settings {
        eprintln!("Remove {}?", exe.display());
        remove_settings = crate::console::ask_yes("Also delete .env and settings?", false)?;
    }
    std::fs::remove_file(&exe).with_context(|| format!("removing {}", exe.display()))?;
    if remove_settings {
        remove_settings_from(&compose_dir()?)?;
    }
    if !quiet {
        eprintln!("Uninstalled Soundmini from {}.", exe.display());
        eprintln!("The music and the library database stay. To remove the service container, run `docker rm -f soundmini`.");
    }
    Ok(())
}

/// Delete only our own files: the user may keep something else in the folder.
fn remove_settings_from(dir: &Path) -> Result<()> {
    for name in SETTINGS_FILES {
        let path = dir.join(name);
        match std::fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                return Err(err).with_context(|| format!("removing {}", path.display()));
            }
            _ => {}
        }
    }
    // Fails when the folder has other files: then it stays.
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

/// `soundmini doctor`: create the missing folders and close the settings to others.
pub(crate) fn verify(quiet: bool) {
    let mut restored = Vec::new();
    if let Ok(dir) = compose_dir() {
        restored = close_settings(&dir);
        let env = dir.join(".env");
        if env.is_file() {
            if let Ok(created) = crate::install::ensure_config_dirs(&env) {
                restored.extend(created.iter().map(|p| format!("folder {}", p.display())));
            }
        }
    }
    if quiet {
        return;
    }
    if installed_exe().is_none() {
        eprintln!("Soundmini is not installed in ~/.local/bin.");
    }
    if restored.is_empty() {
        eprintln!("Install check: everything is in place.");
    } else {
        eprintln!("Install check restored: {}", restored.join(", "));
    }
}

/// Take the access of other users away from the files with secrets.
fn close_settings(dir: &Path) -> Vec<String> {
    let mut changed = Vec::new();
    for name in SETTINGS_FILES {
        let path = dir.join(name);
        let Ok(meta) = path.metadata() else { continue };
        if meta.permissions().mode() & 0o077 == 0 {
            continue;
        }
        match std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
            Ok(()) => changed.push(format!("permissions of {}", path.display())),
            Err(err) => eprintln!(
                "warning: cannot restrict {}: {}",
                path.display(),
                english(&err)
            ),
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_closed_to_others_and_removed_without_foreign_files() {
        let dir = std::env::temp_dir().join(format!("soundmini-unix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(&env, "YANDEX_TOKEN=secret\n").unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();

        assert_eq!(close_settings(&dir).len(), 1);
        assert_eq!(env.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert!(close_settings(&dir).is_empty());

        remove_settings_from(&dir).unwrap();
        assert!(!env.exists());
        assert!(dir.join("notes.txt").is_file());
        std::fs::remove_file(dir.join("notes.txt")).unwrap();
        remove_settings_from(&dir).unwrap();
        assert!(!dir.exists());
    }
}
