//! Update of the player from GitHub.

use super::jobs::{send_job, Job};
use super::App;
use crate::{update, win};
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum UpdateState {
    #[default]
    Idle,
    Checking,
    Downloading,
}

impl App {
    pub(super) fn start_update_check(&mut self) {
        if self.update_state != UpdateState::Idle {
            return;
        }
        self.update_state = UpdateState::Checking;
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match update::latest_release() {
                Ok(release) => Job::UpdateCheck(Some(release)),
                Err(err) => Job::UpdateError(err.to_string()),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    pub(super) fn click_update(&mut self) {
        if self.update_state != UpdateState::Idle {
            return;
        }
        let Some(release) = self.update_available.clone() else {
            return;
        };
        self.update_state = UpdateState::Downloading;
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match update::download_into_place(&release) {
                Ok(()) => Job::UpdateDownloaded,
                Err(err) => Job::UpdateFailed(err.to_string()),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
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
            self.toast("Не удалось заменить exe".to_string());
        }
        unsafe { PostQuitMessage(0) };
    }

    pub(super) fn restart_into_update(&mut self) {
        self.run_update();
    }
}
