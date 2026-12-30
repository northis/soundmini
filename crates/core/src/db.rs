//! SQLite index of playlists and tracks.

use rusqlite::{params, Connection};
use std::path::Path;

pub const SCHEMA_VERSION: i64 = 3;

/// Increase it when the same file gives other tags or another cover than before.
/// It is not a part of the schema: an older image can still open the database.
const TAG_READER_VERSION: &str = "2";

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS playlists (
    id INTEGER PRIMARY KEY,
    folder_name TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    syncable INTEGER NOT NULL DEFAULT 0,
    missing INTEGER NOT NULL DEFAULT 0,
    track_count INTEGER NOT NULL DEFAULT 0,
    last_scanned_at TEXT,
    last_scan_error TEXT,
    last_synced_at TEXT,
    last_sync_status TEXT,
    last_sync_error TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS playlists_one_syncable
    ON playlists(syncable) WHERE syncable = 1;
CREATE TABLE IF NOT EXISTS tracks (
    id INTEGER PRIMARY KEY,
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    number INTEGER NOT NULL,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    artists TEXT NOT NULL,
    album TEXT,
    year INTEGER,
    duration_s REAL,
    format TEXT NOT NULL,
    bitrate_kbps INTEGER,
    sample_rate_hz INTEGER,
    size_bytes INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    etag TEXT NOT NULL,
    has_cover INTEGER NOT NULL DEFAULT 0,
    cover_hash TEXT,
    UNIQUE(playlist_id, filename)
);
CREATE INDEX IF NOT EXISTS tracks_playlist_position
    ON tracks(playlist_id, position);
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

#[derive(Debug, Clone)]
pub struct PlaylistRow {
    pub id: i64,
    pub folder_name: String,
    pub name: String,
    pub syncable: bool,
    pub missing: bool,
    pub track_count: i64,
    pub last_scanned_at: Option<String>,
    pub last_scan_error: Option<String>,
    pub last_synced_at: Option<String>,
    pub last_sync_status: Option<String>,
    pub last_sync_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TrackRow {
    pub id: i64,
    pub playlist_id: i64,
    pub filename: String,
    pub number: i64,
    pub position: i64,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub year: Option<i64>,
    pub duration_s: Option<f64>,
    pub format: String,
    pub bitrate_kbps: Option<i64>,
    pub sample_rate_hz: Option<i64>,
    pub size_bytes: i64,
    pub mtime_ns: i64,
    pub etag: String,
    pub has_cover: bool,
    pub cover_hash: Option<String>,
}

pub fn now_iso() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.6f+00:00")
        .to_string()
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA journal_mode = WAL;",
    )?;
    Ok(conn)
}

fn row_to_playlist(row: &rusqlite::Row) -> rusqlite::Result<PlaylistRow> {
    Ok(PlaylistRow {
        id: row.get("id")?,
        folder_name: row.get("folder_name")?,
        name: row.get("name")?,
        syncable: row.get::<_, i64>("syncable")? != 0,
        missing: row.get::<_, i64>("missing")? != 0,
        track_count: row.get("track_count")?,
        last_scanned_at: row.get("last_scanned_at")?,
        last_scan_error: row.get("last_scan_error")?,
        last_synced_at: row.get("last_synced_at")?,
        last_sync_status: row.get("last_sync_status")?,
        last_sync_error: row.get("last_sync_error")?,
    })
}

fn row_to_track(row: &rusqlite::Row) -> rusqlite::Result<TrackRow> {
    let artists_raw: String = row.get("artists")?;
    let artists: Vec<String> = serde_json::from_str(&artists_raw).unwrap_or_default();
    Ok(TrackRow {
        id: row.get("id")?,
        playlist_id: row.get("playlist_id")?,
        filename: row.get("filename")?,
        number: row.get("number")?,
        position: row.get("position")?,
        title: row.get("title")?,
        artists,
        album: row.get("album")?,
        year: row.get("year")?,
        duration_s: row.get("duration_s")?,
        format: row.get("format")?,
        bitrate_kbps: row.get("bitrate_kbps")?,
        sample_rate_hz: row.get("sample_rate_hz")?,
        size_bytes: row.get("size_bytes")?,
        mtime_ns: row.get("mtime_ns")?,
        etag: row.get("etag")?,
        has_cover: row.get::<_, i64>("has_cover")? != 0,
        cover_hash: row.get("cover_hash")?,
    })
}

pub struct LibraryStore {
    pub path: std::path::PathBuf,
}

pub struct TrackUpsert {
    pub filename: String,
    pub number: i64,
    pub position: i64,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub year: Option<i64>,
    pub duration_s: Option<f64>,
    pub format: String,
    pub bitrate_kbps: Option<i64>,
    pub sample_rate_hz: Option<i64>,
    pub size_bytes: i64,
    pub mtime_ns: i64,
    pub etag: String,
    pub has_cover: bool,
    pub cover_hash: Option<String>,
}

