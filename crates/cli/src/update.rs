//! `soundmini update`: replace the utility from GitHub Releases and recreate the
//! service container.

use crate::console::{ask_yes, interactive_ok};
use crate::doctor::verify_install;
use crate::release::latest_release;
use crate::service::compose::{compose_dir, compose_path, env_values, render_compose_with};
use crate::service::container::{container_running, read_config, restore_previous, run_container};
use crate::service::docker::require_docker;
use anyhow::{bail, Result};
use soundmini_platform::exe_swap::{new_next_to, remove_old_exe, swap_exe};
use soundmini_platform::os_error::english;
use std::path::{Path, PathBuf};

pub(crate) fn run_update(
    env_file: &Path,
    _branch: &str,
    rollback: bool,
    force: bool,
    port: u16,
    quiet: bool,
) -> Result<()> {
    let config = read_config(env_file);
    let port = if port == 8765 { config.web_port } else { port };
    require_docker()?;
    let compose = compose_path()?;
    if rollback {
        if !compose.is_file() {
            let _ = render_compose_with(env_file, &env_values(env_file))?;
        }
        return restore_previous(&compose, port);
    }
    let Some((tag, asset)) = latest_release() else {
        bail!("cannot reach GitHub Releases");
    };
    let updated = update_utility(&tag, &asset, quiet)?;
    // New options may have appeared since this .env was written: ask for the missing ones.
    if !quiet && interactive_ok() {
        let missing = crate::init::missing_settings(&crate::init::read_env_file(env_file));
        if !missing.is_empty() {
            eprintln!(
                "{} {}",
                crate::style::heading("Settings:"),
                crate::style::warn("some options are not set yet")
            );
            if ask_yes("Fill in the missing settings now?", true)? {
                let _ = crate::init::prompt_missing(env_file);
            }
        }
    }
    let port = {
        let config = read_config(env_file);
        if port == 0 {
            config.web_port
        } else {
            port
        }
    };
    // When the utility itself was replaced, the compose template and the port logic in
    // *this* process are the old ones. Run the container step through the new exe.
    if updated {
        let running = container_running();
        let want_container = running
            || quiet
            || !interactive_ok()
            || ask_yes("Start the service container now?", true)?;
        if want_container {
            if !quiet {
                eprintln!("Soundmini {tag} is installed; it replaces this exe now and starts the container.");
            }
            hand_start_to_new_exe(env_file, &tag, quiet)?;
        } else if swap_in_new_exe() {
            if !quiet {
                eprintln!("Soundmini updated to {tag}.");
            }
        } else if !quiet {
            eprintln!(
                "warning: cannot replace this exe now; the new version is kept and takes over on the next start."
            );
        }
        // The shortcuts name the same folder, so recreate them for the installed copy.
        verify_install(quiet);
        return Ok(());
    }
    let running = container_running();
    if running || quiet || !interactive_ok() {
        run_container(env_file, &tag, port, quiet)?;
    } else if ask_yes("Start the service container now?", true)? {
        run_container(env_file, &tag, port, quiet)?;
        if !quiet {
            eprintln!("Service container is running {tag}");
        }
    }
    let _ = force;
    Ok(())
}

fn update_utility(tag: &str, asset_url: &str, quiet: bool) -> Result<bool> {
    let current_version = crate::VERSION;
    let target_version = tag.trim_start_matches('v');
    if target_version == current_version && !std::env::var("SOUNDMINI_FORCE").is_ok() {
        if !quiet {
            eprintln!("soundmini is already {current_version}");
        }
        return Ok(false);
    }
    if !quiet {
        eprintln!("Downloading soundmini {target_version}...");
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent("soundmini")
        .build()?;
    let bytes = client.get(asset_url).send()?.error_for_status()?.bytes()?;
    let cache_dir = compose_dir()?;
    std::fs::create_dir_all(&cache_dir)?;
    let download = cache_dir.join(format!("soundmini-{target_version}.exe"));
    std::fs::write(&download, &bytes)?;
    self_replace(&download)?;
    let _ = std::fs::remove_file(&download);
    cleanup_downloads(&cache_dir);
    if !quiet {
        eprintln!("Downloaded soundmini {target_version}; it replaces the current exe now.");
    }
    Ok(true)
}

/// Remove old downloaded installers and swap scripts left in the cache folder.
fn cleanup_downloads(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let stale = (name.starts_with("soundmini-") && name.ends_with(".exe"))
            || (name.ends_with(".tmp"))
            || (name.ends_with(".cmd"));
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Copy the downloaded exe next to the running one as `<exe>.new`.
fn self_replace(download: &Path) -> Result<()> {
    let current = std::env::current_exe()?;
    let new = new_next_to(&current);
    std::fs::copy(download, &new)?;
    // The swap copies the permissions, and a downloaded file is not executable.
    #[cfg(unix)]
    std::fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    Ok(())
}

/// Put the downloaded exe in place and run the container step from it: the new
/// binary has the fresh compose template and the port logic of this release.
/// The old exe is renamed to `<exe>.old` and removed on the next start.
fn hand_start_to_new_exe(env_file: &Path, tag: &str, quiet: bool) -> Result<()> {
    // Before the swap: on Linux the path follows the renamed file to `<exe>.old`.
    let current = std::env::current_exe()?;
    if !swap_in_new_exe() {
        // Nothing to swap (or the swap failed): run the container step here,
        // with this process's own template.
        return run_container(env_file, tag, read_config(env_file).web_port, quiet);
    }
    let mut cmd = std::process::Command::new(&current);
    cmd.arg("--env-file").arg(env_file);
    cmd.arg("start").arg("--tag").arg(tag);
    if quiet {
        cmd.arg("--quiet");
    }
    // In this console and to the end: the user sees the pull and any error.
    if !cmd.status()?.success() {
        bail!("the container was not updated. Run `soundmini start` to try again.");
    }
    Ok(())
}

/// Path of the pending replacement `soundmini.exe.new` next to the current exe.
pub(crate) fn pending_update_new() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let new = new_next_to(&current);
    if new.is_file() {
        Some(new)
    } else {
        None
    }
}

/// Swap `<exe>.new` in over the running exe without waiting for this process to
/// exit: Windows lets a running program be *renamed* (only delete/replace is
/// denied), so the current exe becomes `<exe>.old` and the new one takes its
/// place. Does nothing when there is nothing to swap.
///
/// Returns true when the exe on disk was replaced.
pub(crate) fn swap_in_new_exe() -> bool {
    match std::env::current_exe() {
        Ok(current) => swap_exe(&current).unwrap_or_else(|err| {
            eprintln!(
                "warning: cannot place the new soundmini.exe: {}",
                english(&err)
            );
            false
        }),
        Err(_) => false,
    }
}

/// Remove `<exe>.old` left behind by a swap. Called on every start: the old
/// process has exited by then and the file is no longer locked.
pub(crate) fn cleanup_old_exe() {
    if let Ok(current) = std::env::current_exe() {
        remove_old_exe(&current);
    }
}
