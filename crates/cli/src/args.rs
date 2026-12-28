//! Command line of the utility.

use crate::{style, VERSION};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "soundmini",
    version = VERSION,
    about = "Soundmini library utility",
    styles = styles(),
    color = style::clap_color()
)]
pub(crate) struct Cli {
    #[arg(long, global = true)]
    pub(crate) env_file: Option<PathBuf>,
    #[arg(long, global = true)]
    pub(crate) verbose: bool,
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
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
pub(crate) enum Command {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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
}
