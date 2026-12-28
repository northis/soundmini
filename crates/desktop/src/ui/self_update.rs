//! Update of the player from GitHub.

use super::jobs::{send_job, Job};
use super::App;
use crate::i18n::t;
use crate::paint::Rect;
use crate::theme::Palette;
use crate::update::Release;
use crate::widgets::Variant;
use crate::{update, win};
use soundmini_platform::version::is_newer;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum UpdateState {
    #[default]
    Idle,
    Checking,
    Downloading,
}

const CHECK_INTERVAL: Duration = Duration::from_secs(3600);

/// What is known about a newer version and what is done about it now.
#[derive(Default)]
pub(super) struct Updater {
    state: UpdateState,
    available: Option<Release>,
    /// The last check got an answer.
    checked: bool,
    last_check: Option<Instant>,
}

impl Updater {
    pub(super) fn state(&self) -> UpdateState {
        self.state
    }

    pub(super) fn is_idle(&self) -> bool {
        self.state == UpdateState::Idle
    }

    pub(super) fn available(&self) -> Option<&Release> {
        self.available.as_ref()
    }

    pub(super) fn is_checked(&self) -> bool {
        self.checked
    }

    /// Is it time for the next automatic check?
    pub(super) fn is_due(&self) -> bool {
        let waited = |at: Instant| at.elapsed() >= CHECK_INTERVAL;
        self.available.is_none() && self.is_idle() && self.last_check.is_none_or(waited)
    }

    /// False when a check or a download is running.
    fn begin_check(&mut self) -> bool {
        let idle = self.is_idle();
        if idle {
            self.state = UpdateState::Checking;
        }
        idle
    }

    /// The newest *release* is known; keep it when it is newer than *current*.
    pub(super) fn finish_check(&mut self, release: Option<Release>, current: &str) {
        self.state = UpdateState::Idle;
        self.checked = true;
        self.last_check = Some(Instant::now());
        self.available = release.filter(|release| is_newer(&release.version, current));
    }

    pub(super) fn fail_check(&mut self) {
        self.state = UpdateState::Idle;
        self.checked = false;
        // Else the timer repeats the failed check every second.
        self.last_check = Some(Instant::now());
    }

    /// The release to download, None when there is none or the updater is busy.
    fn begin_download(&mut self) -> Option<Release> {
        let release = self.available.clone().filter(|_| self.is_idle())?;
        self.state = UpdateState::Downloading;
        Some(release)
    }

    pub(super) fn end_download(&mut self) {
        self.state = UpdateState::Idle;
    }
}

impl App {
    pub(super) fn start_update_check(&mut self) {
        if !self.updater.begin_check() {
            return;
        }
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match update::latest_release() {
                Ok(release) => Job::UpdateCheck(Some(release)),
                Err(err) => Job::UpdateError(err),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    pub(super) fn click_update(&mut self) {
        let Some(release) = self.updater.begin_download() else {
            return;
        };
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match update::download_into_place(&release) {
                Ok(()) => Job::UpdateDownloaded,
                Err(err) => Job::UpdateFailed(err),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    /// Text of the update button, None when there is no newer version.
    pub(super) fn update_label(&self) -> Option<String> {
        let release = self.updater.available()?;
        Some(if self.updater.state() == UpdateState::Downloading {
            t("update.installing").to_string()
        } else {
            format!("{} ↓", release.version)
        })
    }

    /// The same button in the top bar and in the settings.
    pub(super) fn draw_update_button(&mut self, rect: Rect, label: &str, p: Palette) {
        let idle = self.updater.is_idle();
        self.draw_button("update", rect, label, (Variant::Accent, 12.0), idle, p);
    }

    fn run_update(&mut self) {
        // Downloaded and swapped: restart. Music stops exactly here (a pause
        // before closing), the new exe starts and restores the position.
        self.persist_playback();
        let _ = self.config.save();
        self.player.stop();
        if update::swap_in_new_exe() {
            crate::log::write("update: installed, restarting");
            let _ = update::restart();
        } else {
            crate::log::write("update: cannot replace the exe");
            self.toast(t("update.replace_failed").to_string());
        }
        unsafe { PostQuitMessage(0) };
    }

    pub(super) fn restart_into_update(&mut self) {
        self.run_update();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            tag: format!("v{version}"),
            version: version.to_string(),
            asset_url: String::new(),
            size: 0,
        }
    }

    // Catches: an offer to install the same or an older version.
    #[test]
    fn only_a_newer_release_is_offered() {
        let mut updater = Updater::default();
        assert!(updater.is_due() && updater.begin_check());
        updater.finish_check(Some(release("1.2.0")), "1.2.0");
        assert!(updater.is_checked() && updater.available().is_none());
        assert!(updater.begin_download().is_none());
        updater.finish_check(Some(release("1.10.0")), "1.9.0");
        assert_eq!(updater.available(), Some(&release("1.10.0")));
    }

    // Catches: a failed check that is repeated on every timer tick.
    #[test]
    fn a_failed_check_waits_for_the_next_hour() {
        let mut updater = Updater::default();
        assert!(updater.begin_check());
        updater.fail_check();
        assert!(!updater.is_due() && !updater.is_checked());
        // The button in the settings still works.
        assert!(updater.begin_check());
    }

    #[test]
    fn only_one_check_or_download_runs_at_a_time() {
        let mut updater = Updater::default();
        updater.finish_check(Some(release("2.0.0")), "1.0.0");
        assert!(updater.begin_download().is_some());
        assert!(updater.begin_download().is_none() && !updater.begin_check());
        updater.end_download();
        assert!(updater.begin_download().is_some());
    }
}
