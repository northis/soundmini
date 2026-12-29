//! Host utility for the Soundmini library: sync, scan, playlist download, install, update.
#![cfg_attr(not(windows), allow(dead_code))]

mod args;
mod check_keys;
mod commands;
mod console;
mod doctor;
mod init;
mod install;
mod release;
mod service;
mod start_screen;
mod status;
mod style;
mod tools;
#[cfg(unix)]
mod unix_install;
mod update;
#[cfg(windows)]
mod win;
#[cfg(not(windows))]
#[path = "unix.rs"]
mod win;
mod yt_playlist;

use crate::args::{Cli, Command};
use crate::commands::run;
use crate::console::interactive_ok;
use anyhow::Result;
use clap::Parser;
use soundmini_platform::os_error::english;

/// The built version. CI sets SOUNDMINI_VERSION from the release tag, so the
/// binary reports the tag version even when Cargo.toml still holds the dev one.
pub const VERSION: &str = env!("SOUNDMINI_VERSION");
pub const COMMIT: &str = match option_env!("SOUNDMINI_COMMIT") {
    Some(c) => c,
    None => "dev",
};

#[tokio::main]
async fn main() -> Result<()> {
    style::init();
    // A previous update may have left the new exe beside this one (the swap was
    // blocked, e.g. by antivirus): put it in place now, before doing any work.
    if update::pending_update_new().is_some() {
        update::swap_in_new_exe();
    }
    // The exe replaced by an earlier update stays until its process exits.
    update::cleanup_old_exe();
    let cli = Cli::parse();
    if std::env::args().len() == 1 {
        return start_screen::show().await;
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
            eprintln!("{} {}", style::err("error:"), english(err.as_ref()));
            std::process::exit(1);
        }
    }
}
