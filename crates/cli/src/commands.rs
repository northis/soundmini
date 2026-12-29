//! Runs the command that the user asked for.

use crate::args::Command;
use crate::check_keys::check_keys;
use crate::service::container;
use crate::status::print_status;
use crate::{doctor, init, install, update, yt_playlist};
use anyhow::{bail, Result};
use soundmini_core::config::Config;
use soundmini_core::db::LibraryStore;
use soundmini_core::library::{LibraryScanner, ScanReport};
use soundmini_core::settings::WebSettings;
use soundmini_core::sync::run_sync;

pub(crate) async fn run(command: Command, env_file: &std::path::Path) -> Result<()> {
    match command {
        Command::Status => {
            // The status probes docker and HTTP with blocking clients; keep them off the async runtime.
            tokio::task::spawn_blocking(print_status).await?;
        }
        Command::Doctor { quiet } => {
            tokio::task::spawn_blocking(move || doctor::verify_install(quiet)).await?;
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
            #[cfg(unix)]
            {
                let _ = options;
                crate::unix_install::install()?;
            }
            #[cfg(not(unix))]
            install::run_install(options, crate::VERSION)?;
        }
        Command::Uninstall {
            allusers,
            allsettings,
            quiet,
            yes,
            elevated,
        } => {
            let _ = elevated;
            #[cfg(unix)]
            crate::unix_install::uninstall(allusers, allsettings, quiet, yes)?;
            #[cfg(not(unix))]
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
            let config = Config::load(Some(env_file), false)?;
            yt_playlist::download(config.yt_search(), url, format, out).await?;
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
            tokio::task::spawn_blocking(move || container::run_start(&env_file, tag, quiet))
                .await??;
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
