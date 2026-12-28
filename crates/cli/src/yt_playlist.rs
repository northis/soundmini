//! `soundmini yt-playlist`: download a YouTube Music playlist or album.

use anyhow::{bail, Result};
use serde_json::Value;
use soundmini_core::sync::TagSpec;
use soundmini_core::ytmusic::{which, YtSearch};
use soundmini_platform::os_error::english;
use std::path::{Path, PathBuf};

pub(crate) async fn download(url: String, format: String, out: PathBuf) -> Result<()> {
    if which("yt-dlp").is_none() {
        bail!("yt-dlp is not on PATH");
    }
    let out = std::env::current_dir()?.join(out);
    let search = YtSearch::from_env();
    let entries = search
        .playlist_entries(&url)
        .map_err(|e| anyhow::anyhow!(e))?;
    let total = entries.len();
    eprintln!("Playlist has {total} entries");
    let download = search.clone();
    let out_dir = out.clone();
    let result = tokio::task::spawn_blocking(move || {
        soundmini_ytmusic::download_playlist(&download, &url, &out_dir, &format, |info, index| {
            track_path(info, index, &format, &out)
        })
    })
    .await?
    .map_err(|e| anyhow::anyhow!(e))?;
    for entry in &result.entries {
        let Some(path) = &entry.audio else { continue };
        let spec = tag_spec(&entry.info);
        let p = path.clone();
        if let Err(err) =
            tokio::task::spawn_blocking(move || soundmini_core::tags::apply_sync_tags(&p, &spec))
                .await?
        {
            eprintln!(
                "  tag warning for {}: {}",
                path.display(),
                english(err.as_ref())
            );
        }
    }
    if result.failed > 0 {
        eprintln!("{} track(s) failed", result.failed);
    }
    Ok(())
}

/// Where a downloaded track goes: `<album folder>/<number>. <artist> - <title>.<ext>`.
fn track_path(info: &Value, index: usize, format: &str, out: &Path) -> PathBuf {
    let title = info
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let artist = info
        .get("artist")
        .or_else(|| info.get("uploader"))
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let album = info.get("album").and_then(|v| v.as_str()).unwrap_or("");
    let album_artist = info
        .get("album_artist")
        .or_else(|| info.get("channel"))
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let dir = if album.is_empty() {
        sanitize(
            info.get("playlist_title")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube Music"),
        )
    } else {
        sanitize(&format!("{album_artist} - {album}"))
    };
    let number = info
        .get("track_number")
        .and_then(|v| v.as_i64())
        .unwrap_or_else(|| {
            info.get("playlist_index")
                .and_then(|v| v.as_i64())
                .unwrap_or(index as i64 + 1)
        });
    let ext = info
        .get("ext")
        .and_then(|v| v.as_str())
        .unwrap_or(if format == "opus" { "opus" } else { "m4a" });
    out.join(&dir).join(format!(
        "{number:02}. {} - {}.{ext}",
        sanitize(artist),
        sanitize(title)
    ))
}

fn tag_spec(info: &Value) -> TagSpec {
    TagSpec {
        title: info
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string(),
        artists: vec![info
            .get("artist")
            .or_else(|| info.get("uploader"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string()],
        album: info
            .get("album")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        album_artists: {
            let artist = info
                .get("album_artist")
                .or_else(|| info.get("channel"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if artist.is_empty() {
                Vec::new()
            } else {
                vec![artist.to_string()]
            }
        },
        date: info.get("release_date").and_then(|v| v.as_str()).map(|d| {
            if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) {
                format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..])
            } else {
                d.to_string()
            }
        }),
        track_number: Some(
            info.get("track_number")
                .and_then(|v| v.as_i64())
                .unwrap_or_else(|| {
                    info.get("playlist_index")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1)
                }),
        ),
        url: info
            .get("webpage_url")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        lyrics: None,
        cover: None,
    }
}

fn sanitize(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '-'
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Catches: an album saved without its folder or number, or with a name that
    // Windows does not accept.
    #[test]
    fn a_downloaded_track_gets_its_place_and_tags() {
        let out = Path::new("out");
        let album = json!({
            "title": "Who? What",
            "artist": "AC/DC",
            "album": "Live: One",
            "album_artist": "AC/DC",
            "track_number": 7,
            "playlist_index": 3,
            "release_date": "20010515",
            "webpage_url": "https://music.youtube.com/watch?v=1",
            "ext": "opus",
        });
        assert_eq!(
            track_path(&album, 0, "m4a", out),
            out.join("AC-DC - Live- One")
                .join("07. AC-DC - Who- What.opus")
        );
        let spec = tag_spec(&album);
        // The tags keep the real text.
        assert_eq!(spec.title, "Who? What");
        assert_eq!(spec.artists, ["AC/DC"]);
        assert_eq!(spec.album, "Live: One");
        assert_eq!(spec.album_artists, ["AC/DC"]);
        assert_eq!(spec.date.as_deref(), Some("2001-05-15"));
        assert_eq!(spec.track_number, Some(7));
        assert_eq!(spec.url, "https://music.youtube.com/watch?v=1");

        // A plain playlist: no album, the uploader is the artist.
        let video = json!({ "title": "Clip", "uploader": "Channel", "playlist_title": "Mix" });
        assert_eq!(
            track_path(&video, 4, "opus", out),
            out.join("Mix").join("05. Channel - Clip.opus")
        );
        let spec = tag_spec(&video);
        assert_eq!(spec.artists, ["Channel"]);
        assert!(spec.album_artists.is_empty());
        assert_eq!(spec.date, None);
    }
}
