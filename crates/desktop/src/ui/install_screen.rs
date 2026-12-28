//! The install screen.

use super::jobs::{send_job, Job};
use super::App;
use crate::i18n::{t, tf};
use crate::paint::Rect;
use crate::theme::Palette;
use crate::widgets::Variant;
use crate::{i18n, install, paths, theme, update, validate, widgets, win};
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};

/// What the user entered on the install screen, and the progress.
pub(super) struct InstallForm {
    pub(super) dir: String,
    pub(super) cursor: widgets::TextCursor,
    path_check: validate::PathCheck,
    desktop_shortcut: bool,
    running: bool,
    error: Option<String>,
    /// The Browse button was pressed: the folder picker runs from the
    /// message loop, not from inside the window procedure (a modal shell
    /// dialog shown from a WndProc re-enters the window code on the stack).
    browse_requested: bool,
}

impl InstallForm {
    pub(super) fn new() -> InstallForm {
        let dir = default_install_dir_text();
        InstallForm {
            path_check: validate::validate(&dir),
            dir,
            cursor: widgets::TextCursor::new(),
            desktop_shortcut: true,
            running: false,
            error: None,
            browse_requested: false,
        }
    }

    pub(super) fn is_running(&self) -> bool {
        self.running
    }

    /// The folder changed: check it again.
    pub(super) fn dir_changed(&mut self) {
        self.error = None;
        self.path_check = validate::validate(&self.dir);
    }

    pub(super) fn toggle_desktop_shortcut(&mut self) {
        self.desktop_shortcut = !self.desktop_shortcut;
    }

    pub(super) fn request_browse(&mut self) {
        self.browse_requested = true;
    }

    pub(super) fn fail(&mut self, error: String) {
        self.running = false;
        self.error = Some(error);
    }
}

