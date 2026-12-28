//! One frame of the window and the parts that all screens share.

use super::layout::is_field;
use super::player_bar::PLAYER_H;
use super::{App, Screen};
use crate::covers::CoverImage;
use crate::i18n::{t, tf};
use crate::paint::Rect;
use crate::theme::Palette;
use crate::widgets::Variant;
use crate::{theme, widgets, win};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING,
};

thread_local! {
    /// The PWA icon, decoded once and reused by every brand mark.
    static BRAND_ICON: std::cell::RefCell<Option<CoverImage>> = const { std::cell::RefCell::new(None) };
}

/// The 512 px PWA icon compiled into the exe (same art as the window icon).
static BRAND_PNG: &[u8] = include_bytes!("../../../../static/icons/icon-512.png");

pub(super) fn brand_icon() -> Option<CoverImage> {
    BRAND_ICON.with(|icon| {
        let cached = icon.borrow().clone();
        if cached.is_some() {
            return cached;
        }
        let decoded = image::load_from_memory(BRAND_PNG).ok()?.to_rgba8();
        let (w, h) = (decoded.width(), decoded.height());
        let image = (w, h, decoded.into_raw());
        *icon.borrow_mut() = Some(image.clone());
        Some(image)
    })
}

impl App {
    fn palette(&self) -> Palette {
        if theme::is_dark(&self.config.theme) {
            theme::dark()
        } else {
            theme::light()
        }
    }

    pub(super) fn paint_frame(&mut self) {
        let (w, h) = win::client_size(self.hwnd);
        let scale = self.scale;
        if !self.paint.ensure_target(self.hwnd, w, h, 96.0 * scale) {
            return;
        }
        let p = self.palette();
        self.paint.begin(w as f32 / scale, h as f32 / scale, p.bg);
        let size = (w as f32 / scale, h as f32 / scale);
        match self.screen {
            Screen::Install => self.draw_install(p, size),
            Screen::Login => self.draw_login(p, size),
            Screen::Library => self.draw_library(p, size),
        }
        self.draw_focus_ring(p);
        self.draw_tooltip(p, size);
        self.paint.end();
    }

