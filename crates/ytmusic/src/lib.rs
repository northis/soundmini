//! YouTube Music: search and playlist download through yt-dlp.

use serde_json::Value;
use soundmini_platform::os_error::english;
use soundmini_platform::paths::write_private;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct YtCandidate {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_s: Option<f64>,
}

#[derive(Clone)]
pub struct YtSearch {
    /// Path to a cookies file.
    pub cookies: Option<String>,
    /// The text of a cookies file, already decrypted.
    pub cookies_bundle: Option<String>,
    pub cookies_from_browser: Option<String>,
}

impl YtSearch {
    /// A temporary cookies file for the bundle, removed by the returned guard on drop.
    fn materialize_bundle(&self) -> Result<Option<BundleFile>, String> {
        let Some(bundle) = &self.cookies_bundle else {
            return Ok(None);
        };
        let dir = std::env::temp_dir().join("soundmini");
        std::fs::create_dir_all(&dir).map_err(|e| english(&e))?;
        let path = dir.join(format!("cookies-{}.txt", std::process::id()));
        write_private(&path, bundle).map_err(|e| english(&e))?;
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
            .map_err(|e| format!("yt-dlp failed to start: {}", english(&e)))?;
        if !output.status.success() {
            return Err(format!(
                "yt-dlp search failed: {}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(200)
                    .collect::<String>()
            ));
        }
        let value: Value = serde_json::from_slice(&output.stdout).map_err(|e| english(&e))?;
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
        std::fs::create_dir_all(out_dir).map_err(|e| english(&e))?;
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
            .map_err(|e| format!("yt-dlp failed to start: {}", english(&e)))?;
        let found = std::fs::read_dir(out_dir)
            .map_err(|e| english(&e))?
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
            .map_err(|e| format!("yt-dlp failed to start: {}", english(&e)))?;
        if !output.status.success() {
            return Err(format!(
                "yt-dlp playlist failed: {}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(200)
                    .collect::<String>()
            ));
        }
        let value: Value = serde_json::from_slice(&output.stdout).map_err(|e| english(&e))?;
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
        std::fs::create_dir_all(&work).map_err(|e| english(&e))?;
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
            .map_err(|e| format!("yt-dlp failed to start: {}", english(&e)))?;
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
            std::fs::create_dir_all(parent).map_err(|e| english(&e))?;
        }
        std::fs::rename(&audio, &target)
            .or_else(|_| std::fs::copy(&audio, &target).map(|_| ()))
            .map_err(|e| english(&e))?;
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

/// Restrict the temporary cookies file to the current user (icacls /inheritance:r /grant:r).
#[cfg(windows)]
fn restrict_to_current_user(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let user = std::env::var("USERNAME").map_err(|e| english(&e))?;
    let output = std::process::Command::new("icacls")
        .args([
            path.to_string_lossy().as_ref(),
            "/inheritance:r",
            "/grant:r",
            // yt-dlp writes the cookies back at exit and fails when it cannot.
            &format!("{user}:M"),
            "/grant:r",
            "SYSTEM:F",
            "/grant:r",
            "Administrators:F",
        ])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| english(&e))?;
    if !output.status.success() {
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

    // Catches: a file that yt-dlp cannot write back, which makes it fail at exit.
    #[test]
    fn the_cookies_text_becomes_a_writable_file_for_one_run() {
        let search = YtSearch {
            cookies: None,
            cookies_bundle: Some("# Netscape\nrow\n".into()),
            cookies_from_browser: None,
        };
        let (args, file) = search.cookie_args();
        assert_eq!(args[0], "--cookies");
        let path = PathBuf::from(&args[1]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Netscape\nrow\n");
        std::fs::write(&path, "updated").unwrap();
        drop(file);
        assert!(!path.exists());
    }
}
