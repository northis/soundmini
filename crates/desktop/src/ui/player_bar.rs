//! The player bar at the bottom of the window.

use super::pointer::Drag;
use super::track_list::format_time;
use super::App;
use crate::covers::Kind;
use crate::i18n::t;
use crate::paint::Rect;
use crate::theme::Palette;
use crate::widgets;
use crate::widgets::{icon, Variant};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING,
};

pub(super) const PLAYER_H: f32 = 84.0;

impl App {
    pub(super) fn draw_player(&mut self, p: Palette, w: f32, top: f32) {
        let bar = Rect::new(0.0, top, w, top + PLAYER_H);
        self.paint.fill_rect(bar, p.panel);
        self.paint.line(0.0, top, w, top, p.border, 1.0);
        // Cover.
        let cover = Rect::new(16.0, top + 12.0, 16.0 + 60.0, top + 12.0 + 60.0);
        let track = self.current().unwrap_or_default();
        self.draw_cover(p, &track, Kind::Thumb, cover);
        if self.current().is_some() {
            let state = self.control_state("cover", true);
            if matches!(state, widgets::State::Hover | widgets::State::Pressed) {
                self.paint.stroke_round(cover, 7.0, p.accent, 1.0);
            }
            self.layout.buttons.insert("cover", cover);
        }
        let info_l = cover.r + 14.0;
        let (title, artist) = self
            .current()
            .map(|t| (t.title, t.artist))
            .unwrap_or_else(|| (t("player.nothing").to_string(), String::new()));
        self.paint.text(
            &title,
            Rect::new(info_l, top + 14.0, info_l + 240.0, top + 38.0),
            14.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &artist,
            Rect::new(info_l, top + 38.0, info_l + 240.0, top + 60.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        // Controls.
        let controls_center = w / 2.0;
        let cy = top + 30.0;
        let any = !self.catalog.is_empty();
        let toggle = |on: bool| {
            if on {
                Variant::GhostSelected
            } else {
                Variant::Ghost
            }
        };
        let play = if self.player.is_playing() {
            icon::PAUSE
        } else {
            icon::PLAY
        };
        let repeat = if self.config.repeat == "one" {
            icon::REPEAT_ONE
        } else {
            icon::REPEAT_ALL
        };
        let repeat_on = toggle(self.config.repeat != "off");
        let shuffle_on = toggle(self.config.shuffle);
        let controls = [
            ("shuffle", icon::SHUFFLE, shuffle_on, true),
            ("prev", icon::PREVIOUS, Variant::Ghost, any),
            ("play", play, Variant::AccentRound, any),
            ("next", icon::NEXT, Variant::Ghost, any),
            ("repeat", repeat, repeat_on, true),
        ];
        let mut cx = controls_center - 2.0 * 44.0;
        for (key, glyph, variant, enabled) in controls {
            let r = if key == "play" { 18.0 } else { 16.0 };
            let rect = Rect::new(cx - r, cy - r, cx + r, cy + r);
            self.draw_button(key, rect, glyph, (variant, 15.0), enabled, p);
            cx += 44.0;
        }
        // Seek bar.
        let duration = self.duration();
        let position = match self.pointer.drag {
            Some(Drag::Seek(ratio)) => ratio as f64 * duration,
            _ => self.position(),
        };
        let seek = Rect::new(
            controls_center - 180.0,
            top + 52.0,
            controls_center + 180.0,
            top + 70.0,
        );
        self.layout.seek = seek;
        self.paint.text_right(
            &format_time(position),
            Rect::new(seek.l - 52.0, seek.t, seek.l - 8.0, seek.b),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        self.paint.text(
            &format_time(duration),
            Rect::new(seek.r + 8.0, seek.t, seek.r + 52.0, seek.b),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let ratio = if duration > 0.0 {
            (position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let can_seek = self.player.track().is_some() && duration > 0.0;
        let state = self.control_state("seek", can_seek);
        widgets::slider(&self.paint, &p, seek, ratio, self.loaded_ratio(), state);
        if can_seek {
            self.layout.buttons.insert("seek", seek);
        }
        // Volume.
        let vol_r = w - 24.0;
        let mute = Rect::new(vol_r - 34.0, top + 25.0, vol_r, top + 59.0);
        let volume = Rect::new(mute.l - 110.0, top + 33.0, mute.l - 12.0, top + 51.0);
        self.layout.volume = volume;
        let level = if self.config.muted {
            0.0
        } else {
            self.config.volume
        };
        let state = self.control_state("volume", true);
        widgets::slider(&self.paint, &p, volume, level, 0.0, state);
        self.layout.buttons.insert("volume", volume);
        let speaker = if self.is_muted() {
            icon::MUTE
        } else {
            icon::VOLUME
        };
        self.draw_button("mute", mute, speaker, (Variant::Ghost, 15.0), true, p);
        let _ = &bar;
    }
}
