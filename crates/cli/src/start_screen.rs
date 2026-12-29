//! Start without arguments, usually a double-click in Explorer: help, status and
//! an offer to install, update or configure Soundmini.

use crate::args::Cli;
use crate::console::finish_interactive;
#[cfg(windows)]
use crate::console::{ask_yes, interactive_ok};
use crate::status::print_status;
use crate::{init, release, VERSION};
#[cfg(windows)]
use crate::{install, style, win};
use anyhow::Result;
#[cfg(windows)]
use soundmini_platform::os_error::english;

pub(crate) async fn show() -> Result<()> {
    #[cfg(windows)]
    if win::console_is_own() || std::env::var_os("SOUNDMINI_INTERACTIVE").is_some() {
        if let Some((dir, mode, _)) = install::find_install() {
            use soundmini_platform::paths::canonical_path;
            let dir = canonical_path(&dir);
            let current = install::exe_path()?;
            if current.parent().map(canonical_path) != Some(dir.clone()) {
                if let Err(err) = offer_existing(&dir, &mode) {
                    eprintln!("{} {}", style::err("error:"), english(err.as_ref()));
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
    if let Some(latest) = release::check_latest_version().await {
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
                    eprintln!("{} {}", style::err("init failed:"), english(err.as_ref()));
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
            Err(err) => eprintln!("install failed: {}", english(err.as_ref())),
        }
    }
    finish_interactive();
    Ok(())
}

/// Offer to start the installed copy.
#[cfg(windows)]
fn offer_run(installed: &std::path::Path) -> Result<()> {
    if ask_yes(&format!("Run {} now?", installed.display()), true)? {
        match std::process::Command::new(installed).status() {
            Ok(s) if s.success() => {}
            Ok(s) => eprintln!("installed soundmini exited with {s}"),
            Err(err) => eprintln!("cannot start {}: {}", installed.display(), english(&err)),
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
    let choice = crate::console::read_plain_line()?;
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
