//! Releases of this repository on GitHub.

use std::time::Duration;

/// The repository the binary was built from (CI sets it; a fork updates from itself).
const BUILT_REPO: &str = env!("SOUNDMINI_REPO");

/// The release file with the utility for this system. The names are set in
/// `.github/workflows/release.yml`.
fn asset_name(os: &str, arch: &str) -> String {
    match os {
        "windows" => format!("soundmini-host-installer-{arch}-pc-windows-msvc.exe"),
        _ => format!("soundmini-host-{arch}-unknown-{os}-musl"),
    }
}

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
    let name = asset_name(std::env::consts::OS, std::env::consts::ARCH);
    let asset = assets
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name.as_str()))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    // Catches: an update that replaces the program with a file for another system.
    #[test]
    fn each_system_updates_from_its_own_file() {
        assert_eq!(
            asset_name("windows", "x86_64"),
            "soundmini-host-installer-x86_64-pc-windows-msvc.exe"
        );
        assert_eq!(
            asset_name("linux", "x86_64"),
            "soundmini-host-x86_64-unknown-linux-musl"
        );
        assert_eq!(
            asset_name("linux", "aarch64"),
            "soundmini-host-aarch64-unknown-linux-musl"
        );
    }
}
