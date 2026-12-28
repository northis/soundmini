//! `soundmini check-keys`: the Yandex Music token and the YouTube Music cookies.

use crate::console::{ask_yes, interactive_ok};
use crate::{init, style, win};
use anyhow::Result;
use soundmini_core::config::Config;

/// `soundmini check-keys`: verify the Yandex Music token and the YouTube Music
/// cookies, and offer to replace only what stopped working.
pub(crate) async fn check_keys(env_file: &std::path::Path) -> Result<()> {
    let config = Config::load(None, false).or_else(|_| Config::load(Some(env_file), false))?;
    let mut to_replace: Vec<&'static str> = Vec::new();

    match config.yandex_token.as_deref() {
        None if config.playlist_url.is_none() => println!(
            "{} not used (no playlist to import)",
            style::heading("Yandex Music:")
        ),
        None => {
            println!(
                "{} {}",
                style::heading("Yandex Music:"),
                style::warn("no token")
            );
            to_replace.push("token");
        }
        Some(token) => match yandex_probe(token).await {
            Ok(()) => println!("{} {}", style::heading("Yandex Music:"), style::ok("ok")),
            Err(err) => {
                println!("{} {}", style::heading("Yandex Music:"), style::warn(&err));
                to_replace.push("token");
            }
        },
    }

    if config.ytdlp_cookies.is_some() || config.ytdlp_cookies_bundle.is_some() {
        match yt_probe() {
            Ok(()) => println!("{} {}", style::heading("YouTube Music:"), style::ok("ok")),
            Err(err) => {
                println!("{} {}", style::heading("YouTube Music:"), style::warn(&err));
                to_replace.push("cookies");
            }
        }
    } else {
        println!(
            "{} {}",
            style::heading("YouTube Music:"),
            style::warn("no cookies (lower-bitrate fallback needs them)")
        );
    }

    if to_replace.is_empty() {
        println!("All keys work.");
        return Ok(());
    }
    if !interactive_ok() {
        println!(
            "{} {}",
            style::warn("Expired or missing:"),
            to_replace.join(", ")
        );
        println!("Run `soundmini check-keys` in a terminal to replace them.");
        return Ok(());
    }
    println!();
    if ask_yes("Replace the broken keys now?", true)? {
        let mode = init::detect_mode(env_file);
        let mut map = init::read_env_file(env_file);
        for key in to_replace {
            match key {
                "token" => {
                    print!("New Yandex Music token (not shown): ");
                    use std::io::Write;
                    std::io::stdout().flush()?;
                    let value = win::read_secret_line()?;
                    let value = value.trim();
                    if value.is_empty() {
                        continue;
                    }
                    map.remove("API_KEY");
                    map.insert("YANDEX_TOKEN".into(), init::protect_secret(value, &mode)?);
                }
                "cookies" => {
                    print!("Path to the new cookies.txt (or 'bundle'): ");
                    use std::io::Write;
                    std::io::stdout().flush()?;
                    let value = win::read_plain_line()?.trim().to_string();
                    if value.is_empty() {
                        continue;
                    }
                    if value == "bundle" {
                        init::run_init(
                            env_file,
                            init::InitOptions {
                                set: Some("cookies".into()),
                                value: Some("bundle".into()),
                                unset: false,
                                quiet: false,
                                yes: false,
                            },
                        )?;
                        continue;
                    }
                    if std::path::Path::new(&value).is_file() {
                        let text = std::fs::read_to_string(&value)?;
                        map.remove("YTDLP_COOKIES");
                        map.insert(
                            "YTDLP_COOKIES_BUNDLE".into(),
                            init::protect_secret(&text, &mode)?,
                        );
                    } else {
                        eprintln!("cookies file not found: {value}");
                    }
                }
                _ => {}
            }
        }
        init::write_env_file(env_file, &map)?;
        println!("Saved {}.", env_file.display());
    }
    Ok(())
}

async fn yandex_probe(token: &str) -> Result<(), String> {
    let client = soundmini_core::yandex::YandexClient::new(token).map_err(|e| e.to_string())?;
    client
        .search_tracks("test", 1)
        .await
        .map(|_| ())
        .map_err(|e| format!("token is not valid: {e}"))
}

fn yt_probe() -> Result<(), String> {
    let search = soundmini_ytmusic::YtSearch::from_env();
    match search.search("test", 1) {
        Ok(list) if !list.is_empty() => Ok(()),
        Ok(_) => Err("no results (cookies may be expired)".into()),
        Err(err) => Err(format!("cookies are not valid: {err}")),
    }
}
