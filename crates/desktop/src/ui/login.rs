//! The login screen, the session and the logout.

use super::jobs::{send_job, Job};
use super::{App, Screen};
use crate::config::Config;
use crate::paint::Rect;
use crate::theme::Palette;
use crate::widgets::Variant;
use crate::{auth, config, widgets, win};
use anyhow::Result;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};

/// What the user entered on the login screen, and the progress.
#[derive(Default)]
pub(super) struct LoginForm {
    pub(super) domain: String,
    pub(super) cursor: widgets::TextCursor,
    /// The browser is open, its token is not here yet.
    waiting: bool,
    /// The first request to the server is on its way.
    connecting: bool,
    pub(super) error: Option<String>,
}

impl LoginForm {
    /// Start again with the caret after the *domain*.
    fn reset(&mut self, domain: &str) {
        self.waiting = false;
        self.error = None;
        self.domain = domain.to_string();
        self.cursor.move_end(&self.domain, false);
    }
}

impl App {
    /// After install or a successful login: ask the server what it has.
    pub(super) fn after_install_or_login(&mut self) {
        self.login.waiting = false;
        self.login.error = None;
        if self.config.domain.trim().is_empty() {
            self.show_login();
            return;
        }
        self.screen = Screen::Library;
        self.focus = None;
        if let Some(token) = self.config.plain_token() {
            if let Some(claims) = auth::decode_claims(&token) {
                if auth::is_expired(&claims, chrono::Utc::now().timestamp()) {
                    self.show_login();
                    self.login.error = Some("Сессия истекла. Войдите снова.".to_string());
                    return;
                }
                self.logged_in_email = claims.email;
            }
        }
        self.api.apply(&self.config);
        self.start_reload();
        self.server_version = None;
        self.fetch_server_version();
    }

    /// Open the login screen with the caret in the domain field.
    pub(super) fn show_login(&mut self) {
        self.screen = Screen::Login;
        self.settings_open = false;
        self.playlist_menu = None;
        self.login.reset(&self.config.domain);
        self.focus = Some("domain_field");
        self.caret_blink = Some(std::time::Instant::now());
    }

    pub(super) fn require_login(&mut self) {
        crate::log::write("login: the session ended");
        self.config.clear_token();
        let _ = self.config.save();
        self.api.apply(&self.config);
        self.logged_in_email = None;
        self.show_login();
        self.login.error = Some("Сессия истекла. Войдите снова.".to_string());
    }

