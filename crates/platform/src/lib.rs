//! Code that the host utility, the Windows player and the library share: Windows
//! integration, paths, updates of a running exe and versions. It is linked into
//! each program; there is no separate library file.

pub mod base64;
pub mod dpapi;
pub mod exe_swap;
pub mod os_error;
pub mod paths;
pub mod registry;
pub mod shell;
pub mod version;

/// UTF-16 with a trailing NUL, as WinAPI takes it.
#[cfg(windows)]
pub fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref().encode_wide().chain([0]).collect()
}
