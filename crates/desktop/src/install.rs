//! User-only installation of Soundmini Player: marker, registry entry,
//! Start Menu / desktop shortcuts, `soundmini://` URI scheme, uninstall.
//!
//! Everything goes to HKCU and `%LOCALAPPDATA%`, so no elevation is needed.

use crate::{paths, update};
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

#[cfg(windows)]
use windows::core::PCWSTR;
#[cfg(windows)]
use windows::Win32::Foundation::WIN32_ERROR;
#[cfg(windows)]
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};
#[cfg(windows)]
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEDIR, SHCNF_PATHW};

/// A located installation: where it lives and which exe it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Install {
    pub dir: PathBuf,
    pub exe: PathBuf,
}

pub fn marker_path(dir: &Path) -> PathBuf {
    dir.join(paths::MARKER_NAME)
}

/// Locate this install: the marker beside the running exe, else the registry.
pub fn find_install() -> Option<Install> {
    let exe = paths::exe_path().ok()?;
    let dir = exe.parent()?.to_path_buf();
    if marker_path(&dir).is_file() {
        return Some(Install { dir, exe });
    }
    let installed = reg_get(paths::REG_KEY, "InstallDir")?;
    let dir = PathBuf::from(installed);
    let exe = dir.join(paths::EXE_NAME);
    exe.is_file().then_some(Install { dir, exe })
}

/// True when this process runs out of its install folder (not the installer
/// copy the user just launched).
pub fn is_installed_copy() -> bool {
    match (find_install(), paths::exe_path()) {
        (Some(install), Ok(current)) => {
            paths::plain_path(&install.exe) == paths::plain_path(&current)
        }
        _ => false,
    }
}

/// Version of the installed exe. The file itself is asked first: an update from
/// inside the player replaces the exe but not the version in the registry.
pub fn installed_version(install: &Install) -> String {
    exe_version(&install.exe)
        .or_else(|| reg_get(paths::REG_KEY, "Version"))
        .unwrap_or_else(|| "0".to_string())
}

/// `major.minor.patch` from the version resource of an exe.
#[cfg(windows)]
fn exe_version(exe: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
    };
    let path = wide_os(exe);
    let path = PCWSTR(path.as_ptr());
    unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path, 0, size, data.as_mut_ptr() as *mut _).ok()?;
        let mut info = std::ptr::null_mut();
        let mut len = 0u32;
        let root = windows::core::w!("\\");
        let found = VerQueryValueW(data.as_ptr() as *const _, root, &mut info, &mut len);
        if !found.as_bool() || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let info = (info as *const VS_FIXEDFILEINFO).read_unaligned();
        let (high, low) = (info.dwFileVersionMS, info.dwFileVersionLS);
        Some(format!("{}.{}.{}", high >> 16, high & 0xffff, low >> 16))
    }
}

pub fn write_marker(dir: &Path, exe: &Path, version: &str) -> Result<()> {
    let value = serde_json::json!({
        "installed_at": chrono::Utc::now().to_rfc3339(),
        "mode": "user",
        "dir": dir.to_string_lossy(),
        "version": version,
        "exe": exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
    });
    paths::write_text_atomic(&marker_path(dir), &serde_json::to_string_pretty(&value)?)
}

/// Copy the running exe into *dir* and record the install.
pub fn install_into(dir: &Path, version: &str) -> Result<PathBuf> {
    let current = paths::exe_path()?;
    let dir = paths::plain_path(dir);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(paths::EXE_NAME);
    if target.is_file() && paths::plain_path(&current) != target {
        // Over an existing copy: a rename works even while that exe still exits.
        let new = paths::new_next_to(&target);
        std::fs::copy(&current, &new)?;
        if !update::swap_exe(&target) {
            let _ = std::fs::remove_file(&new);
            bail!("не удалось заменить {}", target.display());
        }
    } else if paths::plain_path(&current) != target {
        let tmp = dir.join(format!("{}.tmp", paths::EXE_NAME));
        std::fs::copy(&current, &tmp)?;
        std::fs::rename(&tmp, &target)?;
    }
    write_marker(&dir, &target, version)?;
    write_registry(&dir, &target, version)?;
    create_shortcuts(&dir, &target)?;
    register_uri_scheme(&target)?;
    Ok(target)
}

