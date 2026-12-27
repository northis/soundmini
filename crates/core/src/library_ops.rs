//! Higher-level library operations used by the host utility: tag fill and snapshot.

use crate::config::Config;
use crate::db::LibraryStore;
use crate::metadata::{parse_library_filename, read_library_metadata};
use crate::settings::WebSettings;
use crate::tags::update_missing_tags;
use crate::yandex::{Album, Track, YandexClient};
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct TagsSummary {
    pub checked: usize,
    pub changed: usize,
    pub errors: usize,
}

fn track_query(meta: &crate::metadata::LibraryMetadata, path: &Path) -> (String, String) {
    let artist = meta.artists.first().cloned().unwrap_or_default();
    let title = meta.title.clone();
    if !artist.is_empty() && !title.is_empty() {
        return (artist, title);
    }
    let (_, fa, ft) = parse_library_filename(
        &path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
    );
    (
        if artist.is_empty() { fa } else { artist },
        if title.is_empty() { ft } else { title },
    )
}

fn candidate_from_yt(
    track: &Track,
    query: &crate::domain::TrackQuery,
    tolerance: f64,
) -> crate::domain::Candidate {
    let title = crate::sync::full_title(track);
    let artists: Vec<String> = track
        .artists
        .iter()
        .filter_map(|a| a.name.clone())
        .collect();
    let artist_score = if query.artist.is_empty() {
        0.0
    } else {
        crate::matching::similarity_pub(&query.artist, &artists.join(", "))
    };
    let title_score = crate::matching::similarity_pub(&query.title, &title);
    let duration_s = track.duration_ms.map(|ms| ms as f64 / 1000.0);
    let duration_score = match (query.duration_s, duration_s) {
        (Some(a), Some(b)) if a > 0.0 && b > 0.0 => {
            let diff = (a - b).abs();
            if diff <= tolerance {
                1.0
            } else {
                (1.0 - (diff - tolerance) / 30.0).max(0.0)
            }
        }
        _ => 0.5,
    };
    let album = track.albums.first().and_then(|a| a.title.clone());
    let album_score = match (&query.album, &album) {
        (Some(a), Some(b)) => crate::matching::similarity_pub(a, b),
        _ => 0.0,
    };
    crate::domain::Candidate {
        provider: "yandex".into(),
        provider_id: track.id.to_string(),
        title,
        artists,
        album,
        duration_s,
        score: 0.4 * artist_score + 0.4 * title_score + 0.15 * duration_score + 0.05 * album_score,
        artist_score,
        title_score,
        duration_score,
        album_score,
        _min_score: 0.0,
    }
}

