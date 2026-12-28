//! Host utility for the Soundmini library: sync, scan, playlist download, install, update.
#![cfg_attr(not(windows), allow(dead_code))]

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use serde_json::Value;
use soundmini_core::config::Config;
use soundmini_core::db::LibraryStore;
use soundmini_core::library::{LibraryScanner, ScanReport};
use soundmini_core::settings::WebSettings;
use soundmini_core::sync::{run_sync, TagSpec};
use soundmini_core::ytmusic::{which, YtSearch};
use std::path::{Path, PathBuf};

mod init;
mod install;
mod style;
mod update;
#[cfg(windows)]
mod win;
#[cfg(not(windows))]
#[path = "win_stub.rs"]
mod win;

/// The built version. CI sets SOUNDMINI_VERSION from the release tag, so the
/// binary reports the tag version even when Cargo.toml still holds the dev one.
pub const VERSION: &str = env!("SOUNDMINI_VERSION");
pub const COMMIT: &str = match option_env!("SOUNDMINI_COMMIT") {
    Some(c) => c,
    None => "dev",
};

#[derive(Parser)]
#[command(
    name = "soundmini",
    version = VERSION,
    about = "Soundmini library utility",
    styles = styles(),
    color = style::clap_color()
)]
struct Cli {
    #[arg(long, global = true)]
    env_file: Option<PathBuf>,
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

fn styles() -> clap::builder::Styles {
    use clap::builder::styling::{AnsiColor, Styles};
    Styles::styled()
        .header(AnsiColor::Magenta.on_default().bold())
        .usage(AnsiColor::Magenta.on_default().bold())
        .literal(AnsiColor::Cyan.on_default().bold())
        .placeholder(AnsiColor::Yellow.on_default())
}

#[derive(Subcommand)]
enum Command {
    /// Download new tracks from the Yandex Music playlist
    Sync {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Reconcile the library database with the music folder
    Scan {
        #[arg(long)]
        playlist: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        covers: bool,
    },
    /// Download a YouTube Music playlist or album URL
    YtPlaylist {
        url: String,
        #[arg(long, default_value = "m4a")]
        format: String,
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// Check and fill missing tags, covers and lyrics from Yandex Music
    Tags {
        #[arg(long)]
        playlist: Option<String>,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        no_search: bool,
        #[arg(long)]
        no_lyrics: bool,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Copy the library database to DATA_DIR/backups
    Snapshot {
        #[arg(long, default_value = "manual")]
        label: String,
        #[arg(long, default_value_t = 10)]
        keep: usize,
    },
    /// Write changed tracks into an incremental ZIP backup
    Backup {
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        music_dir: Option<PathBuf>,
        #[arg(long)]
        backup_dir: Option<PathBuf>,
    },
    /// Update the utility and the Docker service to the latest release
    Update {
        #[arg(long, default_value = "master")]
        branch: String,
        #[arg(long)]
        rollback: bool,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        quiet: bool,
    },
    /// Start the service container from the published image
    Start {
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Show the installation, the tools and the service container
    Status,
    /// Check the installation (shortcuts, folders, registry) and restore what is missing
    Doctor {
        #[arg(long)]
        quiet: bool,
    },
    /// Check the Yandex Music token and the YouTube Music cookies, and replace the expired ones
    CheckKeys,
    /// Install Soundmini (copy the exe and .env, PATH, shortcuts)
    Install {
        #[arg(long)]
        allusers: bool,
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        no_shortcuts: bool,
        #[arg(long)]
        no_add_path: bool,
        #[arg(long)]
        quiet: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long, hide = true)]
        elevated: bool,
    },
    /// Remove Soundmini
    Uninstall {
        #[arg(long)]
        allusers: bool,
        #[arg(long)]
        allsettings: bool,
        #[arg(long)]
        quiet: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long, hide = true)]
        elevated: bool,
    },
    /// Configure .env interactively or one value at a time
    Init {
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        value: Option<String>,
        #[arg(long)]
        unset: bool,
        #[arg(long)]
        quiet: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Show what the server sees
    Library,
}

fn print_report(r: &ScanReport) {
    eprintln!(
        "Scanned {} playlists, {} tracks: +{} ~{} -{} ={}, {} covers in {:.2}s",
        r.playlists, r.tracks, r.added, r.updated, r.removed, r.unchanged, r.covers, r.elapsed_s
    );
    for warning in &r.warnings {
        eprintln!("warning: {warning}");
    }
}

fn scanner(config: &Config) -> Result<LibraryScanner> {
    let settings = WebSettings::from_config(config)?;
    settings.ensure()?;
    let store = LibraryStore::new(settings.db_path());
    store.init()?;
    Ok(LibraryScanner::new(settings, store))
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        for ext in ["exe", "cmd", "bat", ""] {
            let candidate = if ext.is_empty() {
                dir.join(name)
            } else {
                dir.join(format!("{name}.{ext}"))
            };
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn sanitize(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '-'
            } else {
                c
            }
        })
        .collect()
}

fn tool_status() -> Vec<(String, bool)> {
    vec![
        ("docker".to_string(), find_in_path("docker").is_some()),
        ("ffmpeg".to_string(), find_in_path("ffmpeg").is_some()),
        ("yt-dlp".to_string(), find_in_path("yt-dlp").is_some()),
    ]
}

fn print_status() {
    println!("{} {VERSION} ({COMMIT})", style::accent("Soundmini"));
    #[cfg(windows)]
    match install::find_install() {
        Some((dir, mode, _)) => println!(
            "{} {} ({})",
            style::heading("Installed:"),
            dir.display(),
            mode.as_str()
        ),
        None => println!(
            "{} {}",
            style::heading("Installed:"),
            style::warn("no (portable run)")
        ),
    }
    #[cfg(not(windows))]
    println!(
        "{} {}",
        style::heading("Installed:"),
        style::warn("portable run (install/uninstall are Windows-only)")
    );
    for (tool, ok) in tool_status() {
        let value = if ok {
            style::ok("available")
        } else {
            style::warn("NOT FOUND")
        };
        println!("{} {value}", style::heading(&format!("{tool}:")));
    }
    match update::container_status() {
        Some(state) => println!("{} {state}", style::heading("Service container:")),
        None => println!(
            "{} {}",
            style::heading("Service container:"),
            style::warn("not running or Docker is not available")
        ),
    }
    println!(
        "{} {}",
        style::heading("Keys:"),
        style::warn("run `soundmini check-keys` to verify the Yandex token and YouTube cookies")
    );
}

/// True when there is a console to ask questions on.
pub fn interactive_ok() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stdin())
        || std::env::var_os("SOUNDMINI_INTERACTIVE").is_some()
}