    pub(super) fn invalidate(&mut self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
        }
    }

    /// State of one named control for the current hover/pressed flags. While a
    /// control is held, only that one reacts to the pointer.
    pub(super) fn control_state(&self, id: &'static str, enabled: bool) -> widgets::State {
        let held = self.pointer.held();
        let over = self.pointer.over() == Some(id);
        widgets::State::from_flags(
            over && held.is_none(),
            held == Some(id) && (over || matches!(id, "seek" | "volume" | "scrollbar")),
            enabled,
        )
    }

    /// Draw a button and, when it is enabled, make it a control.
    pub(super) fn draw_button(
        &mut self,
        id: &'static str,
        rect: Rect,
        label: &str,
        style: (Variant, f32),
        enabled: bool,
        p: Palette,
    ) {
        let state = self.control_state(id, enabled);
        widgets::button(&self.paint, &p, rect, label, style.0, state, style.1);
        if enabled {
            self.layout.buttons.insert(id, rect);
        }
    }

    /// Draw a text link from *left* and return its right edge.
    pub(super) fn draw_link(
        &mut self,
        id: &'static str,
        text: &str,
        (left, top, bottom): (f32, f32, f32),
        p: Palette,
    ) -> f32 {
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let right = left + self.paint.measure_text(text, 11.5, weight).ceil() + 1.0;
        let rect = Rect::new(left, top, right, bottom);
        let enabled = self.link_url(id).is_some();
        let state = self.control_state(id, enabled);
        let over = matches!(state, widgets::State::Hover | widgets::State::Pressed);
        let color = if over { p.accent } else { p.muted };
        let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
        self.paint.text(text, rect, 11.5, weight, color, leading);
        if enabled {
            let y = (top + bottom) / 2.0 + 8.0;
            let line = if over { color } else { p.border };
            self.paint.line(left, y, right - 1.0, y, line, 1.0);
            self.layout.buttons.insert(id, rect);
        }
        right
    }

    /// The ring around the control that takes the keyboard. A text field shows
    /// the focus with its border and caret instead.
    fn draw_focus_ring(&self, p: Palette) {
        let Some(id) = self.focus.filter(|id| !is_field(id)) else {
            return;
        };
        let Some(rect) = self.layout.buttons.get(id) else {
            return;
        };
        if !self.focus_visible || !win::has_focus(self.hwnd) {
            return;
        }
        if id == "tracks" {
            let row = self.layout.rows.iter();
            let row = row
                .clone()
                .find(|(id, _)| Some(*id) == self.catalog.selected);
            let ring = row.map_or(rect, |(_, row)| *row).inset(2.0, 2.0);
            self.paint.push_clip(rect);
            self.paint.stroke_round(ring, 6.0, p.accent, 2.0);
            self.paint.pop_clip();
            return;
        }
        let radius = if id == "play" { rect.h() / 2.0 } else { 8.0 };
        self.paint
            .stroke_round(rect.inset(-3.0, -3.0), radius + 3.0, p.accent, 2.0);
    }

    /// What an icon button does, for the tooltip.
    fn tooltip(&self, id: &str) -> Option<String> {
        let text = match id {
            "refresh" => t("tooltip.refresh"),
            "sync" => t("tooltip.sync"),
            "sync_hide" => t("tooltip.hide"),
            "version" | "app_version" | "server_version" => t("tooltip.release"),
            "app_commit" | "server_commit" => t("tooltip.commit"),
            "update" => {
                let release = self.updater.available()?;
                return Some(tf("tooltip.update", &[("version", &release.version)]));
            }
            "sort_number" => t("tooltip.sort_number"),
            "sort_dir" if self.config.sort_dir == "asc" => t("tooltip.ascending"),
            "sort_dir" => t("tooltip.descending"),
            "theme" if theme::is_dark(&self.config.theme) => t("tooltip.theme_light"),
            "theme" => t("tooltip.theme_dark"),
            "settings" => t("tooltip.settings"),
            "settings_close" => t("tooltip.close"),
            "prev" => t("tooltip.previous"),
            "play" if self.player.is_playing() => t("tooltip.pause"),
            "play" => t("tooltip.play"),
            "next" => t("tooltip.next"),
            "repeat" => match self.config.repeat.as_str() {
                "all" => t("tooltip.repeat_all"),
                "one" => t("tooltip.repeat_one"),
                _ => t("tooltip.repeat_off"),
            },
            "shuffle" if self.config.shuffle => t("tooltip.shuffle_on"),
            "shuffle" => t("tooltip.shuffle_off"),
            "mute" if self.is_muted() => t("tooltip.unmute"),
            "mute" => t("tooltip.mute"),
            _ => return None,
        };
        Some(text.to_string())
    }

    fn draw_tooltip(&self, p: Palette, size: (f32, f32)) {
        if self.pointer.held().is_some() || self.pointer.rests_ms() < 600 {
            return;
        }
        let Some((rect, text)) = self
            .pointer
            .over()
            .and_then(|id| Some((self.layout.buttons.get(id)?, self.tooltip(id)?)))
        else {
            return;
        };
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let w = self.paint.measure_text(&text, 12.0, weight) + 20.0;
        let l = ((rect.l + rect.r - w) / 2.0).clamp(8.0, (size.0 - w - 8.0).max(8.0));
        // Under the control, or above it near the bottom of the window.
        let t = if rect.b + 40.0 < size.1 {
            rect.b + 8.0
        } else {
            rect.t - 36.0
        };
        let tip = Rect::new(l, t, l + w, t + 28.0);
        self.paint.fill_round(tip, 6.0, p.panel);
        self.paint.stroke_round(tip, 6.0, p.border, 1.0);
        self.paint.text_center(&text, tip, 12.0, weight, p.text);
    }

    pub(super) fn toast(&mut self, text: String) {
        self.toasts.push((text, std::time::Instant::now()));
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub(super) fn draw_toasts(&mut self, p: Palette, w: f32, h: f32) {
        self.toasts.retain(|(_, at)| at.elapsed().as_secs() < 4);
        let mut y = h - PLAYER_H - 12.0;
        for (text, _) in self.toasts.iter().rev() {
            let weight = DWRITE_FONT_WEIGHT_NORMAL;
            // One line when it fits, else wrapped.
            let text_w = self.paint.measure_text(text, 12.5, weight).ceil() + 1.0;
            let text_w = text_w.clamp(180.0, 380.0);
            let text_h = self.paint.wrapped_height(text, text_w, 12.5).ceil();
            let rect = Rect::new(w - 16.0 - text_w - 24.0, y - text_h - 20.0, w - 16.0, y);
            self.paint.fill_round(rect, 8.0, p.panel);
            self.paint.stroke_round(rect, 8.0, p.border, 1.0);
            self.paint
                .text_wrap(text, rect.inset(12.0, 10.0), 12.5, weight, p.text);
            y = rect.t - 8.0;
        }
    }

    pub(super) fn draw_clef(&mut self, rect: Rect, _p: Palette) {
        // The brand mark is the PWA icon embedded in the exe — the same art the
        // window icon and the .ico resource come from.
        const BRAND_KEY: u64 = 0;
        if let Some((w, h, rgba)) = brand_icon() {
            self.paint.draw_rgba(BRAND_KEY, rect, (w, h, &rgba), 1.0);
        }
    }
}
