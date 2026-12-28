//! Windows integration: registry, PATH, DPAPI, console input, shortcuts, UAC.

use anyhow::{bail, Result};
use std::ffi::c_void;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_os(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub const HKCU: *mut c_void = 0x8000_0001u32 as *mut c_void;
pub const HKLM: *mut c_void = 0x8000_0002u32 as *mut c_void;
const KEY_READ: u32 = 0x20019;
const KEY_WRITE: u32 = 0x20006;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        hkey: *mut c_void,
        subkey: *const u16,
        options: u32,
        sam: u32,
        result: *mut *mut c_void,
    ) -> i32;
    fn RegCreateKeyExW(
        hkey: *mut c_void,
        subkey: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        sam: u32,
        security: *const c_void,
        result: *mut *mut c_void,
        disposition: *mut u32,
    ) -> i32;
    fn RegQueryValueExW(
        hkey: *mut c_void,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hkey: *mut c_void,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> i32;
    fn RegDeleteValueW(hkey: *mut c_void, name: *const u16) -> i32;
    fn RegDeleteTreeW(hkey: *mut c_void, subkey: *const u16) -> i32;
    fn RegCloseKey(hkey: *mut c_void) -> i32;
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        input: *const DataBlob,
        description: *const u16,
        entropy: *const DataBlob,
        reserved: *const c_void,
        prompt: *const c_void,
        flags: u32,
        output: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const DataBlob,
        description: *mut *mut u16,
        entropy: *const DataBlob,
        reserved: *const c_void,
        prompt: *const c_void,
        flags: u32,
        output: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(ptr: *mut c_void) -> *mut c_void;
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
    fn SHChangeNotify(event: i32, flags: u32, item1: *const u16, item2: *const u16);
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
struct DataBlob {
    cb: u32,
    data: *mut u8,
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

pub fn reg_get(root: *mut c_void, subkey: &str, name: &str) -> Option<String> {
    let mut key: *mut c_void = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide(subkey).as_ptr(), 0, KEY_READ, &mut key) };
    if status != 0 {
        return None;
    }
    let value = reg_query(key, name);
    unsafe { RegCloseKey(key) };
    value
}

fn reg_query(key: *mut c_void, name: &str) -> Option<String> {
    let mut kind = 0u32;
    let mut size = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide(name).as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize) / 2 + 1];
    let mut size2 = size;
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide(name).as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            buf.as_mut_ptr() as *mut u8,
            &mut size2,
        )
    };
    if status != 0 {
        return None;
    }
    Some(from_wide(&buf))
}

pub fn reg_set(
    root: *mut c_void,
    subkey: &str,
    name: &str,
    value: &str,
    expand: bool,
) -> Result<()> {
    let mut key: *mut c_void = std::ptr::null_mut();
    let sub = wide(subkey);
    let status = unsafe {
        RegCreateKeyExW(
            root,
            sub.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_WRITE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        bail!("cannot create registry key {subkey} (error {status})");
    }
    let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let kind = if expand { REG_EXPAND_SZ } else { REG_SZ };
    let status = unsafe {
        RegSetValueExW(
            key,
            wide(name).as_ptr(),
            0,
            kind,
            data.as_ptr() as *const u8,
            (data.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(key) };
    if status != 0 {
        bail!("cannot write registry value {name} (error {status})");
    }
    Ok(())
}

#[allow(dead_code)]
pub fn reg_delete_value(root: *mut c_void, subkey: &str, name: &str) {
    let mut key: *mut c_void = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide(subkey).as_ptr(), 0, KEY_WRITE, &mut key) };
    if status != 0 {
        return;
    }
    unsafe { RegDeleteValueW(key, wide(name).as_ptr()) };
    unsafe { RegCloseKey(key) };
}

pub fn reg_delete_tree(root: *mut c_void, subkey: &str) {
    let sub = wide(subkey);
    unsafe { RegDeleteTreeW(root, sub.as_ptr()) };
}

#[allow(dead_code)]
pub fn reg_get_default(root: *mut c_void, subkey: &str) -> Option<String> {
    let mut key: *mut c_void = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide(subkey).as_ptr(), 0, KEY_READ, &mut key) };
    if status != 0 {
        return None;
    }
    let value = reg_query(key, "");
    unsafe { RegCloseKey(key) };
    value
}

