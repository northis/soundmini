//! Validation of the user-entered install path.
//!
//! Rules follow how Windows installers treat a user-scope target:
//! - must be an absolute path (`C:\...`; `%VAR%` is expanded first);
//! - must not point into a folder that needs elevation to write (Program Files,
//!   ProgramData, Windows, the drive root — the app installs for the current
//!   user only, no admin rights);
//! - must not be a path that already exists as a *file*;
//! - must be writable or creatable; a folder that does not exist yet is fine,
//!   the installer creates the whole chain silently.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum PathCheck {
    Ok(PathBuf),
    Empty,
    /// Not an absolute path or contains invalid characters.
    Invalid(String),
    /// Inside a location that needs administrator rights.
    NeedsElevation(String),
    /// The path names an existing file (not a folder).
    NotAFolder,
    /// The parent chain cannot be created / the folder cannot be written.
    NotWritable(String),
}

impl PathCheck {
    pub fn is_ok(&self) -> bool {
        matches!(self, PathCheck::Ok(_))
    }
    pub fn message(&self) -> Option<String> {
        match self {
            PathCheck::Ok(_) => None,
            PathCheck::Empty => Some("Укажите папку для установки".to_string()),
            PathCheck::Invalid(reason) => Some(reason.clone()),
            PathCheck::NeedsElevation(where_) => Some(format!(
                "Папка {where_} требует прав администратора. Программа устанавливается только \
                 в пользовательскую папку, не требующую прав администратора."
            )),
            PathCheck::NotAFolder => {
                Some("Это файл, а не папка — выберите другую папку.".to_string())
            }
            PathCheck::NotWritable(reason) => Some(format!("Нет доступа к папке: {reason}")),
        }
    }
}

/// Locations that always need admin rights: machine-wide directories and the
/// drive root. Compared case-insensitively, prefix-wise (whole path segments).
fn needs_elevation(path: &Path) -> Option<String> {
    let text = path.to_string_lossy().replace('/', "\\");
    let lower = text.to_lowercase();
    let trimmed = lower.trim_end_matches('\\');
    let env = |key: &str, fallback: &str| -> String {
        std::env::var(key)
            .unwrap_or_else(|_| fallback.to_string())
            .to_lowercase()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string()
    };
    let protected: Vec<(String, &str)> = vec![
        (env("ProgramFiles", "c:\\program files"), "Program Files"),
        (
            env("ProgramFiles(x86)", "c:\\program files (x86)"),
            "Program Files",
        ),
        (env("ProgramW6432", "c:\\program files"), "Program Files"),
        (env("ProgramData", "c:\\programdata"), "ProgramData"),
        (env("SystemRoot", "c:\\windows"), "Windows"),
    ];
    for (prefix, label) in protected {
        if trimmed == prefix || trimmed.starts_with(&format!("{prefix}\\")) {
            return Some(label.to_string());
        }
    }
    // The drive root itself (C:\) and anything directly under it that is a
    // Windows system folder is also off-limits for a user-scope install.
    if is_drive_root(&text) {
        return Some("корень диска".to_string());
    }
    if let Some(system) = lower
        .strip_prefix("c:\\")
        .or_else(|| lower.strip_prefix("c:/"))
    {
        let first = system.split(['\\', '/']).next().unwrap_or("");
        if matches!(
            first,
            "windows"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "system volume information"
        ) {
            return Some(first.to_string());
        }
    }
    None
}

fn is_drive_root(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 3
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
        && bytes[0].is_ascii_alphabetic()
}

