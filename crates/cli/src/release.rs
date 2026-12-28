//! Releases of this repository on GitHub.

use std::time::Duration;

/// The repository the binary was built from (CI sets it; a fork updates from itself).
const BUILT_REPO: &str = env!("SOUNDMINI_REPO");

const ASSET: &str = "soundmini-host-installer-x86_64-pc-windows-msvc.exe";

pub(crate) fn repo() -> String {
    std::env::var("SOUNDMINI_REPO")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| BUILT_REPO.to_string())
}

/// Latest release tag and asset URL from GitHub (works without repository).
pub(crate) fn latest_release() -> Option<(String, String)> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", repo());
    let client = reqwest::blocking::Client::builder()
        .user_agent("soundmini")
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let value: serde_json::Value = client.get(&url).send().ok()?.json().ok()?;
    let tag = value.get("tag_name")?.as_str()?.to_string();
    let assets = value.get("assets")?.as_array()?;
    let asset = assets
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(ASSET))?;
    let url = asset.get("browser_download_url")?.as_str()?.to_string();
    Some((tag, url))
}

/// Check the latest release version (async, for the no-argument start screen).
pub(crate) async fn check_latest_version() -> Option<String> {
    let client = reqwest::Client::builder()
        .user_agent("soundmini")
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    let url = format!("https://api.github.com/repos/{}/releases/latest", repo());
    let value: serde_json::Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    value
        .get("tag_name")
        .and_then(|t| t.as_str())
        .map(|t| t.trim_start_matches('v').to_string())
}
