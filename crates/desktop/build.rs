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
    // Without Common Controls 6 the system file dialog crashes in comdlg32.
    res.set_manifest(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>"#,
    );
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
///
/// Windows picks the nearest stored size and scales it; with only 16/24/32/48/256
/// a 200% DPI title bar (32 px icon slot → 64 px) scales the 32 px art up and it
/// looks jagged. Store the common DPI sizes too; small entries are 32-bit DIBs
/// with an AND mask (what Explorer and the shell expect) and the large ones are
/// PNG, as every mainstream app ships them.
fn make_ico(png: &std::path::Path, out: &std::path::Path) -> anyhow::Result<()> {
    let source = image::open(png)?.to_rgba8();
    let sizes: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
    let mut images: Vec<(u32, Vec<u8>, bool)> = Vec::new();
    for size in sizes {
        let resized = resize_premultiplied(&source, size);
        let png_format = size >= 256;
        let bytes = if png_format {
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgba8(resized).write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )?;
            bytes
        } else {
            dib_bytes(&resized)
        };
        images.push((size, bytes, png_format));
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // icon
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + images.len() * 16;
    for (size, bytes, _) in &images {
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
    for (_, bytes, _) in &images {
        ico.extend_from_slice(bytes);
    }
    std::fs::write(out, ico)?;
    Ok(())
}

/// Downscale with premultiplied alpha so the transparent edges do not pick up
/// dark fringes (the image crate resizes straight channels).
fn resize_premultiplied(source: &image::RgbaImage, size: u32) -> image::RgbaImage {
    let mut premultiplied = image::RgbaImage::new(source.width(), source.height());
    for (x, y, px) in source.enumerate_pixels() {
        let a = px[3] as u32;
        let scale = |c: u8| ((c as u32 * a + 127) / 255) as u8;
        premultiplied.put_pixel(
            x,
            y,
            image::Rgba([scale(px[0]), scale(px[1]), scale(px[2]), px[3]]),
        );
    }
    let resized = image::imageops::resize(
        &premultiplied,
        size,
        size,
        image::imageops::FilterType::Lanczos3,
    );
    let mut out = image::RgbaImage::new(size, size);
    for (x, y, px) in resized.enumerate_pixels() {
        let a = px[3] as u32;
        let unpremultiply = |c: u8| ((c as u32 * 255 + a / 2) / a.max(1)).min(255) as u8;
        out.put_pixel(
            x,
            y,
            image::Rgba([
                unpremultiply(px[0]),
                unpremultiply(px[1]),
                unpremultiply(px[2]),
                px[3],
            ]),
        );
    }
    out
}

/// A 32-bit bottom-up DIB for an .ico entry: BITMAPINFOHEADER with doubled
/// height, BGRA rows, then the 1-bit AND mask (all zero for an alpha image).
fn dib_bytes(image: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = (image.width(), image.height());
    let row_bytes = w * 4;
    let mask_row = w.div_ceil(32) * 4;
    let mask_size = mask_row * h;
    let mut out = Vec::with_capacity(40 + row_bytes as usize * h as usize + mask_size as usize);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&((h * 2) as i32).to_le_bytes()); // XOR + AND masks
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(row_bytes * h + mask_size).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // dpi + palette
                                       // BGRA, bottom-up.
    for y in (0..h).rev() {
        for x in 0..w {
            let px = image.get_pixel(x, y);
            out.push(px[2]);
            out.push(px[1]);
            out.push(px[0]);
            out.push(px[3]);
        }
    }
    out.extend(std::iter::repeat_n(0u8, mask_size as usize));
    out
}
