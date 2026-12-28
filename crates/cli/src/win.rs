//! Windows integration of the utility: PATH, console input, UAC.

use anyhow::{bail, Result};
use soundmini_platform::registry::{self, Root};
use soundmini_platform::wide;
use std::ffi::c_void;

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[link(name = "kernel32")]
extern "system" {
    fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
    fn GetStdHandle(which: i32) -> *mut c_void;
    fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
    fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
    fn ReadConsoleW(
        handle: *mut c_void,
        buf: *mut u16,
        chars: u32,
        read: *mut u32,
        input: *mut c_void,
    ) -> i32;
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    fn IsUserAnAdmin() -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn SendMessageTimeoutW(
        hwnd: *mut c_void,
        msg: u32,
        wparam: usize,
        lparam: *const u16,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
}

#[repr(C)]
struct ShellExecuteInfoW {
    cb_size: u32,
    mask: u32,
    hwnd: *mut c_void,
    verb: *const u16,
    file: *const u16,
    parameters: *const u16,
    directory: *const u16,
    show: i32,
    class: *mut u16,
    hkey_class: *mut c_void,
    hot_key: u32,
    icon: *mut c_void,
    hprocess: *mut c_void,
}

pub fn broadcast_environment_change() {
    const HWND_BROADCAST: *mut c_void = 0xFFFF as *mut c_void;
    const WM_SETTINGCHANGE: u32 = 0x001A;
    let param = wide("Environment");
    unsafe {
        let mut result = 0usize;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            param.as_ptr(),
            0x0002,
            5000,
            &mut result,
        );
    }
}

fn path_target(all_users: bool) -> (Root, &'static str) {
    if all_users {
        (
            Root::LocalMachine,
            "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
        )
    } else {
        (Root::CurrentUser, "Environment")
    }
}

pub fn path_add(all_users: bool, dir: &str) -> Result<bool> {
    let (root, subkey) = path_target(all_users);
    let current = registry::get(root, subkey, "Path").unwrap_or_default();
    let needle = dir.trim_end_matches('\\').to_lowercase();
    if current
        .split(';')
        .any(|part| part.trim().trim_end_matches('\\').to_lowercase() == needle)
    {
        return Ok(false);
    }
    let updated = if current.trim().is_empty() {
        dir.to_string()
    } else {
        format!("{};{}", current.trim_end_matches(';'), dir)
    };
    registry::set(root, subkey, "Path", &updated, true)?;
    broadcast_environment_change();
    Ok(true)
}

pub fn path_remove(all_users: bool, dir: &str) -> Result<bool> {
    let (root, subkey) = path_target(all_users);
    let Some(current) = registry::get(root, subkey, "Path") else {
        return Ok(false);
    };
    let needle = dir.trim_end_matches('\\').to_lowercase();
    let parts: Vec<&str> = current.split(';').collect();
    let kept: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|part| part.trim().trim_end_matches('\\').to_lowercase() != needle)
        .collect();
    if kept.len() == parts.len() {
        return Ok(false);
    }
    registry::set(root, subkey, "Path", &kept.join(";"), true)?;
    broadcast_environment_change();
    Ok(true)
}

pub fn is_elevated() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

pub fn run_elevated(exe: &std::path::Path, args: &[String]) -> Result<u32> {
    let parameters: Vec<String> = args
        .iter()
        .map(|a| {
            if a.contains(' ') || a.contains('"') {
                format!("\"{}\"", a.replace('"', "\\\""))
            } else {
                a.clone()
            }
        })
        .collect();
    let verb = wide("runas");
    let file = wide(exe);
    let params = wide(parameters.join(" "));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        mask: 0x0000_0040 | 0x0000_0100,
        hwnd: std::ptr::null_mut(),
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        parameters: params.as_ptr(),
        directory: std::ptr::null(),
        show: 1,
        class: std::ptr::null_mut(),
        hkey_class: std::ptr::null_mut(),
        hot_key: 0,
        icon: std::ptr::null_mut(),
        hprocess: std::ptr::null_mut(),
    };
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 || info.hprocess.is_null() {
        bail!("elevation was refused or failed");
    }
    unsafe {
        WaitForSingleObject(info.hprocess, 0xFFFF_FFFF);
        let mut code = 1u32;
        GetExitCodeProcess(info.hprocess, &mut code);
        CloseHandle(info.hprocess);
        Ok(code)
    }
}

pub fn console_is_own() -> bool {
    let mut list = [0u32; 4];
    let count = unsafe { GetConsoleProcessList(list.as_mut_ptr(), 4) };
    count <= 1
}

/// Read a line from the console without echoing it.
pub fn read_secret_line() -> Result<String> {
    const STD_INPUT_HANDLE: i32 = -10;
    const ENABLE_ECHO_INPUT: u32 = 0x0004;
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let mut mode = 0u32;
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return read_plain_line();
    }
    unsafe { SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) };
    let mut line = String::new();
    let mut buf = [0u16; 4096];
    loop {
        let mut read = 0u32;
        let ok = unsafe {
            ReadConsoleW(
                handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || read == 0 {
            break;
        }
        let piece = from_wide(&buf[..read as usize]);
        let done = piece.contains('\n');
        line.push_str(piece.trim_end_matches(['\r', '\n']));
        if done {
            break;
        }
    }
    unsafe { SetConsoleMode(handle, mode) };
    println!();
    Ok(line)
}

pub fn read_plain_line() -> Result<String> {
    let mut line = String::new();
    let n = std::io::stdin().read_line(&mut line)?;
    if n == 0 {
        return Ok(String::new());
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}
