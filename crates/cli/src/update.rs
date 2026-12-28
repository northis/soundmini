//! Host-side update: replace the utility from GitHub Releases and recreate the service container.

use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The repository the binary was built from (CI sets it; a fork updates from itself).
const BUILT_REPO: &str = env!("SOUNDMINI_REPO");

fn repo() -> String {
    std::env::var("SOUNDMINI_REPO")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| BUILT_REPO.to_string())
}

fn image() -> String {
    let image = std::env::var("SOUNDMINI_IMAGE")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| format!("ghcr.io/{}", repo()));
    image.to_lowercase()
}
const ASSET: &str = "soundmini-host-installer-x86_64-pc-windows-msvc.exe";
const COMPOSE_TEMPLATE: &str = include_str!("../../../deploy/docker/compose.template.yml");

static CONTAINER_STATE: Mutex<Option<String>> = Mutex::new(None);

fn read_config(env_file: &Path) -> soundmini_core::config::Config {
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

fn env_values(env_file: &Path) -> std::collections::HashMap<String, String> {
    soundmini_core::config::load_env(Some(env_file))
}

fn compose_dir() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    Ok(local.join("Soundmini"))
}

fn compose_path() -> Result<PathBuf> {
    Ok(compose_dir()?.join("docker-compose.yml"))
}

fn docker(args: &[&str], capture: bool) -> Result<(bool, String)> {
    docker_for(args, capture, 8)
}

fn docker_for(args: &[&str], capture: bool, seconds: u64) -> Result<(bool, String)> {
    // The Docker CLI can block for a long time while the daemon is starting; longer
    // operations (pull, compose up on a big library) get their own timeout.
    // Without *capture* the output goes to the console as docker writes it.
    let output = docker_with_timeout(args, capture, seconds)?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .trim()
    .to_string();
    Ok((output.status.success(), text))
}

