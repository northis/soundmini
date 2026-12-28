//! Keyboard input outside the text fields.

use super::actions::DeferredAction;
use super::layout::is_field;
use super::track_list::ROW_H;
use super::{App, Screen};

/// Is the key (virtual-key code) held down right now?
pub(super) fn key_down(vk: u16) -> bool {
    unsafe {
        windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk as i32) as u16 & 0x8000 != 0
    }
}

impl App {
    /// Handle a key press. *repeat* is true while the key is held down.
    pub(super) fn on_key(&mut self, vk: u16, repeat: bool) -> Option<DeferredAction> {
        self.invalidate();
        if self.playlist_menu.is_some() {
            self.playlist_menu_key(vk, repeat);
            return None;
        }
        if self.edit_field_key(vk) {
            return None;
        }
        let library = self.screen == Screen::Library && !self.settings_open;
        let focus = self
            .focus
            .filter(|id| self.layout.buttons.get(id).is_some() && !is_field(id));
        // In the player a clicked button does not keep Space and Enter.
        let button = focus.filter(|_| self.focus_visible || !library);
        match vk {
            // Tab.
            0x09 => {
                self.focus = self.layout.buttons.next(self.focus, key_down(0x10));
                self.focus_visible = true;
                if let Some((text, cursor, _)) = self.focused_field() {
                    cursor.select_all(text);
                    self.show_caret();
                }
            }
            // Enter: the focused button, else the main button of the screen.
            0x0D if !repeat => {
                let main = match self.screen {
                    Screen::Install => "dialog_ok",
                    Screen::Login => "login_submit",
                    Screen::Library => "tracks",
                };
                let id = button.unwrap_or(main);
                if self.layout.buttons.get(id).is_some() {
                    return self.activate_control(id);
                }
            }
            // Space.
            0x20 if !repeat => match button {
                Some(id) if id != "tracks" => return self.activate_control(id),
                _ if library => self.toggle_play(),
                _ => {}
            },
            // Escape.
            0x1B => {
                if self.settings_open {
                    self.close_settings();
                } else if self.preview_open {
                    self.preview_open = false;
                } else {
                    self.focus = None;
                }
            }
            // Left, Right on a slider.
            0x25 | 0x27 => {
                let sign = if vk == 0x25 { -1.0 } else { 1.0 };
                match focus {
                    Some("seek") => self.seek_to(self.position() + sign * 5.0),
                    Some("volume") => self.set_volume(self.config.volume + sign as f32 * 0.05),
                    _ => {}
                }
            }
            // Page Up, Page Down, End, Home, Up, Down in the track list.
            0x21..=0x24 | 0x26 | 0x28 if library && !self.preview_open => {
                let page = (self.layout.list.h() / ROW_H).max(1.0) as i32;
                self.focus = Some("tracks");
                self.focus_visible = true;
                self.move_selection(match vk {
                    0x21 => -page,
                    0x22 => page,
                    0x23 => i32::MAX,
                    0x24 => -i32::MAX,
                    0x26 => -1,
                    _ => 1,
                });
            }
            _ => {}
        }
        None
    }
}
