#![windows_subsystem = "windows"]
//! Soundmini Player: a native Windows client (Direct2D, no WebView) for the
//! Soundmini music library, following the PWA layout and the host utility's
//! install/update conventions.

#[cfg(windows)]
mod api;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod auth;
#[cfg(windows)]
mod config;
#[cfg(windows)]
mod covers;
#[cfg(windows)]
mod dialog;
#[cfg(windows)]
mod i18n;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod log;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod picker;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod validate;
#[cfg(windows)]
mod widgets;
#[cfg(windows)]
mod win;
#[cfg(windows)]
mod win_frame;

/// Command line: `--uri <soundmini://...>` (the scheme callback),
/// `uninstall [--quiet] [--yes]`.
#[cfg(windows)]
fn main() {
    const VERSION: &str = env!("SOUNDMINI_VERSION");
    const COMMIT: &str = match option_env!("SOUNDMINI_COMMIT") {
        Some(value) if !value.is_empty() => value,
        _ => "dev",
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(rest) = args.iter().position(|a| a == "--uri") {
        if let Some(uri) = args.get(rest + 1) {
            let saved = auth::parse_callback(uri)
                .is_some_and(|token| store_token_from_callback(&token).is_ok());
            log::init(config::Config::load_default().logs);
            log::write(if saved {
                "login: the browser returned a token"
            } else {
                "login: the browser returned no token"
            });
            win::post_uri_received(saved);
        }
        return;
    }
    win::use_per_monitor_dpi();
    i18n::apply(&config::Config::load_default().language);
    if args.first().map(|a| a == "uninstall").unwrap_or(false) {
        let quiet = args.iter().any(|a| a == "--quiet");
        let yes = args.iter().any(|a| a == "--yes");
        std::process::exit(ui::run_uninstall(quiet, yes));
    }
    let _ = ui::run(VERSION, COMMIT);
}

/// The scheme callback may arrive while the app is closed: store the token in
/// the config so the next start finds it.
#[cfg(windows)]
fn store_token_from_callback(token: &str) -> anyhow::Result<()> {
    let mut config = config::Config::load_default();
    config.set_token(token)?;
    config.save()
}

#[cfg(not(windows))]
fn main() {
    // Windows-only client; other targets build an empty binary.
}