/// Ask a yes/no question; the default is taken when the answer is empty.
pub fn ask_yes(prompt: &str, default_yes: bool) -> Result<bool> {
    print!("{prompt} [{}]: ", if default_yes { "Y/n" } else { "y/N" });
    use std::io::Write;
    std::io::stdout().flush()?;
    let line = win::read_plain_line()?;
    let line = line.trim().to_lowercase();
    if line.is_empty() {
        return Ok(default_yes);
    }
    Ok(matches!(line.as_str(), "y" | "yes" | "д" | "да"))
}

fn finish_interactive() {
    // Double-clicked from Explorer: keep the window so the user can read it.
    #[cfg(windows)]
    if win::console_is_own() {
        eprintln!();
        eprintln!("Press Enter to exit...");
        let _ = win::read_plain_line();
    }
    #[cfg(not(windows))]
    let _ = ();
}

/// Offer to start the installed copy.
#[cfg(windows)]
fn offer_run(installed: &std::path::Path) -> Result<()> {
    if ask_yes(&format!("Run {} now?", installed.display()), true)? {
        match std::process::Command::new(installed).status() {
            Ok(s) if s.success() => {}
            Ok(s) => eprintln!("installed soundmini exited with {s}"),
            Err(err) => eprintln!("cannot start {}: {err}", installed.display()),
        }
    }
    Ok(())
}

