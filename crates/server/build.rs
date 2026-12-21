//! Expose the build commit to the server binary (SOUNDSAVE_COMMIT or git).

fn main() {
    let commit = std::env::var("SOUNDSAVE_COMMIT")
        .ok()
        .filter(|c| !c.is_empty())
        .or_else(git_head)
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=CARGO_PKG_COMMIT={commit}");
    println!("cargo:rerun-if-env-changed=SOUNDSAVE_COMMIT");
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
