//! Flat playlist discovery and database reconciliation.

use crate::db::{LibraryStore, PlaylistRow, TrackRow, TrackUpsert};
use crate::metadata::{
    etag_for_stat, is_supported_audio, natural_key, read_library_metadata, track_number,
};
use crate::settings::{resolve, WebSettings};
use soundmini_platform::os_error::english;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

const SYSTEM_FOLDERS: &[&str] = &[
    "@eaDir",
    "#recycle",
    "System Volume Information",
    "$RECYCLE.BIN",
];

#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    pub playlists: usize,
    pub tracks: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub covers: usize,
    pub warnings: Vec<String>,
    pub elapsed_s: f64,
}

pub struct LibraryError(pub String);

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub struct LibraryScanner {
    pub settings: WebSettings,
    pub store: LibraryStore,
    lock: Mutex<()>,
}

impl LibraryScanner {
    pub fn new(settings: WebSettings, store: LibraryStore) -> LibraryScanner {
        LibraryScanner {
            settings,
            store,
            lock: Mutex::new(()),
        }
    }

    pub fn reconcile(&self, force: bool, refresh_covers: bool) -> anyhow::Result<ScanReport> {
        let _guard = self.lock.lock().unwrap();
        let started = Instant::now();
        self.settings.ensure()?;
        let mut report = ScanReport::default();
        let mut active: HashSet<String> = HashSet::new();
        for (folder_name, path, name) in self.discover_playlists() {
            active.insert(folder_name.clone());
            let syncable = self.settings.import && path == self.settings.target_dir;
            let playlist_id = self.store.upsert_playlist(&folder_name, &name, syncable)?;
            report.playlists += 1;
            if let Err(err) = self.scan_playlist(
                playlist_id,
                &folder_name,
                &path,
                force,
                refresh_covers,
                &mut report,
            ) {
                report.warnings.push(format!("{name}: {err}"));
                self.store
                    .set_playlist_scanned(playlist_id, 0, Some(&err.to_string()))?;
            }
        }
        self.store.mark_missing(&active)?;
        report.elapsed_s = started.elapsed().as_secs_f64();
        Ok(report)
    }

    pub fn reconcile_playlist(
        &self,
        folder_name: &str,
        force: bool,
        refresh_covers: bool,
    ) -> Result<ScanReport, LibraryError> {
        let _guard = self.lock.lock().unwrap();
        let started = Instant::now();
        self.settings
            .ensure()
            .map_err(|e| LibraryError(english(e.as_ref())))?;
        let (path, name) = self.playlist_target(folder_name)?;
        let mut report = ScanReport {
            playlists: 1,
            ..Default::default()
        };
        let syncable = self.settings.import && path == self.settings.target_dir;
        let playlist_id = self
            .store
            .upsert_playlist(folder_name, &name, syncable)
            .map_err(|e| LibraryError(e.to_string()))?;
        if let Err(err) = self.scan_playlist(
            playlist_id,
            folder_name,
            &path,
            force,
            refresh_covers,
            &mut report,
        ) {
            let _ = self
                .store
                .set_playlist_scanned(playlist_id, 0, Some(&err.to_string()));
            return Err(LibraryError(err.to_string()));
        }
        report.elapsed_s = started.elapsed().as_secs_f64();
        Ok(report)
    }

    fn playlist_target(&self, folder_name: &str) -> Result<(PathBuf, String), LibraryError> {
        if folder_name == "." {
            if self.settings.import && self.settings.is_multi_playlist() {
                return Err(LibraryError(
                    "MUSIC_DIR is the library root; specify a playlist folder instead".into(),
                ));
            }
            let path = self.settings.music_dir.clone();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Library".into());
            return Ok((path, name));
        }
        if !self.settings.is_multi_playlist() {
            return Err(LibraryError(
                "The library is a single flat playlist; scan MUSIC_DIR instead".into(),
            ));
        }
        let path = self
            .settings
            .playlist_path(folder_name)
            .map_err(LibraryError)?;
        if path
            .file_name()
            .map(|n| n.to_string_lossy().starts_with('.'))
            .unwrap_or(false)
        {
            return Err(LibraryError(format!(
                "Not a playlist folder: {}",
                path.display()
            )));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() || SYSTEM_FOLDERS.contains(&name.as_str()) {
            return Err(LibraryError(format!(
                "Not a playlist folder: {}",
                path.display()
            )));
        }
        if path == self.settings.data_dir || path == self.settings.covers_dir() {
            return Err(LibraryError(format!(
                "Not a playlist folder: {}",
                path.display()
            )));
        }
        if !path.is_dir() {
            return Err(LibraryError(format!(
                "Playlist folder does not exist: {}",
                path.display()
            )));
        }
        Ok((path, name))
    }

    pub fn discover_playlists(&self) -> Vec<(String, PathBuf, String)> {
        if !self.settings.is_multi_playlist() {
            let root = self.settings.music_dir.clone();
            let name = root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Library".into());
            return vec![(".".to_string(), root, name)];
        }
        let mut playlists = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.settings.music_dir) else {
            return playlists;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !entry.path().is_dir()
                || name.starts_with('.')
                || SYSTEM_FOLDERS.contains(&name.as_str())
            {
                continue;
            }
            let resolved = resolve(&entry.path());
            if resolved == self.settings.data_dir || resolved == self.settings.covers_dir() {
                continue;
            }
            playlists.push((name.clone(), resolved, name));
        }
        playlists.sort_by_key(|a| natural_key(&a.2));
        // Without the import, tracks beside the folders are a playlist too.
        let root = &self.settings.music_dir;
        let loose = |p: PathBuf| p.is_file() && is_supported_audio(&p);
        let has_loose = std::fs::read_dir(root)
            .is_ok_and(|entries| entries.flatten().any(|entry| loose(entry.path())));
        if !self.settings.import && has_loose {
            let name = root.file_name().map(|n| n.to_string_lossy().to_string());
            let name = name.unwrap_or_else(|| "Library".into());
            playlists.push((".".to_string(), root.clone(), name));
        }
        playlists
    }

