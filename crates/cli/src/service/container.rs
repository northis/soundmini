//! The service container: start, health, status and rollback.

use super::compose::{env_values, image, render_compose_with};
use super::docker::{docker, docker_for, require_docker};
use anyhow::{bail, Context, Result};
use soundmini_platform::paths::write_text_atomic;
use soundmini_platform::version::compare_tags;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static CONTAINER_STATE: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn read_config(env_file: &Path) -> soundmini_core::config::Config {
    soundmini_core::config::Config::load(Some(env_file), false).unwrap_or_else(|_| {
        soundmini_core::config::Config {
            yandex_token: None,
            playlist_url: None,
            target_dir: PathBuf::from("."),
            music_dir: PathBuf::from("."),
            main_playlist: None,
            music_dir_configured: false,
            data_dir: None,
            backup_dir: PathBuf::from("."),
            web_host: "127.0.0.1".to_string(),
            web_port: 8765,
            max_downloads: 20,
            min_score: 0.85,
            duration_tolerance: 5.0,
            delay: 1.0,
            discogs_token: None,
            discogs_delay: 2.0,
            yt_base: "https://music.youtube.com".to_string(),
            ytdlp_cookies: None,
            ytdlp_cookies_bundle: None,
            ytdlp_cookies_from_browser: None,
        }
    })
}

/// `soundmini start`: run the service container for the installed utility version.
///
/// The tag is the newest of: an explicit `--tag`, the `SOUNDMINI_TAG` the last
/// update wrote into `.env`, and the version of this binary. A stale
/// `SOUNDMINI_TAG` (left behind by an interrupted update) must not pull the
/// container back to an older release.
pub(crate) fn run_start(env_file: &Path, tag: Option<String>, quiet: bool) -> Result<()> {
    let config = read_config(env_file);
    let env_tag = env_values(env_file)
        .get("SOUNDMINI_TAG")
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let tag = resolve_start_tag(tag, env_tag, crate::VERSION);
    run_container(env_file, &tag, config.web_port, quiet)?;
    if !quiet {
        eprintln!("Service container is running {tag}");
    }
    Ok(())
}

/// Pick the tag for the container: an explicit one wins; otherwise the highest
/// of the `.env` tag and this binary's version, so a stale pin left by an
/// interrupted update cannot pull the container back to an older release.
fn resolve_start_tag(
    explicit: Option<String>,
    env_tag: Option<String>,
    binary_version: &str,
) -> String {
    if let Some(tag) = explicit {
        let tag = tag.trim().to_string();
        if !tag.is_empty() {
            return tag;
        }
    }
    let from_binary = format!("v{}", binary_version.trim_start_matches('v'));
    match env_tag {
        Some(tag) if compare_tags(&tag, &from_binary) != std::cmp::Ordering::Less => tag,
        _ => from_binary,
    }
}

/// Pull the image for *tag* and (re)create the service container with the settings
/// from `.env`. Shared by `start` and `update`.
pub(crate) fn run_container(env_file: &Path, tag: &str, port: u16, quiet: bool) -> Result<()> {
    require_docker()?;
    let mut rendered_env = env_values(env_file);
    rendered_env.insert("SOUNDMINI_TAG".to_string(), tag.to_string());
    let compose_file = render_compose_with(env_file, &rendered_env)?;
    if !quiet {
        eprintln!("Pulling {}:{tag}...", image());
    }
    let (ok, _) = docker_for(&["pull", &format!("{}:{tag}", image())], false, 900)?;
    if !ok {
        bail!("docker pull failed for {}:{tag}", image());
    }
    if !quiet {
        eprintln!("Starting the service container...");
    }
    let replaced = keep_previous_image(tag)?;
    let failure = if !compose_up(&compose_file, false)?.0 {
        Some("docker compose up failed")
    } else if !wait_ready(port, "") {
        Some("the new container did not become healthy")
    } else {
        None
    };
    if let Some(failure) = failure {
        // With the same image the settings are the cause: an older one does not help.
        if replaced {
            restore_previous(env_file, port).with_context(|| failure)?;
        }
        bail!(failure);
    }
    // The rendered compose now names the tag that actually runs; keep `.env` in
    // step so a later `start` (or a restart of the container) uses the same one
    // instead of a stale pin left by an older release.
    let _ = set_env_tag(env_file, tag);
    Ok(())
}

