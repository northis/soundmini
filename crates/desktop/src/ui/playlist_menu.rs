//! The playlist menu of the top bar.

use super::pointer::Drag;
use super::scroll::SCROLLBAR_W;
use super::App;
use crate::paint::Rect;
use crate::theme::Palette;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING,
};

/// The playlist menu: a longer list scrolls.
pub(super) const MENU_ROWS: usize = 20;

pub(super) const MENU_ROW_H: f32 = 28.0;

pub(super) const MENU_W: f32 = 340.0;

/// The open playlist menu.
pub(super) struct PlaylistMenu {
    /// The highlighted row, moved by the pointer and the arrow keys.
    pub(super) at: usize,
    pub(super) scroll: f32,
}

impl App {
    pub(super) fn open_playlist_menu(&mut self) {
        let current = self.catalog.playlists().iter().map(|pl| pl.id);
        let at = current
            .clone()
            .position(|id| id == self.catalog.playlist_id());
        self.playlist_menu = Some(PlaylistMenu {
            at: at.unwrap_or(0),
            scroll: 0.0,
        });
        self.move_playlist_menu(0);
    }

    /// Highlight the row *step* rows away and keep it in view.
    fn move_playlist_menu(&mut self, step: i32) {
        let last = self.catalog.playlists().len().saturating_sub(1) as i32;
        let Some(menu) = &mut self.playlist_menu else {
            return;
        };
        menu.at = (menu.at as i32).saturating_add(step).clamp(0, last) as usize;
        let top = menu.at as f32 * MENU_ROW_H;
        let lowest = top + MENU_ROW_H - self.layout.playlist_menu.h();
        let scroll = menu.scroll.min(top).max(lowest);
        self.scroll_to(true, scroll);
    }

    /// Highlight the row of the playlist menu under the pointer.
    pub(super) fn point_playlist_menu(&mut self) {
        let (rect, (x, y)) = (self.layout.playlist_menu, self.pointer.at);
        let Some(menu) = &mut self.playlist_menu else {
            return;
        };
        if !matches!(self.pointer.drag, Some(Drag::Scroll(_))) && rect.contains(x, y) {
            let row = ((y - rect.t + menu.scroll) / MENU_ROW_H) as usize;
            menu.at = row.min(self.catalog.playlists().len().saturating_sub(1));
        }
    }

    /// Close the playlist menu and switch to its highlighted row.
    pub(super) fn pick_playlist(&mut self) {
        let menu = self.playlist_menu.take();
        let id = menu.and_then(|menu| self.catalog.playlists().get(menu.at).map(|pl| pl.id));
        if let Some(id) = id {
            self.switch_playlist(id);
        }
    }

    pub(super) fn playlist_menu_key(&mut self, vk: u16, repeat: bool) {
        let page = (self.layout.playlist_menu.h() / MENU_ROW_H).max(1.0) as i32;
        match vk {
            // Enter, Space.
            0x0D | 0x20 if !repeat => self.pick_playlist(),
            // Tab, Escape.
            0x09 | 0x1B => self.playlist_menu = None,
            // Page Up, Page Down, End, Home, Up, Down.
            0x21 => self.move_playlist_menu(-page),
            0x22 => self.move_playlist_menu(page),
            0x23 => self.move_playlist_menu(i32::MAX),
            0x24 => self.move_playlist_menu(-i32::MAX),
            0x26 => self.move_playlist_menu(-1),
            0x28 => self.move_playlist_menu(1),
            _ => {}
        }
    }

    pub(super) fn draw_playlist_menu(&mut self, p: Palette) {
        // The window or the list may have changed.
        self.scroll_to(true, self.scroll_view(true).2);
        let Some(menu) = &self.playlist_menu else {
            return;
        };
        let rect = self.layout.playlist_menu;
        let frame = rect.inset(-4.0, -4.0);
        self.paint.fill_round(frame, 8.0, p.panel);
        self.paint.stroke_round(frame, 8.0, p.border, 1.0);
        self.paint.push_clip(rect);
        let first = (menu.scroll / MENU_ROW_H) as usize;
        let rows = self.catalog.playlists().iter().enumerate();
        for (index, playlist) in rows.skip(first).take(MENU_ROWS + 1) {
            let t = rect.t + index as f32 * MENU_ROW_H - menu.scroll;
            let row = Rect::new(rect.l, t, rect.r - SCROLLBAR_W, t + MENU_ROW_H);
            if index == menu.at {
                self.paint.fill_round(row, 5.0, p.border_soft);
            }
            let (weight, color) = if playlist.id == self.catalog.playlist_id() {
                (DWRITE_FONT_WEIGHT_SEMI_BOLD, p.accent)
            } else {
                (DWRITE_FONT_WEIGHT_NORMAL, p.text)
            };
            let name = Rect::new(row.l + 8.0, row.t, row.r - 60.0, row.b);
            let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
            self.paint
                .text(&playlist.name, name, 12.5, weight, color, leading);
            let count = Rect::new(name.r, row.t, row.r - 8.0, row.b);
            let normal = DWRITE_FONT_WEIGHT_NORMAL;
            self.paint.text_right(
                &playlist.track_count.to_string(),
                count,
                12.0,
                normal,
                p.muted,
            );
        }
        self.layout.buttons.insert("playlist_menu", rect);
        self.draw_scrollbar(p, true);
        self.paint.pop_clip();
    }
}
