//! Download new tracks from a Yandex Music playlist.

use crate::config::Config;
use crate::domain::{MatchStatus, TrackQuery};
use crate::matching::rank_candidates;
use crate::yandex::{parse_playlist_url, DownloadInfo, Track, YandexClient};
use anyhow::{anyhow, Result};
use soundmini_platform::os_error::english;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SYNC_AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "m4a", "aac", "ogg", "opus", "wav", "aiff", "aif",
];
const TARGET_MP3_BITRATE: i64 = 320;

#[derive(Debug, Clone, Default)]
pub struct SyncProgress {
    pub phase: String,
    pub total: usize,
    pub completed: usize,
    pub current_artist: String,
    pub current_title: String,
    pub added: usize,
    pub failed: usize,
    pub limit_reached: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SyncResult {
    pub total_new: usize,
    pub added: usize,
    pub failed: usize,
    pub limit_reached: bool,
}

pub fn sanitize_component(text: &str) -> String {
    let replaced: String = text
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '-'
            } else {
                c
            }
        })
        .collect();
    replaced
}

pub fn full_title_artist(track: &Track) -> String {
    track
        .artists
        .first()
        .and_then(|a| a.name.clone())
        .unwrap_or_default()
}

pub fn full_title(track: &Track) -> String {
    let title = track.title.clone().unwrap_or_default();
    match track.version.as_deref() {
        Some(version) if !version.is_empty() => format!("{title} ({version})"),
        _ => title,
    }
}

fn album_title(track: &Track) -> String {
    track
        .albums
        .first()
        .and_then(|a| a.title.clone())
        .unwrap_or_default()
}

pub fn build_track_identifier(track: &Track) -> String {
    let artist = full_title_artist(track);
    sanitize_component(
        &format!("{artist}-{}", track.title.clone().unwrap_or_default()).to_lowercase(),
    )
}

pub fn get_highest_local_id(target_dir: &Path) -> i64 {
    let mut highest = 0;
    let Ok(entries) = std::fs::read_dir(target_dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if !SYNC_AUDIO_EXTENSIONS
            .iter()
            .any(|ext| lower.ends_with(&format!(".{ext}")))
        {
            continue;
        }
        let digits: String = name.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && name[digits.len()..].starts_with('.') {
            if let Ok(id) = digits.parse::<i64>() {
                highest = highest.max(id);
            }
        }
    }
    highest
}

fn existing_identifiers(target_dir: &Path) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let Ok(entries) = std::fs::read_dir(target_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
        let rest = stem
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches('.')
            .trim();
        if let Some((artist, title)) = rest.split_once(" - ") {
            out.insert(format!("{}-{}", artist.trim(), title.trim()).to_lowercase());
        }
    }
    out
}

fn choose_best_download_info(infos: &[DownloadInfo]) -> Option<&DownloadInfo> {
    let non_preview: Vec<&DownloadInfo> =
        infos.iter().filter(|i| i.preview != Some(true)).collect();
    let pool: Vec<&DownloadInfo> = if non_preview.is_empty() {
        infos.iter().collect()
    } else {
        non_preview
    };
    let mp3: Vec<&DownloadInfo> = pool.iter().copied().filter(|i| i.codec == "mp3").collect();
    let mut candidates: Vec<&DownloadInfo> = if mp3.is_empty() { pool } else { mp3 };
    candidates.sort_by_key(|i| -i.bitrate());
    candidates.first().copied()
}

fn is_320(info: &DownloadInfo) -> bool {
    info.codec == "mp3" && info.bitrate() >= TARGET_MP3_BITRATE
}

async fn download_yandex(
    client: &YandexClient,
    track: &Track,
    destination: &Path,
    info: &DownloadInfo,
) -> Option<PathBuf> {
    let link = match client.direct_link(info).await {
        Ok(link) => link,
        Err(err) => {
            eprintln!("  direct link failed for {}: {err}", track.id);
            return None;
        }
    };
    let temporary = destination.join(format!(".soundmini-{}.mp3", track.id));
    let http = reqwest::Client::new();
    match http.get(&link).send().await {
        Ok(response) if response.status().is_success() => match response.bytes().await {
            Ok(bytes) if !bytes.is_empty() => {
                if let Err(err) = tokio::fs::write(&temporary, &bytes).await {
                    eprintln!("  write failed: {}", english(&err));
                    let _ = tokio::fs::remove_file(&temporary).await;
                    return None;
                }
                Some(temporary)
            }
            _ => {
                let _ = tokio::fs::remove_file(&temporary).await;
                None
            }
        },
        Ok(response) => {
            eprintln!(
                "  download failed for {}: HTTP {}",
                track.id,
                response.status()
            );
            None
        }
        Err(err) => {
            eprintln!("  download failed for {}: {err}", track.id);
            None
        }
    }
}

/// True when yt-dlp is on PATH (the host has it; the container does not).
fn yt_available() -> bool {
    soundmini_ytmusic::which("yt-dlp").is_some()
}

