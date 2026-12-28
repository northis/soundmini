//! The track list: columns, rows and the selected row.

use super::App;
use crate::api::Track;
use crate::covers::Kind;
use crate::paint::Rect;
use crate::theme::Palette;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};

pub(super) const ROW_H: f32 = 52.0;

pub(super) const HEAD_H: f32 = 30.0;

/// Column headers of the track list.
const HEADERS: [&str; 7] = [
    "Название",
    "Альбом",
    "Год",
    "Формат",
    "Битрейт",
    "Частота",
    "Время",
];

#[derive(Clone, Copy)]
pub(super) struct Columns {
    left: f32,
    number_r: f32,
    cover_l: f32,
    title_l: f32,
    title_r: f32,
    album_l: f32,
    album_r: f32,
    year_l: f32,
    year_r: f32,
    format_l: f32,
    format_r: f32,
    bitrate_l: f32,
    bitrate_r: f32,
    sample_l: f32,
    sample_r: f32,
    time_l: f32,
    time_r: f32,
}

pub(super) fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

impl App {
    /// Move the selected row by *step* rows and keep it in view.
    pub(super) fn move_selection(&mut self, step: i32) {
        let Some(last) = self.sorted.len().checked_sub(1) else {
            return;
        };
        let at = self
            .sorted
            .iter()
            .position(|&i| Some(self.tracks[i].id) == self.selected);
        let index = match at {
            Some(at) => (at as i32).saturating_add(step).clamp(0, last as i32) as usize,
            None if step == i32::MAX => last,
            None => 0,
        };
        self.selected = Some(self.tracks[self.sorted[index]].id);
        let top = index as f32 * ROW_H;
        let lowest = top + ROW_H - self.layout.list.h();
        self.scroll_to(false, self.scroll.min(top).max(lowest));
    }

    pub(super) fn column_x(&self, w: f32) -> Columns {
        // Mirror the PWA grid: number, cover/title+artist, album, year,
        // format, bitrate, sample, time, then the action column.
        let cover_l = 52.0;
        let title_l = cover_l + 34.0 + 10.0;
        let gap = 14.0;
        // A column fits its values (*min*) and its translated header.
        let column = |right: f32, label: &str, min: f32| {
            let weight = DWRITE_FONT_WEIGHT_SEMI_BOLD;
            right - min.max(self.paint.measure_text(label, 11.5, weight) + 2.0)
        };
        let time_r = w - 44.0;
        let time_l = column(time_r, HEADERS[6], 44.0);
        let sample_r = time_l - gap;
        let sample_l = column(sample_r, HEADERS[5], 60.0);
        let bitrate_r = sample_l - gap;
        let bitrate_l = column(bitrate_r, HEADERS[4], 62.0);
        let format_r = bitrate_l - gap;
        let format_l = column(format_r, HEADERS[3], 44.0);
        let year_r = format_l - gap;
        let year_l = column(year_r, HEADERS[2], 34.0);
        let album_r = year_l - gap;
        let album_l = album_r - ((album_r - title_l) * 0.35).min(320.0);
        Columns {
            left: 12.0,
            number_r: cover_l - 12.0,
            cover_l,
            title_l,
            title_r: album_l - gap,
            album_l,
            album_r,
            year_l,
            year_r,
            format_l,
            format_r,
            bitrate_l,
            bitrate_r,
            sample_l,
            sample_r,
            time_l,
            time_r,
        }
    }

