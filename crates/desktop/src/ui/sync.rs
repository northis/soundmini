//! The playlist sync and its banner.

use super::jobs::{send_job, Job};
use super::App;
use crate::api::SyncJob;
use crate::i18n::{t, tf};
use crate::paint::Rect;
use crate::theme::Palette;
use crate::widgets::{icon, Variant};
use crate::win;
use anyhow::Result;
use std::fmt::Display;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING,
};

pub(super) const SYNC_H: f32 = 28.0;

/// The playlist sync and its banner.
pub(super) struct Sync {
    pub(super) running: bool,
    pub(super) hidden: bool,
    pub(super) text: String,
    pub(super) progress: f32,
    /// When the banner goes away by itself.
    pub(super) until: Option<std::time::Instant>,
}

impl App {
    pub(super) fn syncing(&self) -> bool {
        self.sync.as_ref().is_some_and(|sync| sync.running)
    }

    /// Ask the server to load the new tracks of the playlist, then follow it.
    pub(super) fn start_sync(&mut self) {
        let id = self.catalog.playlist_id();
        self.sync = Some(Sync {
            running: true,
            hidden: false,
            text: t("sync.running").to_string(),
            progress: 0.0,
            until: None,
        });
        crate::log::write(&format!("sync: started for playlist {id}"));
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut job = api.start_sync(id);
            loop {
                let running = job.as_ref().is_ok_and(|job| job.state == "running");
                send_job(hwnd, Job::Sync(job));
                win::wake(hwnd, win::WM_SMP_DATA);
                if !running {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(900));
                job = api.sync_status(id);
            }
        });
    }

    pub(super) fn sync_progress(&mut self, job: Result<SyncJob>) {
        let job = job.unwrap_or_else(|err| SyncJob {
            state: "error".to_string(),
            error: Some(err.to_string()),
            ..Default::default()
        });
        let Some(sync) = self.sync.as_mut() else {
            return;
        };
        if job.total > 0 {
            sync.progress = job.completed as f32 / job.total as f32;
        }
        if job.state == "running" {
            let names = [job.current_artist.as_str(), job.current_title.as_str()];
            let names = names.map(str::trim).into_iter().filter(|n| !n.is_empty());
            let current = names.collect::<Vec<_>>().join(" — ");
            if !current.is_empty() {
                let counts: [(&str, &dyn Display); 2] =
                    [("completed", &job.completed), ("total", &job.total)];
                sync.text = format!("{} · {current}", tf("sync.progress", &counts));
            }
            return;
        }
        sync.running = false;
        if job.state == "error" {
            let error = job.error.unwrap_or_default();
            crate::log::write(&format!("sync: failed: {error}"));
            if error.contains("UNAUTHORIZED") {
                self.sync = None;
                self.require_login();
                return;
            }
            sync.hidden = false;
            sync.text = tf("sync.failed", &[("error", &error)]);
            return;
        }
        crate::log::write(&format!("sync: finished, {} tracks added", job.added));
        sync.hidden = false;
        sync.progress = 1.0;
        sync.text = if job.limit_reached {
            tf("sync.limit", &[("added", &job.added)])
        } else {
            tf("sync.done", &[("added", &job.added)])
        };
        sync.until = Some(std::time::Instant::now() + std::time::Duration::from_secs(8));
        self.start_reload();
    }

    pub(super) fn draw_sync_banner(&mut self, p: Palette, rect: Rect) {
        let Some(sync) = &self.sync else { return };
        let (text, progress) = (sync.text.clone(), sync.progress.clamp(0.0, 1.0));
        self.paint.fill_rect(rect, p.panel2);
        self.paint
            .line(0.0, rect.b, rect.r, rect.b, p.border_soft, 1.0);
        let mid = (rect.t + rect.b) / 2.0;
        self.paint.circle(17.0, mid, 3.5, p.accent);
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let hide = Rect::new(rect.r - 34.0, rect.t + 2.0, rect.r - 10.0, rect.b - 2.0);
        let text_w = self.paint.measure_text(&text, 11.5, weight).ceil() + 1.0;
        let text_r = (28.0 + text_w).min(hide.l - 90.0);
        self.paint.text(
            &text,
            Rect::new(28.0, rect.t, text_r, rect.b),
            11.5,
            weight,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let mut bar = Rect::new(text_r + 10.0, mid - 1.5, hide.l - 10.0, mid + 1.5);
        self.paint.fill_round(bar, 1.5, p.track);
        bar.r = bar.l + bar.w() * progress;
        self.paint.fill_round(bar, 1.5, p.accent);
        let style = (Variant::Ghost, 10.0);
        self.draw_button("sync_hide", hide, icon::CLOSE, style, true, p);
    }
}