/// Test that the folder chain can be created and a file can be written there.
fn writable(path: &Path) -> Result<(), String> {
    // Walk up to the nearest existing ancestor; it must be a writable directory.
    let mut probe = path.to_path_buf();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut missing = false;
    while !probe.exists() {
        missing = true;
        let Some(parent) = probe.parent().map(|p| p.to_path_buf()) else {
            return Err("папка недоступна".to_string());
        };
        if parent == probe {
            break;
        }
        probe = parent;
    }
    if !probe.is_dir() {
        return Err("родительский путь — файл".to_string());
    }
    // Try creating the missing chain (silently, like the installer itself
    // does), remembering what we created so a failed validation rolls back.
    if missing {
        let stages: Vec<PathBuf> = {
            let mut staged = Vec::new();
            let mut cursor = path.to_path_buf();
            while !cursor.exists() {
                staged.push(cursor.clone());
                match cursor.parent() {
                    Some(parent) if parent != cursor => cursor = parent.to_path_buf(),
                    _ => break,
                }
            }
            staged.reverse();
            staged
        };
        for stage in &stages {
            match std::fs::create_dir(stage) {
                Ok(()) => created_dirs.push(stage.clone()),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => {
                    // Clean up what was created and report.
                    for dir in created_dirs.iter().rev() {
                        let _ = std::fs::remove_dir(dir);
                    }
                    return Err(format!("не удалось создать папку: {err}"));
                }
            }
        }
    }
    // A small write probe in the target folder.
    let target = if missing {
        probes_last(&created_dirs).unwrap_or_else(|| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let probe_file = target.join(format!(".smp-write-test-{}", std::process::id()));
    let result = std::fs::write(&probe_file, b"ok")
        .map_err(|err| err.to_string())
        .and_then(|()| {
            std::fs::remove_file(&probe_file)
                .map_err(|err| err.to_string())
                .map(|_| ())
        });
    for dir in created_dirs.iter().rev() {
        let _ = std::fs::remove_dir(dir);
    }
    result
}

fn probes_last(created: &[PathBuf]) -> Option<PathBuf> {
    created.last().filter(|d| d.exists()).cloned()
}

/// Validate a raw string from the text field.
pub fn validate(raw: &str) -> PathCheck {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return PathCheck::Empty;
    }
    let expanded = expand_env(trimmed);
    let path = PathBuf::from(&expanded);
    if !path.is_absolute() {
        return PathCheck::Invalid(
            "Нужен полный путь, например C:\\Users\\...\\Soundmini Player".to_string(),
        );
    }
    if let Some(where_) = needs_elevation(&path) {
        return PathCheck::NeedsElevation(where_);
    }
    if path.exists() && !path.is_dir() {
        return PathCheck::NotAFolder;
    }
    match writable(&path) {
        Ok(()) => PathCheck::Ok(path),
        Err(reason) => PathCheck::NotWritable(reason),
    }
}

/// Expand `%VAR%` references like Explorer's address bar does.
fn expand_env(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(end) = text[i + 1..].find('%').map(|pos| i + 1 + pos) {
                let key = &text[i + 1..end];
                if let Ok(value) = std::env::var(key) {
                    out.push_str(&value);
                    i = end + 1;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_relative_paths_are_rejected() {
        assert_eq!(validate("   "), PathCheck::Empty);
        assert!(matches!(validate("relative\\path"), PathCheck::Invalid(_)));
        assert!(matches!(
            validate("\\\\server\\share"), // UNC isn't absolute by Path::is_absolute on Windows? it is; still not drive-root
            PathCheck::Ok(_) | PathCheck::NotWritable(_) | PathCheck::NeedsElevation(_)
        ));
    }

    #[test]
    fn drive_root_and_system_folders_need_elevation() {
        assert!(matches!(validate("C:\\"), PathCheck::NeedsElevation(_)));
        assert!(matches!(
            validate("C:\\Windows\\Soundmini Player"),
            PathCheck::NeedsElevation(_)
        ));
        assert!(matches!(
            validate("C:\\Program Files\\Soundmini Player"),
            PathCheck::NeedsElevation(_)
        ));
    }

    #[test]
    fn a_user_folder_is_accepted_and_created_silently() {
        let base = std::env::temp_dir().join(format!("smp-validate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let target = base.join("Nested").join("Soundmini Player");
        let result = validate(&target.to_string_lossy());
        assert!(result.is_ok(), "{result:?}");
        // Rolled back after the probe, so validation leaves no traces.
        assert!(!base.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn expand_env_keeps_unknown_vars() {
        assert_eq!(expand_env("%PATH_INVALID%\\x"), "%PATH_INVALID%\\x");
        assert!(expand_env("%TEMP%\\x").to_lowercase().contains("temp"));
    }
}
