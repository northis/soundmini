//! The settings panel and the theme.

use super::self_update::UpdateState;
use super::{App, Screen};
use crate::i18n::{self, t, tf};
use crate::paint::{Color, Rect};
use crate::theme::Palette;
use crate::widgets::{icon, Variant};
use crate::{paths, theme, widgets, win};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING,
};

/// Values and labels of the theme setting.
pub(super) fn themes() -> [(&'static str, &'static str); 3] {
    [
        ("system", t("settings.theme_system")),
        ("light", t("settings.theme_light")),
        ("dark", t("settings.theme_dark")),
    ]
}

/// Values and labels of the language setting. Each language has its own name,
/// so that a user finds it in any interface language.
pub(super) fn languages() -> Vec<(&'static str, &'static str)> {
    let system = (i18n::SYSTEM, t("settings.language_system"));
    let known = i18n::LANGUAGES.iter().map(|l| (l.code, l.name));
    std::iter::once(system).chain(known).collect()
}

/// Label of the chosen *value*; the first option is the default one.
fn label_of(options: &[(&'static str, &'static str)], value: &str) -> &'static str {
    let chosen = options.iter().find(|(option, _)| *option == value);
    chosen.unwrap_or(&options[0]).1
}

fn format_bytes(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes < MB {
        tf("size.kb", &[("value", &(bytes / 1024).max(1))])
    } else if bytes < 1024 * MB {
        let value = format!("{:.1}", bytes as f64 / MB as f64);
        tf("size.mb", &[("value", &value)])
    } else {
        let value = format!("{:.2}", bytes as f64 / (1024 * MB) as f64);
        tf("size.gb", &[("value", &value)])
    }
}

impl App {
    pub(super) fn close_settings(&mut self) {
        self.settings_open = false;
        self.focus = Some("settings");
        self.invalidate();
    }

    pub(super) fn set_theme(&mut self, theme: &str) {
        self.config.theme = theme.to_string();
        let _ = self.config.save();
        self.apply_titlebar_theme();
        self.invalidate();
    }

    pub(super) fn set_language(&mut self, language: &str) {
        self.config.language = language.to_string();
        let _ = self.config.save();
        i18n::apply(language);
        // The message about the folder is already a text.
        if self.screen == Screen::Install {
            self.install.dir_changed();
        }
        self.invalidate();
    }

    /// Keep the native title bar in tone with the app theme.
    fn apply_titlebar_theme(&self) {
        let (dark, caption, text) = theme::titlebar_colors(&self.config.theme);
        win::apply_titlebar_theme(self.hwnd, dark, caption, text);
    }

