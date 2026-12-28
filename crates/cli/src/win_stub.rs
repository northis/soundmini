//! Non-Windows stubs so the install module compiles (it is never used there).

use anyhow::{bail, Result};
use std::path::Path;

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
pub fn read_plain_line() -> Result<String> {
    Ok(String::new())
}
pub fn read_secret_line() -> Result<String> {
    Ok(String::new())
}
