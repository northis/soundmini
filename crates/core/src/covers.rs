//! Embedded cover extraction and thumbnail caching (cache layout version 3).

use crate::metadata::read_cover;
use anyhow::Result;
use image::imageops::FilterType;
use soundmini_platform::os_error::english;
use std::path::{Path, PathBuf};

pub const COVER_CACHE_VERSION: i64 = 3;
pub const COVER_CACHE_EXTENSIONS: &[&str] = &["webp", "png", "jpg", "gif"];
const MAX_SIZE: u32 = 1000;
const MAX_PIXELS: u32 = 50_000_000;

#[derive(Debug, Clone)]
pub struct CoverResult {
    pub path: PathBuf,
    pub media_type: String,
    pub cover_hash: String,
}

pub fn cover_extensions() -> &'static [&'static str] {
    COVER_CACHE_EXTENSIONS
}

pub fn split_name(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(idx) if idx > 0 => (
            name[..idx].to_string(),
            name[idx + 1..].to_ascii_lowercase(),
        ),
        _ => (name.to_string(), String::new()),
    }
}

pub fn is_cover_ext(ext: &str) -> bool {
    COVER_CACHE_EXTENSIONS.contains(&ext)
}

pub fn is_legacy_cover_stem(stem: &str) -> bool {
    stem.len() == 24
        && stem
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn playlist_cover_scope(folder_name: &str) -> String {
    let digest = sha256(folder_name.as_bytes());
    hex_prefix(&digest, 12)
}

pub fn cover_content_key(scope: &str, cover_hash: &str) -> String {
    format!("p{scope}-{}", &cover_hash[..cover_hash.len().min(24)])
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex_prefix(&sha256(data), 64)
}

fn hex_prefix(bytes: &[u8], chars: usize) -> String {
    let full = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    full[..chars.min(full.len())].to_string()
}

/// Minimal SHA-256 (FIPS 180-4), enough for content and playlist keys.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn media_type_for_mime(mime: &str) -> Option<&'static str> {
    match mime.to_ascii_lowercase().as_str() {
        "image/webp" => Some("image/webp"),
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        _ => None,
    }
}

fn extension_for_media(media: &str) -> Option<&'static str> {
    match media {
        "image/webp" => Some("webp"),
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        _ => None,
    }
}

fn media_from_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "webp" => Some("image/webp"),
        "png" => Some("image/png"),
        "jpg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

fn magic_mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if data.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        "image/png"
    } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        "image/webp"
    } else if data.starts_with(b"GIF8") {
        "image/gif"
    } else {
        "image/jpeg"
    }
}

pub struct CoverCache {
    pub directory: PathBuf,
}

impl CoverCache {
    pub fn new(directory: impl AsRef<Path>) -> Result<CoverCache> {
        let directory = directory.as_ref().to_path_buf();
        std::fs::create_dir_all(&directory)?;
        Ok(CoverCache { directory })
    }

    pub fn get(
        &self,
        audio_path: &Path,
        playlist_folder: &str,
        cover_hash: Option<&str>,
    ) -> Option<CoverResult> {
        let scope = playlist_cover_scope(playlist_folder);
        if let Some(hash) = cover_hash {
            if !hash.is_empty() {
                let key = cover_content_key(&scope, hash);
                if let Some((path, media)) = self.find(&key) {
                    return Some(CoverResult {
                        path,
                        media_type: media.to_string(),
                        cover_hash: hash.to_string(),
                    });
                }
            }
        }
        let (bytes, mime) = match read_cover(audio_path) {
            Ok(Some(v)) => v,
            Ok(None) => {
                eprintln!("No embedded cover in {}", audio_path.display());
                return None;
            }
            Err(err) => {
                let err = english(err.as_ref());
                eprintln!("Cannot read the cover of {}: {err}", audio_path.display());
                return None;
            }
        };
        let hash = sha256_hex(&bytes);
        let key = cover_content_key(&scope, &hash);
        if let Some((path, media)) = self.find(&key) {
            return Some(CoverResult {
                path,
                media_type: media.to_string(),
                cover_hash: hash,
            });
        }
        match self.build(&key, &bytes, mime.as_deref()) {
            Ok((path, media)) => Some(CoverResult {
                path,
                media_type: media.to_string(),
                cover_hash: hash,
            }),
            Err(err) => {
                eprintln!(
                    "Cannot prepare the cover of {} ({} bytes, {}): {}",
                    audio_path.display(),
                    bytes.len(),
                    mime.as_deref().unwrap_or("unknown type"),
                    english(err.as_ref())
                );
                None
            }
        }
    }

    fn build(
        &self,
        key: &str,
        bytes: &[u8],
        mime: Option<&str>,
    ) -> Result<(PathBuf, &'static str)> {
        let img = image::load_from_memory(bytes)?;
        let (w, h) = (img.width(), img.height());
        if w * h > MAX_PIXELS {
            anyhow::bail!("image too large: {w}x{h}");
        }
        if w <= MAX_SIZE && h <= MAX_SIZE {
            let media = media_type_for_mime(mime.unwrap_or_else(|| magic_mime(bytes)))
                .unwrap_or_else(|| media_type_for_mime(magic_mime(bytes)).unwrap_or("image/jpeg"));
            if let Some(ext) = extension_for_media(media) {
                let target = self.directory.join(format!("{key}.{ext}"));
                if !target.is_file() {
                    let tmp = self.temp_path(key);
                    std::fs::write(&tmp, bytes)?;
                    std::fs::rename(&tmp, &target)?;
                }
                return Ok((target, media));
            }
        }
        let resized = img.resize(MAX_SIZE, MAX_SIZE, FilterType::Lanczos3);
        let target = self.directory.join(format!("{key}.webp"));
        let tmp = self.temp_path(key);
        resized.save_with_format(&tmp, image::ImageFormat::WebP)?;
        std::fs::rename(&tmp, &target)?;
        Ok((target, "image/webp"))
    }

    fn temp_path(&self, key: &str) -> PathBuf {
        let unique = format!(
            "{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0)
        );
        self.directory.join(format!(".{key}.{unique}.tmp"))
    }

    fn find(&self, key: &str) -> Option<(PathBuf, &'static str)> {
        for ext in COVER_CACHE_EXTENSIONS {
            let p = self.directory.join(format!("{key}.{ext}"));
            if p.is_file() {
                if let Some(media) = media_from_ext(ext) {
                    return Some((p, media));
                }
            }
        }
        None
    }

    pub fn cleanup_legacy(&self) -> usize {
        let mut removed = 0;
        let Ok(entries) = std::fs::read_dir(&self.directory) else {
            return 0;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let (stem, ext) = split_name(&name);
            let legacy = is_cover_ext(&ext) && is_legacy_cover_stem(&stem);
            let temporary = name.starts_with('.') && name.ends_with(".tmp");
            if (legacy || temporary) && std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}
