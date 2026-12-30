//! Tag writing and reading for the host utility.

use crate::metadata::read_library_metadata;
use crate::sync::{sanitize_component, TagSpec};
use anyhow::Result;
use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::file::{TaggedFile, TaggedFileExt};
use lofty::id3::v2::{Frame, Id3v2Tag, UrlLinkFrame};
use lofty::picture::{Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};
use std::path::Path;

/// `push`, unlike `insert_text`, keeps the artists added before.
fn set_artists(tag: &mut Tag, artists: &[String]) {
    tag.remove_key(ItemKey::TrackArtist);
    for artist in artists {
        tag.push(TagItem::new(
            ItemKey::TrackArtist,
            ItemValue::Text(artist.clone()),
        ));
    }
}

/// ID3v2 has a field only for lyrics without time codes.
fn lyrics_key(tag: &Tag) -> ItemKey {
    match tag.tag_type() {
        TagType::Id3v2 => ItemKey::UnsyncLyrics,
        _ => ItemKey::Lyrics,
    }
}

/// An ID3v2 tag is saved as `Id3v2Tag`: lofty writes a generic `Tag` with one
/// `TPE1` frame per artist, and readers keep only the last of them.
fn save(tagged: &TaggedFile, path: &Path) -> Result<()> {
    match tagged.primary_tag() {
        Some(tag) if tag.tag_type() == TagType::Id3v2 => {
            Id3v2Tag::from(tag.clone()).save_to_path(path, WriteOptions::default())?
        }
        _ => tagged.save_to_path(path, WriteOptions::default())?,
    }
    Ok(())
}

pub fn apply_sync_tags(path: &Path, spec: &TagSpec) -> Result<()> {
    let mut tagged = lofty::read_from_path(path)?;
    let tag_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    // The URL frame WOAF is written as a raw ID3v2 UrlLinkFrame for MP3; for the
    // other formats lofty maps ItemKey::AudioFileUrl to a Vorbis/MP4 key.
    let is_mp3 = tagged.file_type() == FileType::Mpeg;
    if let Some(tag) = tagged.primary_tag_mut() {
        tag.set_title(spec.title.clone());
        set_artists(tag, &spec.artists);
        if !spec.album.is_empty() {
            tag.set_album(spec.album.clone());
        }
        if !spec.album_artists.is_empty() {
            tag.insert_text(ItemKey::AlbumArtist, spec.album_artists.join(", "));
        }
        if let Some(date) = &spec.date {
            // RecordingDate maps to TDRC (ID3v2) / DATE (Vorbis, MP4); Year has no
            // ID3v2 mapping and would be dropped on write, losing the year.
            tag.insert_text(ItemKey::RecordingDate, date.clone());
        }
        if let Some(number) = spec.track_number {
            tag.set_track(number as u32);
        }
        if !is_mp3 {
            tag.insert_text(ItemKey::AudioFileUrl, spec.url.clone());
        }
        if let Some(lyrics) = &spec.lyrics {
            tag.insert_text(lyrics_key(tag), lyrics.clone());
        }
        if let Some((bytes, mime)) = &spec.cover {
            let mime_type = if mime.contains("png") {
                lofty::picture::MimeType::Png
            } else {
                lofty::picture::MimeType::Jpeg
            };
            let picture = Picture::unchecked(bytes.clone())
                .pic_type(PictureType::CoverFront)
                .mime_type(mime_type)
                .build();
            tag.push_picture(picture);
        }
    }
    if is_mp3 && !spec.url.is_empty() {
        let id3tag: Id3v2Tag = tagged
            .primary_tag()
            .cloned()
            .map(Id3v2Tag::from)
            .unwrap_or_default();
        let mut id3tag = id3tag;
        let frame = Frame::Url(UrlLinkFrame::new(
            lofty::id3::v2::FrameId::Valid(std::borrow::Cow::Borrowed("WOAF")),
            spec.url.clone(),
        ));
        id3tag.insert(frame);
        let new_tag: Tag = id3tag.into();
        tagged.remove(TagType::Id3v2);
        tagged.insert_tag(new_tag);
    }
    save(&tagged, path)?;
    Ok(())
}

