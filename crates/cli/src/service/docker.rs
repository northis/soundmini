//! Calls of the Docker CLI.

use anyhow::{bail, Result};
use std::time::{Duration, Instant};

pub(crate) fn docker(args: &[&str], capture: bool) -> Result<(bool, String)> {
    docker_for(args, capture, 8)
}

pub(crate) fn docker_for(args: &[&str], capture: bool, seconds: u64) -> Result<(bool, String)> {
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
            bail!("docker {} timed out", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Fail with a clear message when the Docker CLI or its daemon does not answer.
pub(crate) fn require_docker() -> Result<()> {
    if find_docker().is_none() {
        bail!("docker was not found in PATH");
    }
    let (ok, _) = docker(&["info"], true)?;
    if !ok {
        if cfg!(unix) {
            bail!("Docker is not available. Start the Docker service, or allow this user to use it: `sudo usermod -aG docker $USER`, then log in again.");
        }
        bail!("Docker is not available");
    }
    Ok(())
}

pub(crate) fn find_docker() -> Option<std::path::PathBuf> {
    crate::tools::find_in_path("docker")
}
