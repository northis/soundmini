//! Linux side of the module that `win.rs` implements on Windows. Only the console
//! input does real work: the install code that calls the rest is for Windows.

use crate::console::read_plain_line;
use anyhow::{bail, Result};
use std::io::IsTerminal;
use std::path::Path;
use std::process::Command;

pub fn path_add(_all_users: bool, _dir: &str) -> Result<bool> {
    Ok(false)
}
pub fn path_remove(_all_users: bool, _dir: &str) -> Result<bool> {
    Ok(false)
}
pub fn is_elevated() -> bool {
    false
}
pub fn run_elevated(_exe: &Path, _args: &[String]) -> Result<u32> {
    bail!("Windows only")
}
pub fn console_is_own() -> bool {
    false
}

/// Read a line from the terminal without echoing it.
// shortcut: Ctrl+C here leaves the echo off in a shell that does not restore it
// (bash does); handle SIGINT if users report it.
pub fn read_secret_line() -> Result<String> {
    if !std::io::stdin().is_terminal() {
        return read_plain_line();
    }
    let echo = |mode: &str| Command::new("stty").arg(mode).status();
    if !echo("-echo").is_ok_and(|status| status.success()) {
        bail!("cannot hide the input: `stty` failed");
    }
    let line = read_plain_line();
    let _ = echo("echo");
    println!();
    line
}
