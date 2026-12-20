//! Host utility for the Soundmini library: sync, scan, playlist download.

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use soundmini_core::config::Config;
use soundmini_core::db::LibraryStore;
use soundmini_core::library::{LibraryScanner, ScanReport};
use soundmini_core::settings::WebSettings;
use soundmini_core::sync::{run_sync, TagSpec};
use soundmini_core::ytmusic::{which, YtSearch};
use std::path::PathBuf;

mod update;

#[derive(Parser)]
#[command(name = "soundmini", version, about = "Soundmini library utility")]
struct Cli {
    #[arg(long, global = true)]
    env_file: Option<PathBuf>,
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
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
    /// Update the host: git fast-forward and recreate the container from ghcr
    Update {
        #[arg(long, default_value = "master")]
        branch: String,
        #[arg(long)]
        rollback: bool,
        #[arg(long)]
        force: bool,
        #[arg(long, default_value_t = 8765)]
        port: u16,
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

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let _ = cli.verbose;
    let env_path = cli.env_file.clone();
    let result = run(cli.command, env_path).await;
    match result {
        Ok(()) => Ok(()),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

async fn run(command: Command, env_file: Option<PathBuf>) -> Result<()> {
    match command {
        Command::Sync { dry_run, limit } => {
            let config = Config::load(env_file.as_deref(), true)?;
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
            let config = Config::load(env_file.as_deref(), true)?;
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
            let out = out.canonicalize().unwrap_or(out);
            let search = YtSearch::from_env();
            let search_for_list = search.clone();
            let entries = search_for_list
                .playlist_entries(&url)
                .map_err(|e| anyhow::anyhow!(e))?;
            let total = entries.len();
            eprintln!("Playlist has {total} entries");
            let download = search.clone();
            let out_dir = out.clone();
            let entries_clone = entries.clone();
            let mut counter = 0usize;
            let result = tokio::task::spawn_blocking(move || {
                soundmini_ytmusic::download_playlist(
                    &download,
                    &url,
                    &out_dir,
                    &format,
                    |info, index| {
                        let _ = &entries_clone;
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
                        counter += 1;
                        out.join(&dir).join(format!(
                            "{number:02}. {} - {}.{ext}",
                            sanitize(artist),
                            sanitize(title)
                        ))
                    },
                )
            })
            .await?
            .map_err(|e| anyhow::anyhow!(e))?;
            let failed = result.failed;
            for entry in &result.entries {
                let Some(path) = &entry.audio else { continue };
                let info = &entry.info;
                let title = info
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
                    .to_string();
                let artist = info
                    .get("artist")
                    .or_else(|| info.get("uploader"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
                    .to_string();
                let album = info
                    .get("album")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let album_artist = info
                    .get("album_artist")
                    .or_else(|| info.get("channel"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let number = info
                    .get("track_number")
                    .and_then(|v| v.as_i64())
                    .unwrap_or_else(|| {
                        info.get("playlist_index")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(1)
                    });
                let spec = TagSpec {
                    title,
                    artists: vec![artist],
                    album,
                    album_artists: if album_artist.is_empty() {
                        Vec::new()
                    } else {
                        vec![album_artist]
                    },
                    date: info.get("release_date").and_then(|v| v.as_str()).map(|d| {
                        if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) {
                            format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..])
                        } else {
                            d.to_string()
                        }
                    }),
                    track_number: Some(number),
                    url: info
                        .get("webpage_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    lyrics: None,
                    cover: None,
                };
                let p = path.clone();
                if let Err(err) = tokio::task::spawn_blocking(move || {
                    soundmini_core::tags::apply_sync_tags(&p, &spec)
                })
                .await?
                {
                    eprintln!("  tag warning for {}: {err}", path.display());
                }
            }
            if failed > 0 {
                eprintln!("{failed} track(s) failed");
            }
            let _ = counter;
        }
        Command::Tags {
            playlist,
            apply,
            no_search,
            no_lyrics,
            limit,
        } => {
            let config = Config::load(env_file.as_deref(), true)?;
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
            let config = Config::load(env_file.as_deref(), true)?;
            soundmini_core::library_ops::run_snapshot(&config, &label, keep)?;
        }
        Command::Update {
            branch,
            rollback,
            force,
            port,
        } => {
            let cwd = std::env::current_dir()?;
            update::run_update(&cwd, &branch, rollback, force, port)?;
        }
        Command::Library => {
            let config = Config::load(env_file.as_deref(), true)?;
            let settings = WebSettings::from_config(&config)?;
            let store = LibraryStore::new(settings.db_path());
            let playlists = store.list_playlists(true)?;
            for playlist in playlists {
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
