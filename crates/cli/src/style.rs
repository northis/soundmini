//! Console styling: ANSI colors that switch off for non-terminals and NO_COLOR.

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Call once at startup. `NO_COLOR` or a piped stdout disables colors unless
/// `SOUNDMINI_FORCE_COLOR` is set (and `NO_COLOR` is not).
pub fn init() {
    let forced = std::env::var_os("SOUNDMINI_FORCE_COLOR").is_some();
    if std::env::var_os("NO_COLOR").is_some() {
        ENABLED.store(false, Ordering::Relaxed);
        return;
    }
    ENABLED.store(forced || std::io::stdout().is_terminal(), Ordering::Relaxed);
}

/// clap's own color choice, matching `init`.
pub fn clap_color() -> clap::ColorChoice {
    if std::env::var_os("NO_COLOR").is_some() {
        return clap::ColorChoice::Never;
    }
    let forced = std::env::var_os("SOUNDMINI_FORCE_COLOR").is_some();
    if forced || std::io::stdout().is_terminal() {
        clap::ColorChoice::Always
    } else {
        clap::ColorChoice::Never
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed) && std::env::var_os("NO_COLOR").is_none()
}

fn paint(code: &str, text: &str) -> String {
    if enabled() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

#[allow(dead_code)]
pub fn bold(text: &str) -> String {
    paint("1", text)
}

#[allow(dead_code)]
pub fn dim(text: &str) -> String {
    paint("2", text)
}

/// Command names and headings.
pub fn accent(text: &str) -> String {
    paint("1;36", text)
}

/// Section headings.
pub fn heading(text: &str) -> String {
    paint("1;35", text)
}

/// Success and "available" markers.
pub fn ok(text: &str) -> String {
    paint("32", text)
}

/// Warnings and missing tools.
pub fn warn(text: &str) -> String {
    paint("33", text)
}

/// Errors.
pub fn err(text: &str) -> String {
    paint("1;31", text)
}

/// Questions and prompts.
#[allow(dead_code)]
pub fn prompt(text: &str) -> String {
    paint("1;33", text)
}

/// Print the help: headings, command names and descriptions in separate colors.
#[allow(dead_code)]
pub fn print_help(cmd: &mut clap::Command) {
    let name = cmd.get_name().to_string();
    let about = cmd.get_about().map(|a| a.to_string()).unwrap_or_default();
    println!("{} {}", accent(&name), bold(&about));
    println!();
    println!("{}", heading("Usage:"));
    println!("  {} [OPTIONS] <COMMAND>", name);
    println!();
    println!("{}", heading("Commands:"));
    let mut rows: Vec<(String, String)> = Vec::new();
    for sub in cmd.get_subcommands_mut() {
        if sub.is_hide_set() {
            continue;
        }
        let desc = sub.get_about().map(|a| a.to_string()).unwrap_or_default();
        rows.push((sub.get_name().to_string(), desc));
    }
    let width = rows.iter().map(|(n, _)| n.len()).max().unwrap_or(8).max(8);
    for (n, d) in rows {
        println!("  {:<width$}  {}", accent(&n), dim(&d), width = width);
    }
    println!();
    println!("{}", heading("Options:"));
    let mut opts: Vec<(String, String)> = Vec::new();
    for arg in cmd.get_arguments() {
        if arg.is_hide_set() || arg.get_id() == "help" || arg.get_id() == "version" {
            continue;
        }
        let mut label = String::new();
        if let Some(long) = arg.get_long() {
            label.push_str(&format!("--{long}"));
        }
        if let Some(value_name) = arg
            .get_value_names()
            .and_then(|v| v.first())
            .map(|v| v.to_string())
        {
            if !label.is_empty() {
                label.push(' ');
            }
            label.push_str(&format!("<{value_name}>"));
        }
        if label.is_empty() {
            continue;
        }
        opts.push((
            label,
            arg.get_help().map(|h| h.to_string()).unwrap_or_default(),
        ));
    }
    opts.push(("-h, --help".to_string(), "Print help".to_string()));
    opts.push(("-V, --version".to_string(), "Print version".to_string()));
    let owidth = opts
        .iter()
        .map(|(n, _)| n.len())
        .max()
        .unwrap_or(16)
        .max(16);
    for (n, d) in opts {
        println!("  {:<owidth$}  {}", accent(&n), dim(&d), owidth = owidth);
    }
}