async fn download_yt(
    search: &soundmini_ytmusic::YtSearch,
    track: &Track,
    destination: &Path,
    min_score: f64,
    duration_tolerance: f64,
) -> Option<PathBuf> {
    let artist = full_title_artist(track);
    let title = full_title(track);
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    let query = TrackQuery {
        artist: artist.clone(),
        title: title.clone(),
        album: Some(album_title(track)).filter(|a| !a.is_empty()),
        duration_s: track.duration_ms.map(|ms| ms as f64 / 1000.0),
    };
    let tolerance = duration_tolerance.max(query.duration_s.unwrap_or(0.0) * 0.02);
    let text = format!("{artist} - {}", track.title.clone().unwrap_or_default());
    let finder = search.clone();
    let candidates = match tokio::task::spawn_blocking(move || finder.search(&text, 10)).await {
        Ok(Ok(c)) => c,
        _ => return None,
    };
    let match_result = rank_candidates(&query, &candidates, min_score, tolerance);
    if match_result.status != MatchStatus::Matched {
        eprintln!(
            "  no confident YouTube Music match for {artist} - {title}: {}",
            match_result.reason
        );
        return None;
    }
    let candidate = match_result.candidate?;
    let video_id = candidate.provider_id.clone();
    let work = destination.join(format!(".soundmini-{}-yt", track.id));
    let _ = std::fs::remove_dir_all(&work);
    let work_clone = work.clone();
    let downloader = search.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        downloader.download_track(&video_id, &work_clone, "audio")
    })
    .await;
    match outcome {
        Ok(Ok(path)) => Some(path),
        _ => {
            let _ = std::fs::remove_dir_all(&work);
            None
        }
    }
}

fn image_magic_mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if data.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        "image/png"
    } else {
        "image/jpeg"
    }
}

pub struct TagSpec {
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_artists: Vec<String>,
    pub date: Option<String>,
    pub track_number: Option<i64>,
    pub url: String,
    pub lyrics: Option<String>,
    pub cover: Option<(Vec<u8>, String)>,
}

async fn build_tag_spec(client: &YandexClient, track: &Track, track_id: i64) -> TagSpec {
    let album = track.albums.first().cloned().unwrap_or_default();
    let track_artists: Vec<String> = track
        .artists
        .iter()
        .filter_map(|a| a.name.clone())
        .filter(|n| !n.is_empty())
        .collect();
    let album_artists: Vec<String> = album
        .artists
        .iter()
        .filter_map(|a| a.name.clone())
        .filter(|n| !n.is_empty())
        .collect();
    let release = album.release_date.as_deref().and_then(|d| {
        chrono::DateTime::parse_from_rfc3339(d)
            .ok()
            .map(|dt| {
                dt.with_timezone(&chrono::Utc)
                    .format("%Y-%m-%d")
                    .to_string()
            })
            .or_else(|| d.get(..10).map(|s| s.to_string()))
    });
    let date = album.year.map(|y| y.to_string()).or(release);
    let lyrics = if track
        .lyrics_info
        .as_ref()
        .and_then(|l| l.has_available_text_lyrics)
        == Some(true)
    {
        None::<String>
    } else {
        None
    };
    let cover = if let Some(uri) = &track.cover_uri {
        client.cover_bytes(uri, "orig").await.ok().map(|bytes| {
            let mime = image_magic_mime(&bytes).to_string();
            (bytes, mime)
        })
    } else {
        None
    };
    TagSpec {
        title: full_title(track),
        artists: track_artists,
        album: album_title(track),
        album_artists,
        date,
        track_number: Some(track_id),
        url: format!(
            "https://music.yandex.ru/album/{}/track/{}",
            album.id, track.id
        ),
        lyrics,
        cover,
    }
}

async fn install_track(
    temporary: &Path,
    spec: TagSpec,
    destination: &Path,
    next_id: i64,
    artist: &str,
    title: &str,
) -> Result<()> {
    // Tagging uses lofty in blocking mode; the extension comes from the downloaded file.
    let ext = temporary
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "mp3".to_string());
    let final_path = destination.join(format!("{next_id:04}. {artist} - {title}.{ext}"));
    let tmp = temporary.to_path_buf();
    tokio::task::spawn_blocking(move || crate::tags::apply_sync_tags(&tmp, &spec))
        .await
        .map_err(|e| anyhow!("tagging task failed: {e}"))??;
    std::fs::create_dir_all(destination)?;
    if final_path.exists() {
        std::fs::remove_file(&final_path)?;
    }
    std::fs::rename(temporary, &final_path)?;
    Ok(())
}