/// Everything that goes to the registry: app row, uninstall row, URI scheme.
pub fn write_registry(dir: &Path, exe: &Path, version: &str) -> Result<()> {
    let exe_s = exe.to_string_lossy().to_string();
    let dir_s = dir.to_string_lossy().to_string();
    reg_set(paths::REG_KEY, "InstallDir", &dir_s, false)?;
    reg_set(paths::REG_KEY, "Version", version, false)?;
    let uninstall = paths::UNINSTALL_KEY;
    reg_set(uninstall, "DisplayName", paths::PRODUCT, false)?;
    reg_set(uninstall, "DisplayVersion", version, false)?;
    reg_set(uninstall, "Publisher", "northis", false)?;
    reg_set(uninstall, "InstallLocation", &dir_s, false)?;
    reg_set(uninstall, "DisplayIcon", &format!("{exe_s},0"), false)?;
    reg_set(
        uninstall,
        "UninstallString",
        &format!("\"{exe_s}\" uninstall"),
        false,
    )?;
    reg_set(
        uninstall,
        "QuietUninstallString",
        &format!("\"{exe_s}\" uninstall --quiet --yes"),
        false,
    )?;
    reg_set(uninstall, "NoModify", "1", false)?;
    reg_set(uninstall, "NoRepair", "1", false)?;
    Ok(())
}

/// Start Menu group with the launcher and the uninstaller.
pub fn create_shortcuts(dir: &Path, exe: &Path) -> Result<()> {
    let group = paths::start_menu_dir()?;
    std::fs::create_dir_all(&group)?;
    create_lnk(
        &group.join(paths::SHORTCUT_NAME),
        exe,
        "",
        dir,
        paths::PRODUCT,
        exe,
        0,
    )?;
    create_lnk(
        &group.join(paths::UNINSTALL_SHORTCUT_NAME),
        exe,
        "uninstall",
        dir,
        &format!("Remove {}", paths::PRODUCT),
        exe,
        0,
    )?;
    notify_shell(group.parent().unwrap_or(&group));
    Ok(())
}

/// The optional desktop shortcut (the install screen asks).
pub fn create_desktop_shortcut(dir: &Path, exe: &Path) -> Result<()> {
    let desktop = paths::desktop_dir()?;
    std::fs::create_dir_all(&desktop)?;
    create_lnk(
        &desktop.join(paths::SHORTCUT_NAME),
        exe,
        "",
        dir,
        paths::PRODUCT,
        exe,
        0,
    )?;
    notify_shell(&desktop);
    Ok(())
}

pub fn remove_desktop_shortcut() {
    if let Ok(desktop) = paths::desktop_dir() {
        let _ = std::fs::remove_file(desktop.join(paths::SHORTCUT_NAME));
        notify_shell(&desktop);
    }
}

/// Register `soundmini://` under HKCU\Software\Classes so Access can return the
/// token through `soundmini://callback?token=...` without elevation.
pub fn register_uri_scheme(exe: &Path) -> Result<()> {
    let key = format!("Software\\Classes\\{}", paths::URI_SCHEME);
    reg_set(&key, "", &format!("URL:{}", paths::PRODUCT), false)?;
    reg_set(&key, "URL Protocol", "", false)?;
    reg_set(
        &format!("{key}\\shell\\open\\command"),
        "",
        &format!("\"{}\" --uri \"%1\"", exe.to_string_lossy()),
        false,
    )?;
    Ok(())
}

fn unregister_uri_scheme() {
    reg_delete_tree(&format!("Software\\Classes\\{}", paths::URI_SCHEME));
}

pub fn remove_shortcuts() {
    if let Ok(group) = paths::start_menu_dir() {
        let parent = group.parent().map(PathBuf::from);
        let _ = std::fs::remove_dir_all(&group);
        if let Some(parent) = parent {
            notify_shell(&parent);
        }
    }
    remove_desktop_shortcut();
}

/// Delete the registry rows, the URI scheme and every shortcut.
pub fn remove_registry() {
    reg_delete_tree(paths::REG_KEY);
    reg_delete_tree(paths::UNINSTALL_KEY);
    unregister_uri_scheme();
    remove_shortcuts();
}

/// Delete the program files and their folder once this process has exited: a
/// running exe cannot delete itself, so a hidden cmd retries until it can.
/// Only our own files go; a folder with anything else in it stays.
pub fn remove_files_after_exit(install: &Install) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd")
        .raw_arg("/C")
        .raw_arg(removal_script(install))
        // The inherited folder may be the install folder: cmd would lock it.
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    Ok(())
}

fn removal_script(install: &Install) -> String {
    let exe = &install.exe;
    let tmp = install.dir.join(format!("{}.tmp", paths::EXE_NAME));
    let files = [
        exe.clone(),
        paths::new_next_to(exe),
        paths::old_next_to(exe),
        tmp,
        marker_path(&install.dir),
    ];
    let files = files
        .map(|file| format!("\"{}\"", file.display()))
        .join(" ");
    let dir = install.dir.display();
    format!(
        "for /l %i in (1,1,30) do @if exist \"{dir}\" \
         (del /f /q {files} & rmdir \"{dir}\" & if exist \"{dir}\" ping -n 2 127.0.0.1) >nul 2>&1"
    )
}

