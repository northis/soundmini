//! User-only installation of Soundmini Player: marker, registry entry,
//! Start Menu / desktop shortcuts, `soundmini://` URI scheme, uninstall.
//!
//! Everything goes to HKCU and `%LOCALAPPDATA%`, so no elevation is needed.

use crate::i18n::tf;
use crate::paths;
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

use soundmini_platform::exe_swap::{new_next_to, old_next_to, swap_exe};
use soundmini_platform::os_error::english;
use soundmini_platform::paths::{canonical_path, write_text_atomic};
use soundmini_platform::registry::{self, Root};
use soundmini_platform::shell::{create_shortcut, has_app_id, notify_shell, Shortcut};
use soundmini_platform::wide;
use windows::core::PCWSTR;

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
    let installed = registry::get(Root::CurrentUser, paths::REG_KEY, "InstallDir")?;
    let dir = PathBuf::from(installed);
    let exe = dir.join(paths::EXE_NAME);
    exe.is_file().then_some(Install { dir, exe })
}

/// True when this process runs out of its install folder (not the installer
/// copy the user just launched).
pub fn is_installed_copy() -> bool {
    match (find_install(), paths::exe_path()) {
        (Some(install), Ok(current)) => canonical_path(&install.exe) == canonical_path(&current),
        _ => false,
    }
}

/// Version of the installed exe. The file itself is asked first: an update from
/// inside the player replaces the exe but not the version in the registry.
pub fn installed_version(install: &Install) -> String {
    exe_version(&install.exe)
        .or_else(|| registry::get(Root::CurrentUser, paths::REG_KEY, "Version"))
        .unwrap_or_else(|| "0".to_string())
}

/// `major.minor.patch` from the version resource of an exe.
#[cfg(windows)]
fn exe_version(exe: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
    };
    let path = wide(exe);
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
    write_text_atomic(&marker_path(dir), &serde_json::to_string_pretty(&value)?)
}

/// Copy the running exe into *dir* and record the install.
pub fn install_into(dir: &Path, version: &str) -> Result<PathBuf> {
    let current = paths::exe_path()?;
    let dir = canonical_path(dir);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(paths::EXE_NAME);
    if target.is_file() && canonical_path(&current) != target {
        // Over an existing copy: a rename works even while that exe still exits.
        let new = new_next_to(&target);
        std::fs::copy(&current, &new)?;
        if !swap_exe(&target).unwrap_or(false) {
            let _ = std::fs::remove_file(&new);
            bail!(tf("install.replace_failed", &[("file", &target.display())]));
        }
    } else if canonical_path(&current) != target {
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
    registry::set(
        Root::CurrentUser,
        paths::REG_KEY,
        "InstallDir",
        &dir_s,
        false,
    )?;
    registry::set(Root::CurrentUser, paths::REG_KEY, "Version", version, false)?;
    let uninstall = paths::UNINSTALL_KEY;
    registry::set(
        Root::CurrentUser,
        uninstall,
        "DisplayName",
        paths::PRODUCT,
        false,
    )?;
    registry::set(
        Root::CurrentUser,
        uninstall,
        "DisplayVersion",
        version,
        false,
    )?;
    registry::set(Root::CurrentUser, uninstall, "Publisher", "northis", false)?;
    registry::set(
        Root::CurrentUser,
        uninstall,
        "InstallLocation",
        &dir_s,
        false,
    )?;
    registry::set(
        Root::CurrentUser,
        uninstall,
        "DisplayIcon",
        &format!("{exe_s},0"),
        false,
    )?;
    registry::set(
        Root::CurrentUser,
        uninstall,
        "UninstallString",
        &format!("\"{exe_s}\" uninstall"),
        false,
    )?;
    registry::set(
        Root::CurrentUser,
        uninstall,
        "QuietUninstallString",
        &format!("\"{exe_s}\" uninstall --quiet --yes"),
        false,
    )?;
    registry::set(Root::CurrentUser, uninstall, "NoModify", "1", false)?;
    registry::set(Root::CurrentUser, uninstall, "NoRepair", "1", false)?;
    Ok(())
}

/// Start Menu group with the launcher and the uninstaller.
pub fn create_shortcuts(dir: &Path, exe: &Path) -> Result<()> {
    let group = paths::start_menu_dir()?;
    std::fs::create_dir_all(&group)?;
    create_shortcut(
        &group.join(paths::SHORTCUT_NAME),
        &Shortcut {
            target: exe,
            args: "",
            working_dir: dir,
            description: paths::PRODUCT,
            app_id: None,
        },
    )?;
    create_uninstall_shortcut(&group, dir, exe)?;
    notify_shell(group.parent().unwrap_or(&group));
    notify_shell(&group);
    Ok(())
}

fn create_uninstall_shortcut(group: &Path, dir: &Path, exe: &Path) -> Result<()> {
    create_shortcut(
        &group.join(paths::UNINSTALL_SHORTCUT_NAME),
        &Shortcut {
            target: exe,
            args: "uninstall",
            working_dir: dir,
            description: &format!("Remove {}", paths::PRODUCT),
            app_id: Some(paths::UNINSTALL_APP_ID),
        },
    )
}

/// Versions up to 0.1.44 wrote the uninstall shortcut without its own ID, and an
/// update from inside the player does not write shortcuts. A shortcut that the
/// user deleted stays deleted.
pub fn repair_uninstall_shortcut() {
    let (Some(install), Ok(group)) = (find_install(), paths::start_menu_dir()) else {
        return;
    };
    let lnk = group.join(paths::UNINSTALL_SHORTCUT_NAME);
    if !lnk.is_file() || has_app_id(&lnk, paths::UNINSTALL_APP_ID) {
        return;
    }
    match create_uninstall_shortcut(&group, &install.dir, &install.exe) {
        Ok(()) => notify_shell(&group),
        Err(err) => crate::log::write(&format!(
            "cannot update the uninstall shortcut: {}",
            english(err.as_ref())
        )),
    }
}

/// The optional desktop shortcut (the install screen asks).
pub fn create_desktop_shortcut(dir: &Path, exe: &Path) -> Result<()> {
    let desktop = paths::desktop_dir()?;
    std::fs::create_dir_all(&desktop)?;
    create_shortcut(
        &desktop.join(paths::SHORTCUT_NAME),
        &Shortcut {
            target: exe,
            args: "",
            working_dir: dir,
            description: paths::PRODUCT,
            app_id: None,
        },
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
    registry::set(
        Root::CurrentUser,
        &key,
        "",
        &format!("URL:{}", paths::PRODUCT),
        false,
    )?;
    registry::set(Root::CurrentUser, &key, "URL Protocol", "", false)?;
    registry::set(
        Root::CurrentUser,
        &format!("{key}\\shell\\open\\command"),
        "",
        &format!("\"{}\" --uri \"%1\"", exe.to_string_lossy()),
        false,
    )?;
    Ok(())
}

fn unregister_uri_scheme() {
    registry::delete_tree(
        Root::CurrentUser,
        &format!("Software\\Classes\\{}", paths::URI_SCHEME),
    );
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
    registry::delete_tree(Root::CurrentUser, paths::REG_KEY);
    registry::delete_tree(Root::CurrentUser, paths::UNINSTALL_KEY);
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
        new_next_to(exe),
        old_next_to(exe),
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
            std::fs::write(old_next_to(&exe), "x").unwrap();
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