/// Tell the shell a file or folder changed, so the Start Menu rescans it.
/// Without this the shortcuts sit on disk but the menu keeps its cached list.
pub fn notify_shell(path: &std::path::Path) {
    const SHCNE_UPDATEDIR: i32 = 0x0000_1000;
    const SHCNF_PATHW: u32 = 0x0005;
    let wide_path = wide_os(path.as_os_str());
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEDIR,
            SHCNF_PATHW,
            wide_path.as_ptr(),
            std::ptr::null(),
        );
    }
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

fn path_target(all_users: bool) -> (*mut c_void, &'static str) {
    if all_users {
        (
            HKLM,
            "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
        )
    } else {
        (HKCU, "Environment")
    }
}

pub fn path_add(all_users: bool, dir: &str) -> Result<bool> {
    let (root, subkey) = path_target(all_users);
    let current = reg_get(root, subkey, "Path").unwrap_or_default();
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
    reg_set(root, subkey, "Path", &updated, true)?;
    broadcast_environment_change();
    Ok(true)
}

pub fn path_remove(all_users: bool, dir: &str) -> Result<bool> {
    let (root, subkey) = path_target(all_users);
    let Some(current) = reg_get(root, subkey, "Path") else {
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
    reg_set(root, subkey, "Path", &kept.join(";"), true)?;
    broadcast_environment_change();
    Ok(true)
}

pub fn dpapi_protect(data: &[u8], machine: bool) -> Result<Vec<u8>> {
    let input = DataBlob {
        cb: data.len() as u32,
        data: data.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb: 0,
        data: std::ptr::null_mut(),
    };
    let flags = if machine { 0x4 } else { 0 };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
            &mut output,
        )
    };
    if ok == 0 {
        bail!("CryptProtectData failed");
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.cb as usize).to_vec() };
    unsafe { LocalFree(output.data as *mut c_void) };
    Ok(bytes)
}

#[allow(dead_code)]
pub fn dpapi_unprotect(data: &[u8]) -> Result<Vec<u8>> {
    let input = DataBlob {
        cb: data.len() as u32,
        data: data.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb: 0,
        data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            &mut output,
        )
    };
    if ok == 0 {
        bail!("CryptUnprotectData failed (the secret was stored by another user or on another machine)");
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.cb as usize).to_vec() };
    unsafe { LocalFree(output.data as *mut c_void) };
    Ok(bytes)
}

pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b[2] & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[allow(dead_code)]
pub fn base64_decode(text: &str) -> Result<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let Some(a) = val(bytes[i]) else {
            bail!("invalid base64")
        };
        let b = val(*bytes.get(i + 1).unwrap_or(&b'A')).unwrap_or(0);
        out.push((a << 2) | (b >> 4));
        if i + 2 < bytes.len() && bytes[i + 2] != b'=' {
            let c = val(bytes[i + 2]).unwrap_or(0);
            out.push((b << 4) | (c >> 2));
            if i + 3 < bytes.len() && bytes[i + 3] != b'=' {
                let d = val(bytes[i + 3]).unwrap_or(0);
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Ok(out)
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
    let file = wide_os(exe.as_os_str());
    let params = wide(&parameters.join(" "));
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

/// Drop the `\\?\` extended-length prefix: file APIs accept it, but Explorer
/// shows a shortcut with it as having no Target, and the shell cannot run it.
pub fn plain_path(path: &std::path::Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => std::path::PathBuf::from(format!(r"\\{share}")),
            None => std::path::PathBuf::from(rest),
        },
        None => path.to_path_buf(),
    }
}

