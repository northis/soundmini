//! YouTube Music: search and playlist download through yt-dlp.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct YtCandidate {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_s: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct YtSearch {
    pub cookies: Option<String>,
    pub cookies_bundle: Option<String>,
    pub cookies_from_browser: Option<String>,
}

impl YtSearch {
    pub fn from_env() -> YtSearch {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        YtSearch {
            cookies: read("YTDLP_COOKIES"),
            cookies_bundle: read("YTDLP_COOKIES_BUNDLE"),
            cookies_from_browser: read("YTDLP_COOKIES_FROM_BROWSER"),
        }
    }

    /// A temporary cookies file for the bundle, removed by the returned guard on drop.
    fn materialize_bundle(&self) -> Result<Option<BundleFile>, String> {
        let Some(bundle) = &self.cookies_bundle else {
            return Ok(None);
        };
        let encoded = bundle.strip_prefix("dpapi:").unwrap_or(bundle);
        let bytes = decode_b64(encoded).map_err(|e| format!("bad cookie bundle: {e}"))?;
        let plain = unprotect(&bytes).map_err(|e| format!("cannot decrypt cookie bundle: {e}"))?;
        let dir = std::env::temp_dir().join("soundmini");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("cookies-{}.txt", std::process::id()));
        std::fs::write(&path, plain).map_err(|e| e.to_string())?;
        let _ = restrict_to_current_user(&path);
        Ok(Some(BundleFile { path }))
    }

    fn cookie_args(&self) -> (Vec<String>, Option<BundleFile>) {
        if let Some(file) = &self.cookies {
            if Path::new(file).is_file() {
                return (vec!["--cookies".to_string(), file.clone()], None);
            }
        }
        if let Ok(Some(bundle)) = self.materialize_bundle() {
            let args = vec![
                "--cookies".to_string(),
                bundle.path.to_string_lossy().to_string(),
            ];
            return (args, Some(bundle));
        }
        if let Some(browser) = &self.cookies_from_browser {
            return (
                vec!["--cookies-from-browser".to_string(), browser.clone()],
                None,
            );
        }
        (Vec::new(), None)
    }

    fn js_args() -> Vec<String> {
        for name in ["deno", "node", "bun"] {
            if which(name).is_some() {
                return vec![
                    "--js-runtimes".to_string(),
                    name.to_string(),
                    "--remote-components".to_string(),
                    "ejs:github".to_string(),
                ];
            }
        }
        Vec::new()
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<YtCandidate>, String> {
        let exe = which("yt-dlp").ok_or_else(|| "yt-dlp is not on PATH".to_string())?;
        let target = format!("ytsearch{limit}:{query}");
        let mut cmd = Command::new(exe);
        cmd.args([
            "--flat-playlist",
            "--dump-single-json",
            "--no-warnings",
            "--skip-download",
        ]);
        let (cookies, _bundle) = self.cookie_args();
        cmd.args(cookies);
        cmd.arg(target);
        let output = cmd
            .output()
            .map_err(|e| format!("yt-dlp failed to start: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "yt-dlp search failed: {}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(200)
                    .collect::<String>()
            ));
        }
        let value: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
        let entries = value
            .get("entries")
            .and_then(|e| e.as_array())
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for entry in entries {
            let id = entry
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if id.is_empty() {
                continue;
            }
            let artist = entry
                .get("channel")
                .or_else(|| entry.get("uploader"))
                .or_else(|| entry.get("creator"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let title = entry
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let duration_s = entry.get("duration").and_then(|v| v.as_f64());
            out.push(YtCandidate {
                id,
                title,
                artist,
                duration_s,
            });
        }
        Ok(out)
    }

    pub fn download_track(
        &self,
        video_id: &str,
        out_dir: &Path,
        stem: &str,
    ) -> Result<PathBuf, String> {
        let exe = which("yt-dlp").ok_or_else(|| "yt-dlp is not on PATH".to_string())?;
        std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
        let template = out_dir.join(format!("{stem}.%(ext)s"));
        let mut cmd = Command::new(exe);
        cmd.args([
            "--ignore-errors",
            "--no-warnings",
            "--format",
            "bestaudio[ext=m4a]/bestaudio",
            "--embed-thumbnail",
            "--add-metadata",
            "--output",
            template.to_string_lossy().as_ref(),
        ]);
        let (cookies, _bundle) = self.cookie_args();
        cmd.args(cookies);
        cmd.args(Self::js_args());
        cmd.arg(video_id);
        let output = cmd
            .output()
            .map_err(|e| format!("yt-dlp failed to start: {e}"))?;
        let found = std::fs::read_dir(out_dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().starts_with(stem))
                    .unwrap_or(false)
                    && p.extension().map(|e| e != "part").unwrap_or(true)
            });
        found.ok_or_else(|| {
            format!(
                "yt-dlp download failed: {}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(300)
                    .collect::<String>()
            )
        })
    }

    /// Read playlist tracks with their metadata (flat dump, no media download).
    pub fn playlist_entries(&self, url: &str) -> Result<Vec<Value>, String> {
        let exe = which("yt-dlp").ok_or_else(|| "yt-dlp is not on PATH".to_string())?;
        let mut cmd = Command::new(exe);
        cmd.args([
            "--flat-playlist",
            "--dump-single-json",
            "--no-warnings",
            "--skip-download",
        ]);
        let (cookies, _bundle) = self.cookie_args();
        cmd.args(cookies);
        cmd.arg(url);
        let output = cmd
            .output()
            .map_err(|e| format!("yt-dlp failed to start: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "yt-dlp playlist failed: {}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(200)
                    .collect::<String>()
            ));
        }
        let value: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
        Ok(value
            .get("entries")
            .and_then(|e| e.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// Download a YouTube Music playlist/album into a temporary folder and return its files.
    pub fn download_entries(
        &self,
        url: &str,
        format: &str,
    ) -> Result<Vec<DownloadedEntry>, String> {
        let exe = which("yt-dlp").ok_or_else(|| "yt-dlp is not on PATH".to_string())?;
        let work = work_dir();
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        let format_spec = if format == "opus" {
            "bestaudio[ext=webm]/bestaudio"
        } else {
            "bestaudio[ext=m4a]/bestaudio"
        };
        let mut cmd = Command::new(exe);
        cmd.args([
            "--ignore-errors",
            "--format",
            format_spec,
            "--embed-thumbnail",
            "--write-info-json",
            "--output",
        ]);
        let template = work.join("%(playlist_index|0)03d. %(title)s.%(ext)s");
        cmd.arg(template.to_string_lossy().as_ref());
        let (cookies, _bundle) = self.cookie_args();
        cmd.args(cookies);
        cmd.args(Self::js_args());
        cmd.arg(url);
        let output = cmd
            .output()
            .map_err(|e| format!("yt-dlp failed to start: {e}"))?;
        if !output.status.success() {
            let _ = std::fs::remove_dir_all(&work);
            return Err(format!(
                "yt-dlp playlist download failed: {}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(300)
                    .collect::<String>()
            ));
        }
        Ok(collect_entries(&work))
    }
}

pub struct DownloadedEntry {
    pub work: PathBuf,
    pub info: Value,
    pub audio: Option<PathBuf>,
}

impl Drop for DownloadedEntry {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

fn work_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("soundmini-yt-{nanos}"))
}

