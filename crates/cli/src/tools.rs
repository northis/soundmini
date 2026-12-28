//! External programs that the utility needs.

use std::path::PathBuf;

pub(crate) fn find_in_path(name: &str) -> Option<PathBuf> {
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

pub(crate) fn tool_status() -> Vec<(String, bool)> {
    vec![
        ("docker".to_string(), find_in_path("docker").is_some()),
        ("ffmpeg".to_string(), find_in_path("ffmpeg").is_some()),
        ("yt-dlp".to_string(), find_in_path("yt-dlp").is_some()),
    ]
}