    pub(super) fn do_login(&mut self) {
        let domain = config::server_address(&self.login.domain);
        if domain.is_empty() {
            self.login.error = Some("Укажите адрес сервера".to_string());
            return;
        }
        self.config.domain = domain.clone();
        // Wait for a new token; an old one may belong to another domain.
        self.config.clear_token();
        let _ = self.config.save();
        self.api.apply(&self.config);
        self.login.error = None;
        self.login.connecting = true;
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            send_job(hwnd, Job::ServerOpen(domain, api.is_open()));
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    /// A server in a trusted network has no login; else the browser opens it.
    pub(super) fn server_answered(&mut self, domain: &str, open: Result<bool>) {
        self.login.connecting = false;
        if self.screen != Screen::Login || domain != self.config.domain {
            return;
        }
        match open {
            Ok(true) => self.after_install_or_login(),
            // The token must not travel without HTTPS.
            Ok(false) if self.config.base_url().starts_with("http://") => {
                self.login.error = Some("По этому адресу нет сервера Soundmini.".to_string());
            }
            Ok(false) => self.login_in_browser(),
            Err(err) => self.login.error = Some(format!("Нет связи с сервером. {err}")),
        }
    }

    fn login_in_browser(&mut self) {
        let waiting = std::mem::replace(&mut self.login.waiting, true);

        // The browser returns the token through `soundmini://callback`, handled
        // by `--uri`.
        let url = auth::login_url(&self.config.base_url());
        // Off the UI thread: the shell may pump messages while the App is borrowed.
        std::thread::spawn(move || auth::open_login(&url));
        if !waiting {
            self.swing_to_login();
        }
    }

    /// The browser called the app back, but without a token.
    pub(super) fn login_returned_nothing(&mut self) {
        if self.screen == Screen::Login {
            self.login.waiting = false;
            self.login.error = Some(
                "Браузер не передал данные входа. Возможно, сервер Soundmini нужно обновить."
                    .to_string(),
            );
            self.invalidate();
        }
    }

    /// Wait in the background for the token to land in the config file.
    fn swing_to_login(&mut self) {
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            for _ in 0..600 {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                let config = Config::load_default();
                if config.token.is_some() {
                    send_job(hwnd, Job::TokenChanged);
                    win::wake(hwnd, win::WM_SMP_DATA);
                    return;
                }
            }
        });
    }

    pub(super) fn logout(&mut self) {
        crate::log::write("login: logged out");
        self.config.clear_token();
        self.config.remember_playback(
            self.catalog.playlist_id(),
            self.player.track().unwrap_or(0),
            self.player.position(None),
        );
        let _ = self.config.save();
        self.player.clear();
        self.logged_in_email = None;
        self.api.apply(&self.config);
        self.show_login();
    }

    pub(super) fn draw_login(&mut self, p: Palette, size: (f32, f32)) {
        let (w, h) = size;
        self.layout.buttons.clear();
        let card_w = 460.0f32.min(w - 40.0);
        let card_h = 300.0f32.min(h - 40.0);
        let card = Rect::new(
            (w - card_w) / 2.0,
            (h - card_h) / 2.0,
            (w + card_w) / 2.0,
            (h + card_h) / 2.0,
        );
        self.paint.fill_round(card, 14.0, p.panel);
        self.paint.stroke_round(card, 14.0, p.border, 1.0);
        self.draw_clef(
            Rect::new(card.l + 24.0, card.t + 24.0, card.l + 64.0, card.t + 64.0),
            p,
        );
        self.paint.text(
            "Soundmini Player",
            Rect::new(card.l + 76.0, card.t + 22.0, card.r - 24.0, card.t + 48.0),
            19.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_wrap(
            "Укажите адрес сервера. Если нужен вход, откроется браузер",
            Rect::new(card.l + 76.0, card.t + 51.0, card.r - 24.0, card.t + 86.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        let label = Rect::new(card.l + 24.0, card.t + 96.0, card.r - 24.0, card.t + 116.0);
        self.paint.text(
            "Адрес сервера",
            label,
            12.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let field = Rect::new(card.l + 24.0, card.t + 120.0, card.r - 24.0, card.t + 158.0);
        self.draw_field("domain_field", field, "192.168.0.1:8765", false, p);
        if let Some(err) = self.login.error.clone() {
            self.paint.text_wrap(
                &err,
                Rect::new(card.l + 24.0, card.t + 166.0, card.r - 24.0, card.b - 66.0),
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.danger,
            );
        } else if self.login.waiting {
            self.paint.text(
                "Ожидаем вход в браузере…",
                Rect::new(card.l + 24.0, card.t + 166.0, card.r - 24.0, card.t + 186.0),
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.muted,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
        }
        let ok = Rect::new(card.l + 24.0, card.b - 60.0, card.r - 24.0, card.b - 20.0);
        // The browser window may be closed without a login, so the button stays
        // enabled while the app waits.
        let label = if self.login.connecting {
            "Подключение…"
        } else if self.login.waiting {
            "Открыть браузер ещё раз"
        } else {
            "Подключиться"
        };
        self.draw_button(
            "login_submit",
            ok,
            label,
            (Variant::Accent, 14.0),
            !self.login.connecting && !self.login.domain.trim().is_empty(),
            p,
        );
    }
}
