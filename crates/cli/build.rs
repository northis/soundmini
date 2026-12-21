//! Embed the icon and the version resources into soundmini.exe (Windows only).
//!
//! Version: `SOUNDMINI_VERSION` (set by CI from the release tag) or the cargo
//! package version. Commit: `SOUNDMINI_COMMIT` goes into the Comments resource.

fn main() {
    println!("cargo:rerun-if-changed=assets/soundmini.ico");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_COMMIT");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_VERSION");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_AUTHOR");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_REPO");
    // Always expose the version, Windows or not (the binary needs it at compile time).
    let version_for_env = std::env::var("SOUNDMINI_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string())
        });
    println!("cargo:rustc-env=SOUNDMINI_VERSION={version_for_env}");
    // The fork that builds the binary is its update source: bake repo and author in.
    let repo_for_env = std::env::var("SOUNDMINI_REPO")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            std::env::var("GITHUB_REPOSITORY")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "northis/soundmini".to_string())
        });
    println!("cargo:rustc-env=SOUNDMINI_REPO={repo_for_env}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let icon_path = std::path::Path::new(&manifest_dir)
        .join("assets")
        .join("soundmini.ico");
    if !icon_path.is_file() {
        return;
    }
    // The release workflow bumps Cargo.toml to the tag before building; a local
    // build may still say 0.x.0. SOUNDMINI_VERSION, when set, wins.
    // Also expose the same version to the binary so `--version` and the resource agree.
    let version_for_env = std::env::var("SOUNDMINI_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string())
        });
    println!("cargo:rustc-env=SOUNDMINI_VERSION={version_for_env}");
    // The fork that builds the binary is its update source: bake repo and author in.
    let repo_for_env = std::env::var("SOUNDMINI_REPO")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            std::env::var("GITHUB_REPOSITORY")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "northis/soundmini".to_string())
        });
    println!("cargo:rustc-env=SOUNDMINI_REPO={repo_for_env}");
    let version = std::env::var("SOUNDMINI_VERSION")
        .ok()
        .filter(|v| !v.is_empty() && v != "0.1.0")
        .or_else(|| std::env::var("CARGO_PKG_VERSION").ok())
        .unwrap_or_else(|| "0.0.0".to_string());
    let author = std::env::var("SOUNDMINI_AUTHOR")
        .ok()
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| "Mikhail Berdnikov".to_string());
    let year = std::env::var("SOUNDMINI_YEAR")
        .ok()
        .filter(|y| !y.is_empty())
        .unwrap_or_else(|| "2026".to_string());
    let repo = std::env::var("SOUNDMINI_REPO")
        .ok()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "northis/soundmini".to_string());
    let commit = std::env::var("SOUNDMINI_COMMIT")
        .ok()
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "dev".to_string());
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon_path.to_str().unwrap_or(""));
    res.set("FileDescription", "Soundmini library utility");
    res.set("ProductName", "Soundmini");
    res.set("OriginalFilename", "soundmini.exe");
    res.set("CompanyName", &author);
    res.set(
        "LegalCopyright",
        &format!("Copyright (c) {year} {author}, MIT License"),
    );
    res.set("ProductVersion", &version);
    res.set("FileVersion", &format!("{version}.0"));
    res.set("Comments", &format!("commit {commit}; repo {repo}"));
    if let Err(err) = res.compile() {
        println!("cargo:warning=winresource failed: {err}");
    }
}
