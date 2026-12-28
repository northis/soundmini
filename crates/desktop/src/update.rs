//! In-place update from GitHub Releases, same scheme as the host utility:
//! download the installer, put it next to the running exe as `<exe>.new`,
//! rename the running exe to `<exe>.old`, copy `.new` into place, restart and
//! remove `.old` on the next start.

use crate::paths;
use anyhow::{anyhow, Result};
use soundmini_platform::exe_swap::{new_next_to, remove_old_exe, swap_exe};
use std::time::Duration;

/// The repository this binary was built from (a fork updates from itself).
pub const BUILT_REPO: &str = env!("SOUNDMINI_REPO");
pub const ASSET: &str = "soundmini-player-installer-x86_64-pc-windows-msvc.exe";

pub fn repo() -> String {
    std::env::var("SOUNDMINI_REPO")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| BUILT_REPO.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub tag: String,
    pub version: String,
    pub asset_url: String,
    pub size: u64,
}

pub const fn current_version() -> &'static str {
    env!("SOUNDMINI_VERSION")
}

pub const fn commit() -> &'static str {
    match option_env!("SOUNDMINI_COMMIT") {
        Some(value) if !value.is_empty() => value,
        _ => "dev",
    }
}

/// GitHub page of this build's release.
pub fn release_url() -> String {
    format!(
        "https://github.com/{BUILT_REPO}/releases/tag/v{}",
        current_version()
    )
}

/// GitHub page of the commit this build was made from.
pub fn commit_url() -> String {
    format!("https://github.com/{BUILT_REPO}/commit/{}", commit())
}

/// Query GitHub Releases for the newest version of our repository.
pub fn latest_release() -> Result<Release> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", repo());
    let client = reqwest::blocking::Client::builder()
        .user_agent("soundmini-player")
        .timeout(Duration::from_secs(15))
        .build()?;
    let response = client.get(&url).send()?;
    if !response.status().is_success() {
        return Err(anyhow!("GitHub answered {}", response.status()));
    }
    let value: serde_json::Value = response.json()?;
    let tag = value
        .get("tag_name")
        .and_then(|t| t.as_str())
        .ok_or_else(|| anyhow!("no tag_name in the release"))?
        .to_string();
    let assets = value
        .get("assets")
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default();
    let asset = player_asset(&assets).ok_or_else(|| anyhow!("the release has no {ASSET}"))?;
    let asset_url = asset
        .get("browser_download_url")
        .and_then(|u| u.as_str())
        .ok_or_else(|| anyhow!("asset without a URL"))?
        .to_string();
    let size = asset.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
    Ok(Release {
        version: tag.trim_start_matches('v').to_string(),
        tag,
        asset_url,
        size,
    })
}

/// Only the exact name: another asset of the release is another program.
fn player_asset(assets: &[serde_json::Value]) -> Option<&serde_json::Value> {
    assets
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(ASSET))
}

/// Download the release asset into `<exe>.new`, replacing any older leftover.
pub fn download_into_place(release: &Release) -> Result<()> {
    let current = paths::exe_path()?;
    let new = new_next_to(&current);
    let _ = std::fs::remove_file(&new);
    let client = reqwest::blocking::Client::builder()
        .user_agent("soundmini-player")
        .timeout(Duration::from_secs(300))
        .build()?;
    let mut response = client.get(&release.asset_url).send()?;
    if !response.status().is_success() {
        return Err(anyhow!("download failed: {}", response.status()));
    }
    let mut file = std::fs::File::create(&new)?;
    std::io::copy(&mut response, &mut file)?;
    drop(file);
    if std::fs::metadata(&new).map(|m| m.len()).unwrap_or(0) == 0 {
        let _ = std::fs::remove_file(&new);
        return Err(anyhow!("downloaded an empty file"));
    }
    Ok(())
}

/// Swap `<exe>.new` in over the running exe without waiting for exit: Windows
/// allows a running program to be renamed, only delete/replace is denied.
/// Returns true when the exe on disk was replaced.
pub fn swap_in_new_exe() -> bool {
    match paths::exe_path() {
        Ok(current) => swap_exe(&current).unwrap_or(false),
        Err(_) => false,
    }
}

/// Remove `<exe>.old` left by a swap. Called on every start.
pub fn cleanup_old_exe() {
    if let Ok(current) = paths::exe_path() {
        remove_old_exe(&current);
    }
}

/// Launch the (already swapped-in) exe again.
pub fn restart() -> Result<()> {
    let current = paths::exe_path()?;
    let mut command = std::process::Command::new(&current);
    command.stdin(std::process::Stdio::null());
    command.spawn()?;
    Ok(())
}

/// A `.new` left in place from an interrupted earlier start is applied on the
/// next run, the same way the host utility retries the swap.
pub fn resume_pending_swap() {
    if swap_in_new_exe() {
        let _ = restart();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_takes_the_player_asset_only() {
        let host =
            serde_json::json!({"name": "soundmini-host-installer-x86_64-pc-windows-msvc.exe"});
        let player = serde_json::json!({"name": ASSET});
        assert_eq!(player_asset(&[host.clone(), player.clone()]), Some(&player));
        assert_eq!(player_asset(&[host]), None);
        // The release workflow must publish the name this client looks for.
        let workflow = include_str!("../../../.github/workflows/release.yml");
        let artifact = ASSET.trim_end_matches("-x86_64-pc-windows-msvc.exe");
        assert!(
            workflow.contains(&format!("artifact: {artifact}\n"))
                || workflow.contains(&format!("artifact: {artifact}\r\n"))
        );
    }
}
