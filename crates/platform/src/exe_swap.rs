//! Replace the exe of a running program.
//!
//! Windows lets a running program be *renamed* (only delete and replace are
//! denied), so the current exe becomes `<exe>.old` and `<exe>.new` takes its place.

use std::io;
use std::path::{Path, PathBuf};

/// `<dir>/<exe name>.new` next to *exe*: the update that waits for the swap.
pub fn new_next_to(exe: &Path) -> PathBuf {
    sibling(exe, "new")
}

/// `<dir>/<exe name>.old`: the previous exe, removed on the next start.
pub fn old_next_to(exe: &Path) -> PathBuf {
    sibling(exe, "old")
}

fn sibling(exe: &Path, ext: &str) -> PathBuf {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    exe.with_file_name(format!("{name}.{ext}"))
}

/// Put `<exe>.new` in the place of *exe*. Returns true when the exe on disk was
/// replaced, and an error when the new exe could not be placed.
pub fn swap_exe(exe: &Path) -> io::Result<bool> {
    let new = new_next_to(exe);
    if !new.is_file() {
        return Ok(false);
    }
    let old = old_next_to(exe);
    // A leftover .old from an older run would block the rename.
    let _ = std::fs::remove_file(&old);
    if std::fs::rename(exe, &old).is_err() {
        // Some antivirus holds the exe open; leave .new for the retry on the
        // next start rather than losing the update.
        return Ok(false);
    }
    if let Err(err) = std::fs::copy(&new, exe) {
        // Put the old exe back so the program still starts.
        let _ = std::fs::rename(&old, exe);
        return Err(err);
    }
    let _ = std::fs::remove_file(&new);
    Ok(true)
}

/// Remove `<exe>.old`. Call it on every start: the old process has exited by then
/// and the file is no longer locked.
pub fn remove_old_exe(exe: &Path) {
    let _ = std::fs::remove_file(old_next_to(exe));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("soundmini-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn swap_files_are_next_to_the_exe() {
        let exe = Path::new("Soundmini").join("soundmini.exe");
        let dir = Path::new("Soundmini");
        assert_eq!(new_next_to(&exe), dir.join("soundmini.exe.new"));
        assert_eq!(old_next_to(&exe), dir.join("soundmini.exe.old"));
    }

    #[test]
    fn swap_puts_the_new_exe_in_place_and_keeps_the_old_one() {
        let dir = folder("swap");
        let exe = dir.join("soundmini.exe");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(new_next_to(&exe), "new").unwrap();
        assert!(swap_exe(&exe).unwrap());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(old_next_to(&exe)).unwrap(), "old");
        // .new is consumed; nothing left to swap on the next start.
        assert!(!new_next_to(&exe).exists());
        assert!(!swap_exe(&exe).unwrap());
        remove_old_exe(&exe);
        assert!(!old_next_to(&exe).exists());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_keeps_the_old_exe_when_there_is_nothing_to_swap() {
        let dir = folder("swap-none");
        let exe = dir.join("soundmini.exe");
        std::fs::write(&exe, "old").unwrap();
        assert!(!swap_exe(&exe).unwrap());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