    fn scan_playlist(
        &self,
        playlist_id: i64,
        folder_name: &str,
        path: &Path,
        force: bool,
        refresh_covers: bool,
        report: &mut ScanReport,
    ) -> anyhow::Result<()> {
        if refresh_covers {
            report.covers += self.invalidate_covers(folder_name);
        }
        let existing: HashMap<String, TrackRow> = self
            .store
            .tracks_for_playlist(playlist_id)?
            .into_iter()
            .map(|t| (t.filename.clone(), t))
            .collect();
        let mut files: Vec<(PathBuf, i64, i64)> = Vec::new();
        let base_canon = resolve(path);
        let entries = std::fs::read_dir(path)?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let p = entry.path();
            if p.is_dir() {
                // These folders are playlists themselves.
                if folder_name == "." && self.settings.is_multi_playlist() {
                    continue;
                }
                report.warnings.push(format!(
                    "{}/{name}: nested directories are ignored",
                    path.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                ));
                continue;
            }
            if !p.is_file() || !is_supported_audio(&p) {
                continue;
            }
            match std::fs::metadata(&p) {
                Ok(meta) => {
                    let resolved = resolve(&p);
                    if !resolved.starts_with(&base_canon) {
                        continue;
                    }
                    let mtime_ns = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos() as i64)
                        .unwrap_or(0);
                    files.push((p, meta.len() as i64, mtime_ns));
                }
                Err(err) => report.warnings.push(format!("{name}: {}", english(&err))),
            }
        }
        files.sort_by(|a, b| {
            natural_key(&a.0.file_name().unwrap_or_default().to_string_lossy()).cmp(&natural_key(
                &b.0.file_name().unwrap_or_default().to_string_lossy(),
            ))
        });

        let mut present: HashSet<String> = HashSet::new();
        let mut ordered: Vec<(String, i64, i64)> = Vec::new();
        for (index, (file, size, mtime_ns)) in files.iter().enumerate() {
            let position = (index + 1) as i64;
            let filename = file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            present.insert(filename.clone());
            let number = track_number(&filename).unwrap_or(position);
            ordered.push((filename.clone(), number, position));
            let etag = etag_for_stat(*size, *mtime_ns);
            let old = existing.get(&filename);
            if let Some(old) = old {
                // Older versions stored no hash until the cover was requested.
                let hashed = !old.has_cover || old.cover_hash.is_some();
                if !force && hashed && old.size_bytes == *size && old.mtime_ns == *mtime_ns {
                    report.unchanged += 1;
                    continue;
                }
            }
            let meta = read_library_metadata(file);
            self.store.upsert_track(
                playlist_id,
                &TrackUpsert {
                    filename,
                    number,
                    position,
                    title: meta.title,
                    artists: meta.artists,
                    album: meta.album,
                    year: meta.year,
                    duration_s: meta.duration_s,
                    format: meta.format,
                    bitrate_kbps: meta.bitrate_kbps,
                    sample_rate_hz: meta.sample_rate_hz,
                    size_bytes: *size,
                    mtime_ns: *mtime_ns,
                    etag,
                    has_cover: meta.cover_hash.is_some(),
                    cover_hash: meta.cover_hash,
                },
            )?;
            if old.is_none() {
                report.added += 1;
            } else {
                report.updated += 1;
            }
        }
        let missing: Vec<String> = existing
            .keys()
            .filter(|k| !present.contains(*k))
            .cloned()
            .collect();
        if !missing.is_empty() {
            report.removed += self.store.delete_tracks(playlist_id, &missing)?;
        }
        if !ordered.is_empty() {
            self.store.update_positions(playlist_id, &ordered)?;
        }
        self.store
            .set_playlist_scanned(playlist_id, files.len() as i64, None)?;
        report.tracks += files.len();
        Ok(())
    }

    fn invalidate_covers(&self, folder_name: &str) -> usize {
        let prefix = format!("p{}-", crate::covers::playlist_cover_scope(folder_name));
        let mut removed = 0;
        let Ok(entries) = std::fs::read_dir(self.settings.covers_dir()) else {
            return 0;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_string()) else {
                continue;
            };
            let (stem, ext) = crate::covers::split_name(&name);
            let is_image = crate::covers::is_cover_ext(&ext);
            let current = is_image && stem.starts_with(&prefix);
            let legacy = is_image && crate::covers::is_legacy_cover_stem(&stem);
            let temporary = name.starts_with('.') && name.ends_with(".tmp");
            if (current || legacy || temporary) && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    pub fn track_path(
        &self,
        playlist: &PlaylistRow,
        track: &TrackRow,
    ) -> Result<PathBuf, LibraryError> {
        let folder = self
            .settings
            .playlist_path(&playlist.folder_name)
            .map_err(LibraryError)?;
        let base = resolve(&folder);
        let path = resolve(&folder.join(&track.filename));
        if !path.starts_with(&base) {
            return Err(LibraryError(format!(
                "Track escapes its playlist: {}",
                track.filename
            )));
        }
        if !path.is_file() {
            return Err(LibraryError(format!(
                "Track is missing on disk: {}",
                track.filename
            )));
        }
        Ok(path)
    }
}
