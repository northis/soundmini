//! Metadata extraction from audio files (tags and audio properties).

use anyhow::Result;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::tag::{ItemKey, Tag};
use soundmini_platform::os_error::english;
use std::path::Path;

pub const LIBRARY_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "m4a", "mp4", "aac", "ogg", "opus", "wav", "aiff", "aif",
];

#[derive(Debug, Clone)]
pub struct LibraryMetadata {
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub year: Option<i64>,
    pub duration_s: Option<f64>,
    pub format: String,
    pub bitrate_kbps: Option<i64>,
    pub sample_rate_hz: Option<i64>,
    /// SHA-256 of the front cover; tracks of one album usually share it.
    pub cover_hash: Option<String>,
}

pub fn is_supported_audio(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .map(|e| LIBRARY_EXTENSIONS.contains(&e.as_str()))
        .unwrap_or(false)
}

pub fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("m4a") | Some("mp4") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("ogg") | Some("opus") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("aiff") | Some("aif") => "audio/aiff",
        _ => "application/octet-stream",
    }
}

pub fn natural_key(value: &str) -> Vec<Part> {
    // Split ASCII digits from the rest so 02 sorts before 10 regardless of case.
    let lower = value.to_lowercase();
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut is_digit = false;
    for ch in lower.chars() {
        let d = ch.is_ascii_digit();
        if !current.is_empty() && d != is_digit {
            parts.push(if is_digit {
                Part::Num(current.parse::<u64>().unwrap_or(u64::MAX))
            } else {
                Part::Str(std::mem::take(&mut current))
            });
            current.clear();
        }
        is_digit = d;
        current.push(ch);
    }
    if !current.is_empty() {
        parts.push(if is_digit {
            Part::Num(current.parse::<u64>().unwrap_or(u64::MAX))
        } else {
            Part::Str(current)
        });
    }
    parts
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Num(u64),
    Str(String),
}

pub fn etag_for_stat(size: i64, mtime_ns: i64) -> String {
    format!("{size:x}-{mtime_ns:x}")
}

pub fn track_number(filename: &str) -> Option<i64> {
    let bytes = filename.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 {
        return None;
    }
    let rest = &filename[i..];
    let rest = rest.trim_start_matches([' ', '\t']);
    if let Some(first) = rest.chars().next() {
        if matches!(first, '.' | '-' | '_' | ')') {
            return filename[..i].parse::<i64>().ok();
        }
    }
    None
}

pub fn parse_library_filename(filename: &str) -> (Option<i64>, String, String) {
    let stem = Path::new(filename)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let number = track_number(&stem);
    let rest = match number {
        Some(_) => {
            let idx = stem
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(stem.len());
            let after = stem[idx..].trim_start_matches([' ', '\t', '.', '-', '_', ')']);
            after.to_string()
        }
        None => stem.clone(),
    };
    if let Some((artist, title)) = rest.split_once(" - ") {
        return (number, artist.trim().to_string(), title.trim().to_string());
    }
    (number, String::new(), rest)
}

fn year_from_date(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i..i + 4].iter().all(|b| b.is_ascii_digit()) {
            let year: i64 = value[i..i + 4].parse().ok()?;
            if (1000..=9999).contains(&year) {
                return Some(year);
            }
        }
    }
    None
}

fn tag_text(tag: &Tag, keys: &[ItemKey]) -> Option<String> {
    for key in keys {
        if let Some(item) = tag.get(*key) {
            if let Some(text) = item.value().text() {
                if !text.trim().is_empty() {
                    return Some(text.to_string());
                }
            }
        }
    }
    None
}

fn format_name(file_type: lofty::file::FileType, path: &Path) -> String {
    match file_type {
        lofty::file::FileType::Mpeg => "MP3".to_string(),
        lofty::file::FileType::Flac => "FLAC".to_string(),
        lofty::file::FileType::Mp4 => "AAC".to_string(),
        lofty::file::FileType::Aac => "AAC".to_string(),
        lofty::file::FileType::Vorbis => "OGG".to_string(),
        lofty::file::FileType::Opus => "OPUS".to_string(),
        lofty::file::FileType::Wav => "WAV".to_string(),
        lofty::file::FileType::Aiff => "AIFF".to_string(),
        _ => path
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_else(|| "UNKNOWN".to_string()),
    }
}

pub fn read_library_metadata(path: &Path) -> LibraryMetadata {
    let (_, filename_artist, filename_title) = parse_library_filename(
        &path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
    );
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut title = String::new();
    let mut artists: Vec<String> = Vec::new();
    let mut album = None;
    let mut year = None;
    let mut duration_s = None;
    let mut bitrate_kbps = None;
    let mut sample_rate_hz = None;
    let mut format = path
        .extension()
        .map(|e| e.to_string_lossy().to_uppercase())
        .unwrap_or_else(|| "UNKNOWN".to_string());
    let mut cover_hash = None;

    let tagged = lofty::read_from_path(path)
        .inspect_err(|err| eprintln!("Cannot read tags of {}: {}", path.display(), english(err)));
    if let Ok(tagged) = tagged {
        let props = tagged.properties();
        let dur = props.duration();
        if dur.as_secs_f64() > 0.0 {
            duration_s = Some(dur.as_secs_f64());
        }
        if let Some(br) = props.audio_bitrate() {
            if br > 0 {
                bitrate_kbps = Some(br as i64);
            }
        }
        if let Some(sr) = props.sample_rate() {
            if sr > 0 {
                sample_rate_hz = Some(sr as i64);
            }
        }
        format = format_name(tagged.file_type(), path);
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag_text(tag, &[ItemKey::TrackTitle]) {
                title = t.trim().to_string();
            }
            for item in tag.get_strings(ItemKey::TrackArtist) {
                artists.push(item.to_string());
            }
            if artists.is_empty() {
                for item in tag.get_strings(ItemKey::AlbumArtist) {
                    artists.push(item.to_string());
                }
            }
            if let Some(a) = tag_text(tag, &[ItemKey::AlbumTitle]) {
                album = Some(a);
            }
            if let Some(d) = tag_text(tag, &[ItemKey::RecordingDate, ItemKey::Year]) {
                year = year_from_date(&d);
            }
        }
        cover_hash = front_cover(&tagged).map(|p| crate::covers::sha256_hex(p.data()));
    }

    if title.is_empty() {
        title = if !filename_title.is_empty() {
            filename_title
        } else {
            stem
        };
    }
    if artists.is_empty() && !filename_artist.is_empty() {
        artists.push(filename_artist);
    }

    LibraryMetadata {
        title,
        artists,
        album,
        year,
        duration_s,
        format,
        bitrate_kbps,
        sample_rate_hz,
        cover_hash,
    }
}

/// The front cover, else any picture. The main tag comes first, but a file may
/// keep the picture only in another tag.
fn front_cover(tagged: &TaggedFile) -> Option<&Picture> {
    let tags = tagged.primary_tag().into_iter().chain(tagged.tags());
    tags.flat_map(|tag| tag.pictures())
        .min_by_key(|p| p.pic_type() != PictureType::CoverFront)
}

/// Read the front cover picture bytes from an audio file.
pub fn read_cover(path: &Path) -> Result<Option<(Vec<u8>, Option<String>)>> {
    let tagged = lofty::read_from_path(path)?;
    let Some(pic) = front_cover(&tagged) else {
        return Ok(None);
    };
    let mime = pic.mime_type().map(|m| m.to_string());
    Ok(Some((pic.data().to_vec(), mime)))
}
