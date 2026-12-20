//! Host-side update: fast-forward the repository and restart the ghcr image.

use anyhow::{bail, Result};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const HEALTH_TIMEOUT: u64 = 180;
const HEALTH_INTERVAL: u64 = 3;
const IMAGE: &str = "ghcr.io/northis/soundmini";

fn run(cmd: &str, args: &[&str], cwd: &Path, capture: bool) -> Result<(bool, String)> {
    let output = Command::new(cmd).args(args).current_dir(cwd).output()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .trim()
    .to_string();
    if !capture && !text.is_empty() {
        eprintln!("{text}");
    }
    Ok((output.status.success(), text))
}

fn version_from(cwd: &Path, commit: &str) -> String {
    let source = run("git", &["show", &format!("{commit}:Cargo.toml")], cwd, true)
        .map(|(_, s)| s)
        .unwrap_or_default();
    source
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("version = ")
                .map(|v| v.trim().trim_matches('"').to_string())
        })
        .unwrap_or_default()
}

fn container_commit(port: u16) -> Option<String> {
    let url = format!("http://127.0.0.1:{port}/api/version");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    let value: serde_json::Value = client.get(&url).send().ok()?.json().ok()?;
    Some(
        value
            .get("commit")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    )
}

fn wait_ready(port: u16, expected: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(HEALTH_TIMEOUT);
    while Instant::now() < deadline {
        if let Some(commit) = container_commit(port) {
            if expected.is_empty() || commit.starts_with(&expected[..expected.len().min(12)]) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_secs(HEALTH_INTERVAL));
    }
    false
}

fn compose(cwd: &Path, tag: Option<&str>, args: &[&str], capture: bool) -> Result<(bool, String)> {
    let mut full = vec![
        "compose",
        "-f",
        "deploy/docker/docker-compose.yml",
        "--project-directory",
        ".",
    ];
    full.extend_from_slice(args);
    let output = {
        let mut command = Command::new("docker");
        command.args(&full).current_dir(cwd);
        if let Some(tag) = tag {
            command.env("SOUNDMINI_TAG", tag);
        }
        command.output()?
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .trim()
    .to_string();
    if !capture && !text.is_empty() {
        eprintln!("{text}");
    }
    Ok((output.status.success(), text))
}

fn restore_previous(cwd: &Path, port: u16) -> Result<()> {
    eprintln!("warning: restoring the previous image");
    let previous = format!("{IMAGE}:previous");
    let (ok, _) = run("docker", &["image", "inspect", &previous], cwd, true)?;
    if !ok {
        bail!("cannot roll back: the {previous} image does not exist");
    }
    let (ok, _) = compose(cwd, Some("previous"), &["up", "-d", "--no-build"], false)?;
    if !ok || !wait_ready(port, "") {
        bail!("rollback failed: the container did not become healthy");
    }
    eprintln!("Rolled back to {previous}.");
    Ok(())
}

pub fn run_update(cwd: &Path, branch: &str, rollback: bool, force: bool, port: u16) -> Result<()> {
    for tool in ["git", "docker"] {
        if super::find_in_path(tool).is_none() {
            bail!("{tool} was not found in PATH");
        }
    }
    let (ok, _) = run("docker", &["info"], cwd, true)?;
    if !ok {
        bail!("Docker is not available");
    }
    if rollback {
        return restore_previous(cwd, port);
    }
    eprintln!("Fetching origin/{branch}");
    let (ok, _) = run(
        "git",
        &["fetch", "--prune", "--tags", "origin", branch],
        cwd,
        false,
    )?;
    if !ok {
        bail!("git fetch failed");
    }
    let (_, current) = run("git", &["symbolic-ref", "--short", "HEAD"], cwd, true)?;
    if current.trim() != branch {
        bail!(
            "the working copy is on '{}', not '{branch}'",
            current.trim()
        );
    }
    eprintln!("Fast-forwarding the working copy");
    let (ok, _) = run(
        "git",
        &["merge", "--ff-only", &format!("origin/{branch}")],
        cwd,
        false,
    )?;
    if !ok {
        bail!("git merge --ff-only failed");
    }
    let (_, target) = run("git", &["rev-parse", "HEAD"], cwd, true)?;
    let target = target.trim().to_string();
    let short = &target[..target.len().min(12)];
    let version = version_from(cwd, &target);
    if let Some(deployed) = container_commit(port) {
        if !force && deployed.starts_with(short) {
            eprintln!(
                "Already running {short} (v{version}) - nothing to do. Use --force to recreate."
            );
            return Ok(());
        }
    }
    let (ok, _) = compose(cwd, None, &["pull"], false)?;
    if !ok {
        bail!("docker compose pull failed");
    }
    let (ok, _) = run(
        "docker",
        &["image", "inspect", &format!("{IMAGE}:latest")],
        cwd,
        true,
    )?;
    if ok {
        let _ = run(
            "docker",
            &[
                "image",
                "tag",
                &format!("{IMAGE}:latest"),
                &format!("{IMAGE}:previous"),
            ],
            cwd,
            true,
        );
    }
    eprintln!("Recreating the container");
    let (ok, _) = compose(cwd, None, &["up", "-d", "--no-build"], false)?;
    if !ok || !wait_ready(port, &target) {
        restore_previous(cwd, port)?;
        bail!("the new container did not become healthy");
    }
    eprintln!("Done: v{version} ({short}) is running");
    Ok(())
}
