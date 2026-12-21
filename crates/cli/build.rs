//! Embed the icon and the version resources into soundmini.exe (Windows only).

fn main() {
    println!("cargo:rerun-if-changed=assets/soundmini.ico");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_COMMIT");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = std::path::Path::new("assets/soundmini.ico");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let icon_path = std::path::Path::new(&manifest_dir).join(icon);
    if !icon_path.is_file() {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let commit = std::env::var("SOUNDMINI_COMMIT").unwrap_or_else(|_| "dev".to_string());
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon_path.to_str().unwrap_or(""));
    res.set("FileDescription", "Soundmini library utility");
    res.set("ProductName", "Soundmini");
    res.set("OriginalFilename", "soundmini.exe");
    res.set("LegalCopyright", "LGPL-3.0-only");
    res.set("ProductVersion", &version);
    res.set("FileVersion", &format!("{version}.0"));
    res.set("Comments", &format!("commit {commit}"));
    if let Err(err) = res.compile() {
        println!("cargo:warning=winresource failed: {err}");
    }
}
