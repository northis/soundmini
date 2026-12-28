//! Questions to the user in the console.

use crate::win;
use anyhow::Result;

/// True when there is a console to ask questions on.
pub(crate) fn interactive_ok() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stdin())
        || std::env::var_os("SOUNDMINI_INTERACTIVE").is_some()
}

/// Ask a yes/no question; the default is taken when the answer is empty.
pub(crate) fn ask_yes(prompt: &str, default_yes: bool) -> Result<bool> {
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

pub(crate) fn finish_interactive() {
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
