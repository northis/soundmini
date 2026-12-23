//! Installation, uninstallation, marker and paths.

use crate::win;
use anyhow::{bail, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const MARKER_NAME: &str = ".soundmini-install.json";
pub const REG_KEY: &str = "Software\\Soundmini";
pub const UNINSTALL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Soundmini";

#[derive(Debug, Clone)]
pub enum Mode {
    User,
    AllUsers,
}

impl Mode {
    pub fn from_all_users(all: bool) -> Mode {
        if all {
            Mode::AllUsers
        } else {
            Mode::User
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::User => "user",
            Mode::AllUsers => "allusers",
        }
    }
    pub fn root(&self) -> *mut std::ffi::c_void {
        match self {
            Mode::User => win::HKCU,
            Mode::AllUsers => win::HKLM,
        }
    }
    pub fn config_dir(&self) -> Result<PathBuf> {
        match self {
            Mode::User => Ok(user_appdata()?.join("Soundmini")),
            Mode::AllUsers => Ok(win::reg_get(
                win::HKLM,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion",
                "ProgramData",
            )
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"))
            .join("Soundmini")),
        }
    }
    pub fn default_dir(&self) -> Result<PathBuf> {
        match self {
            Mode::User => Ok(user_localappdata()?.join("Programs").join("Soundmini")),
            Mode::AllUsers => {
                let pf = win::reg_get(
                    win::HKLM,
                    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion",
                    "ProgramFilesDir",
                )
                .unwrap_or_else(|| "C:\\Program Files".to_string());
                Ok(PathBuf::from(pf).join("Soundmini"))
            }
        }
    }
    pub fn start_menu_dir(&self) -> Result<PathBuf> {
        match self {
            Mode::User => Ok(user_appdata()?
                .join("Microsoft\\Windows\\Start Menu\\Programs")
                .join("Soundmini")),
            Mode::AllUsers => {
                let pd = win::reg_get(
                    win::HKLM,
                    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion",
                    "ProgramData",
                )
                .unwrap_or_else(|| "C:\\ProgramData".to_string());
                Ok(PathBuf::from(pd)
                    .join("Microsoft\\Windows\\Start Menu\\Programs")
                    .join("Soundmini"))
            }
        }
    }
}

pub fn user_appdata() -> Result<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("APPDATA is not set"))
}

pub fn user_localappdata() -> Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("LOCALAPPDATA is not set"))
}

pub fn exe_path() -> Result<PathBuf> {
    Ok(std::env::current_exe()?)
}

/// Locate the install marker next to the running exe, or via the registry.
pub fn find_install() -> Option<(PathBuf, Mode, Value)> {
    let exe = exe_path().ok()?;
    let beside = exe.parent()?.to_path_buf();
    let marker = beside.join(MARKER_NAME);
    if marker.is_file() {
        if let Ok(text) = std::fs::read_to_string(&marker) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                let mode = match value.get("mode").and_then(|m| m.as_str()) {
                    Some("allusers") => Mode::AllUsers,
                    _ => Mode::User,
                };
                return Some((beside, mode, value));
            }
        }
    }
    for (root, mode) in [(win::HKCU, Mode::User), (win::HKLM, Mode::AllUsers)] {
        if let Some(dir) = win::reg_get(root, REG_KEY, "InstallDir") {
            let dir = PathBuf::from(dir);
            // The registry row alone identifies the install: the marker may have
            // been deleted by hand or by a cleanup tool, and `doctor`/`update`
            // must still find the copy to restore it.
            if dir.join("soundmini.exe").is_file() {
                let marker = dir.join(MARKER_NAME);
                let value = std::fs::read_to_string(&marker)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .unwrap_or(Value::Null);
                return Some((dir, mode, value));
            }
        }
    }
    None
}

pub fn marker_write(dir: &Path, mode: &Mode, version: &str, env_file: &Path) -> Result<()> {
    let value = serde_json::json!({
        "installed_at": chrono::Utc::now().to_rfc3339(),
        "mode": mode.as_str(),
        "dir": dir.to_string_lossy(),
        "version": version,
        "env_file": env_file.to_string_lossy(),
    });
    win::write_text_atomic(
        &dir.join(MARKER_NAME),
        &serde_json::to_string_pretty(&value)?,
    )?;
    Ok(())
}