/// Version of an installed exe. The file itself is asked: an update replaces the
/// exe but not the version in the install marker.
#[cfg(windows)]
fn exe_version(exe: &std::path::Path) -> Option<String> {
    let output = std::process::Command::new(exe)
        .arg("--version")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    text.split_whitespace().last().map(str::to_string)
}

/// The installer runs, but Soundmini is already installed in *dir*: start that
/// copy when it is not older, else update or remove it.
#[cfg(windows)]
fn offer_existing(dir: &std::path::Path, mode: &install::Mode) -> Result<()> {
    use std::cmp::Ordering;
    let exe = dir.join("soundmini.exe");
    let installed = exe_version(&exe).unwrap_or_else(|| "0".to_string());
    println!(
        "{} {installed} is already installed in {}.",
        style::accent("Soundmini"),
        dir.display()
    );
    match soundmini_platform::version::compare_tags(VERSION, &installed) {
        Ordering::Equal => return offer_run(&exe),
        Ordering::Less => {
            println!("It is newer than this installer ({VERSION}).");
            return offer_run(&exe);
        }
        Ordering::Greater => {}
    }
    println!("This installer has version {VERSION}.");
    println!("  1 - update the installed version");
    println!("  2 - remove the installed version");
    print!("Your choice (Enter to cancel): ");
    std::io::Write::flush(&mut std::io::stdout())?;
    let choice = win::read_plain_line()?;
    // A separate process: an all-users install restarts itself elevated with
    // its own arguments.
    let mut command = std::process::Command::new(install::exe_path()?);
    let update = match choice.trim() {
        "1" => true,
        "2" => false,
        _ => return Ok(()),
    };
    if update {
        // The installed .env stays: one beside the installer must not replace it.
        command.arg("--env-file").arg(dir.join(".env"));
        command.arg("install").arg("--dir").arg(dir);
    } else {
        command.arg("uninstall");
    }
    if matches!(mode, install::Mode::AllUsers) {
        command.arg("--allusers");
    }
    if command.status()?.success() && update {
        println!("Run `soundmini start` to move the service container to this version.");
        offer_run(&exe)?;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    style::init();
    // A previous update may have left the new exe beside this one (the swap was
    // blocked, e.g. by antivirus): put it in place now, before doing any work.
    #[cfg(windows)]
    if update::pending_update_new().is_some() {
        update::swap_in_new_exe();
    }
    // The exe replaced by an earlier update stays until its process exits.
    update::cleanup_old_exe();
    let cli = Cli::parse();
    if std::env::args().len() == 1 {
        #[cfg(windows)]
        if win::console_is_own() || std::env::var_os("SOUNDMINI_INTERACTIVE").is_some() {
            if let Some((dir, mode, _)) = install::find_install() {
                use soundmini_platform::paths::canonical_path;
                let dir = canonical_path(&dir);
                let current = install::exe_path()?;
                if current.parent().map(canonical_path) != Some(dir.clone()) {
                    if let Err(err) = offer_existing(&dir, &mode) {
                        eprintln!("{} {err}", style::err("error:"));
                    }
                    finish_interactive();
                    return Ok(());
                }
            }
        }
        // Started by double-click: show help, status, update check and keep the window.
        let mut cmd = <Cli as clap::CommandFactory>::command();
        let _ = cmd.print_help();
        println!();
        let _ = tokio::task::spawn_blocking(print_status).await;
        if let Some(latest) = update::check_latest_version().await {
            if latest != VERSION {
                println!("Update available: v{latest} (run `soundmini update`)");
            }
        }
        // Installed, but no settings yet: offer the init wizard.
        #[cfg(windows)]
        {
            let installed = install::find_install().is_some();
            if installed && !init::resolve_env_file(None).is_file() && interactive_ok() {
                println!(
                    "{} {}",
                    style::heading("Settings:"),
                    style::warn("not configured yet")
                );
                if ask_yes("Run `soundmini init` now?", true)? {
                    let env_file = init::resolve_env_file(None);
                    let options = init::InitOptions {
                        set: None,
                        value: None,
                        unset: false,
                        quiet: false,
                        yes: false,
                    };
                    if let Err(err) = init::run_init(&env_file, options) {
                        eprintln!("{} {err}", style::err("init failed:"));
                    } else {
                        println!("Settings saved. Run `soundmini status` or start a command.");
                    }
                }
                finish_interactive();
                return Ok(());
            }
        }
        if !init::resolve_env_file(None).is_file() {
            println!("No configuration found. Run `soundmini init` to create one.");
        }
        // Not installed: offer the install; after it, offer to run the installed copy.
        #[cfg(windows)]
        if install::find_install().is_none()
            && (win::console_is_own() || std::env::var_os("SOUNDMINI_INTERACTIVE").is_some())
            && ask_yes("Install Soundmini now?", true)?
        {
            let options = install::InstallOptions {
                all_users: false,
                dir: None,
                no_shortcuts: false,
                no_add_path: false,
                quiet: false,
                yes: false,
                env_file: None,
            };
            match install::run_install(options, VERSION) {
                Ok(()) => {
                    if let Some((dir, _mode, _)) = install::find_install() {
                        let installed = dir.join("soundmini.exe");
                        println!("Installed to {}.", dir.display());
                        offer_run(&installed)?;
                    } else {
                        eprintln!("install finished but the installation was not found");
                    }
                }
                Err(err) => eprintln!("install failed: {err}"),
            }
        }
        finish_interactive();
        return Ok(());
    }
    let env_file = init::resolve_env_file(cli.env_file.as_deref());
    let _ = cli.verbose;
    let command = cli.command.unwrap_or(Command::Status);
    let needs_config = !matches!(
        command,
        Command::Status
            | Command::Install { .. }
            | Command::Uninstall { .. }
            | Command::Init { .. }
            | Command::Doctor { .. }
            | Command::CheckKeys
    );
    if needs_config && !env_file.is_file() {
        if interactive_ok() {
            eprintln!(
                "{} {}",
                style::warn("No settings found."),
                format_args!("Creating {} first.", env_file.display())
            );
            init::run_init(
                &env_file,
                init::InitOptions {
                    set: None,
                    value: None,
                    unset: false,
                    quiet: false,
                    yes: false,
                },
            )?;
        } else {
            return Err(anyhow::anyhow!(
                "no settings at {}. Run `soundmini init` to create them.",
                env_file.display()
            ));
        }
    }
    let result = run(command, &env_file).await;
    match result {
        Ok(()) => Ok(()),
        Err(err) => {
            eprintln!("{} {err}", style::err("error:"));
            std::process::exit(1);
        }
    }
}

/// `soundmini check-keys`: verify the Yandex Music token and the YouTube Music
/// cookies, and offer to replace only what stopped working.
async fn check_keys(env_file: &std::path::Path) -> Result<()> {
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

/// Where a downloaded track goes: `<album folder>/<number>. <artist> - <title>.<ext>`.
fn track_path(info: &Value, index: usize, format: &str, out: &Path) -> PathBuf {
    let title = info
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let artist = info
        .get("artist")
        .or_else(|| info.get("uploader"))
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let album = info.get("album").and_then(|v| v.as_str()).unwrap_or("");
    let album_artist = info
        .get("album_artist")
        .or_else(|| info.get("channel"))
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let dir = if album.is_empty() {
        sanitize(
            info.get("playlist_title")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube Music"),
        )
    } else {
        sanitize(&format!("{album_artist} - {album}"))
    };
    let number = info
        .get("track_number")
        .and_then(|v| v.as_i64())
        .unwrap_or_else(|| {
            info.get("playlist_index")
                .and_then(|v| v.as_i64())
                .unwrap_or(index as i64 + 1)
        });
    let ext = info
        .get("ext")
        .and_then(|v| v.as_str())
        .unwrap_or(if format == "opus" { "opus" } else { "m4a" });
    out.join(&dir).join(format!(
        "{number:02}. {} - {}.{ext}",
        sanitize(artist),
        sanitize(title)
    ))
}

fn tag_spec(info: &Value) -> TagSpec {
    TagSpec {
        title: info
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string(),
        artists: vec![info
            .get("artist")
            .or_else(|| info.get("uploader"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string()],
        album: info
            .get("album")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        album_artists: {
            let artist = info
                .get("album_artist")
                .or_else(|| info.get("channel"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if artist.is_empty() {
                Vec::new()
            } else {
                vec![artist.to_string()]
            }
        },
        date: info.get("release_date").and_then(|v| v.as_str()).map(|d| {
            if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) {
                format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..])
            } else {
                d.to_string()
            }
        }),
        track_number: Some(
            info.get("track_number")
                .and_then(|v| v.as_i64())
                .unwrap_or_else(|| {
                    info.get("playlist_index")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1)
                }),
        ),
        url: info
            .get("webpage_url")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        lyrics: None,
        cover: None,
    }
}

async fn run(command: Command, env_file: &std::path::Path) -> Result<()> {
    match command {
        Command::Status => {
            // The status probes docker and HTTP with blocking clients; keep them off the async runtime.
            tokio::task::spawn_blocking(print_status).await?;
        }
        Command::Doctor { quiet } => {
            tokio::task::spawn_blocking(move || update::verify_install(quiet)).await?;
        }
        Command::CheckKeys => {
            check_keys(env_file).await?;
        }
        Command::Install {
            allusers,
            dir,
            no_shortcuts,
            no_add_path,
            quiet,
            yes,
            elevated,
        } => {
            let options = install::InstallOptions {
                all_users: allusers,
                dir,
                no_shortcuts,
                no_add_path,
                quiet,
                yes,
                env_file: Some(env_file.to_path_buf()),
            };
            let _ = elevated;
            install::run_install(options, VERSION)?;
        }
        Command::Uninstall {
            allusers,
            allsettings,
            quiet,
            yes,
            elevated,
        } => {
            let _ = elevated;
            install::run_uninstall(allusers, allsettings, quiet, yes)?;
        }
        Command::Init {
            set,
            value,
            unset,
            quiet,
            yes,
        } => {
            let options = init::InitOptions {
                set,
                value,
                unset,
                quiet,
                yes,
            };
            init::run_init(env_file, options)?;
        }
        Command::Sync { dry_run, limit } => {
            let config = Config::load(Some(env_file), true)?;
            let result = run_sync(&config, dry_run, limit, None).await?;
            eprintln!(
                "Sync done: new {}, added {}, failed {}{}",
                result.total_new,
                result.added,
                result.failed,
                if result.limit_reached {
                    " (limit reached)"
                } else {
                    ""
                }
            );
            if !dry_run && result.added > 0 {
                let scan = scanner(&config)?;
                print_report(&scan.reconcile(false, false)?);
            }
        }
        Command::Scan {
            playlist,
            force,
            covers,
        } => {
            let config = Config::load(Some(env_file), true)?;
            let scan = scanner(&config)?;
            let report = match playlist {
                Some(name) => scan
                    .reconcile_playlist(&name, force, covers)
                    .map_err(|e| anyhow::anyhow!(e.to_string()))?,
                None => scan.reconcile(force, covers)?,
            };
            print_report(&report);
        }
        Command::YtPlaylist { url, format, out } => {
            if which("yt-dlp").is_none() {
                bail!("yt-dlp is not on PATH");
            }
            let out = std::env::current_dir()?.join(out);
            let search = YtSearch::from_env();
            let entries = search
                .playlist_entries(&url)
                .map_err(|e| anyhow::anyhow!(e))?;
            let total = entries.len();
            eprintln!("Playlist has {total} entries");
            let download = search.clone();
            let out_dir = out.clone();
            let result = tokio::task::spawn_blocking(move || {
                soundmini_ytmusic::download_playlist(
                    &download,
                    &url,
                    &out_dir,
                    &format,
                    |info, index| track_path(info, index, &format, &out),
                )
            })
            .await?
            .map_err(|e| anyhow::anyhow!(e))?;
            for entry in &result.entries {
                let Some(path) = &entry.audio else { continue };
                let spec = tag_spec(&entry.info);
                let p = path.clone();
                if let Err(err) = tokio::task::spawn_blocking(move || {
                    soundmini_core::tags::apply_sync_tags(&p, &spec)
                })
                .await?
                {
                    eprintln!("  tag warning for {}: {err}", path.display());
                }
            }
            if result.failed > 0 {
                eprintln!("{} track(s) failed", result.failed);
            }
        }
        Command::Tags {
            playlist,
            apply,
            no_search,
            no_lyrics,
            limit,
        } => {
            let config = Config::load(Some(env_file), true)?;
            let target = match playlist {
                Some(name) => {
                    let settings = WebSettings::from_config(&config)?;
                    settings
                        .playlist_path(&name)
                        .map_err(|e| anyhow::anyhow!(e))?
                }
                None => config.target_dir.clone(),
            };
            soundmini_core::library_ops::run_tags(
                &config, &target, apply, !no_search, !no_lyrics, limit,
            )
            .await?;
        }
        Command::Snapshot { label, keep } => {
            let config = Config::load(Some(env_file), true)?;
            soundmini_core::library_ops::run_snapshot(&config, &label, keep)?;
        }
        Command::Backup {
            since,
            music_dir,
            backup_dir,
        } => {
            let config = Config::load(Some(env_file), true)?;
            let music = music_dir.unwrap_or_else(|| config.music_dir.clone());
            let backup = backup_dir.unwrap_or_else(|| config.backup_dir.clone());
            if backup.as_os_str().is_empty() {
                bail!("BACKUP_DIR is not set in the configuration");
            }
            if !music.is_absolute() {
                bail!("--music-dir must be an absolute path: {}", music.display());
            }
            if !backup.is_absolute() {
                bail!(
                    "--backup-dir must be an absolute path: {}",
                    backup.display()
                );
            }
            let outcome = soundmini_core::backup::run_backup(&music, &backup, since.as_deref())?;
            match outcome.archive {
                Some(path) => eprintln!(
                    "Backup written to {}: {} changed, {} deleted",
                    path.display(),
                    outcome.changed,
                    outcome.deleted
                ),
                None => eprintln!("Nothing changed; no archive written"),
            }
        }
        Command::Start { tag, quiet } => {
            let env_file = env_file.to_path_buf();
            tokio::task::spawn_blocking(move || update::run_start(&env_file, tag, quiet)).await??;
        }
        Command::Update {
            branch,
            rollback,
            force,
            port,
            quiet,
        } => {
            let env_file = env_file.to_path_buf();
            tokio::task::spawn_blocking(move || {
                let port = port.unwrap_or_else(|| {
                    soundmini_core::config::Config::load(Some(&env_file), false)
                        .map(|c| c.web_port)
                        .unwrap_or(8765)
                });
                update::run_update(&env_file, &branch, rollback, force, port, quiet)
            })
            .await??;
        }
        Command::Library => {
            let config = Config::load(Some(env_file), true)?;
            let settings = WebSettings::from_config(&config)?;
            let store = LibraryStore::new(settings.db_path());
            for playlist in store.list_playlists(true)? {
                println!(
                    "{} (id={}, folder={}, syncable={}, missing={}, tracks={})",
                    playlist.name,
                    playlist.id,
                    playlist.folder_name,
                    playlist.syncable,
                    playlist.missing,
                    playlist.track_count
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(line: &[&str]) -> Cli {
        let args = std::iter::once("soundmini").chain(line.iter().copied());
        Cli::try_parse_from(args).unwrap_or_else(|err| panic!("{line:?}: {err}"))
    }

    // Catches: a renamed flag. These lines are in the registry, in shortcuts, in
    // the restart after an update and in the elevated run of installed copies.
    #[test]
    fn the_command_lines_that_the_program_writes_are_accepted() {
        let env = || Some(PathBuf::from(r"C:\My Music\.env"));
        let cli = parse(&["uninstall", "--env-file", r"C:\My Music\.env"]);
        assert_eq!(cli.env_file, env());
        assert!(matches!(
            cli.command,
            Some(Command::Uninstall {
                allusers: false,
                allsettings: false,
                quiet: false,
                yes: false,
                elevated: false,
            })
        ));
        assert!(matches!(
            parse(&["uninstall", "--quiet", "--yes"]).command,
            Some(Command::Uninstall {
                quiet: true,
                yes: true,
                allsettings: false,
                ..
            })
        ));
        assert!(matches!(
            parse(&["uninstall", "--allusers", "--elevated"]).command,
            Some(Command::Uninstall {
                allusers: true,
                elevated: true,
                ..
            })
        ));

        let line = [
            "--env-file",
            r"C:\My Music\.env",
            "install",
            "--dir",
            "D:\\S",
            "--allusers",
            "--elevated",
        ];
        let cli = parse(&line);
        assert_eq!(cli.env_file, env());
        let Some(Command::Install {
            allusers: true,
            elevated: true,
            dir: Some(dir),
            ..
        }) = cli.command
        else {
            panic!("another command");
        };
        assert_eq!(dir, Path::new("D:\\S"));

        let line = [
            "--env-file",
            r"C:\My Music\.env",
            "start",
            "--tag",
            "v0.1.2",
        ];
        let cli = parse(&[&line[..], &["--quiet"]].concat());
        assert_eq!(cli.env_file, env());
        let Some(Command::Start {
            tag: Some(tag),
            quiet: true,
        }) = cli.command
        else {
            panic!("another command");
        };
        assert_eq!(tag, "v0.1.2");
    }

    // Catches: an album saved without its folder or number, or with a name that
    // Windows does not accept.
    #[test]
    fn a_downloaded_track_gets_its_place_and_tags() {
        let out = Path::new("out");
        let album = json!({
            "title": "Who? What",
            "artist": "AC/DC",
            "album": "Live: One",
            "album_artist": "AC/DC",
            "track_number": 7,
            "playlist_index": 3,
            "release_date": "20010515",
            "webpage_url": "https://music.youtube.com/watch?v=1",
            "ext": "opus",
        });
        assert_eq!(
            track_path(&album, 0, "m4a", out),
            out.join("AC-DC - Live- One")
                .join("07. AC-DC - Who- What.opus")
        );
        let spec = tag_spec(&album);
        // The tags keep the real text.
        assert_eq!(spec.title, "Who? What");
        assert_eq!(spec.artists, ["AC/DC"]);
        assert_eq!(spec.album, "Live: One");
        assert_eq!(spec.album_artists, ["AC/DC"]);
        assert_eq!(spec.date.as_deref(), Some("2001-05-15"));
        assert_eq!(spec.track_number, Some(7));
        assert_eq!(spec.url, "https://music.youtube.com/watch?v=1");

        // A plain playlist: no album, the uploader is the artist.
        let video = json!({ "title": "Clip", "uploader": "Channel", "playlist_title": "Mix" });
        assert_eq!(
            track_path(&video, 4, "opus", out),
            out.join("Mix").join("05. Channel - Clip.opus")
        );
        let spec = tag_spec(&video);
        assert_eq!(spec.artists, ["Channel"]);
        assert!(spec.album_artists.is_empty());
        assert_eq!(spec.date, None);
    }
}