    pub(super) fn draw_settings(&mut self, p: Palette, w: f32, h: f32) {
        // Scrim.
        self.paint
            .fill_rect(Rect::new(0.0, 0.0, w, h), Color(0.0, 0.0, 0.0, 0.35));
        let pw = 440.0f32.min(w - 40.0);
        let ph = 482.0f32.min(h - 40.0);
        let panel = Rect::new(
            (w - pw) / 2.0,
            (h - ph) / 2.0,
            (w + pw) / 2.0,
            (h + ph) / 2.0,
        );
        self.layout.settings = panel;
        self.paint.fill_round(panel, 14.0, p.panel);
        self.paint.stroke_round(panel, 14.0, p.border, 1.0);
        self.paint.text(
            t("settings.title"),
            Rect::new(
                panel.l + 20.0,
                panel.t + 14.0,
                panel.r - 60.0,
                panel.t + 40.0,
            ),
            17.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let close = Rect::new(
            panel.r - 48.0,
            panel.t + 12.0,
            panel.r - 16.0,
            panel.t + 44.0,
        );
        self.draw_button(
            "settings_close",
            close,
            icon::CLOSE,
            (Variant::Ghost, 13.0),
            true,
            p,
        );

        let mut y = panel.t + 56.0;
        let language = label_of(&languages(), &self.config.language);
        let theme = label_of(&themes(), &self.config.theme);
        let usage = paths::cache_dir()
            .map(|d| crate::api::cache_usage(&d) + crate::api::cache_usage(&d.join("covers")))
            .unwrap_or(0);
        let updates = match (self.updater.available(), self.updater.state()) {
            (_, UpdateState::Checking) => t("settings.updates_checking").to_string(),
            (_, UpdateState::Downloading) => t("settings.updates_downloading").to_string(),
            (Some(release), _) => tf(
                "settings.updates_available",
                &[("version", &release.version)],
            ),
            _ if self.updater.is_checked() => t("settings.updates_none").to_string(),
            _ => t("settings.updates").to_string(),
        };
        let update_label = self.update_label();
        let rows = [
            (
                "language_menu",
                tf("settings.language", &[("value", &language)]),
                t("settings.select"),
                true,
            ),
            (
                "theme_menu",
                tf("settings.theme", &[("value", &theme)]),
                t("settings.select"),
                true,
            ),
            (
                "clear_cache",
                tf("settings.cache", &[("size", &format_bytes(usage))]),
                t("settings.cache_clear"),
                usage > 0,
            ),
            (
                "domain_edit",
                tf("settings.server", &[("address", &self.config.domain)]),
                t("settings.server_change"),
                true,
            ),
            (
                "update_check",
                updates,
                t("settings.updates_check"),
                self.updater.is_idle(),
            ),
        ];
        let open_logs = t("settings.log_open");
        let mut actions = vec![open_logs];
        actions.extend(rows.iter().map(|row| row.2));
        actions.extend(update_label.as_deref());
        let action_w = widgets::button_width(&self.paint, &actions, 12.5, 100.0);
        for (id, label, action, enabled) in rows {
            let button = Rect::new(panel.r - 20.0 - action_w, y, panel.r - 20.0, y + 34.0);
            self.paint.text(
                &label,
                Rect::new(panel.l + 20.0, y, button.l - 12.0, y + 34.0),
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.text,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            match &update_label {
                Some(label) if id == "update_check" => self.draw_update_button(button, label, p),
                _ => self.draw_button(id, button, action, (Variant::Default, 12.5), enabled, p),
            }
            y += 42.0;
        }
        let button = Rect::new(panel.r - 20.0 - action_w, y, panel.r - 20.0, y + 34.0);
        let style = (Variant::Default, 12.5);
        let toggle = Rect::new(panel.l + 20.0, y, button.l - 12.0, y + 34.0);
        let state = self.control_state("logs_toggle", true);
        widgets::checkbox(&self.paint, &p, toggle, self.config.logs, state);
        self.paint.text(
            t("settings.log"),
            Rect::new(toggle.l + 26.0, toggle.t, toggle.r, toggle.b),
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.layout.buttons.insert("logs_toggle", toggle);
        self.draw_button("logs_open", button, open_logs, style, true, p);
        y += 42.0;
        // Login status.
        let status = match &self.logged_in_email {
            Some(email) if !email.is_empty() => tf("settings.logged_in_as", &[("email", email)]),
            _ => match self.config.token {
                Some(_) => t("settings.logged_in").to_string(),
                None => t("settings.no_login").to_string(),
            },
        };
        self.paint.text(
            &status,
            Rect::new(panel.l + 20.0, y, panel.r - 20.0, y + 24.0),
            12.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        y += 32.0;
        let logout = Rect::new(panel.l + 20.0, y, panel.r - 20.0, y + 34.0);
        self.draw_button(
            "logout",
            logout,
            t("settings.logout"),
            (Variant::Danger, 13.0),
            self.config.token.is_some(),
            p,
        );
        // The player and the container are updated separately.
        let (version, commit) = &self.version;
        let short: String = commit.chars().take(7).collect();
        let player = (format!("v{version}"), short);
        let server = self.server_version.clone();
        let server = server.map_or(
            (t("settings.no_data").to_string(), String::new()),
            |server| (server.tag, server.short),
        );
        let builds = [
            (t("settings.player"), player, "app_version", "app_commit"),
            (
                t("settings.server_name"),
                server,
                "server_version",
                "server_commit",
            ),
        ];
        let mut top = panel.b - 60.0;
        for (name, (version, commit), version_id, commit_id) in builds {
            let bottom = top + 22.0;
            self.paint.text(
                name,
                Rect::new(panel.l + 20.0, top, panel.l + 76.0, bottom),
                11.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.muted,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let left = panel.l + 76.0;
            let right = self.draw_link(version_id, &version, (left, top, bottom), p);
            if !commit.is_empty() {
                self.draw_link(commit_id, &commit, (right + 12.0, top, bottom), p);
            }
            top = bottom;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_readable() {
        assert_eq!(format_bytes(0), "1 KB");
        assert_eq!(format_bytes(1024 * 1024 * 3 / 2), "1.5 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }
}