pub fn write_install_registry(mode: &Mode, dir: &Path, version: &str, exe: &Path) -> Result<()> {
    win::reg_set(
        mode.root(),
        REG_KEY,
        "InstallDir",
        &dir.to_string_lossy(),
        false,
    )?;
    win::reg_set(mode.root(), REG_KEY, "Version", version, false)?;
    win::reg_set(
        mode.root(),
        UNINSTALL_KEY,
        "DisplayName",
        "Soundmini",
        false,
    )?;
    win::reg_set(mode.root(), UNINSTALL_KEY, "DisplayVersion", version, false)?;
    win::reg_set(mode.root(), UNINSTALL_KEY, "Publisher", "northis", false)?;
    win::reg_set(
        mode.root(),
        UNINSTALL_KEY,
        "InstallLocation",
        &dir.to_string_lossy(),
        false,
    )?;
    win::reg_set(
        mode.root(),
        UNINSTALL_KEY,
        "DisplayIcon",
        &format!("{},0", exe.to_string_lossy()),
        false,
    )?;
    win::reg_set(
        mode.root(),
        UNINSTALL_KEY,
        "UninstallString",
        &format!("\"{}\" uninstall", exe.to_string_lossy()),
        false,
    )?;
    win::reg_set(
        mode.root(),
        UNINSTALL_KEY,
        "QuietUninstallString",
        &format!("\"{}\" uninstall --quiet --yes", exe.to_string_lossy()),
        false,
    )?;
    win::reg_set(mode.root(), UNINSTALL_KEY, "NoModify", "1", false)?;
    win::reg_set(mode.root(), UNINSTALL_KEY, "NoRepair", "1", false)?;
    Ok(())
}

#[allow(dead_code)]
pub fn below_size(exe: &Path) -> u64 {
    std::fs::metadata(exe).map(|m| m.len() / 1024).unwrap_or(0)
}

pub fn create_shortcuts(mode: &Mode, dir: &Path, exe: &Path, env_file: &Path) -> Result<()> {
    let group = mode.start_menu_dir()?;
    std::fs::create_dir_all(&group)?;
    win::create_shortcut(
        &group.join("Soundmini.lnk"),
        exe,
        "",
        dir,
        "Soundmini",
        exe,
        0,
    )?;
    win::create_shortcut(
        &group.join("Uninstall Soundmini.lnk"),
        exe,
        &format!("uninstall --env-file \"{}\"", env_file.to_string_lossy()),
        dir,
        "Remove Soundmini",
        exe,
        0,
    )?;
    // The Start Menu keeps a cached list: without this the shortcuts stay
    // invisible until Explorer is restarted.
    win::notify_shell(group.parent().unwrap_or(&group));
    write_uninstall_verb(mode, dir, exe, env_file)?;
    Ok(())
}

/// Explorer's shortcut menu: a direct "Uninstall Soundmini" verb that runs the
/// uninstaller, instead of the Windows 11 item that only opens Settings > Apps
/// and makes the user find the app in the list.
///
/// `.lnk` verbs are global to every shortcut on the machine, so the label names
/// the app. The built-in Start Menu item cannot be changed: it is synthesised by
/// the shell from the uninstall registration and always opens Settings on 11.
fn write_uninstall_verb(mode: &Mode, dir: &Path, exe: &Path, env_file: &Path) -> Result<()> {
    let subkey = "Classes\\SystemFileAssociations\\.lnk\\shell\\SoundminiUninstall";
    let label = "Uninstall Soundmini";
    let command = format!(
        "\"{}\" uninstall --env-file \"{}\"",
        exe.to_string_lossy(),
        env_file.to_string_lossy()
    );
    // HKCR is the merged view; a user install writes HKCU\Software\Classes (no admin).
    let root = match mode {
        Mode::User => win::HKCU,
        Mode::AllUsers => win::HKLM,
    };
    let base = format!("Software\\{subkey}");
    win::reg_set(root, &base, "", label, false)?;
    win::reg_set(root, &base, "Icon", &format!("{},0", exe.to_string_lossy()), false)?;
    win::reg_set(root, &base, "MultiSelectModel", "Single", false)?;
    win::reg_set(root, &format!("{base}\\command"), "", &command, false)?;
    // The shell caches verb lists; notify that associations changed.
    win::notify_shell(dir);
    Ok(())
}

fn remove_uninstall_verb(mode: &Mode) {
    let root = match mode {
        Mode::User => win::HKCU,
        Mode::AllUsers => win::HKLM,
    };
    win::reg_delete_tree(
        root,
        "Software\\Classes\\SystemFileAssociations\\.lnk\\shell\\SoundminiUninstall",
    );
}

pub fn remove_shortcuts(mode: &Mode) -> Result<()> {
    let group = mode.start_menu_dir()?;
    let parent = group.parent().map(PathBuf::from);
    let _ = std::fs::remove_dir_all(&group);
    if let Some(parent) = parent {
        win::notify_shell(&parent);
    }
    Ok(())
}