fn collect_entries(work: &Path) -> Vec<DownloadedEntry> {
    let mut infos: Vec<(PathBuf, Value)> = Vec::new();
    let Ok(entries) = std::fs::read_dir(work) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().map(|e| e == "json").unwrap_or(false) {
            if let Ok(text) = std::fs::read_to_string(&p) {
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    if value.get("_type").and_then(|v| v.as_str()) != Some("playlist") {
                        infos.push((p, value));
                    }
                }
            }
        }
    }
    infos.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (info_path, info) in infos {
        let stem = info_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .trim_end_matches(".info.json")
            .to_string();
        let audio = std::fs::read_dir(work)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().starts_with(&format!("{stem}.")))
                    .unwrap_or(false)
                    && !p
                        .extension()
                        .map(|e| e == "json" || e == "jpg" || e == "webp" || e == "png")
                        .unwrap_or(true)
            });
        out.push(DownloadedEntry {
            work: work.to_path_buf(),
            info,
            audio,
        });
    }
    out
}

pub struct YtPlaylistDownload {
    pub entries: Vec<DownloadedEntry>,
    pub failed: usize,
}

/// Download a playlist and move each track into `<out>/<Album Artist> - <Album>/`.
/// Tagging is done by the caller so the core does not need to depend on this crate.
pub fn download_playlist(
    search: &YtSearch,
    url: &str,
    _out_dir: &Path,
    format: &str,
    mut target_for: impl FnMut(&Value, usize) -> PathBuf,
) -> Result<YtPlaylistDownload, String> {
    let mut entries = search.download_entries(url, format)?;
    let total = entries.len();
    let mut failed = 0usize;
    for (index, entry) in entries.iter_mut().enumerate() {
        let Some(audio) = entry.audio.clone() else {
            eprintln!(
                "  skipped (no audio): {}",
                entry
                    .info
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
            );
            failed += 1;
            continue;
        };
        let target = target_for(&entry.info, index);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&audio, &target)
            .or_else(|_| std::fs::copy(&audio, &target).map(|_| ()))
            .map_err(|e| e.to_string())?;
        entry.audio = Some(target.clone());
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        println!("  [{}/{}] {}", index + 1, total, name);
    }
    Ok(YtPlaylistDownload { entries, failed })
}