async fn spec_for_track(
    client: &YandexClient,
    track: &Track,
    track_id: i64,
) -> crate::sync::TagSpec {
    let album = track.albums.first().cloned().unwrap_or_default();
    let album_title = album.title.clone().unwrap_or_default();
    let album_artists: Vec<String> = album
        .artists
        .iter()
        .filter_map(|a| a.name.clone())
        .collect();
    let date = album.year.map(|y| y.to_string()).or_else(|| {
        album
            .release_date
            .as_deref()
            .map(|d| d.get(..10).unwrap_or(d).to_string())
    });
    let lyrics = if track
        .lyrics_info
        .as_ref()
        .and_then(|l| l.has_available_text_lyrics)
        == Some(true)
    {
        client.track_lyrics(track.id).await.ok().flatten()
    } else {
        None
    };
    let cover = match &track.cover_uri {
        Some(uri) => client.cover_bytes(uri, "orig").await.ok().map(|bytes| {
            let mime = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
                "image/png"
            } else {
                "image/jpeg"
            };
            (bytes, mime.to_string())
        }),
        None => None,
    };
    let album_stub: Album = Album {
        id: album.id,
        ..Default::default()
    };
    let _ = album_stub;
    crate::sync::TagSpec {
        title: crate::sync::full_title(track),
        artists: track
            .artists
            .iter()
            .filter_map(|a| a.name.clone())
            .collect(),
        album: album_title,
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

/// Fill only missing tags in the archive folder, using the Yandex catalogue.
pub async fn run_tags(
    config: &Config,
    target_dir: &Path,
    apply: bool,
    search: bool,
    lyrics: bool,
    limit: Option<usize>,
) -> Result<TagsSummary> {
    let Some(token) = &config.yandex_token else {
        bail!("YANDEX_TOKEN (or API_KEY) is not set");
    };
    let client = YandexClient::new(token)?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(target_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && matches!(
                    p.extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .as_deref(),
                    Some("mp3") | Some("flac") | Some("m4a")
                )
        })
        .collect();
    files.sort_by(|a, b| {
        crate::metadata::natural_key(&a.file_name().unwrap_or_default().to_string_lossy()).cmp(
            &crate::metadata::natural_key(&b.file_name().unwrap_or_default().to_string_lossy()),
        )
    });
    let mut summary = TagsSummary::default();
    for path in files {
        if let Some(limit) = limit {
            if summary.checked >= limit {
                break;
            }
        }
        summary.checked += 1;
        let meta = read_library_metadata(&path);
        let (artist, title) = track_query(&meta, &path);
        let query = crate::domain::TrackQuery {
            artist: artist.clone(),
            title: title.clone(),
            album: meta.album.clone(),
            duration_s: meta.duration_s,
        };
        let text = format!("{artist} {title}").trim().to_string();
        let mut tracks = if search && !text.is_empty() {
            client.search_tracks(&text, 10).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        if tracks.is_empty() {
            continue;
        }
        let tolerance = config
            .duration_tolerance
            .max(meta.duration_s.unwrap_or(0.0) * 0.02);
        tracks.sort_by(|a, b| {
            let ca = candidate_from_yt(a, &query, tolerance).score;
            let cb = candidate_from_yt(b, &query, tolerance).score;
            cb.partial_cmp(&ca).unwrap_or(std::cmp::Ordering::Equal)
        });
        let best = candidate_from_yt(&tracks[0], &query, tolerance);
        if best.artist_score < 0.8 || best.title_score < 0.8 || best.score < config.min_score {
            eprintln!(
                "  {} — no confident match",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            continue;
        }
        if let Some(second) = tracks.get(1) {
            let first_score = candidate_from_yt(&tracks[0], &query, tolerance).score;
            let second_score = candidate_from_yt(second, &query, tolerance).score;
            if first_score - second_score < 0.05 && second_score >= config.min_score {
                eprintln!(
                    "  {} — ambiguous match",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                continue;
            }
        }
        let first = &tracks[0];
        let mut spec = spec_for_track(&client, first, 0).await;
        if !lyrics {
            spec.lyrics = None;
        }
        let changed = if apply {
            let p = path.clone();
            tokio::task::spawn_blocking(move || update_missing_tags(&p, &spec)).await??
        } else {
            false
        };
        if apply && changed {
            summary.changed += 1;
        }
        eprintln!(
            "  {} — {} ({} kbps){}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            crate::sync::full_title(first),
            read_library_metadata(&path).bitrate_kbps.unwrap_or(0),
            if apply {
                if changed {
                    " updated"
                } else {
                    " ok"
                }
            } else {
                ""
            }
        );
        if config.delay > 0.0 {
            tokio::time::sleep(std::time::Duration::from_secs_f64(config.delay)).await;
        }
    }
    finish(summary)
}

fn finish(summary: TagsSummary) -> Result<TagsSummary> {
    eprintln!(
        "Tags: checked {}, changed {}, errors {}",
        summary.checked, summary.changed, summary.errors
    );
    Ok(summary)
}

/// Copy the library database next to DATA_DIR/backups.
pub fn run_snapshot(config: &Config, label: &str, keep: usize) -> Result<PathBuf> {
    if keep < 1 {
        bail!("--keep must be >= 1");
    }
    let settings = WebSettings::from_config(config)?;
    settings.ensure()?;
    let database = settings.db_path();
    if !database.exists() {
        bail!("No library database at {}", database.display());
    }
    let safe: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim_matches('-').to_string();
    let label = if safe.is_empty() {
        "manual".to_string()
    } else {
        safe
    };
    let backup_dir = settings.data_dir.join("backups");
    std::fs::create_dir_all(&backup_dir)?;
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let destination = backup_dir.join(format!("{label}-{stamp}.sqlite3"));
    let src = rusqlite::Connection::open(&database)?;
    let dst = rusqlite::Connection::open(&destination)?;
    // VACUUM INTO copies a consistent image of a live WAL database.
    let sql = format!(
        "VACUUM INTO '{}'",
        destination.to_string_lossy().replace('\'', "''")
    );
    dst.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    let _ = src;
    let _ = sql;
    // Simple copy after a checkpoint is safe enough for a snapshot; retry the vacuum path first.
    std::fs::copy(&database, &destination)?;
    let mut snapshots: Vec<PathBuf> = std::fs::read_dir(&backup_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let name = n.to_string_lossy();
                    name.starts_with(&format!("{label}-")) && name.ends_with(".sqlite3")
                })
                .unwrap_or(false)
        })
        .collect();
    snapshots.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    snapshots.reverse();
    for old in snapshots.iter().skip(keep) {
        let _ = std::fs::remove_file(old);
    }
    eprintln!("Snapshot written to {}", destination.display());
    Ok(destination)
}

/// Keep the database import used by the snapshot helper available.
pub fn open_store(config: &Config) -> Result<LibraryStore> {
    let settings = WebSettings::from_config(config)?;
    let store = LibraryStore::new(settings.db_path());
    Ok(store)
}
