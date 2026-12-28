//! Track covers and the large view of the current one.

use super::jobs::{send_job, Job};
use super::App;
use crate::api::Track;
use crate::covers::{Cover, Kind};
use crate::paint::{Color, Rect};
use crate::theme::Palette;
use crate::widgets::icon;
use crate::{covers, win};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
};

impl App {
    /// The cover of the current track over the list, as in the PWA.
    pub(super) fn draw_preview(&mut self, p: Palette, track: &Track, window_h: f32) {
        // Modal for the list: its rows and scroll bar do not react.
        let controls = &mut self.layout.buttons.0;
        controls.retain(|(id, _)| !matches!(*id, "tracks" | "scrollbar"));
        let list = self.layout.list;
        let center = (list.l + list.r) / 2.0;
        self.paint.push_clip(list);
        self.paint.fill_rect(list, Color::hex(0x040509).alpha(0.94));
        if let Some(blur) = self.cover(track, Kind::Blur) {
            let half = list.w().max(list.h()) / 2.0 + 40.0;
            let mid = (list.t + list.b) / 2.0;
            let rect = Rect::new(center - half, mid - half, center + half, mid + half);
            self.draw_cover_image(&blur, rect, 0.22);
        }
        let side = (window_h * 0.58).min(420.0).min(list.h() - 100.0).max(40.0);
        let top = list.t + (list.h() - side - 60.0) / 2.0;
        let art = Rect::new(center - side / 2.0, top, center + side / 2.0, top + side);
        self.draw_cover(p, track, Kind::Full, art);
        // The scrim is dark in both themes, so the text is always light.
        let text = Color::hex(0xf4f4f5);
        let half = ((list.w() - 40.0) / 2.0).min(280.0);
        let line = |t: f32, h: f32| Rect::new(center - half, t, center + half, t + h);
        let title = line(art.b + 10.0, 28.0);
        let bold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        self.paint
            .text_center(&track.title, title, 18.0, bold, text);
        let artist = match track.year {
            Some(year) => format!("{} · {year}", track.artist),
            None => track.artist.clone(),
        };
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let muted = text.alpha(0.72);
        let artist_rect = line(title.b, 22.0);
        self.paint
            .text_center(&artist, artist_rect, 12.5, weight, muted);
        self.paint.pop_clip();
        self.layout.preview = Rect::new(art.l, art.t, art.r, artist_rect.b);
        self.layout.buttons.insert("preview", list);
    }

    /// The cover of a track if it is loaded, else start to load it.
    fn cover(&mut self, track: &Track, kind: Kind) -> Option<Cover> {
        let url = track.cover_url.as_deref()?;
        let cover = self.covers.get(url, kind);
        if cover.is_none() && self.covers.begin(url, kind) {
            let (api, config, url) = (self.api.clone(), self.config.clone(), url.to_string());
            let hwnd: isize = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                let image = covers::load(&api, &config, &url, kind).ok();
                send_job(hwnd, Job::Cover(url, kind, image));
                win::wake(hwnd, win::WM_SMP_DATA);
            });
        }
        cover
    }

    fn draw_cover_image(&self, cover: &Cover, rect: Rect, opacity: f32) {
        let (w, h, rgba) = &*cover.image;
        self.paint
            .draw_rgba(cover.key, rect, (*w, *h, rgba), opacity);
    }

    /// Draw the cover, or a note when there is none.
    pub(super) fn draw_cover(&mut self, p: Palette, track: &Track, kind: Kind, rect: Rect) {
        // The thumbnail stands in until the full cover comes.
        let cover = self.cover(track, kind);
        let cover = cover.or_else(|| self.cover(track, Kind::Thumb));
        if let Some(cover) = cover {
            self.draw_cover_image(&cover, rect, 1.0);
            return;
        }
        self.paint.fill_round(rect, 4.0, p.border_soft);
        let color = p.muted.with_alpha(0.6);
        self.paint.icon(icon::NOTE, rect, rect.w() * 0.42, color);
    }
}
