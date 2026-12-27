//! Track covers: loaded and scaled on background threads, kept in memory for
//! the UI. Only thumbnails go to disk, the originals can be megabytes each.

use crate::api::Api;
use crate::config::Config;
use anyhow::Result;
use image::imageops::FilterType;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Decoded pixels (width, height, RGBA).
pub type CoverImage = (u32, u32, Vec<u8>);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// The list and the player bar.
    Thumb,
    /// The cover view.
    Full,
    /// The backdrop of the cover view: a few pixels, stretched when drawn.
    Blur,
}

const THUMB_PX: u32 = 128;
const FULL_PX: u32 = 1024;
const BLUR_PX: u32 = 12;
/// Parallel loads. The list asks for the visible rows again on every frame, so
/// the rest wait there and the rows scrolled past are never loaded.
const MAX_LOADS: usize = 4;
/// Images kept in memory: 64 KB each, except a few full covers.
const MAX_KEPT: usize = 400;

/// A cover ready to draw; *key* names its bitmap in `Paint`.
#[derive(Clone)]
pub struct Cover {
    pub key: u64,
    pub image: Rc<CoverImage>,
}

#[derive(Default)]
pub struct Covers {
    /// None: being loaded, or the load failed.
    items: HashMap<(String, Kind), Option<Cover>>,
    loads: usize,
    last_key: u64,
}

impl Covers {
    pub fn get(&self, url: &str, kind: Kind) -> Option<Cover> {
        self.items.get(&(url.to_string(), kind))?.clone()
    }

    /// Must the caller start a load? Counts it as started.
    pub fn begin(&mut self, url: &str, kind: Kind) -> bool {
        let key = (url.to_string(), kind);
        if self.loads >= MAX_LOADS || self.items.contains_key(&key) {
            return false;
        }
        self.items.insert(key, None);
        self.loads += 1;
        true
    }

    /// Store a finished load. Returns true when the older images were dropped
    /// to make room.
    pub fn finish(&mut self, url: String, kind: Kind, image: Option<CoverImage>) -> bool {
        self.loads = self.loads.saturating_sub(1);
        let full = self.items.len() > MAX_KEPT;
        if full {
            self.items.clear();
        }
        self.last_key += 1;
        let cover = image.map(|image| Cover {
            key: self.last_key,
            image: Rc::new(image),
        });
        self.items.insert((url, kind), cover);
        full
    }

    /// Let the failed loads run again.
    pub fn retry_failed(&mut self) {
        self.items.retain(|_, cover| cover.is_some());
    }
}

/// Load one cover. Runs on a background thread.
pub fn load(api: &Api, config: &Config, url: &str, kind: Kind) -> Result<CoverImage> {
    if kind == Kind::Full {
        let source = image::load_from_memory(&api.fetch_cover(config, url)?)?;
        let side = source.width().min(source.height()).clamp(1, FULL_PX);
        let image = source.resize_to_fill(side, side, FilterType::CatmullRom);
        return Ok(rounded(image.to_rgba8(), 0.02));
    }
    let file = thumb_file(&crate::paths::covers_dir()?, url);
    let thumb = match image::open(&file) {
        Ok(thumb) => thumb,
        Err(_) => {
            let source = image::load_from_memory(&api.fetch_cover(config, url)?)?;
            let thumb = source.resize_to_fill(THUMB_PX, THUMB_PX, FilterType::CatmullRom);
            let thumb = image::DynamicImage::ImageRgb8(thumb.to_rgb8());
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = thumb.save(&file);
            thumb
        }
    };
    Ok(match kind {
        Kind::Blur => {
            let blur = thumb.resize_exact(BLUR_PX, BLUR_PX, FilterType::Triangle);
            (BLUR_PX, BLUR_PX, blur.to_rgba8().into_raw())
        }
        _ => rounded(thumb.to_rgba8(), 0.12),
    })
}

/// The URL names the track and the version of its cover.
fn thumb_file(dir: &Path, url: &str) -> PathBuf {
    let name: String = url
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    dir.join(format!("{}.jpg", name.trim_matches('_')))
}

/// Cut the corners with a radius of *ratio* of the side.
fn rounded(mut image: image::RgbaImage, ratio: f32) -> CoverImage {
    let (w, h) = image.dimensions();
    let radius = w.min(h) as f32 * ratio;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        // Distance from the pixel centre into the corner square on each axis.
        let into = |at: u32, side: u32| {
            let at = at as f32 + 0.5;
            (radius - at.min(side as f32 - at)).max(0.0)
        };
        let outside = into(x, w).hypot(into(y, h)) - radius;
        pixel[3] = (pixel[3] as f32 * (0.5 - outside).clamp(0.0, 1.0)) as u8;
    }
    (w, h, image.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_loads_once_and_a_failed_one_can_be_retried() {
        let mut covers = Covers::default();
        assert!(covers.begin("/a", Kind::Thumb));
        assert!(!covers.begin("/a", Kind::Thumb));
        assert!(covers.begin("/a", Kind::Full));
        covers.finish("/a".into(), Kind::Thumb, None);
        covers.finish("/a".into(), Kind::Full, Some((1, 1, vec![0; 4])));
        assert!(!covers.begin("/a", Kind::Thumb));
        covers.retry_failed();
        assert!(covers.begin("/a", Kind::Thumb));
        assert!(covers.get("/a", Kind::Full).is_some());
    }

    #[test]
    fn loads_are_limited() {
        let mut covers = Covers::default();
        let started = (0..10).filter(|i| covers.begin(&format!("/{i}"), Kind::Thumb));
        assert_eq!(started.count(), MAX_LOADS);
        covers.finish("/0".into(), Kind::Thumb, None);
        assert!(covers.begin("/9", Kind::Thumb));
    }

    #[test]
    fn corners_are_cut_and_the_middle_stays() {
        let image = image::RgbaImage::from_pixel(40, 40, image::Rgba([9, 9, 9, 255]));
        let (w, _, rgba) = rounded(image, 0.25);
        let alpha = |x: u32, y: u32| rgba[((y * w + x) * 4 + 3) as usize];
        assert_eq!((alpha(0, 0), alpha(39, 39)), (0, 0));
        assert_eq!((alpha(20, 0), alpha(20, 20)), (255, 255));
    }

    #[test]
    fn another_cover_version_gets_another_file() {
        let file = |v: &str| {
            let url = format!("/api/playlists/1/tracks/7/cover?v={v}");
            thumb_file(Path::new("c"), &url)
        };
        assert_ne!(file("1-abc"), file("1-abd"));
        assert_eq!(
            file("1-abc"),
            Path::new("c").join("api_playlists_1_tracks_7_cover_v_1_abc.jpg")
        );
    }
}