/// The default install folder as text for the field.
fn default_install_dir_text() -> String {
    paths::default_install_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl App {
    /// Take the pending Browse request (cleared when read).
    pub(super) fn take_pending_browse(&mut self) -> Option<(HWND, String)> {
        if !self.install.browse_requested {
            return None;
        }
        self.install.browse_requested = false;
        Some((self.hwnd, self.install.dir.clone()))
    }

    /// Sync the folder dialog result back into the field.
    pub(super) fn browse_for_folder(&mut self, picked: windows::core::Result<Option<PathBuf>>) {
        match picked {
            Ok(Some(dir)) => {
                self.install.dir = paths::install_dir_in(dir).to_string_lossy().to_string();
                self.install.cursor.clamp_to(&self.install.dir);
                self.install.dir_changed();
            }
            Ok(None) => {}
            Err(err) => {
                self.install.error = Some(tf("install.dialog_failed", &[("error", &err)]));
            }
        }
    }

    pub(super) fn do_install(&mut self) {
        // The validated path has its `%VAR%` parts expanded, the field text does not.
        let validate::PathCheck::Ok(dir) = self.install.path_check.clone() else {
            return;
        };
        self.install.running = true;
        self.focus = None;
        self.install.error = None;
        let desktop = self.install.desktop_shortcut;
        let hwnd = self.hwnd.0 as isize;
        // Off the UI thread, so the window shows the progress at once.
        std::thread::spawn(move || {
            let result = install::install_into(&dir, update::current_version());
            if let (Ok(exe), true) = (&result, desktop) {
                let _ = install::create_desktop_shortcut(&dir, exe);
            }
            send_job(hwnd, Job::Installed(result));
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    /// The language and the theme in the top right corner of the *card*.
    fn draw_install_options(&mut self, card: Rect, p: Palette) {
        let enabled = !self.install.running;
        let (top, bottom) = (card.t + 16.0, card.t + 46.0);
        let theme = Rect::new(card.r - 24.0 - 34.0, top, card.r - 24.0, bottom);
        let names = i18n::LANGUAGES.each_ref().map(|language| language.name);
        let right = theme.l - 8.0;
        let left = right - widgets::button_width(&self.paint, &names, 12.5, 80.0);
        let language = Rect::new(left, top, right, bottom);
        let name = i18n::current().name;
        let style = (Variant::Default, 12.5);
        self.draw_button("language_menu", language, name, style, enabled, p);
        let sun_moon = theme::cycle_icon(&self.config.theme);
        let style = (Variant::Default, 14.0);
        self.draw_button("theme", theme, sun_moon, style, enabled, p);
    }

    pub(super) fn draw_install(&mut self, p: Palette, size: (f32, f32)) {
        let (w, h) = size;
        self.layout.buttons.clear();
        let card_w = 600.0f32.min(w - 40.0);
        let card_h = 440.0f32.min(h - 40.0);
        let card = Rect::new(
            (w - card_w) / 2.0,
            (h - card_h) / 2.0,
            (w + card_w) / 2.0,
            (h + card_h) / 2.0,
        );
        self.paint.fill_round(card, 14.0, p.panel);
        self.paint.stroke_round(card, 14.0, p.border, 1.0);
        self.draw_clef(
            Rect::new(card.l + 24.0, card.t + 24.0, card.l + 66.0, card.t + 66.0),
            p,
        );
        self.draw_install_options(card, p);
        self.paint.text(
            "Soundmini Player",
            Rect::new(card.l + 78.0, card.t + 22.0, card.r - 24.0, card.t + 50.0),
            20.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_wrap(
            t("install.note"),
            Rect::new(card.l + 78.0, card.t + 51.0, card.r - 24.0, card.t + 86.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );

        // Install path: label, editable field, browse button, inline error.
        let dir_label = Rect::new(card.l + 24.0, card.t + 92.0, card.r - 24.0, card.t + 112.0);
        self.paint.text(
            t("install.folder"),
            dir_label,
            12.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let browse_w = widgets::button_width(&self.paint, &[t("install.browse")], 13.0, 92.0);
        let field_rect = Rect::new(
            card.l + 24.0,
            card.t + 114.0,
            card.r - 24.0 - browse_w - 8.0,
            card.t + 150.0,
        );
        let browse_rect = Rect::new(
            field_rect.r + 8.0,
            field_rect.t,
            card.r - 24.0,
            field_rect.b,
        );
        let path_error = matches!(
            self.install.path_check,
            validate::PathCheck::Invalid(_)
                | validate::PathCheck::NeedsElevation(_)
                | validate::PathCheck::NotAFolder
                | validate::PathCheck::NotWritable(_)
                | validate::PathCheck::Empty
        );
        self.draw_field(
            "install_dir",
            field_rect,
            t("install.folder_example"),
            path_error,
            p,
        );
        self.draw_button(
            "browse",
            browse_rect,
            t("install.browse"),
            (Variant::Default, 13.0),
            !self.install.running,
            p,
        );

        // Inline validation message under the field, wrapped over two lines.
        let error_text = self
            .install
            .error
            .clone()
            .or_else(|| self.install.path_check.message());
        if let Some(message) = error_text {
            self.paint.text_wrap(
                &message,
                Rect::new(card.l + 24.0, card.t + 156.0, card.r - 24.0, card.t + 200.0),
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.danger,
            );
        }

        // Desktop shortcut checkbox.
        let checkbox_rect = Rect::new(card.l + 24.0, card.t + 212.0, card.r - 24.0, card.t + 240.0);
        let toggle_state = self.control_state("desktop_toggle", !self.install.running);
        widgets::checkbox(
            &self.paint,
            &p,
            checkbox_rect,
            self.install.desktop_shortcut,
            toggle_state,
        );
        self.paint.text(
            t("install.desktop_shortcut"),
            Rect::new(
                card.l + 24.0 + 26.0,
                card.t + 212.0,
                card.r - 24.0,
                card.t + 240.0,
            ),
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            if toggle_state == widgets::State::Disabled {
                p.muted
            } else {
                p.text
            },
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        if !self.install.running {
            self.layout.buttons.insert("desktop_toggle", checkbox_rect);
        }
        self.paint.text_wrap(
            t("install.shortcuts_note"),
            Rect::new(card.l + 24.0, card.t + 242.0, card.r - 24.0, card.t + 274.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );

        // Install button: disabled while installing or while the path is bad.
        let can_install = !self.install.running && self.install.path_check.is_ok();
        let ok_labels = [t("install.start"), t("install.running")];
        let ok_w = widgets::button_width(&self.paint, &ok_labels, 14.0, 170.0);
        let ok_r = card.r - 24.0;
        let ok_rect = Rect::new(ok_r - ok_w, card.b - 60.0, ok_r, card.b - 20.0);
        let ok_label = ok_labels[usize::from(self.install.running)];
        self.draw_button(
            "dialog_ok",
            ok_rect,
            ok_label,
            (Variant::Accent, 14.0),
            can_install,
            p,
        );
    }
}