/// Create a .lnk shortcut with IShellLinkW.
pub fn create_shortcut(
    lnk: &std::path::Path,
    target: &std::path::Path,
    args: &str,
    working_dir: &std::path::Path,
    description: &str,
    icon: &std::path::Path,
    icon_index: i32,
) -> Result<()> {
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            clsctx: u32,
            iid: *const Guid,
            out: *mut *mut c_void,
        ) -> i32;
    }
    #[repr(C)]
    struct Guid {
        d1: u32,
        d2: u16,
        d3: u16,
        d4: [u8; 8],
    }
    const CLSID_SHELL_LINK: Guid = Guid {
        d1: 0x0002_1401,
        d2: 0,
        d3: 0,
        d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_ISHELL_LINK_W: Guid = Guid {
        d1: 0x0002_14F9,
        d2: 0,
        d3: 0,
        d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_IPERSIST_FILE: Guid = Guid {
        d1: 0x0000_010B,
        d2: 0,
        d3: 0,
        d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };

    unsafe {
        let _ = CoInitializeEx(std::ptr::null_mut(), 0x2);
    }
    let mut link: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null_mut(),
            1,
            &IID_ISHELL_LINK_W,
            &mut link,
        )
    };
    if hr != 0 || link.is_null() {
        bail!("CoCreateInstance(ShellLink) failed: 0x{hr:08x}");
    }
    unsafe {
        let vtbl = *(link as *const *const *const c_void);
        let set_desc: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(vtbl.add(7).read());
        let set_work: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(vtbl.add(9).read());
        let set_args: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(vtbl.add(11).read());
        let set_icon: extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
            std::mem::transmute(vtbl.add(17).read());
        let set_path: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(vtbl.add(20).read());
        let query: extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            std::mem::transmute(vtbl.add(0).read());
        let release: extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(vtbl.add(2).read());

        set_path(link, wide_os(plain_path(target).as_os_str()).as_ptr());
        set_args(link, wide(args).as_ptr());
        set_work(link, wide_os(plain_path(working_dir).as_os_str()).as_ptr());
        set_desc(link, wide(description).as_ptr());
        if icon.is_file() {
            set_icon(
                link,
                wide_os(plain_path(icon).as_os_str()).as_ptr(),
                icon_index,
            );
        }
        let mut persist: *mut c_void = std::ptr::null_mut();
        let hr = query(link, &IID_IPERSIST_FILE, &mut persist);
        if hr != 0 || persist.is_null() {
            release(link);
            bail!("QueryInterface(IPersistFile) failed: 0x{hr:08x}");
        }
        let pvtbl = *(persist as *const *const *const c_void);
        let save: extern "system" fn(*mut c_void, *const u16, i32) -> i32 =
            std::mem::transmute(pvtbl.add(6).read());
        let prelease: extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(pvtbl.add(2).read());
        if let Some(parent) = lnk.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let hr = save(persist, wide_os(lnk.as_os_str()).as_ptr(), 1);
        prelease(persist);
        release(link);
        if hr != 0 {
            bail!("saving shortcut {} failed: 0x{hr:08x}", lnk.display());
        }
    }
    Ok(())
}

/// Write text to a file, replacing it atomically.
pub fn write_text_atomic(path: &std::path::Path, text: &str) -> Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_path_strips_the_extended_length_prefix() {
        // A shortcut written with `\\?` shows an empty Target in Explorer and
        // cannot be launched by the shell.
        let cleaned = plain_path(std::path::Path::new(
            r"\\?\C:\Programs\Soundmini\soundmini.exe",
        ));
        assert_eq!(
            cleaned,
            std::path::Path::new(r"C:\Programs\Soundmini\soundmini.exe")
        );
        let clean = std::path::Path::new(r"C:\Programs\Soundmini");
        assert_eq!(plain_path(clean), clean);
        // A network folder keeps the two leading backslashes.
        assert_eq!(
            plain_path(std::path::Path::new(r"\\?\UNC\nas\music\a.mp3")),
            std::path::Path::new(r"\\nas\music\a.mp3")
        );
    }

    #[test]
    fn base64_matches_the_standard() {
        // RFC 4648, section 10, and bytes that need `+` and `/`.
        for (plain, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (&[0xFB, 0xEF, 0xFF], "++//"),
        ] {
            assert_eq!(base64_encode(plain), text);
            assert_eq!(base64_decode(text).unwrap(), plain);
        }
        assert_eq!(base64_decode("Zm9v\r\nYmFy\n").unwrap(), b"foobar");
        assert!(base64_decode("!").is_err());
    }

    #[test]
    fn a_shortcut_holds_its_target_and_arguments() {
        let dir = std::env::temp_dir().join(format!("soundmini-lnk-{}", std::process::id()));
        let exe = std::env::current_exe().unwrap();
        let lnk = dir.join("group").join("Test.lnk");
        create_shortcut(&lnk, &exe, "uninstall --yes", &dir, "About", &exe, 0).unwrap();
        let bytes = std::fs::read(&lnk).unwrap();
        let name = exe.file_name().unwrap().to_string_lossy();
        for text in [&*name, "uninstall --yes", "About"] {
            let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(bytes.windows(text.len()).any(|w| w == text));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
