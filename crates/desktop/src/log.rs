//! The log: main events only, one file per day in `%LOCALAPPDATA%`. Never log
//! the Access token.

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);

struct State {
    enabled: bool,
    /// Day of the last line. A new day starts a new file and drops the old ones,
    /// so a player that runs for weeks needs no timer.
    day: String,
}

static STATE: Mutex<State> = Mutex::new(State {
    enabled: false,
    day: String::new(),
});

/// Delete old files, take the setting and log panics: a windowed program has no
/// console to show them.
pub fn init(enabled: bool) {
    if let Ok(dir) = crate::paths::logs_dir() {
        remove_old(&dir);
    }
    set_enabled(enabled);
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        write(&format!("panic: {panic}"));
        default(panic);
    }));
}

pub fn set_enabled(enabled: bool) {
    if let Ok(mut state) = STATE.lock() {
        state.enabled = enabled;
    }
}

/// Add a line. A log that cannot be written must not disturb the player.
pub fn write(message: &str) {
    let (Ok(mut state), Ok(dir)) = (STATE.lock(), crate::paths::logs_dir()) else {
        return;
    };
    if !state.enabled {
        return;
    }
    let now = chrono::Local::now();
    let day = now.format("%Y-%m-%d").to_string();
    if state.day != day {
        remove_old(&dir);
        let _ = std::fs::create_dir_all(&dir);
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("player-{day}.log")));
    state.day = day;
    if let Ok(mut file) = file {
        // One write call, so lines of two processes do not mix.
        let line = format!("{} {message}\r\n", now.format("%H:%M:%S"));
        let _ = file.write_all(line.as_bytes());
    }
}

fn remove_old(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_string_lossy().ends_with(".log");
        let age = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.elapsed().ok());
        if ours && age > Some(KEEP) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_logs_older_than_a_week_are_deleted() {
        let dir = std::env::temp_dir().join(format!("smp-logs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let day = Duration::from_secs(24 * 60 * 60);
        for (name, days) in [("old.log", 8), ("new.log", 6), ("old.txt", 8)] {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - day * days)
                .unwrap();
        }
        remove_old(&dir);
        let left = ["old.log", "new.log", "old.txt"].map(|name| dir.join(name).exists());
        assert_eq!(left, [false, true, true]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
