//! Embed the PWA icon and the Soundmini Player version resources.
//!
//! Icons are rebuilt from `static/icons/icon-512.png` so the desktop exe carries
//! the same art as the PWA. Version and repository follow the host utility:
//! `SOUNDMINI_VERSION` / `SOUNDMINI_REPO` from CI (a fork updates from itself).

fn main() {
    println!("cargo:rerun-if-changed=../../static/icons/icon-512.png");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_COMMIT");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_VERSION");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_AUTHOR");
    println!("cargo:rerun-if-env-changed=SOUNDMINI_REPO");
    let version = std::env::var("SOUNDMINI_VERSION")
        .ok()
        .filter(|v| !v.is_empty() && v != "0.1.0")
        .or_else(|| std::env::var("CARGO_PKG_VERSION").ok())
        .unwrap_or_else(|| "0.0.0".to_string());
    println!("cargo:rustc-env=SOUNDMINI_VERSION={version}");
    let repo = std::env::var("SOUNDMINI_REPO")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::env::var("GITHUB_REPOSITORY")
                .ok()
                .filter(|v| !v.is_empty())
        })
        .unwrap_or_else(|| "northis/soundmini".to_string());
    println!("cargo:rustc-env=SOUNDMINI_REPO={repo}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let icon = std::path::Path::new(&manifest).join("../../static/icons/icon-512.png");
    if !icon.is_file() {
        return;
    }
    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default());
    let ico_path = out_dir.join("soundmini-player.ico");
    if let Err(err) = make_ico(&icon, &ico_path) {
        println!("cargo:warning=cannot build ico from icon-512.png: {err}");
        return;
    }
    let author = std::env::var("SOUNDMINI_AUTHOR")
        .ok()
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| "Mikhail Berdnikov".to_string());
    let year = std::env::var("SOUNDMINI_YEAR")
        .ok()
        .filter(|y| !y.is_empty())
        .unwrap_or_else(|| "2026".to_string());
    let commit = std::env::var("SOUNDMINI_COMMIT")
        .ok()
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "dev".to_string());
    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().unwrap_or(""));
    res.set("FileDescription", "Soundmini Player");
    res.set("ProductName", "Soundmini Player");
    res.set("OriginalFilename", "soundmini-player.exe");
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

/// Build a multi-size `.ico` from the 512 px PWA icon.
fn make_ico(png: &std::path::Path, out: &std::path::Path) -> anyhow::Result<()> {
    let source = image::open(png)?.to_rgba8();
    let sizes: [u32; 5] = [16, 24, 32, 48, 256];
    let mut images: Vec<(u32, Vec<u8>)> = Vec::new();
    for size in sizes {
        let resized =
            image::imageops::resize(&source, size, size, image::imageops::FilterType::Lanczos3);
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(resized).write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )?;
        images.push((size, bytes));
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // icon
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + images.len() * 16;
    for (size, bytes) in &images {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        ico.push(dim);
        ico.push(dim);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += bytes.len();
    }
    for (_, bytes) in &images {
        ico.extend_from_slice(bytes);
    }
    std::fs::write(out, ico)?;
    Ok(())
}