/// Rewrite only the `SOUNDMINI_TAG` line of `.env`, keeping every other line.
fn set_env_tag(env_file: &Path, tag: &str) -> Result<()> {
    let text = std::fs::read_to_string(env_file)?;
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in text.lines() {
        let key = line.split_once('=').map(|(k, _)| k.trim()).unwrap_or("");
        if key == "SOUNDMINI_TAG" {
            if !replaced {
                lines.push(format!("SOUNDMINI_TAG={tag}"));
                replaced = true;
            }
            continue;
        }
        lines.push(line.to_string());
    }
    if !replaced {
        lines.push(format!("SOUNDMINI_TAG={tag}"));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    write_text_atomic(env_file, &out)?;
    Ok(())
}

/// Tag the image of the present container as `previous` when *tag* is another
/// image. Returns true when it is: then a rollback has a version to return to.
fn keep_previous_image(tag: &str) -> Result<bool> {
    let id = |args: &[&str]| -> Result<Option<String>> {
        let (ok, text) = docker(args, true)?;
        Ok(ok.then(|| text.trim().to_string()))
    };
    let new = format!("{}:{tag}", image());
    let new = id(&["image", "inspect", "--format", "{{.Id}}", &new])?;
    let Some(current) = id(&["inspect", "--format", "{{.Image}}", "soundmini"])? else {
        return Ok(false);
    };
    if new.as_ref() == Some(&current) {
        return Ok(false);
    }
    let previous = format!("{}:previous", image());
    let (ok, text) = docker(&["image", "tag", &current, &previous], true)?;
    if !ok {
        eprintln!("warning: cannot keep the previous image for a rollback: {text}");
    }
    Ok(ok)
}

/// Run the container from the image that the last update replaced.
pub(crate) fn restore_previous(env_file: &Path, port: u16) -> Result<()> {
    let previous = format!("{}:previous", image());
    if !docker(&["image", "inspect", &previous], true)?.0 {
        bail!("cannot roll back: there is no previous image");
    }
    eprintln!("warning: restoring the previous image");
    let mut values = env_values(env_file);
    values.insert("SOUNDMINI_TAG".to_string(), "previous".to_string());
    let compose = render_compose_with(env_file, &values)?;
    let (ok, _) = compose_up(&compose, false)?;
    if !ok || !wait_ready(port, "") {
        bail!("rollback failed: the container did not become healthy");
    }
    eprintln!("Rolled back to the previous image. The next `soundmini start` or `soundmini update` installs the current version again.");
    Ok(())
}

fn compose_up(compose: &Path, capture: bool) -> Result<(bool, String)> {
    // The first start reconciles the whole library inside the container: minutes, not seconds.
    docker_for(
        &[
            "compose",
            "-f",
            &compose.to_string_lossy(),
            "up",
            "-d",
            "--no-build",
        ],
        capture,
        600,
    )
}

fn wait_ready(port: u16, expected: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        if docker_health().as_deref() == Some("healthy") {
            return true;
        }
        if health(port).is_some() {
            if expected.is_empty() {
                return true;
            }
            if let Some(commit) = container_commit(port) {
                if commit.starts_with(&expected[..expected.len().min(12)]) {
                    return true;
                }
            }
        }
        std::thread::sleep(Duration::from_secs(3));
    }
    false
}

/// `docker inspect` health of the container: "healthy", "starting" or "unhealthy".
fn docker_health() -> Option<String> {
    let (ok, text) = docker(
        &[
            "inspect",
            "--format",
            "{{.State.Health.Status}}",
            "soundmini",
        ],
        true,
    )
    .ok()?;
    if !ok {
        return None;
    }
    Some(text.trim().to_string())
}

fn health(port: u16) -> Option<serde_json::Value> {
    let url = format!("http://127.0.0.1:{port}/api/health");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    let value: serde_json::Value = client.get(&url).send().ok()?.json().ok()?;
    Some(value)
}