impl LibraryStore {
    pub fn new(path: impl AsRef<Path>) -> LibraryStore {
        LibraryStore {
            path: path.as_ref().to_path_buf(),
        }
    }

    pub fn init(&self) -> anyhow::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = connect(&self.path)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            anyhow::bail!("Library database is newer than this app (schema {version})");
        }
        conn.execute_batch(SCHEMA)?;
        if version < SCHEMA_VERSION {
            let columns: Vec<String> = conn
                .prepare("PRAGMA table_info(tracks)")?
                .query_map([], |r| r.get::<_, String>(1))?
                .collect::<Result<_, _>>()?;
            if !columns.iter().any(|c| c == "year") {
                conn.execute("ALTER TABLE tracks ADD COLUMN year INTEGER", [])?;
            }
            if !columns.iter().any(|c| c == "cover_hash") {
                conn.execute("ALTER TABLE tracks ADD COLUMN cover_hash TEXT", [])?;
            }
            if version < 2 {
                conn.execute("UPDATE tracks SET mtime_ns = -1", [])?;
            }
            if version == 0 {
                // A new index: the first scan already reads the files the current way.
                conn.execute(
                    "INSERT OR IGNORE INTO meta (key, value) VALUES ('tag_reader', ?)",
                    params![TAG_READER_VERSION],
                )?;
            }
            conn.execute(&format!("PRAGMA user_version = {SCHEMA_VERSION}"), [])?;
        }
        conn.execute(
            "CREATE INDEX IF NOT EXISTS tracks_cover_hash ON tracks(cover_hash)",
            [],
        )?;
        Ok(())
    }

    /// Mark all tracks for a new read of their files when an older version filled
    /// the index. Returns true when the next scan has this work.
    pub fn expire_old_tags(&self) -> anyhow::Result<bool> {
        let mut conn = connect(&self.path)?;
        let transaction = conn.transaction()?;
        let current: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM meta WHERE key = 'tag_reader' AND value = ?)",
            params![TAG_READER_VERSION],
            |r| r.get(0),
        )?;
        if current {
            return Ok(false);
        }
        let expired = transaction.execute("UPDATE tracks SET mtime_ns = -1", [])?;
        transaction.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('tag_reader', ?)",
            params![TAG_READER_VERSION],
        )?;
        transaction.commit()?;
        Ok(expired > 0)
    }

    pub fn list_playlists(&self, include_missing: bool) -> anyhow::Result<Vec<PlaylistRow>> {
        let conn = connect(&self.path)?;
        let mut query = String::from("SELECT * FROM playlists");
        if !include_missing {
            query.push_str(" WHERE missing = 0");
        }
        query.push_str(" ORDER BY syncable DESC, name COLLATE NOCASE, id");
        let mut stmt = conn.prepare(&query)?;
        let rows = stmt
            .query_map([], row_to_playlist)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_playlist(&self, id: i64) -> anyhow::Result<Option<PlaylistRow>> {
        let conn = connect(&self.path)?;
        let mut stmt = conn.prepare("SELECT * FROM playlists WHERE id = ?")?;
        let mut rows = stmt.query_map(params![id], row_to_playlist)?;
        Ok(rows.next().transpose()?)
    }

    pub fn upsert_playlist(
        &self,
        folder_name: &str,
        name: &str,
        syncable: bool,
    ) -> anyhow::Result<i64> {
        let conn = connect(&self.path)?;
        if syncable {
            conn.execute(
                "UPDATE playlists SET syncable = 0 WHERE folder_name != ?",
                params![folder_name],
            )?;
        }
        conn.execute(
            "INSERT INTO playlists (folder_name, name, syncable, missing) VALUES (?, ?, ?, 0)
             ON CONFLICT(folder_name) DO UPDATE SET name = excluded.name, syncable = excluded.syncable, missing = 0",
            params![folder_name, name, syncable as i64],
        )?;
        let id: i64 = conn.query_row(
            "SELECT id FROM playlists WHERE folder_name = ?",
            params![folder_name],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    pub fn mark_missing(&self, active: &std::collections::HashSet<String>) -> anyhow::Result<()> {
        let conn = connect(&self.path)?;
        let mut stmt = conn.prepare("SELECT folder_name FROM playlists WHERE missing = 0")?;
        let existing: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for folder in existing {
            if !active.contains(&folder) {
                conn.execute(
                    "UPDATE playlists SET missing = 1 WHERE folder_name = ?",
                    params![folder],
                )?;
            }
        }
        Ok(())
    }

    pub fn set_playlist_scanned(
        &self,
        id: i64,
        track_count: i64,
        error: Option<&str>,
    ) -> anyhow::Result<()> {
        let conn = connect(&self.path)?;
        conn.execute(
            "UPDATE playlists SET track_count = ?, last_scanned_at = ?, last_scan_error = ? WHERE id = ?",
            params![track_count, now_iso(), error, id],
        )?;
        Ok(())
    }

    pub fn record_sync(&self, id: i64, status: &str, error: Option<&str>) -> anyhow::Result<()> {
        let conn = connect(&self.path)?;
        conn.execute(
            "UPDATE playlists SET last_synced_at = ?, last_sync_status = ?, last_sync_error = ? WHERE id = ?",
            params![now_iso(), status, error, id],
        )?;
        Ok(())
    }

    pub fn tracks_for_playlist(&self, playlist_id: i64) -> anyhow::Result<Vec<TrackRow>> {
        let conn = connect(&self.path)?;
        let mut stmt =
            conn.prepare("SELECT * FROM tracks WHERE playlist_id = ? ORDER BY position, id")?;
        let rows = stmt
            .query_map(params![playlist_id], row_to_track)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_track(&self, playlist_id: i64, track_id: i64) -> anyhow::Result<Option<TrackRow>> {
        let conn = connect(&self.path)?;
        let mut stmt = conn.prepare("SELECT * FROM tracks WHERE playlist_id = ? AND id = ?")?;
        let mut rows = stmt.query_map(params![playlist_id, track_id], row_to_track)?;
        Ok(rows.next().transpose()?)
    }

    /// Tracks with this cover: the first ones, in case a file is already gone.
    pub fn tracks_with_cover(&self, cover_hash: &str) -> anyhow::Result<Vec<TrackRow>> {
        let conn = connect(&self.path)?;
        let mut stmt = conn.prepare(
            "SELECT * FROM tracks WHERE cover_hash = ?
             AND playlist_id IN (SELECT id FROM playlists WHERE missing = 0)
             ORDER BY id LIMIT 5",
        )?;
        let rows = stmt
            .query_map(params![cover_hash], row_to_track)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn upsert_track(&self, playlist_id: i64, t: &TrackUpsert) -> anyhow::Result<()> {
        let conn = connect(&self.path)?;
        conn.execute(
            "INSERT INTO tracks (playlist_id, filename, number, position, title, artists, album, year, duration_s,
                format, bitrate_kbps, sample_rate_hz, size_bytes, mtime_ns, etag, has_cover, cover_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(playlist_id, filename) DO UPDATE SET
                number = excluded.number, position = excluded.position, title = excluded.title,
                artists = excluded.artists, album = excluded.album, year = excluded.year,
                duration_s = excluded.duration_s, format = excluded.format, bitrate_kbps = excluded.bitrate_kbps,
                sample_rate_hz = excluded.sample_rate_hz, size_bytes = excluded.size_bytes,
                mtime_ns = excluded.mtime_ns, etag = excluded.etag, has_cover = excluded.has_cover,
                cover_hash = excluded.cover_hash",
            params![
                playlist_id,
                t.filename,
                t.number,
                t.position,
                t.title,
                serde_json::to_string(&t.artists).unwrap_or_else(|_| "[]".to_string()),
                t.album,
                t.year,
                t.duration_s,
                t.format,
                t.bitrate_kbps,
                t.sample_rate_hz,
                t.size_bytes,
                t.mtime_ns,
                t.etag,
                t.has_cover as i64,
                t.cover_hash,
            ],
        )?;
        Ok(())
    }

    pub fn set_cover_hash(&self, track_id: i64, cover_hash: &str) -> anyhow::Result<()> {
        let conn = connect(&self.path)?;
        conn.execute(
            "UPDATE tracks SET cover_hash = ? WHERE id = ?",
            params![cover_hash, track_id],
        )?;
        Ok(())
    }

    pub fn delete_tracks(&self, playlist_id: i64, filenames: &[String]) -> anyhow::Result<usize> {
        if filenames.is_empty() {
            return Ok(0);
        }
        let conn = connect(&self.path)?;
        let mut deleted = 0;
        for filename in filenames {
            deleted += conn.execute(
                "DELETE FROM tracks WHERE playlist_id = ? AND filename = ?",
                params![playlist_id, filename],
            )?;
        }
        Ok(deleted)
    }

    pub fn update_positions(
        &self,
        playlist_id: i64,
        ordered: &[(String, i64, i64)],
    ) -> anyhow::Result<()> {
        let conn = connect(&self.path)?;
        for (filename, number, position) in ordered {
            conn.execute(
                "UPDATE tracks SET number = ?, position = ? WHERE playlist_id = ? AND filename = ?",
                params![number, position, playlist_id, filename],
            )?;
        }
        Ok(())
    }
}
