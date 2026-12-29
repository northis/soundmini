//! `soundmini status`: the installation, the tools and the service container.

#[cfg(windows)]
use crate::install;
use crate::service::container;
use crate::tools::tool_status;
use crate::{style, COMMIT, VERSION};

pub(crate) fn print_status() {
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
    #[cfg(unix)]
    match crate::unix_install::installed_exe() {
        Some(exe) => println!("{} {}", style::heading("Installed:"), exe.display()),
        None => println!(
            "{} {}",
            style::heading("Installed:"),
            style::warn("no (portable run)")
        ),
    }
    for (tool, ok) in tool_status() {
        let value = if ok {
            style::ok("available")
        } else {
            style::warn("NOT FOUND")
        };
        println!("{} {value}", style::heading(&format!("{tool}:")));
    }
    match container::container_status() {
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