fn version_json(port: u16) -> Option<serde_json::Value> {
    let url = format!("http://127.0.0.1:{port}/api/version");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    let value: serde_json::Value = client.get(&url).send().ok()?.json().ok()?;
    Some(value)
}

fn container_commit(port: u16) -> Option<String> {
    version_json(port).and_then(|v| {
        v.get("commit")
            .and_then(|c| c.as_str())
            .map(|s| s.to_string())
    })
}

/// True when the service container exists and is running.
pub(crate) fn container_running() -> bool {
    let Ok((ok, text)) = docker(
        &["inspect", "--format", "{{.State.Running}}", "soundmini"],
        true,
    ) else {
        return false;
    };
    ok && text.trim() == "true"
}

/// One-line description of the service container for `status`.
pub(crate) fn container_status() -> Option<String> {
    if let Some(cached) = CONTAINER_STATE.lock().unwrap().clone() {
        return Some(cached);
    }
    let (ok, text) = docker(
        &[
            "inspect",
            "--format",
            "{{.State.Status}}|{{.Config.Image}}",
            "soundmini",
        ],
        true,
    )
    .ok()?;
    if !ok {
        return None;
    }
    let line = text.lines().next()?.trim().to_string();
    let (state, image) = line.split_once('|').unwrap_or((line.as_str(), ""));
    let tag = image.rsplit(':').next().unwrap_or("latest").to_string();
    let port: u16 = std::env::var("SOUNDSAVE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8765);
    let mut out = format!("{state}, image {image} ({tag})");
    if let Some(v) = version_json(port) {
        let version = v.get("version").and_then(|x| x.as_str()).unwrap_or("");
        let commit = v.get("commit").and_then(|x| x.as_str()).unwrap_or("");
        let short: String = commit.chars().take(7).collect();
        out.push_str(&format!(
            ", api v{} ({short})",
            version.trim_start_matches('v')
        ));
    } else {
        // The port proxy may be down; the container log/version file still tells the truth.
        if let Ok((true, text)) = docker(
            &["exec", "soundmini", "cat", "/etc/soundmini-release"],
            true,
        ) {
            let version = text
                .lines()
                .find_map(|l| l.strip_prefix("VERSION="))
                .unwrap_or("");
            let commit = text
                .lines()
                .find_map(|l| l.strip_prefix("COMMIT="))
                .unwrap_or("");
            let short: String = commit.chars().take(7).collect();
            if !version.is_empty() {
                let shown = version.trim_start_matches('v');
                out.push_str(&format!(
                    ", server v{shown} ({short}), api port not answering"
                ));
            } else {
                out.push_str(", api not answering");
            }
        } else {
            out.push_str(", api not answering");
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_tag_never_goes_back_from_a_stale_pin() {
        // The .env pin left by an interrupted update must not pull the container
        // back to an older release than the installed binary.
        assert_eq!(
            resolve_start_tag(None, Some("v0.1.15".into()), "0.1.18"),
            "v0.1.18"
        );
        // A pin newer than the binary is kept.
        assert_eq!(
            resolve_start_tag(None, Some("v0.1.20".into()), "0.1.18"),
            "v0.1.20"
        );
        // No pin: the binary version.
        assert_eq!(resolve_start_tag(None, None, "0.1.18"), "v0.1.18");
        // An explicit --tag always wins (rollback, pinning by hand).
        assert_eq!(
            resolve_start_tag(Some("v0.1.15".into()), Some("v0.1.18".into()), "0.1.18"),
            "v0.1.15"
        );
    }

    #[test]
    fn set_env_tag_rewrites_only_that_line() {
        let dir = std::env::temp_dir().join(format!("soundmini-tag-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            "MUSIC_DIR=E:/!sound\nSOUNDMINI_TAG=v0.1.15\nYANDEX_TOKEN=secret\n",
        )
        .unwrap();
        set_env_tag(&env, "v0.1.18").unwrap();
        let text = std::fs::read_to_string(&env).unwrap();
        assert!(text.contains("SOUNDMINI_TAG=v0.1.18"), "{text}");
        assert!(!text.contains("v0.1.15"), "{text}");
        assert!(text.contains("YANDEX_TOKEN=secret"), "{text}");
        assert_eq!(text.matches("SOUNDMINI_TAG=").count(), 1, "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
