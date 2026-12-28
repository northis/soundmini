//! The library screen: loading, the top bar and the order of the parts.

use super::jobs::{send_job, Job};
use super::player_bar::PLAYER_H;
use super::playlist_menu::{MENU_ROWS, MENU_ROW_H, MENU_W};
use super::self_update::UpdateState;
use super::sync::{Sync, SYNC_H};
use super::track_list::HEAD_H;
use super::App;
use crate::api::{Playlist, Track};
use crate::paint::Rect;
use crate::theme::Palette;
use crate::widgets::{icon, Variant};
use crate::{theme, win};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};

const TOPBAR_H: f32 = 48.0;

pub(super) fn rect_str(key: &str) -> &'static str {
    match key {
        "sort_number" => "number",
        "sort_title" => "title",
        "sort_artist" => "artist",
        _ => "number",
    }
}

/// Track indexes in the order of the list.
fn track_order(tracks: &[Track], key: &str, asc: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&tracks[a], &tracks[b]);
        let ord = match key {
            "title" => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            "artist" => a.artist.to_lowercase().cmp(&b.artist.to_lowercase()),
            _ => a.number.cmp(&b.number),
        };
        if asc {
            ord
        } else {
            ord.reverse()
        }
    });
    order
}

impl App {
    pub(super) fn start_reload(&mut self) {
        if self.loading {
            return;
        }
        self.loading = true;
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = api
                .playlists()
                .map(|r| Job::Playlists(r.playlists, r.sync_available, None))
                .unwrap_or_else(|e| Job::Playlists(Vec::new(), false, Some(e.to_string())));
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    /// The container can have another version than this program.
    pub(super) fn fetch_server_version(&self) {
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            if let Ok(version) = api.server_version() {
                send_job(hwnd, Job::ServerVersion(version));
                win::wake(hwnd, win::WM_SMP_DATA);
            }
        });
    }

    fn current_playlist(&self) -> Option<&Playlist> {
        self.playlists.iter().find(|pl| pl.id == self.playlist_id)
    }

    pub(super) fn load_tracks(&mut self) {
        if self.playlist_id == 0 || self.loading {
            return;
        }
        self.loading = true;
        self.loaded = false;
        let api = self.api.clone();
        let id = self.playlist_id;
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match api.tracks(id) {
                Ok(response) => Job::Tracks(id, response.tracks),
                Err(err) => Job::TracksFailed(err.to_string()),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    pub(super) fn rebuild_sorted(&mut self) {
        let asc = self.config.sort_dir != "desc";
        self.sorted = track_order(&self.tracks, &self.config.sort, asc);
    }

    /// Restore the current track/position remembered for this playlist.
    pub(super) fn restore_position(&mut self) {
        if let Some(saved) = self.config.playback(self.playlist_id).cloned() {
            if self.tracks.iter().any(|t| t.id == saved.track_id) {
                self.current_track = Some(saved.track_id);
            }
        }
    }

    pub(super) fn switch_playlist(&mut self, id: i64) {
        if id == self.playlist_id {
            return;
        }
        self.persist_playback();
        let _ = self.config.save();
        self.playlist_id = id;
        self.config.last_playlist = Some(id);
        let _ = self.config.save();
        self.tracks.clear();
        self.sorted.clear();
        self.current_track = None;
        self.playing = false;
        self.audio.stop();
        self.scroll = 0.0;
        self.load_tracks();
    }

    pub(super) fn draw_library(&mut self, p: Palette, size: (f32, f32)) {
        let (w, h) = size;
        self.layout.buttons.clear();
        self.layout.rows.clear();
        // Top bar.
        self.layout.topbar = Rect::new(0.0, 0.0, w, TOPBAR_H);
        self.paint.fill_rect(self.layout.topbar, p.panel);
        self.paint.line(0.0, TOPBAR_H, w, TOPBAR_H, p.border, 1.0);
        self.draw_clef(Rect::new(12.0, 12.0, 36.0, 36.0), p);
        self.paint.text(
            "Soundmini Player",
            Rect::new(42.0, 0.0, 200.0, TOPBAR_H),
            14.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let syncable = self.current_playlist().filter(|pl| pl.syncable);
        let sync_ready = syncable.map(|pl| pl.sync_available);
        let current_name = self
            .current_playlist()
            .map(|pl| format!("{} ({})", pl.name, pl.track_count))
            .unwrap_or_else(|| "Плейлист".to_string());
        let bar_button = |l: f32, w: f32| Rect::new(l, 9.0, l + w, TOPBAR_H - 9.0);
        let sorts = [
            ("#", "sort_number"),
            ("Название", "sort_title"),
            ("Исполнитель", "sort_artist"),
        ];
        // Right side: version, update, theme, settings.
        let downloading = self.update_state == UpdateState::Downloading;
        let update_label = self.update_available.as_ref().map(|release| {
            if downloading {
                "Обновление…".to_string()
            } else {
                format!("{} ↓", release.version)
            }
        });
        let settings = bar_button(w - 12.0 - 34.0, 34.0);
        let theme_btn = bar_button(settings.l - 8.0 - 34.0, 34.0);
        // Labels keep their full width; in a narrow window the playlist shrinks.
        let picker_l = 186.0;
        let version = format!("v{}", self.version.0);
        let version_w = self
            .paint
            .measure_text(&version, 11.5, DWRITE_FONT_WEIGHT_NORMAL)
            .ceil()
            + 1.0;
        let sorts_w: f32 = sorts.iter().map(|s| self.label_width(s.0) + 4.0).sum();
        let fixed = 8.0 + 34.0 + 8.0 + sorts_w + 34.0 + 8.0;
        let mut room = theme_btn.l - 8.0 - picker_l - fixed - version_w - 12.0;
        if sync_ready.is_some() {
            room -= 34.0 + 8.0;
        }
        let mut version_r = theme_btn.l - 12.0;
        if let Some(label) = update_label {
            let update_w = self.label_width(&label);
            let update = bar_button(theme_btn.l - 8.0 - update_w, update_w);
            let idle = self.update_state == UpdateState::Idle;
            self.draw_button("update", update, &label, (Variant::Accent, 12.0), idle, p);
            room -= update_w;
            version_r = update.l - 12.0;
        }
        let picker = bar_button(picker_l, room.clamp(120.0, 200.0));
        let menu_t = picker.b + 8.0;
        let fit = ((h - 8.0 - menu_t) / MENU_ROW_H).max(1.0) as usize;
        let menu_h = self.playlists.len().min(MENU_ROWS).min(fit) as f32 * MENU_ROW_H;
        self.layout.playlist_menu = Rect::new(picker.l, menu_t, picker.l + MENU_W, menu_t + menu_h);
        let can_pick = !self.playlists.is_empty();
        self.draw_button(
            "playlist",
            picker,
            "",
            (Variant::Default, 12.5),
            can_pick,
            p,
        );
        let color = if can_pick {
            p.text
        } else {
            p.muted.with_alpha(0.5)
        };
        self.paint.text(
            &current_name,
            Rect::new(picker.l + 10.0, picker.t, picker.r - 30.0, picker.b),
            12.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            color,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let chevron = Rect::new(picker.r - 28.0, picker.t, picker.r - 6.0, picker.b);
        self.paint.icon(icon::CHEVRON_DOWN, chevron, 10.0, color);
        let mut x = picker.r + 8.0;
        let icon_style = (Variant::Default, 14.0);
        if let Some(ready) = sync_ready {
            let sync = bar_button(x, 34.0);
            let enabled = ready && !self.syncing();
            let style = (Variant::Accent, 15.0);
            self.draw_button("sync", sync, icon::SYNC, style, enabled, p);
            x = sync.r + 8.0;
        }
        let refresh = bar_button(x, 34.0);
        self.draw_button(
            "refresh",
            refresh,
            icon::REFRESH,
            icon_style,
            !self.loading,
            p,
        );
        x = refresh.r + 8.0;
        // Sort buttons.
        for (label, key) in sorts {
            let variant = if rect_str(key) == self.config.sort {
                Variant::Selected
            } else {
                Variant::Default
            };
            let rect = bar_button(x, self.label_width(label));
            self.draw_button(key, rect, label, (variant, 12.0), true, p);
            x = rect.r + 4.0;
        }
        let dir = bar_button(x, 34.0);
        let arrow = if self.config.sort_dir == "asc" {
            icon::UP
        } else {
            icon::DOWN
        };
        self.draw_button("sort_dir", dir, arrow, (Variant::Default, 12.0), true, p);

        let sun_moon = if theme::is_dark(&self.config.theme) {
            icon::SUN
        } else {
            icon::MOON
        };
        self.draw_button("theme", theme_btn, sun_moon, icon_style, true, p);
        self.draw_button("settings", settings, icon::SETTINGS, icon_style, true, p);
        let version_l = version_r - version_w;
        self.draw_link("version", &version, (version_l, 9.0, TOPBAR_H - 9.0), p);

        let expired = |sync: &Sync| sync.until.is_some_and(|at| at <= std::time::Instant::now());
        if self.sync.as_ref().is_some_and(expired) {
            self.sync = None;
        }
        let mut head_top = TOPBAR_H;
        if self.sync.as_ref().is_some_and(|sync| !sync.hidden) {
            self.draw_sync_banner(p, Rect::new(0.0, TOPBAR_H, w, TOPBAR_H + SYNC_H));
            head_top += SYNC_H;
        }
        let player_top = h - PLAYER_H;
        let list_top = head_top + HEAD_H;
        let list_bottom = player_top;
        self.layout.head = Rect::new(0.0, head_top, w, list_top);
        self.paint.fill_rect(self.layout.head, p.panel);
        self.paint
            .line(0.0, list_top, w, list_top, p.border_soft, 1.0);
        let columns = self.column_x(w);
        self.draw_header(p, columns);
        self.layout.list = Rect::new(0.0, list_top, w, list_bottom);
        self.paint.fill_rect(self.layout.list, p.bg);
        self.draw_rows(p, columns);
        match self.current().filter(|_| self.preview_open) {
            Some(track) => self.draw_preview(p, &track, h),
            None => self.preview_open = false,
        }
        self.layout.player = Rect::new(0.0, player_top, w, h);
        self.draw_player(p, w, player_top);
        if self.settings_open {
            // The panel is modal: the controls under it do not react.
            self.layout.buttons.clear();
            self.draw_settings(p, w, h);
        }
        if self.playlist_menu.is_some() {
            self.layout.buttons.clear();
            self.draw_playlist_menu(p);
        }
        self.draw_toasts(p, w, h);
        let _ = size;
    }

    /// Width of a top bar button with a text label.
    fn label_width(&self, label: &str) -> f32 {
        let weight = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        self.paint.measure_text(label, 12.0, weight) + 24.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches: a case-sensitive sort, and a wrong order of equal keys.
    #[test]
    fn tracks_sort_by_the_chosen_column_and_keep_the_order_of_equal_ones() {
        let track = |number, title: &str, artist: &str| Track {
            number,
            title: title.to_string(),
            artist: artist.to_string(),
            ..Default::default()
        };
        let tracks = [
            track(3, "весна", "B"),
            track(1, "Arc", "a"),
            track(2, "Бор", "b"),
        ];
        assert_eq!(track_order(&tracks, "number", true), [1, 2, 0]);
        assert_eq!(track_order(&tracks, "number", false), [0, 2, 1]);
        assert_eq!(track_order(&tracks, "title", true), [1, 2, 0]);
        assert_eq!(track_order(&tracks, "artist", true), [1, 0, 2]);
        assert_eq!(track_order(&tracks, "artist", false), [0, 2, 1]);
    }
}
