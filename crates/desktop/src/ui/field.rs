//! The text field: caret, selection, editing keys and its menu.

use super::clipboard::{copy_selection, read_clipboard_text};
use super::keyboard::key_down;
use super::layout::is_field;
use super::popup_menu::{popup_menu, MenuItem};
use super::window::lparam_xy;
use super::{App, Screen};
use crate::i18n::t;
use crate::paint::{Paint, Rect};
use crate::theme::Palette;
use crate::{widgets, win};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL;

/// Font size of the text fields.
pub(super) const FIELD_FONT: f32 = 13.0;

/// Commands of the text field's context menu.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum FieldCommand {
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

/// Which commands of the field menu apply right now; the rest are greyed out.
#[derive(Clone, Copy)]
pub(super) struct FieldMenuState {
    selection: bool,
    paste: bool,
    select_all: bool,
}

/// The menu of a text field, with the items and order of the Windows edit control.
pub(super) fn show_field_menu(
    hwnd: HWND,
    x: i32,
    y: i32,
    enabled: FieldMenuState,
) -> Option<FieldCommand> {
    let commands = [
        Some((
            FieldCommand::Cut,
            t("edit.cut"),
            "Ctrl+X",
            enabled.selection,
        )),
        Some((
            FieldCommand::Copy,
            t("edit.copy"),
            "Ctrl+C",
            enabled.selection,
        )),
        Some((
            FieldCommand::Paste,
            t("edit.paste"),
            "Ctrl+V",
            enabled.paste,
        )),
        Some((
            FieldCommand::Delete,
            t("edit.delete"),
            "Del",
            enabled.selection,
        )),
        None,
        Some((
            FieldCommand::SelectAll,
            t("edit.select_all"),
            "Ctrl+A",
            enabled.select_all,
        )),
    ];
    let items = commands.map(|command| {
        command.map(|(_, label, key, enabled)| MenuItem {
            label: format!("{label}\t{key}"),
            enabled,
            checked: false,
        })
    });
    let index = popup_menu(hwnd, x, y, &items)?;
    commands[index].map(|command| command.0)
}

impl App {
    /// The focused text field with its caret.
    pub(super) fn focused_field(
        &mut self,
    ) -> Option<(&mut String, &mut widgets::TextCursor, &Paint)> {
        match (self.screen, self.focus) {
            (Screen::Install, Some("install_dir")) => {
                Some((&mut self.install.dir, &mut self.install.cursor, &self.paint))
            }
            (Screen::Login, Some("domain_field")) => {
                Some((&mut self.login.domain, &mut self.login.cursor, &self.paint))
            }
            _ => None,
        }
    }

    /// The text of the focused field changed: refresh what depends on it.
    fn field_changed(&mut self) {
        if self.screen == Screen::Install {
            self.install.dir_changed();
        } else {
            self.login.error = None;
        }
    }

    /// Restart the blink with the caret visible.
    pub(super) fn show_caret(&mut self) {
        self.caret_blink = Some(std::time::Instant::now());
        self.invalidate();
    }

    /// Put the caret at the clicked character. A second press within the
    /// double-click time selects the word, a press with Shift extends.
    pub(super) fn press_field(&mut self, mx: f32) {
        let double = self.pointer.press_field();
        let left = self.layout.field_text.l;
        if let Some((text, cursor, paint)) = self.focused_field() {
            let rel_x = mx - left + cursor.scroll_x;
            let weight = DWRITE_FONT_WEIGHT_NORMAL;
            if double {
                let index = cursor.index_from_x(paint, text, FIELD_FONT, weight, rel_x);
                cursor.select_word_at(text, index);
            } else if key_down(0x10) {
                cursor.drag_to(paint, text, FIELD_FONT, weight, rel_x);
            } else {
                cursor.set_from_click(paint, text, FIELD_FONT, weight, rel_x);
                cursor.begin_selection();
            }
        }
        self.show_caret();
    }