fn docker_with_timeout(args: &[&str], capture: bool, seconds: u64) -> Result<std::process::Output> {
    let mut command = std::process::Command::new("docker");
    command.args(args);
    if capture {
        command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
    }
    let mut child = command.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(_status) = child.try_wait()? {
            return Ok(child.wait_with_output()?);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("docker {} timed out", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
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

/// One-line description of the service container for `status`.
pub fn container_status() -> Option<String> {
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

/// Latest release tag and asset URL from GitHub (works without repository).
pub fn latest_release() -> Option<(String, String)> {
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
pub async fn check_latest_version() -> Option<String> {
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

/// Path of the pending replacement `soundmini.exe.new` next to the current exe.
pub fn pending_update_new() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let new = new_next_to(&current);
    if new.is_file() {
        Some(new)
    } else {
        None
    }
}

/// `<dir>/<exe name>.new` next to *exe* (e.g. `soundmini.exe.new`).
pub fn new_next_to(exe: &Path) -> PathBuf {
    sibling(exe, "new")
}

/// `<dir>/<exe name>.old` — the previous exe kept until this process exits.
pub fn old_next_to(exe: &Path) -> PathBuf {
    sibling(exe, "old")
}

fn sibling(exe: &Path, ext: &str) -> PathBuf {
    exe.with_file_name(format!(
        "{}.{ext}",
        exe.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "soundmini.exe".to_string())
    ))
}

/// Copy the downloaded exe next to the running one as `<exe>.new`.
fn self_replace(download: &Path) -> Result<()> {
    let current = std::env::current_exe()?;
    std::fs::copy(download, new_next_to(&current))?;
    Ok(())
}

/// Swap `<exe>.new` in over the running exe without waiting for this process to
/// exit: Windows lets a running program be *renamed* (only delete/replace is
/// denied), so the current exe becomes `<exe>.old` and the new one takes its
/// place. Does nothing when there is nothing to swap.
///
/// Returns true when the exe on disk was replaced.
pub fn swap_in_new_exe() -> bool {
    match std::env::current_exe() {
        Ok(current) => swap_exe(&current),
        Err(_) => false,
    }
}

fn swap_exe(current: &Path) -> bool {
    let new = new_next_to(current);
    if !new.is_file() {
        return false;
    }
    let old = old_next_to(current);
    // A leftover .old from an older run would block the rename.
    let _ = std::fs::remove_file(&old);
    if std::fs::rename(current, &old).is_err() {
        // Some antivirus holds the exe open; leave .new for the retry on the
        // next start rather than losing the update.
        return false;
    }
    if let Err(err) = std::fs::copy(&new, current) {
        // Put the old exe back so the program still starts.
        let _ = std::fs::rename(&old, current);
        eprintln!("warning: cannot place the new soundmini.exe: {err}");
        return false;
    }
    let _ = std::fs::remove_file(&new);
    true
}

/// Remove `<exe>.old` left behind by a swap. Called on every start: the old
/// process has exited by then and the file is no longer locked.
pub fn cleanup_old_exe() {
    if let Ok(current) = std::env::current_exe() {
        cleanup_old_next_to(&current);
    }
}

fn cleanup_old_next_to(current: &Path) {
    let old = old_next_to(current);
    if old.is_file() {
        let _ = std::fs::remove_file(old);
    }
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
    let bytes = client.get(asset_url).send()?.bytes()?;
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

fn restore_previous(compose: &Path, port: u16) -> Result<()> {
    eprintln!("warning: restoring the previous image");
    let (ok, _) = docker(
        &["image", "inspect", &format!("{}:previous", image())],
        true,
    )?;
    if !ok {
        bail!("cannot roll back: no previous image tag");
    }
    let (ok, _) = docker(
        &[
            "image",
            "tag",
            &format!("{}:previous", image()),
            &format!("{}:latest", image()),
        ],
        true,
    )?;
    let _ = ok;
    // Replace the image tag in the rendered compose file and start it again.
    let rendered = std::fs::read_to_string(compose)?.replace(
        &format!("{}:latest", image()),
        &format!("{}:previous", image()),
    );
    std::fs::write(compose, rendered)?;
    let (ok, _) = compose_up(compose, false)?;
    if !ok || !wait_ready(port, "") {
        bail!("rollback failed: the container did not become healthy");
    }
    eprintln!("Rolled back to the previous image.");
    Ok(())
}

/// True when the service container exists and is running.
pub fn container_running() -> bool {
    let Ok((ok, text)) = docker(
        &["inspect", "--format", "{{.State.Running}}", "soundmini"],
        true,
    ) else {
        return false;
    };
    ok && text.trim() == "true"
}

fn find_docker() -> Option<std::path::PathBuf> {
    crate::find_in_path("docker")
}

/// Pull the image for *tag* and (re)create the service container with the settings
/// from `.env`. Shared by `start` and `update`.
fn run_container(env_file: &Path, tag: &str, port: u16, quiet: bool) -> Result<()> {
    if find_docker().is_none() {
        bail!("docker was not found in PATH");
    }
    let (ok, _) = docker(&["info"], true)?;
    if !ok {
        bail!("Docker is not available");
    }
    let mut rendered_env = env_values(env_file);
    rendered_env.insert("SOUNDMINI_TAG".to_string(), tag.to_string());
    let compose_file = render_compose_with(env_file, &rendered_env)?;
    if !quiet {
        eprintln!("Pulling {}:{tag}...", image());
    }
    let _ = docker(
        &[
            "image",
            "tag",
            &format!("{}:latest", image()),
            &format!("{}:previous", image()),
        ],
        true,
    );
    let (ok, _) = docker_for(&["pull", &format!("{}:{tag}", image())], false, 900)?;
    if !ok {
        bail!("docker pull failed for {}:{tag}", image());
    }
    if !quiet {
        eprintln!("Starting the service container...");
    }
    let (ok, _) = compose_up(&compose_file, false)?;
    if !ok {
        restore_previous(&compose_file, port)?;
        bail!("docker compose up failed");
    }
    if !wait_ready(port, "") {
        restore_previous(&compose_file, port)?;
        bail!("the new container did not become healthy");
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
    crate::win::write_text_atomic(env_file, &out)?;
    Ok(())
}

/// Put the downloaded exe in place and run the container step from it: the new
/// binary has the fresh compose template and the port logic of this release.
/// The old exe is renamed to `<exe>.old` and removed on the next start.
fn hand_start_to_new_exe(env_file: &Path, tag: &str, quiet: bool) -> Result<()> {
    if !swap_in_new_exe() {
        // Nothing to swap (or the swap failed): run the container step here,
        // with this process's own template.
        return run_container(env_file, tag, read_config(env_file).web_port, quiet);
    }
    let current = std::env::current_exe()?;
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

/// `soundmini start`: run the service container for the installed utility version.
///
/// The tag is the newest of: an explicit `--tag`, the `SOUNDMINI_TAG` the last
/// update wrote into `.env`, and the version of this binary. A stale
/// `SOUNDMINI_TAG` (left behind by an interrupted update) must not pull the
/// container back to an older release.
pub fn run_start(env_file: &Path, tag: Option<String>, quiet: bool) -> Result<()> {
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

/// Compare two release tags as dot-separated numbers, ignoring a leading `v`.
pub fn compare_tags(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(tag: &str) -> Vec<u64> {
        tag.trim_start_matches('v')
            .split(['.', '-', '+'])
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    }
    let (mut a, mut b) = (parts(a), parts(b));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a.cmp(&b)
}

pub fn run_update(
    env_file: &Path,
    _branch: &str,
    rollback: bool,
    force: bool,
    port: u16,
    quiet: bool,
) -> Result<()> {
    let config = read_config(env_file);
    let port = if port == 8765 { config.web_port } else { port };
    if find_docker().is_none() {
        bail!("docker was not found in PATH");
    }
    let (ok, _) = docker(&["info"], true)?;
    if !ok {
        bail!("Docker is not available");
    }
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
    if !quiet && crate::interactive_ok() {
        let missing = crate::init::missing_settings(&crate::init::read_env_file(env_file));
        if !missing.is_empty() {
            eprintln!(
                "{} {}",
                crate::style::heading("Settings:"),
                crate::style::warn("some options are not set yet")
            );
            if crate::ask_yes("Fill in the missing settings now?", true)? {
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
            || !crate::interactive_ok()
            || crate::ask_yes("Start the service container now?", true)?;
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
    if running || quiet || !crate::interactive_ok() {
        run_container(env_file, &tag, port, quiet)?;
    } else if crate::ask_yes("Start the service container now?", true)? {
        run_container(env_file, &tag, port, quiet)?;
        if !quiet {
            eprintln!("Service container is running {tag}");
        }
    }
    let _ = force;
    Ok(())
}

/// After every update: check that the installed copy is still whole — the
/// shortcut folder, the uninstall registry entry, the marker and the folders
/// from `.env` — and put back whatever is missing. A user who deletes a
/// shortcut by hand (or an antivirus that does it for them) gets it back on
/// the next update.
pub fn verify_install(quiet: bool) {
    #[cfg(windows)]
    {
        let Some((dir, mode, _)) = crate::install::find_install() else {
            if !quiet {
                eprintln!("Soundmini is not installed; nothing to verify.");
            }
            return;
        };
        let exe = dir.join("soundmini.exe");
        if !exe.is_file() {
            if !quiet {
                eprintln!(
                    "warning: {} is missing; run `soundmini install` to restore the program.",
                    exe.display()
                );
            }
            return;
        }
        let env = dir.join(".env");
        let version = crate::VERSION;
        let mut restored: Vec<String> = Vec::new();

        // The marker may have been deleted while the exe stayed: write it back.
        if !dir.join(crate::install::MARKER_NAME).is_file()
            && crate::install::marker_write(&dir, &mode, version, &env).is_ok()
        {
            restored.push("install marker".to_string());
        }
        // The uninstall entry is what Windows shows in Apps & features and reads
        // for the Start Menu "Uninstall" item.
        let registry_ok = crate::win::reg_get(
            mode.root(),
            crate::install::UNINSTALL_KEY,
            "UninstallString",
        )
        .is_some();
        if !registry_ok
            && crate::install::write_install_registry(&mode, &dir, version, &exe).is_ok()
        {
            restored.push("uninstall registry entry".to_string());
        }
        // Shortcuts are rewritten every time: a .lnk can exist yet point nowhere
        // (an older build wrote the `\\?\` path, which Explorer shows as an empty
        // Target and the shell refuses to run). Writing them again is cheap.
        let shortcuts_missing = match mode.start_menu_dir() {
            Ok(group) => {
                !group.join("Soundmini.lnk").is_file()
                    || !group.join("Uninstall Soundmini.lnk").is_file()
            }
            Err(_) => true,
        };
        match crate::install::create_shortcuts(&mode, &dir, &exe, &env) {
            Ok(()) => {
                if shortcuts_missing {
                    restored.push("Start Menu shortcuts".to_string());
                }
            }
            Err(err) => {
                if !quiet {
                    eprintln!("warning: cannot recreate Start Menu shortcuts: {err}");
                }
            }
        }
        // Folders from `.env` (music, data, backups) must exist for the container.
        if env.is_file() {
            if let Ok(created) = crate::install::ensure_config_dirs(&env) {
                for path in created {
                    restored.push(format!("folder {}", path.display()));
                }
            }
        }
        if !quiet {
            if restored.is_empty() {
                eprintln!("Install check: everything is in place.");
            } else {
                eprintln!("Install check restored: {}", restored.join(", "));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = quiet;
}

/// True when *addr* (an IP literal) can be bound on this host right now.
fn bind_address_available(addr: &str) -> bool {
    let Ok(ip) = addr.parse::<std::net::IpAddr>() else {
        return false;
    };
    // Port 0: the OS picks a free port; we only ask whether the address exists.
    std::net::TcpListener::bind(std::net::SocketAddr::new(ip, 0)).is_ok()
}

fn render_compose_with(
    env_file: &Path,
    map: &std::collections::HashMap<String, String>,
) -> Result<PathBuf> {
    let merged: std::collections::HashMap<String, String> =
        soundmini_core::config::load_env(Some(env_file))
            .into_iter()
            .chain(map.iter().map(|(k, v)| (k.clone(), v.clone())))
            .collect();
    let get = |key: &str, default: &str| -> String {
        let value = merged
            .get(key)
            .map(|v| soundmini_core::config::normalize_value(v))
            .unwrap_or_default();
        if value.is_empty() {
            default.to_string()
        } else {
            value
        }
    };
    // ~ is expanded like Config does; Windows separators become forward slashes for compose.
    let expand = |raw: &str| -> String {
        let value = if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
            match std::env::var_os("USERPROFILE") {
                Some(home) => format!("{}/{}", std::path::PathBuf::from(home).display(), rest),
                None => raw.to_string(),
            }
        } else {
            raw.to_string()
        };
        let slashed = value.replace('\\', "/");
        // A path written with doubled backslashes collapses to single slashes.
        if slashed.starts_with("//") {
            slashed
        } else {
            slashed.replace("//", "/")
        }
    };
    let music = expand(&get("MUSIC_DIR", ""));
    if music.is_empty() {
        bail!(
            "MUSIC_DIR is not set in {}. Set it with `soundmini init --set music-dir --value <absolute path>`.",
            env_file.display()
        );
    }
    let data = expand(&get("DATA_DIR", ""));
    let data = if data.is_empty() {
        format!("{}/.soundsave", music.trim_end_matches('/'))
    } else {
        data
    };
    // Publish the web port on the configured address; 0.0.0.0 already includes
    // loopback, and a second loopback entry on the same port makes compose fail
    // ("address already in use"). A specific interface (the VPN) plus loopback:
    // the host reaches the site on 127.0.0.1:PORT and Traefik over the VPN.
    let port = get("SOUNDSAVE_PORT", "8765");
    let bind = get("SOUNDSAVE_BIND_ADDR", "0.0.0.0");
    let mut ports = String::new();
    if bind == "0.0.0.0" || bind.is_empty() {
        // 0.0.0.0 publishes on every interface; keep it explicit (the port may be
        // reached from the VPN too).
        ports.push_str("    ports:\n      - \"0.0.0.0:");
        ports.push_str(&port);
        ports.push_str(":8765\"");
    } else {
        ports.push_str("    ports:\n      - \"127.0.0.1:");
        ports.push_str(&port);
        ports.push_str(":8765\"");
        if bind != "127.0.0.1" {
            // The VPN address changes between connections: publishing an address this
            // host does not hold makes `compose up` fail, which also drops the
            // loopback port. Add it only when it is bindable right now.
            if bind_address_available(&bind) {
                ports.push_str("\n      - \"");
                ports.push_str(&bind);
                ports.push(':');
                ports.push_str(&port);
                ports.push_str(":8765\"");
            } else {
                eprintln!(
                    "warning: {} is not an address of this host right now; publishing 127.0.0.1:{port} only",
                    bind
                );
            }
        }
    }
    // The token cannot travel in `.env` when stored as `dpapi:` — the Linux container
    // has no DPAPI key to reveal it. Decrypt it on the host and mount it as a Docker
    // secret instead: the plaintext never lands in this file or in `docker inspect`.
    let dir = compose_dir()?;
    std::fs::create_dir_all(&dir)?;
    let token = soundmini_core::config::reveal(&get("YANDEX_TOKEN", ""))
        .or_else(|| soundmini_core::config::reveal(&get("API_KEY", "")));
    let token_path = dir.join("yandex_token");
    let secrets = if token.is_some() {
        let _ = std::fs::write(&token_path, token.as_deref().unwrap_or_default());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o600));
        }
        "    secrets:\n      - yandex_token".to_string()
    } else {
        let _ = std::fs::remove_file(&token_path);
        String::new()
    };
    let secrets_top = if token.is_some() {
        let path = token_path.to_string_lossy().replace('\\', "/");
        format!("secrets:\n  yandex_token:\n    file: \"{path}\"")
    } else {
        String::new()
    };
    // The secrets stay in .env: compose reads it through env_file, not through this file.
    let env_path = env_file
        .canonicalize()
        .unwrap_or_else(|_| env_file.to_path_buf())
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let text = COMPOSE_TEMPLATE
        .replace("{{IMAGE}}", &image())
        .replace("{{TAG}}", &get("SOUNDMINI_TAG", "latest"))
        .replace("{{PORTS}}", &ports)
        .replace("{{ENV_FILE}}", &env_path)
        .replace("{{MUSIC_DIR}}", &music)
        .replace("{{DATA_DIR}}", &data)
        .replace("{{MAIN_PLAYLIST}}", &get("MAIN_PLAYLIST", "Main"))
        .replace("{{MAX_DOWNLOADS}}", &get("MAX_DOWNLOADS", "20"))
        .replace("{{DELAY}}", &get("SOUNDSAVE_DELAY", "1.0"))
        .replace("{{SECRETS}}", &secrets)
        .replace("{{SECRETS_TOP}}", &secrets_top);
    let path = compose_path()?;
    std::fs::write(&path, text)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `render_compose_with` writes one shared file under LOCALAPPDATA; tests that
    /// render it must not run at the same time or they read each other's output.
    static COMPOSE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    fn default_bind_publishes_the_port_once() {
        // 0.0.0.0 already includes loopback; publishing 127.0.0.1 as well made
        // compose fail with "address already in use".
        let _guard = COMPOSE_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("soundmini-port-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            format!("MUSIC_DIR={}\nSOUNDSAVE_PORT=8966\n", dir.display()),
        )
        .unwrap();
        let map = soundmini_core::config::load_env(Some(&env));
        let rendered = render_compose_with(&env, &map).unwrap();
        let text = std::fs::read_to_string(&rendered).unwrap();
        assert!(text.contains("\"0.0.0.0:8966:8765\""), "{text}");
        assert!(
            !text.contains("127.0.0.1:8966"),
            "duplicate loopback port: {text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn token_is_mounted_as_a_secret_not_passed_as_env() {
        // A `dpapi:` value cannot be decrypted inside the Linux container; the host
        // decrypts it into a file and compose mounts that as a secret.
        let _guard = COMPOSE_LOCK.lock().unwrap();
        let dir =
            std::env::temp_dir().join(format!("soundmini-secret-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            format!("MUSIC_DIR={}\nYANDEX_TOKEN=plain-token-42\n", dir.display()),
        )
        .unwrap();
        let map = soundmini_core::config::load_env(Some(&env));
        let rendered = render_compose_with(&env, &map).unwrap();
        let text = std::fs::read_to_string(&rendered).unwrap();
        assert!(text.contains("secret"), "{text}");
        assert!(
            !text.contains("plain-token-42"),
            "token leaked into compose: {text}"
        );
        let token_file = rendered.parent().unwrap().join("yandex_token");
        assert_eq!(
            std::fs::read_to_string(&token_file).unwrap().trim(),
            "plain-token-42"
        );
        let _ = std::fs::remove_file(&token_file);
        let _ = std::fs::remove_dir_all(&dir);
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

    #[test]
    fn tags_are_compared_as_numbers() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        for (a, b, expected) in [
            ("v0.1.10", "0.1.9", Greater),
            ("0.1.0", "v0.1.1", Less),
            ("0.2", "0.2.0", Equal),
            ("1.0", "0.9.9", Greater),
        ] {
            assert_eq!(compare_tags(a, b), expected, "{a} {b}");
        }
    }

    #[test]
    fn swap_files_are_next_to_the_exe() {
        let exe = Path::new(r"C:\Programs\Soundmini\soundmini.exe");
        assert_eq!(
            new_next_to(exe),
            Path::new(r"C:\Programs\Soundmini\soundmini.exe.new")
        );
        assert_eq!(
            old_next_to(exe),
            Path::new(r"C:\Programs\Soundmini\soundmini.exe.old")
        );
    }

    #[test]
    fn swap_puts_the_new_exe_in_place_and_keeps_the_old_one() {
        let dir = std::env::temp_dir().join(format!("soundmini-swap-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("soundmini.exe");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(new_next_to(&exe), "new").unwrap();
        assert!(swap_exe(&exe));
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(old_next_to(&exe)).unwrap(), "old");
        // .new is consumed; nothing left to swap on the next start.
        assert!(!new_next_to(&exe).exists());
        assert!(!swap_exe(&exe));
        // The old exe goes on the next start, once the previous process exited.
        cleanup_old_next_to(&exe);
        assert!(!old_next_to(&exe).exists());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_keeps_the_old_exe_when_there_is_nothing_to_swap() {
        let dir = std::env::temp_dir().join(format!("soundmini-swap-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("soundmini.exe");
        std::fs::write(&exe, "old").unwrap();
        assert!(!swap_exe(&exe));
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compose_paths_are_unquoted_and_slashed() {
        let _guard = COMPOSE_LOCK.lock().unwrap();
        let dir =
            std::env::temp_dir().join(format!("soundmini-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            "MUSIC_DIR=\"E:\\\\!sound\"\nMAIN_PLAYLIST=Library\nSOUNDSAVE_PORT=8965\nSOUNDSAVE_BIND_ADDR=10.77.77.12\n",
        )
        .unwrap();
        let map = soundmini_core::config::load_env(Some(&env));
        let rendered = render_compose_with(&env, &map).unwrap();
        let text = std::fs::read_to_string(&rendered).unwrap();
        assert!(text.contains("\"E:/!sound:/music\""), "{text}");
        assert!(text.contains("MAIN_PLAYLIST: \"Library\""), "{text}");
        // The server inside the container must listen on all interfaces, or the
        // published port cannot reach it.
        assert!(text.contains("SOUNDSAVE_HOST: 0.0.0.0"), "{text}");
        // Loopback is always published, even when the VPN address is not on this host.
        assert!(text.contains("\"127.0.0.1:8965:8765\""), "{text}");
        if bind_address_available("10.77.77.12") {
            assert!(text.contains("\"10.77.77.12:8965:8765\""), "{text}");
        }
        assert!(text.contains("SOUNDSAVE_PORT: 8765"), "{text}");
        // The compose file must not hold secrets: they come from the env_file.
        assert!(!text.contains("YANDEX_TOKEN:"), "{text}");
        assert!(!text.contains("API_KEY"), "{text}");
        assert!(text.contains("env_file:"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