/// Ensure the directories from .env exist (MUSIC_DIR, DATA_DIR, BACKUP_DIR).
pub fn ensure_config_dirs(env_file: &Path) -> Result<Vec<PathBuf>> {
    let mut created = Vec::new();
    let map = soundmini_core::config::load_env(Some(env_file));
    for key in ["MUSIC_DIR", "DATA_DIR", "BACKUP_DIR"] {
        if let Some(value) = map.get(key) {
            let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
            if value.is_empty() {
                continue;
            }
            let expanded = if let Some(rest) = value
                .strip_prefix("~/")
                .or_else(|| value.strip_prefix("~\\"))
            {
                std::env::var_os("USERPROFILE")
                    .map(|h| PathBuf::from(h).join(rest))
                    .unwrap_or_else(|| PathBuf::from(value))
            } else {
                PathBuf::from(value)
            };
            if !expanded.is_absolute() {
                continue;
            }
            if !expanded.exists() {
                // A missing drive (or a path we may not create) must not abort the
                // install: the shortcut, marker and registry come later, and the
                // user gets a warning instead of a half-installed program.
                match std::fs::create_dir_all(&expanded) {
                    Ok(()) => created.push(expanded),
                    Err(err) => eprintln!("warning: cannot create {}: {err}", expanded.display()),
                }
            }
        }
    }
    Ok(created)
}

#[allow(dead_code)]
pub struct InstallOptions {
    pub all_users: bool,
    pub dir: Option<PathBuf>,
    pub no_shortcuts: bool,
    pub no_add_path: bool,
    pub quiet: bool,
    pub yes: bool,
    pub env_file: Option<PathBuf>,
}

pub fn run_install(options: InstallOptions, version: &str) -> Result<()> {
    let mode = Mode::from_all_users(options.all_users);
    if options.all_users && !win::is_elevated() {
        // Re-run this exe elevated with the same arguments.
        let exe = exe_path()?;
        let mut args: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| a != "--elevated")
            .collect();
        if !args.iter().any(|a| a == "--elevated") {
            args.push("--elevated".to_string());
        }
        eprintln!("Requesting administrator rights...");
        let code = win::run_elevated(&exe, &args)?;
        if code != 0 {
            bail!("elevated install failed with code {code}");
        }
        return Ok(());
    }
    let dir = match options.dir.clone() {
        Some(d) => d,
        None => mode.default_dir()?,
    };
    let dir = canonical_install_dir(&dir);
    let current = exe_path()?;
    let env_or_ok = options.env_file.clone();
    let source_env =
        env_or_ok.unwrap_or_else(|| current.parent().unwrap_or(Path::new(".")).join(".env"));
    // .env is optional: without it the utility asks for the settings on first start.
    std::fs::create_dir_all(&dir)?;
    let target_exe = dir.join("soundmini.exe");
    let target_env = dir.join(".env");
    if current != target_exe {
        let tmp = dir.join("soundmini.exe.tmp");
        std::fs::copy(&current, &tmp)?;
        std::fs::rename(&tmp, &target_exe)?;
    }
    if source_env.is_file() && source_env != target_env {
        std::fs::copy(&source_env, &target_env)?;
    }
    if target_env.is_file() {
        // The config lives where the install mode says, next to the exe.
        ensure_config_dirs(&target_env)?;
    }
    // Record the install before the optional steps (PATH, shortcuts): a failure in
    // one of them must not leave an exe the utility no longer recognizes as installed.
    marker_write(&dir, &mode, version, &target_env)?;
    write_install_registry(&mode, &dir, version, &target_exe)?;
    if !options.no_add_path && win::path_add(options.all_users, &dir.to_string_lossy())? {
        eprintln!(
            "Added {} to {} PATH",
            dir.display(),
            if options.all_users { "system" } else { "user" }
        );
    }
    if !options.no_shortcuts {
        match create_shortcuts(&mode, &dir, &target_exe, &target_env) {
            Ok(()) => eprintln!(
                "Created Start Menu shortcuts in {}",
                mode.start_menu_dir()?.display()
            ),
            Err(err) => eprintln!(
                "warning: cannot create Start Menu shortcuts: {err}. Run `soundmini install` again, or create them by hand for {}.",
                target_exe.display()
            ),
        }
    }
    eprintln!(
        "Installed Soundmini {version} to {} ({})",
        dir.display(),
        mode.as_str()
    );
    if target_env.is_file() {
        eprintln!("The .env file is at {}.", target_env.display());
    } else {
        eprintln!("No .env yet: soundmini will ask for the settings on the first start.");
    }
    if options.all_users {
        eprintln!("Note: for all-users installs, keep secrets DPAPI-protected (soundmini init --set ...).");
    }
    Ok(())
}