pub async fn run_sync(
    config: &Config,
    dry_run: bool,
    limit: Option<usize>,
    progress: Option<Arc<dyn Fn(SyncProgress) + Send + Sync>>,
) -> Result<SyncResult> {
    let report = |p: SyncProgress| {
        if let Some(cb) = &progress {
            cb(p);
        }
    };
    report(SyncProgress {
        phase: "fetching".into(),
        ..Default::default()
    });
    let (token, playlist_url) = config.require_yandex()?;
    let (owner, kind) = parse_playlist_url(&playlist_url)?;
    let client = YandexClient::new(&token)?;
    let playlist = client.playlist(&owner, kind).await?;
    let refs = playlist.tracks;
    eprintln!(
        "Fetched playlist '{}' ({} tracks)",
        playlist.title.unwrap_or_default(),
        refs.len()
    );
    report(SyncProgress {
        phase: "scanning".into(),
        ..Default::default()
    });

    let target_dir = config.target_dir.clone();
    std::fs::create_dir_all(&target_dir)?;
    let highest_id = get_highest_local_id(&target_dir);
    let existing = Arc::new(Mutex::new(existing_identifiers(&target_dir)));
    let max_downloads = limit.unwrap_or(config.max_downloads);

    // Yandex returns playlist tracks newest-first; walk the playlist in that order and stop
    // at the first already-local track (everything older is assumed present).
    let mut new_tracks: Vec<Track> = Vec::new();
    let mut limit_reached = false;
    let mut with_tracks: Vec<Track> = Vec::new();
    for item in &refs {
        if let Some(track) = &item.track {
            with_tracks.push(track.clone());
        }
    }
    if with_tracks.is_empty() && !refs.is_empty() {
        let ids: Vec<i64> = refs.iter().map(|r| r.id).collect();
        let fetched = client.tracks(&ids).await.unwrap_or_default();
        with_tracks = fetched;
    }
    let mut pending: Vec<Track> = Vec::new();
    for track in with_tracks.iter() {
        let identifier = build_track_identifier(track);
        if existing.lock().unwrap().contains(&identifier) {
            break;
        }
        pending.push(track.clone());
        if pending.len() >= max_downloads {
            limit_reached = true;
            break;
        }
    }
    // pending is newest-first; download oldest of the new ones first
    pending.reverse();
    new_tracks.extend(pending);

    let total_new = new_tracks.len();
    if new_tracks.is_empty() {
        eprintln!("No new tracks to download.");
        report(SyncProgress {
            phase: "done".into(),
            ..Default::default()
        });
        return Ok(SyncResult::default());
    }
    eprintln!("Will download {total_new} new tracks");

    if dry_run {
        for track in &new_tracks {
            eprintln!(
                "[dry-run] would download: {} - {}",
                sanitize_component(&full_title_artist(track)),
                sanitize_component(&track.title.clone().unwrap_or_default())
            );
        }
        report(SyncProgress {
            phase: "done".into(),
            total: total_new,
            limit_reached,
            ..Default::default()
        });
        return Ok(SyncResult {
            total_new,
            limit_reached,
            ..Default::default()
        });
    }

    let mut next_id = highest_id + 1;
    let mut added = 0usize;
    let mut failed = 0usize;
    let mut completed = 0usize;
    for track in &new_tracks {
        let artist = sanitize_component(&full_title_artist(track));
        let title = sanitize_component(&track.title.clone().unwrap_or_default());
        report(SyncProgress {
            phase: "downloading".into(),
            total: total_new,
            completed,
            current_artist: artist.clone(),
            current_title: title.clone(),
            added,
            failed,
            limit_reached,
        });
        let infos = client
            .track_download_info(track.id)
            .await
            .unwrap_or_default();
        let best = choose_best_download_info(&infos);
        let mut temporary: Option<PathBuf> = None;
        if let Some(info) = best {
            // Without yt-dlp on PATH (the container has none) the YouTube Music
            // fallback cannot run at all: take the Yandex stream straight away.
            if is_320(info) || !yt_available() {
                temporary = download_yandex(&client, track, &target_dir, info).await;
            } else {
                eprintln!(
                    "Yandex bitrate for track {} is {} kbps ({}) - trying YouTube Music",
                    track.id,
                    info.bitrate(),
                    info.codec
                );
                temporary = download_yt(
                    &config.yt_search(),
                    track,
                    &target_dir,
                    config.min_score,
                    config.duration_tolerance,
                )
                .await;
                if temporary.is_none() {
                    temporary = download_yandex(&client, track, &target_dir, info).await;
                }
            }
        }
        let Some(tmp) = temporary else {
            eprintln!(
                "  no stream for track {} ({} - {})",
                track.id, artist, title
            );
            failed += 1;
            completed += 1;
            continue;
        };
        let spec = build_tag_spec(&client, track, next_id).await;
        match install_track(&tmp, spec, &target_dir, next_id, &artist, &title).await {
            Ok(()) => {
                added += 1;
                next_id += 1;
            }
            Err(err) => {
                eprintln!(
                    "  failed to install track {}: {}",
                    track.id,
                    english(err.as_ref())
                );
                let _ = std::fs::remove_file(&tmp);
                failed += 1;
            }
        }
        completed += 1;
        if config.delay > 0.0 {
            tokio::time::sleep(std::time::Duration::from_secs_f64(config.delay)).await;
        }
    }
    eprintln!("Done. Collection now contains {} items.", next_id - 1);
    report(SyncProgress {
        phase: "done".into(),
        total: total_new,
        completed,
        added,
        failed,
        limit_reached,
        ..Default::default()
    });
    Ok(SyncResult {
        total_new,
        added,
        failed,
        limit_reached,
    })
}