/// Ask the shell to rescan a folder; without it the Start Menu keeps a stale list.
pub fn notify_shell(path: &Path) {
    #[cfg(windows)]
    unsafe {
        let wide = wide_os(path);
        SHChangeNotify(
            SHCNE_UPDATEDIR,
            SHCNF_PATHW,
            Some(wide.as_ptr() as *const _),
            None,
        );
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Plain UTF-16 with a trailing NUL.
#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn wide_os(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
pub fn reg_get(subkey: &str, name: &str) -> Option<String> {
    let mut key = HKEY::default();
    let wide_sub = wide(subkey);
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_sub.as_ptr()),
            0,
            KEY_READ,
            &mut key,
        )
    };
    if status != WIN32_ERROR(0) {
        return None;
    }
    let value = reg_query(key, name);
    unsafe {
        let _ = RegCloseKey(key);
    }
    value
}

#[cfg(not(windows))]
pub fn reg_get(_subkey: &str, _name: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn reg_query(key: HKEY, name: &str) -> Option<String> {
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let wide_name = wide(name);
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if status != WIN32_ERROR(0) || size == 0 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize) / 2 + 1];
    let mut size2 = size;
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size2),
        )
    };
    if status != WIN32_ERROR(0) {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

#[cfg(windows)]
pub fn reg_set(subkey: &str, name: &str, value: &str, expand: bool) -> Result<()> {
    let mut key = HKEY::default();
    let wide_sub = wide(subkey);
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_sub.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if status != WIN32_ERROR(0) {
        bail!("cannot create registry key {subkey} ({status:?})");
    }
    let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let kind = if expand { REG_EXPAND_SZ } else { REG_SZ };
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2) };
    let status = unsafe { RegSetValueExW(key, PCWSTR(wide(name).as_ptr()), 0, kind, Some(bytes)) };
    unsafe {
        let _ = RegCloseKey(key);
    };
    if status != WIN32_ERROR(0) {
        bail!("cannot write registry value {name} ({status:?})");
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn reg_set(_subkey: &str, _name: &str, _value: &str, _expand: bool) -> Result<()> {
    bail!("Windows only")
}

#[cfg(windows)]
pub fn reg_delete_tree(subkey: &str) {
    let wide_sub = wide(subkey);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide_sub.as_ptr()));
    }
}

#[cfg(not(windows))]
pub fn reg_delete_tree(_subkey: &str) {}

/// Create a Windows shell link (.lnk) pointing at *target*. Same COM vtable
/// calls the host utility uses: they already work under the user's profile.
#[cfg(windows)]
pub fn create_lnk(
    lnk: &Path,
    target: &Path,
    args: &str,
    work: &Path,
    description: &str,
    icon: &Path,
    icon_index: i32,
) -> Result<()> {
    use std::ffi::c_void;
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

        set_path(link, wide_os(&paths::plain_path(target)).as_ptr());
        set_args(link, wide(args).as_ptr());
        set_work(link, wide_os(&paths::plain_path(work)).as_ptr());
        set_desc(link, wide(description).as_ptr());
        if icon.is_file() {
            set_icon(link, wide_os(&paths::plain_path(icon)).as_ptr(), icon_index);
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
        let hr = save(persist, wide_os(lnk).as_ptr(), 1);
        prelease(persist);
        release(link);
        if hr != 0 {
            bail!("saving shortcut {} failed: 0x{hr:08x}", lnk.display());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn create_lnk(
    _lnk: &Path,
    _target: &Path,
    _args: &str,
    _work: &Path,
    _description: &str,
    _icon: &Path,
    _icon_index: i32,
) -> Result<()> {
    bail!("Windows only")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_is_written_beside_the_exe() {
        let dir = std::env::temp_dir().join(format!("smp-marker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(paths::EXE_NAME);
        write_marker(&dir, &exe, "0.1.0").unwrap();
        let text = std::fs::read_to_string(marker_path(&dir)).unwrap();
        assert!(text.contains("user"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exe_version_comes_from_the_file() {
        // The build script puts the same resource into the test exe.
        let own = exe_version(&std::env::current_exe().unwrap());
        assert_eq!(own.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(exe_version(Path::new("Cargo.toml")), None);
    }

    #[test]
    fn removal_deletes_our_files_and_keeps_foreign_ones() {
        let root = std::env::temp_dir().join(format!("smp remove (x86) & {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for name in ["clean", "foreign"] {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            let exe = dir.join(paths::EXE_NAME);
            std::fs::write(&exe, "x").unwrap();
            std::fs::write(paths::old_next_to(&exe), "x").unwrap();
            std::fs::write(marker_path(&dir), "x").unwrap();
            if name == "foreign" {
                std::fs::write(dir.join("notes.txt"), "x").unwrap();
            }
            remove_files_after_exit(&Install { dir, exe }).unwrap();
        }
        let gone = |path: PathBuf| {
            (0..100).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                !path.exists()
            })
        };
        assert!(gone(root.join("clean")));
        assert!(gone(root.join("foreign").join(paths::EXE_NAME)));
        assert!(root.join("foreign").join("notes.txt").is_file());
        // The second cmd retries while the foreign folder exists.
        let _ = std::fs::remove_dir_all(&root);
    }
}