    /// Where to open the text field menu for a WM_CONTEXTMENU, in screen pixels,
    /// and which commands apply. None when the request is not for a field.
    pub(super) fn field_menu_at(&mut self, lparam: LPARAM) -> Option<(i32, i32, FieldMenuState)> {
        use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
        let origin = win::client_to_screen(self.hwnd, 0, 0);
        let (x, y) = if lparam.0 == -1 {
            // From the keyboard: open under the field that has the focus.
            self.focus
                .filter(|id| is_field(id))
                .map(|id| self.menu_origin(id))?
        } else {
            let (x, y) = lparam_xy(lparam);
            let id = self.layout.buttons.at(
                (x - origin.0 as f32) / self.scale,
                (y - origin.1 as f32) / self.scale,
            );
            self.focus = Some(id.filter(|id| is_field(id))?);
            (x as i32, y as i32)
        };
        self.show_caret();
        let (text, cursor, _) = self.focused_field()?;
        let selection = cursor.selection(text);
        let len = text.chars().count();
        let unicode = windows::Win32::System::Ole::CF_UNICODETEXT.0 as u32;
        let state = FieldMenuState {
            selection: selection.is_some(),
            paste: unsafe { IsClipboardFormatAvailable(unicode) }.is_ok(),
            select_all: len > 0 && selection != Some((0, len)),
        };
        Some((x, y, state))
    }

    /// Apply a command of the text field menu or its shortcut.
    pub(super) fn apply_field_command(&mut self, command: FieldCommand) {
        let Some((text, cursor, _)) = self.focused_field() else {
            return;
        };
        let selection = cursor.selection(text);
        let changed = match command {
            FieldCommand::Cut => {
                copy_selection(text, selection);
                cursor.delete_selection(text)
            }
            FieldCommand::Copy => {
                copy_selection(text, selection);
                false
            }
            FieldCommand::Paste => match read_clipboard_text() {
                Some(input) => {
                    cursor.insert_str(text, input.trim());
                    true
                }
                None => false,
            },
            FieldCommand::Delete => cursor.delete_selection(text),
            FieldCommand::SelectAll => {
                cursor.select_all(text);
                false
            }
        };
        if changed {
            self.field_changed();
        }
        self.show_caret();
    }

    pub(super) fn on_char(&mut self, ch: Option<char>) {
        let Some(ch) = ch.filter(|ch| !ch.is_control()) else {
            return;
        };
        if let Some((text, cursor, _)) = self.focused_field() {
            cursor.insert_char(text, ch);
            self.field_changed();
            self.show_caret();
        }
    }

    /// Handle an editing key of the focused text field. Returns true when the
    /// key was consumed.
    pub(super) fn edit_field_key(&mut self, vk: u16) -> bool {
        let ctrl = key_down(0x11);
        let shift = key_down(0x10);
        let Some((text, cursor, _)) = self.focused_field() else {
            return false;
        };
        let mut changed = false;
        match vk {
            0x08 => changed = cursor.backspace(text, ctrl),
            0x2E => changed = cursor.delete_forward(text),
            0x25 => cursor.move_left(text, shift, ctrl),
            0x27 => cursor.move_right(text, shift, ctrl),
            0x24 => cursor.move_home(shift),
            0x23 => cursor.move_end(text, shift),
            0x41 | 0x43 | 0x56 | 0x58 if ctrl => {
                self.apply_field_command(match vk {
                    0x41 => FieldCommand::SelectAll,
                    0x43 => FieldCommand::Copy,
                    0x56 => FieldCommand::Paste,
                    _ => FieldCommand::Cut,
                });
                return true;
            }
            _ => return false,
        }
        if changed {
            self.field_changed();
        }
        self.show_caret();
        true
    }

    pub(super) fn draw_field(
        &mut self,
        id: &'static str,
        rect: Rect,
        placeholder: &str,
        error: bool,
        p: Palette,
    ) {
        let blink_on = self
            .caret_blink
            .is_none_or(|at| at.elapsed().as_millis() % 1060 < 620);
        let (text, cursor) = if id == "install_dir" {
            (&self.install.dir, &mut self.install.cursor)
        } else {
            (&self.login.domain, &mut self.login.cursor)
        };
        self.layout.field_text = widgets::text_field(
            &self.paint,
            &p,
            rect,
            &widgets::FieldState {
                text,
                placeholder,
                focused: self.focus == Some(id) && win::has_focus(self.hwnd),
                hovered: self.pointer.over() == Some(id),
                error,
                blink_on,
                font_size: FIELD_FONT,
            },
            cursor,
        );
        if !self.install.is_running() {
            self.layout.buttons.insert(id, rect);
        }
    }
}
