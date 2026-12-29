//! What the buttons, menus and links do.

use super::library::rect_str;
use super::App;
use crate::i18n::t;
use crate::{paths, theme, update, win};

/// Actions that cannot run while the `App` is borrowed (they open modal
/// system dialogs with their own message loop).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum DeferredAction {
    BrowseFolder,
    ThemeMenu,
    LanguageMenu,
}

impl App {
    /// Fire the action of an enabled control (a click, Enter or Space).
    pub(super) fn activate_control(&mut self, id: &'static str) -> Option<DeferredAction> {
        self.invalidate();
        match id {
            // Install and login screens.
            "dialog_ok" => self.do_install(),
            "browse" => return Some(DeferredAction::BrowseFolder),
            "desktop_toggle" => self.install.toggle_desktop_shortcut(),
            "login_submit" => self.do_login(),
            // Top bar.
            "playlist" => self.open_playlist_menu(),
            "playlist_menu" => self.pick_playlist(),
            "refresh" => self.start_reload(),
            "sync" => self.start_sync(),
            "sync_hide" => {
                if let Some(sync) = &mut self.sync {
                    sync.hidden = true;
                }
            }
            "sort_number" | "sort_title" | "sort_artist" => {
                self.config.sort = rect_str(id).to_string();
                let _ = self.config.save();
                self.rebuild_sorted();
            }
            "sort_dir" => {
                let next = if self.config.sort_dir == "asc" {
                    "desc"
                } else {
                    "asc"
                };
                self.config.sort_dir = next.to_string();
                let _ = self.config.save();
                self.rebuild_sorted();
            }
            "update" => self.click_update(),
            "update_check" => self.start_update_check(),
            "theme" => self.set_theme(theme::cycle(&self.config.theme)),
            "settings" => {
                self.settings_open = true;
                self.focus = Some("settings_close");
                self.fetch_server_version();
            }
            // Settings panel.
            "settings_close" => self.close_settings(),
            "theme_menu" => return Some(DeferredAction::ThemeMenu),
            "language_menu" => return Some(DeferredAction::LanguageMenu),
            "clear_cache" => {
                if let Ok(dir) = paths::cache_dir() {
                    let _ = crate::api::clear_cache(&dir);
                }
                if let Ok(dir) = paths::covers_dir() {
                    let _ = crate::api::clear_cache(&dir);
                }
                self.toast(t("settings.cache_cleared").to_string());
            }
            "logs_toggle" => {
                self.config.logs = !self.config.logs;
                let _ = self.config.save();
                crate::log::set_enabled(self.config.logs);
            }
            "logs_open" => {
                if let Ok(dir) = paths::logs_dir() {
                    let _ = std::fs::create_dir_all(&dir);
                    std::thread::spawn(move || win::shell_open(&dir.to_string_lossy()));
                }
            }
            // Another server can need another login.
            "domain_edit" => self.show_login(),
            "logout" => self.logout(),
            // Track list and player bar.
            "tracks" => {
                if let Some(id) = self.catalog.selected {
                    if self.player.track() == Some(id) && self.player.is_playing() {
                        self.preview_open = true;
                    } else if self.player.track() == Some(id) {
                        self.toggle_play();
                    } else {
                        self.play_track(id, 0.0);
                    }
                }
            }
            "jump" => self.scroll_to_current(),
            "preview" => self.preview_open = false,
            "cover" => self.preview_open = !self.preview_open,
            "prev" => self.next_track(-1),
            "play" => self.toggle_play(),
            "next" => self.next_track(1),
            "repeat" => {
                let next = match self.config.repeat.as_str() {
                    "off" => "all",
                    "all" => "one",
                    _ => "off",
                };
                self.config.repeat = next.to_string();
                let _ = self.config.save();
            }
            "shuffle" => {
                self.config.shuffle = !self.config.shuffle;
                let _ = self.config.save();
            }
            "mute" => {
                self.config.muted = !self.is_muted();
                if !self.config.muted && self.config.volume <= 0.001 {
                    self.config.volume = 1.0;
                }
                self.player.set_volume(if self.config.muted {
                    0.0
                } else {
                    self.config.volume
                });
                let _ = self.config.save();
            }
            _ => {
                if let Some(url) = self.link_url(id) {
                    std::thread::spawn(move || win::shell_open(&url));
                }
            }
        }
        None
    }

    /// Screen point under the left edge of a control, where its menu opens.
    pub(super) fn menu_origin(&self, id: &str) -> (i32, i32) {
        let rect = self.layout.buttons.get(id).unwrap_or_default();
        win::client_to_screen(
            self.hwnd,
            (rect.l * self.scale) as i32,
            ((rect.b + 2.0) * self.scale) as i32,
        )
    }

    /// Address behind a text link.
    pub(super) fn link_url(&self, id: &str) -> Option<String> {
        let server = self.server_version.as_ref();
        let url = match id {
            "version" | "app_version" => update::release_url(),
            "app_commit" if update::commit() != "dev" => update::commit_url(),
            "server_version" => server?.tag_url.clone(),
            "server_commit" => server?.commit_url.clone(),
            _ => return None,
        };
        // The server sends two of them, and the shell also starts programs.
        url.starts_with("https://").then_some(url)
    }

    pub(super) fn on_close(&mut self) {
        crate::log::write("exit");
        // Remember where the user stopped before the window goes away.
        self.persist_playback();
        let _ = self.config.save();
        if self.player.is_playing() {
            self.player.stop();
        }
    }
}