pub fn run_uninstall(all_users: bool, all_settings: bool, quiet: bool, yes: bool) -> Result<()> {
    let Some((dir, mode, _value)) = find_install() else {
        if !quiet {
            eprintln!("Soundmini is not installed.");
        }
        return Ok(());
    };
    let use_all = all_users || matches!(mode, Mode::AllUsers);
    if use_all && !win::is_elevated() {
        let exe = exe_path()?;
        let mut args: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| a != "--elevated")
            .collect();
        args.push("--elevated".to_string());
        eprintln!("Requesting administrator rights...");
        let code = win::run_elevated(&exe, &args)?;
        if code != 0 {
            bail!("elevated uninstall failed with code {code}");
        }
        return Ok(());
    }
    let mut remove_settings = all_settings;
    if !quiet && !yes && !all_settings {
        eprintln!("Remove Soundmini from {}?", dir.display());
        remove_settings = ask_yes("Also delete .env and settings? [y/N]: ")?;
    }
    let exe = dir.join("soundmini.exe");
    let env = dir.join(".env");
    let _ = win::path_remove(use_all, &dir.to_string_lossy());
    win::reg_delete_tree(mode.root(), REG_KEY);
    win::reg_delete_tree(mode.root(), UNINSTALL_KEY);
    remove_uninstall_verb(&mode);
    let _ = remove_shortcuts(&mode);
    let _ = std::fs::remove_file(dir.join(MARKER_NAME));
    if remove_settings {
        let _ = std::fs::remove_file(&env);
    }
    let current = exe_path()?;
    let self_target = current == exe;
    if !self_target {
        let _ = std::fs::remove_file(&exe);
    }
    if remove_settings && !quiet {
        eprintln!("Settings removed.");
    }
    if self_target {
        // The running exe cannot delete itself; ask cmd.exe to finish the job after exit.
        let exe_s = exe.to_string_lossy().to_string();
        let _ = std::process::Command::new("cmd")
            .args([
                "/C",
                "ping",
                "-n",
                "2",
                "127.0.0.1",
                ">nul",
                "&",
                "del",
                "/f",
                "/q",
                &exe_s,
            ])
            .spawn();
    }
    if !quiet {
        eprintln!("Uninstalled Soundmini from {}.", dir.display());
    }
    Ok(())
}

fn ask_yes(prompt: &str) -> Result<bool> {
    print!("{prompt}");
    use std::io::Write;
    std::io::stdout().flush()?;
    let answer = win::read_plain_line()?;
    Ok(matches!(
        answer.trim().to_lowercase().as_str(),
        "y" | "yes" | "д" | "да"
    ))
}

/// Canonicalize without the `\\?\` prefix: that extended-length form is valid for
/// the file APIs but breaks the command line the shell runs for uninstall.
fn canonical_install_dir(dir: &Path) -> PathBuf {
    let canonical = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let text = canonical.to_string_lossy().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => canonical,
    }
}

/// Default config path when nothing is installed: next to the exe.
pub fn default_env_file() -> PathBuf {
    exe_path()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(".env")))
        .unwrap_or_else(|| PathBuf::from(".env"))
}

pub fn installed_config_path(mode: &Mode) -> Result<PathBuf> {
    Ok(mode.config_dir()?.join(".env"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_dir_has_no_extended_length_prefix() {
        // `\\?\C:\...` works for file APIs but the shell breaks the uninstall
        // command line it builds from the registry.
        let dir = std::env::temp_dir().join(format!("soundmini-dir-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cleaned = canonical_install_dir(&dir);
        assert!(!cleaned.to_string_lossy().starts_with(r"\\?\"), "{cleaned:?}");
        assert!(cleaned.is_absolute());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn uncreatable_music_dir_does_not_fail_the_install() {
        // A music folder on a drive that is not mounted must warn, not abort:
        // aborting is what left installs without shortcuts and without a marker.
        let dir =
            std::env::temp_dir().join(format!("soundmini-install-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        // Z: is not a drive on any CI host, so create_dir_all fails there.
        std::fs::write(&env, "MUSIC_DIR=Z:\\!nope\\sound\nSOUNDSAVE_PORT=8965\n").unwrap();
        let created = ensure_config_dirs(&env).unwrap();
        assert!(created.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