pub fn which(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        for ext in ["exe", "cmd", "bat", ""] {
            let candidate = if ext.is_empty() {
                dir.join(name)
            } else {
                dir.join(format!("{name}.{ext}"))
            };
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Temporary cookies file created from the encrypted bundle; deleted on drop.
struct BundleFile {
    path: PathBuf,
}

impl Drop for BundleFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn decode_b64(text: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let Some(a) = val(bytes[i]) else {
            return Err("invalid base64".into());
        };
        let b = val(*bytes.get(i + 1).unwrap_or(&b'A')).unwrap_or(0);
        out.push((a << 2) | (b >> 4));
        if i + 2 < bytes.len() && bytes[i + 2] != b'=' {
            let c = val(bytes[i + 2]).unwrap_or(0);
            out.push((b << 4) | (c >> 2));
            if i + 3 < bytes.len() && bytes[i + 3] != b'=' {
                let d = val(bytes[i + 3]).unwrap_or(0);
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Ok(out)
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    #[repr(C)]
    struct Blob {
        cb: u32,
        data: *mut u8,
    }
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptUnprotectData(
            input: *const Blob,
            desc: *mut *mut u16,
            entropy: *const Blob,
            reserved: *const std::ffi::c_void,
            prompt: *const std::ffi::c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(ptr: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }
    let input = Blob {
        cb: data.len() as u32,
        data: data.as_ptr() as *mut u8,
    };
    let mut output = Blob {
        cb: 0,
        data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("CryptUnprotectData failed".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.cb as usize).to_vec() };
    unsafe { LocalFree(output.data as *mut std::ffi::c_void) };
    Ok(bytes)
}

#[cfg(not(windows))]
fn unprotect(_data: &[u8]) -> Result<Vec<u8>, String> {
    Err("DPAPI cookies are only available on Windows".into())
}

/// Restrict the temporary cookies file to the current user (icacls /inheritance:r /grant:r).
#[cfg(windows)]
fn restrict_to_current_user(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let user = std::env::var("USERNAME").map_err(|e| e.to_string())?;
    let status = std::process::Command::new("icacls")
        .args([
            path.to_string_lossy().as_ref(),
            "/inheritance:r",
            "/grant:r",
            &format!("{user}:R"),
            "/grant:r",
            "SYSTEM:F",
            "/grant:r",
            "Administrators:F",
        ])
        .creation_flags(0x0800_0000)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("icacls failed".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn restrict_to_current_user(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        // RFC 4648, section 10, and bytes that need `+` and `/`.
        for (plain, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (&[0xFB, 0xEF, 0xFF], "++//"),
        ] {
            assert_eq!(decode_b64(text).unwrap(), plain);
        }
        assert_eq!(decode_b64("Zm9v\r\nYmFy\n").unwrap(), b"foobar");
        assert!(decode_b64("!").is_err());
    }
}
