//! Mouse input.

use super::actions::DeferredAction;
use super::field::FIELD_FONT;
use super::layout::is_field;
use super::playlist_menu::MENU_ROW_H;
use super::track_list::ROW_H;
use super::{App, Screen};
use crate::paint::Rect;
use windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL;

impl App {
    fn slider_ratio(rect: Rect, x: f32) -> f32 {
        ((x - rect.l) / rect.w().max(1.0)).clamp(0.0, 1.0)
    }

    fn row_at(&self, x: f32, y: f32) -> Option<i64> {
        let hit = self.layout.rows.iter().find(|(_, r)| r.contains(x, y));
        hit.map(|(id, _)| *id)
    }

    pub(super) fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.mouse = (x / self.scale, y / self.scale);
        let (mx, my) = self.mouse;
        if self.seek_drag.is_some() {
            self.seek_drag = Some(Self::slider_ratio(self.layout.seek, mx));
        }
        if self.volume_drag {
            self.set_volume(Self::slider_ratio(self.layout.volume, mx));
        }
        if let Some(grab) = self.scroll_drag {
            self.drag_scrollbar(my - grab);
        }
        // Dragging inside a text field extends the selection.
        if self.text_select_drag {
            let left = self.layout.field_text.l;
            if let Some((text, cursor, paint)) = self.focused_field() {
                let rel_x = mx - left + cursor.scroll_x;
                cursor.drag_to(paint, text, FIELD_FONT, DWRITE_FONT_WEIGHT_NORMAL, rel_x);
            }
            self.show_caret();
        }
        self.point_playlist_menu();
        let over = self.layout.buttons.at(mx, my);
        if over != self.hover_control {
            self.hover_since = std::time::Instant::now();
        }
        self.hover_control = over;
        self.hover = if over == Some("tracks") {
            self.row_at(mx, my)
        } else {
            None
        };
        self.invalidate();
    }

    pub(super) fn on_mouse_leave(&mut self) {
        self.hover_control = None;
        self.hover = None;
        self.invalidate();
    }

    /// Forget a press that will get no release (the capture went elsewhere).
    pub(super) fn cancel_press(&mut self) {
        self.pressed_control = None;
        self.pressed_row = None;
        self.seek_drag = None;
        self.volume_drag = false;
        self.scroll_drag = None;
        self.text_select_drag = false;
        self.invalidate();
    }

    /// Mouse button pressed: focus the control and draw it pressed. Buttons act
    /// on release, sliders and text fields follow the pointer from here.
    pub(super) fn on_mouse_down(&mut self, x: f32, y: f32) {
        self.mouse = (x / self.scale, y / self.scale);
        let (mx, my) = self.mouse;
        let hit = self.layout.buttons.at(mx, my);
        if self.settings_open && !self.layout.settings.contains(mx, my) {
            self.close_settings();
            self.focus_visible = false;
            return;
        }
        if self.playlist_menu.is_some() {
            if !self.layout.playlist_menu.contains(mx, my) {
                self.playlist_menu = None;
                self.invalidate();
                return;
            }
            self.point_playlist_menu();
        }
        self.pressed_control = hit;
        // The focus stays on the button that opened the menu.
        if self.playlist_menu.is_none() {
            self.focus = hit;
        }
        self.focus_visible = false;
        match hit {
            Some("seek") => self.seek_drag = Some(Self::slider_ratio(self.layout.seek, mx)),
            Some("volume") => {
                self.volume_drag = true;
                self.set_volume(Self::slider_ratio(self.layout.volume, mx));
            }
            Some("scrollbar") => {
                if let Some(thumb) = self.scroll_thumb(self.playlist_menu.is_some()) {
                    // A press beside the thumb brings its middle to the pointer.
                    let grab = if thumb.contains(mx, my) {
                        my - thumb.t
                    } else {
                        thumb.h() / 2.0
                    };
                    self.scroll_drag = Some(grab);
                    self.drag_scrollbar(my - grab);
                }
            }
            Some("tracks") => {
                self.pressed_row = self.row_at(mx, my);
                self.catalog.selected = self.pressed_row.or(self.catalog.selected);
            }
            Some(id) if is_field(id) => self.press_field(mx),
            _ => {}
        }
        self.invalidate();
    }

    /// Mouse button released: fire the control's action at release time, the
    /// way native buttons do, so a press can be cancelled by dragging off.
    /// Returns an action that must run after the App borrow is released (a menu
    /// or a dialog pumps messages, and a borrowed App would panic when the
    /// window repaints meanwhile).
    pub(super) fn on_mouse_up(&mut self, x: f32, y: f32) -> Option<DeferredAction> {
        self.mouse = (x / self.scale, y / self.scale);
        let (mx, my) = self.mouse;
        let pressed = self.pressed_control.take();
        let row = self.pressed_row.take();
        if let Some(ratio) = self.seek_drag.take() {
            self.seek_to(ratio as f64 * self.duration());
        }
        if self.volume_drag {
            let _ = self.config.save();
        }
        self.cancel_press();
        let id = pressed.filter(|id| self.layout.buttons.at(mx, my) == Some(*id))?;
        if id == "tracks" && (row.is_none() || row != self.row_at(mx, my)) {
            return None;
        }
        // Only a click beside the cover closes it.
        if id == "preview" && self.layout.preview.contains(mx, my) {
            return None;
        }
        self.activate_control(id)
    }

    pub(super) fn on_wheel(&mut self, lines: f32) {
        if self.screen != Screen::Library || self.settings_open {
            return;
        }
        if let Some(menu) = &self.playlist_menu {
            self.scroll_to(true, menu.scroll - lines * MENU_ROW_H * 3.0);
            self.point_playlist_menu();
            self.invalidate();
            return;
        }
        let over_volume = matches!(self.hover_control, Some("volume" | "mute"));
        if self.preview_open && !over_volume {
            return;
        }
        if over_volume {
            self.set_volume(self.config.volume + lines * 0.05);
        } else {
            self.scroll_to(false, self.scroll - lines * (ROW_H * 0.8));
        }
        self.invalidate();
    }
}
