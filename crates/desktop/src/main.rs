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
mod dialog;
#[cfg(windows)]
mod folderpicker;
#[cfg(windows)]
mod install;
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
            if let Some(token) = auth::parse_callback(uri) {
                let _ = store_token_from_callback(&token);
                // A running window picks the token up on its next frame.
                let _ = win::post_uri_received();
                return;
            }
        }
        return;
    }
    if let Some(rest) = args.iter().position(|a| a == "--pick-folder") {
        // Helper mode: show the standard folder dialog in this short-lived
        // process and write the chosen path to the file given after the flag.
        let initial = args.get(rest + 1).cloned().unwrap_or_default();
        let out_file = args.get(rest + 2).cloned().unwrap_or_default();
        std::process::exit(picker::run_dialog_helper(&initial, &out_file));
    }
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
