//! Scrolling of the track list and of the playlist menu.

use super::playlist_menu::MENU_ROW_H;
use super::track_list::ROW_H;
use super::App;
use crate::paint::Rect;
use crate::theme::Palette;
use crate::widgets;

pub(super) const SCROLLBAR_W: f32 = 12.0;

/// The scroll bar thumb of the area *view*, None when the content fits.
fn thumb_rect(view: Rect, content_h: f32, scroll: f32) -> Option<Rect> {
    if content_h <= view.h() {
        return None;
    }
    let h = (view.h() * view.h() / content_h).max(32.0).min(view.h());
    let t = view.t + scroll / (content_h - view.h()) * (view.h() - h);
    Some(Rect::new(view.r - SCROLLBAR_W, t, view.r, t + h))
}

impl App {
    /// Visible area, content height and scroll position of the playlist menu
    /// or of the track list.
    pub(super) fn scroll_view(&self, in_menu: bool) -> (Rect, f32, f32) {
        match self.playlist_menu.as_ref().filter(|_| in_menu) {
            Some(menu) => (
                self.layout.playlist_menu,
                self.catalog.playlists().len() as f32 * MENU_ROW_H,
                menu.scroll,
            ),
            None => (
                self.layout.list,
                self.catalog.len() as f32 * ROW_H,
                self.scroll,
            ),
        }
    }

    pub(super) fn scroll_to(&mut self, in_menu: bool, top: f32) {
        let (view, content_h, _) = self.scroll_view(in_menu);
        let scroll = top.clamp(0.0, (content_h - view.h()).max(0.0));
        match self.playlist_menu.as_mut().filter(|_| in_menu) {
            Some(menu) => menu.scroll = scroll,
            None => self.scroll = scroll,
        }
    }

    /// The scroll bar thumb, None when every row fits.
    pub(super) fn scroll_thumb(&self, in_menu: bool) -> Option<Rect> {
        let (list, content_h, scroll) = self.scroll_view(in_menu);
        thumb_rect(list, content_h, scroll)
    }

    /// Scroll so that the thumb starts at *top*.
    pub(super) fn drag_scrollbar(&mut self, top: f32) {
        let in_menu = self.playlist_menu.is_some();
        let Some(thumb) = self.scroll_thumb(in_menu) else {
            return;
        };
        let (list, content_h, _) = self.scroll_view(in_menu);
        let hidden = content_h - list.h();
        let ratio = (top - list.t) / (list.h() - thumb.h()).max(1.0);
        self.scroll_to(in_menu, ratio * hidden);
    }

    pub(super) fn draw_scrollbar(&mut self, p: Palette, in_menu: bool) {
        if let Some(thumb) = self.scroll_thumb(in_menu) {
            let (inset, color) = match self.control_state("scrollbar", true) {
                widgets::State::Normal => (3.0, p.border),
                widgets::State::Hover => (2.0, p.muted.with_alpha(0.7)),
                _ => (2.0, p.muted),
            };
            let bar = thumb.inset(inset, 2.0);
            self.paint.fill_round(bar, bar.w() / 2.0, color);
            let (list, ..) = self.scroll_view(in_menu);
            let track = Rect::new(thumb.l, list.t, list.r, list.b);
            self.layout.buttons.insert("scrollbar", track);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scroll_thumb_stays_inside_the_view() {
        let view = Rect::new(0.0, 100.0, 50.0, 300.0);
        assert!(thumb_rect(view, 200.0, 0.0).is_none());
        let top = thumb_rect(view, 400.0, 0.0).expect("a thumb");
        assert_eq!((top.t, top.b), (100.0, 200.0));
        let end = thumb_rect(view, 400.0, 200.0).expect("a thumb");
        assert_eq!((end.t, end.b), (200.0, 300.0));
        // A very long list: the thumb is still big enough to grab.
        let long = thumb_rect(view, 100_000.0, 99_800.0).expect("a thumb");
        assert_eq!((long.h(), long.b), (32.0, 300.0));
    }
}
