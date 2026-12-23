//! Non-Windows stubs so the install module compiles (it is never used there).

use anyhow::{bail, Result};
use std::ffi::c_void;
use std::path::{Path, PathBuf};

pub const HKCU: *mut c_void = std::ptr::null_mut();
pub const HKLM: *mut c_void = std::ptr::null_mut();
pub const REG_KEY: &str = "Software\\Soundmini";

pub fn reg_get(_root: *mut c_void, _subkey: &str, _name: &str) -> Option<String> {
    None
}
pub fn reg_set(
    _root: *mut c_void,
    _subkey: &str,
    _name: &str,
    _value: &str,
    _expand: bool,
) -> Result<()> {
    bail!("Windows only")
}
pub fn reg_delete_tree(_root: *mut c_void, _subkey: &str) {}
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
pub fn create_shortcut(
    _lnk: &Path,
    _target: &Path,
    _args: &str,
    _work: &Path,
    _desc: &str,
    _icon: &Path,
    _icon_index: i32,
) -> Result<()> {
    bail!("Windows only")
}
pub fn notify_shell(_path: &Path) {}
pub fn plain_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}
pub fn write_text_atomic(path: &Path, text: &str) -> Result<()> {
    // Same portable write-then-rename as the Windows version: no Win32 API here.
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default()
    ));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
pub fn dpapi_protect(_data: &[u8], _machine: bool) -> Result<Vec<u8>> {
    bail!("Windows only")
}
pub fn dpapi_unprotect(_data: &[u8]) -> Result<Vec<u8>> {
    bail!("Windows only")
}
pub fn base64_encode(_data: &[u8]) -> String {
    String::new()
}
pub fn base64_decode(_text: &str) -> Result<Vec<u8>> {
    bail!("Windows only")
}
pub fn reg_delete_value(_root: *mut c_void, _subkey: &str, _name: &str) {}
pub fn reg_get_default(_root: *mut c_void, _subkey: &str) -> Option<String> {
    None
}
#[allow(dead_code)]
pub fn _unused(_: PathBuf) {}