    pub(super) fn draw_header(&self, p: Palette, c: Columns) {
        let y = self.layout.head.t;
        let rect = |l: f32, r: f32| Rect::new(l, y, r, y + HEAD_H);
        let style = (11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, p.muted);
        self.paint.text(
            HEADERS[0],
            rect(c.title_l, c.title_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[1],
            rect(c.album_l, c.album_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[2],
            rect(c.year_l, c.year_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[3],
            rect(c.format_l, c.format_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[4],
            rect(c.bitrate_l, c.bitrate_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[5],
            rect(c.sample_l, c.sample_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_right(
            HEADERS[6],
            rect(c.time_l, c.time_r),
            style.0,
            style.1,
            style.2,
        );
    }

    pub(super) fn draw_rows(&mut self, p: Palette, c: Columns) {
        if self.tracks.is_empty() {
            if let Some(error) = self.error.as_ref().filter(|_| !self.loading) {
                let list = self.layout.list;
                self.paint.text_center(
                    "Не удалось загрузить библиотеку",
                    Rect::new(0.0, list.t + 40.0, list.r, list.t + 80.0),
                    18.0,
                    DWRITE_FONT_WEIGHT_BOLD,
                    p.text,
                );
                self.paint.text_center(
                    error,
                    Rect::new(20.0, list.t + 82.0, list.r - 20.0, list.t + 110.0),
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    p.danger,
                );
            } else if self.loaded {
                self.paint.text_center(
                    "Библиотека пуста",
                    Rect::new(
                        0.0,
                        self.layout.list.t,
                        self.layout.list.r,
                        self.layout.list.t + 120.0,
                    ),
                    18.0,
                    DWRITE_FONT_WEIGHT_BOLD,
                    p.text,
                );
                self.paint.text_center(
                    "Добавьте треки в папку библиотеки на сервере.",
                    Rect::new(
                        0.0,
                        self.layout.list.t + 122.0,
                        self.layout.list.r,
                        self.layout.list.t + 150.0,
                    ),
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    p.muted,
                );
            } else {
                self.paint.text_center(
                    "Загрузка…",
                    Rect::new(
                        0.0,
                        self.layout.list.t,
                        self.layout.list.r,
                        self.layout.list.t + 80.0,
                    ),
                    14.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    p.muted,
                );
            }
            return;
        }
        // The window may have grown.
        self.scroll_to(false, self.scroll);
        self.layout.buttons.insert("tracks", self.layout.list);
        self.paint.push_clip(self.layout.list);
        let list_top = self.layout.list.t;
        let list_bottom = self.layout.list.b;
        let first = (self.scroll / ROW_H).floor() as usize;
        let visible = (self.layout.list.h() / ROW_H).ceil() as usize + 2;
        for index in first..(first + visible).min(self.sorted.len()) {
            let track = self.tracks[self.sorted[index]].clone();
            let top = list_top + index as f32 * ROW_H - self.scroll;
            if top + ROW_H < list_top || top > list_bottom {
                continue;
            }
            let row = Rect::new(0.0, top, self.layout.list.r, top + ROW_H);
            let is_current = self.player.track() == Some(track.id);
            let over = self.hover == Some(track.id);
            if self.pressed_row == Some(track.id) && over {
                self.paint.fill_rect(row, p.border);
            } else if over && self.pressed_control.is_none() {
                self.paint.fill_rect(row, p.border_soft);
            }
            if is_current {
                self.paint.fill_rect(row, p.accent_soft);
            }
            self.paint
                .line(0.0, row.b, row.r, row.b, p.border_soft, 1.0);
            self.layout.rows.push((track.id, row));
            self.draw_row(p, row, &track, c, is_current);
        }
        self.draw_scrollbar(p, false);
        self.paint.pop_clip();
    }

    fn draw_row(&mut self, p: Palette, row: Rect, track: &Track, c: Columns, is_current: bool) {
        let mid = 13.0;
        let name_color = if is_current { p.accent } else { p.text };
        self.paint.text_right(
            &track.number.to_string(),
            Rect::new(c.left, row.t, c.number_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        let cover_t = row.t + (ROW_H - 34.0) / 2.0;
        let cover = Rect::new(c.cover_l, cover_t, c.cover_l + 34.0, cover_t + 34.0);
        self.draw_cover(p, track, Kind::Thumb, cover);
        // Title and artist.
        self.paint.text(
            &track.title,
            Rect::new(c.title_l, row.t + 8.0, c.title_r, row.t + 30.0),
            mid,
            if is_current {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            name_color,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track.artist,
            Rect::new(c.title_l, row.t + 29.0, c.title_r, row.t + 48.0),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            track.album.as_deref().unwrap_or("-"),
            Rect::new(c.album_l, row.t, c.album_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track
                .year
                .map(|y| y.to_string())
                .unwrap_or_else(|| "-".to_string()),
            Rect::new(c.year_l, row.t, c.year_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track.format,
            Rect::new(c.format_l, row.t, c.format_r, row.b),
            11.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track
                .bitrate_kbps
                .map(|b| format!("{b} kbps"))
                .unwrap_or_else(|| "-".to_string()),
            Rect::new(c.bitrate_l, row.t, c.bitrate_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track
                .sample_rate_hz
                .map(|s| format!("{:.1} kHz", s as f64 / 1000.0))
                .unwrap_or_else(|| "-".to_string()),
            Rect::new(c.sample_l, row.t, c.sample_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_right(
            &format_time(track.duration_s.unwrap_or(0.0)),
            Rect::new(c.time_l, row.t, c.time_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        // Cache button marks whether the track is on disk.
        if let Ok(path) = crate::api::cache_path(track) {
            if path.is_file() {
                self.paint
                    .circle(c.time_r + 14.0, row.t + ROW_H / 2.0, 4.0, p.accent);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_readable() {
        assert_eq!(format_time(-1.0), "0:00");
        assert_eq!(format_time(65.9), "1:05");
        assert_eq!(format_time(3661.0), "61:01");
    }
}