/// Fill only missing tags, cover and lyrics in an existing file. Returns true when anything changed.
pub fn update_missing_tags(path: &Path, spec: &TagSpec) -> Result<bool> {
    let mut tagged = lofty::read_from_path(path)?;
    let tag_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let is_mp3 = tagged.file_type() == FileType::Mpeg;
    let mut changed = false;
    if let Some(tag) = tagged.primary_tag_mut() {
        if tag.title().map(|t| t.trim().is_empty()).unwrap_or(true) && !spec.title.is_empty() {
            tag.set_title(spec.title.clone());
            changed = true;
        }
        if tag
            .get_strings(ItemKey::TrackArtist)
            .all(|a| a.trim().is_empty())
            && !spec.artists.is_empty()
        {
            set_artists(tag, &spec.artists);
            changed = true;
        }
        if tag.album().map(|a| a.trim().is_empty()).unwrap_or(true) && !spec.album.is_empty() {
            tag.set_album(spec.album.clone());
            changed = true;
        }
        if tag
            .get_strings(ItemKey::AlbumArtist)
            .all(|a| a.trim().is_empty())
            && !spec.album_artists.is_empty()
        {
            tag.insert_text(ItemKey::AlbumArtist, spec.album_artists.join(", "));
            changed = true;
        }
        if tag
            .get_strings(ItemKey::RecordingDate)
            .chain(tag.get_strings(ItemKey::Year))
            .all(|a| a.trim().is_empty())
        {
            if let Some(date) = &spec.date {
                tag.insert_text(ItemKey::RecordingDate, date.clone());
                changed = true;
            }
        }
        if !is_mp3
            && tag
                .get_strings(ItemKey::AudioFileUrl)
                .all(|a| a.trim().is_empty())
            && !spec.url.is_empty()
        {
            tag.insert_text(ItemKey::AudioFileUrl, spec.url.clone());
            changed = true;
        }
        if tag
            .get_strings(lyrics_key(tag))
            .all(|a| a.trim().is_empty())
        {
            if let Some(lyrics) = &spec.lyrics {
                tag.insert_text(lyrics_key(tag), lyrics.clone());
                changed = true;
            }
        }
        if tag
            .pictures()
            .iter()
            .all(|p| p.pic_type() != PictureType::CoverFront)
        {
            if let Some((bytes, mime)) = &spec.cover {
                let mime_type = if mime.contains("png") {
                    lofty::picture::MimeType::Png
                } else {
                    lofty::picture::MimeType::Jpeg
                };
                tag.push_picture(
                    Picture::unchecked(bytes.clone())
                        .pic_type(PictureType::CoverFront)
                        .mime_type(mime_type)
                        .build(),
                );
                changed = true;
            }
        }
    }
    if is_mp3 && !spec.url.is_empty() {
        let has_woaf = tagged
            .primary_tag()
            .map(|t| {
                t.get_strings(ItemKey::AudioFileUrl)
                    .any(|s| !s.trim().is_empty())
            })
            .unwrap_or(false);
        if !has_woaf {
            let id3tag: Id3v2Tag = tagged
                .primary_tag()
                .cloned()
                .map(Id3v2Tag::from)
                .unwrap_or_default();
            let mut id3tag = id3tag;
            let frame = Frame::Url(UrlLinkFrame::new(
                lofty::id3::v2::FrameId::Valid(std::borrow::Cow::Borrowed("WOAF")),
                spec.url.clone(),
            ));
            id3tag.insert(frame);
            tagged.remove(TagType::Id3v2);
            tagged.insert_tag(id3tag.into());
            changed = true;
        }
    }
    if changed {
        save(&tagged, path)?;
    }
    Ok(changed)
}

/// Build the canonical archive filename: `NNNN. Artist - Title.ext`.
pub fn build_archive_filename(file_id: i64, artist: &str, title: &str, extension: &str) -> String {
    let ext = extension.trim_start_matches('.').to_lowercase();
    format!(
        "{file_id:04}. {} - {}.{ext}",
        sanitize_component(artist),
        sanitize_component(title)
    )
}

/// Describe one archive file for reports.
pub fn sticky_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub fn describe_file(path: &Path) -> Result<String> {
    let meta = read_library_metadata(path);
    Ok(format!(
        "{} - {} ({} kbps)",
        meta.artists.join(", "),
        meta.title,
        meta.bitrate_kbps.unwrap_or(0)
    ))
}

pub fn tag_with_number(path: &Path, number: u32) -> Result<()> {
    let mut tagged = lofty::read_from_path(path)?;
    let tag_type = tagged.primary_tag_type();
    if let Some(tag) = tagged.primary_tag_mut() {
        tag.set_track(number);
    } else {
        let mut tag = Tag::new(tag_type);
        tag.set_track(number);
        tagged.insert_tag(tag);
    }
    save(&tagged, path)?;
    Ok(())
}
