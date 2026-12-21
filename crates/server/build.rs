//! Expose the build version and commit to the server binary.
//! Version: SOUNDSAVE_VERSION or the cargo package version.
//! Commit: SOUNDSAVE_COMMIT or the git HEAD.

fn main() {
    let commit = std::env::var("SOUNDSAVE_COMMIT")
        .ok()
        .filter(|c| !c.is_empty())
        .or_else(git_head)
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=CARGO_PKG_COMMIT={commit}");
    let version = std::env::var("SOUNDSAVE_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "dev".to_string())
        });
    println!("cargo:rustc-env=CARGO_PKG_SVERSION={version}");
    println!("cargo:rerun-if-env-changed=SOUNDSAVE_COMMIT");
    println!("cargo:rerun-if-env-changed=SOUNDSAVE_VERSION");
    let repo = std::env::var("SOUNDSAVE_REPO")
        .ok()
        .filter(|r| !r.is_empty())
        .or_else(|| {
            std::env::var("GITHUB_REPOSITORY")
                .ok()
                .filter(|r| !r.is_empty())
        })
        .unwrap_or_else(|| "northis/soundmini".to_string());
    println!("cargo:rustc-env=CARGO_PKG_REPO={repo}");
    println!("cargo:rerun-if-env-changed=SOUNDSAVE_REPO");
    println!("cargo:rerun-if-env-changed=GITHUB_REPOSITORY");
}

fn git_head() -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}
