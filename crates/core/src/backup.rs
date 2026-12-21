//! Incremental track backups: uncompressed ZIP archives of changed files.

use crate::covers::sha256_hex;
use crate::metadata::LIBRARY_EXTENSIONS;
use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const STATE_FILE: &str = "state.json";
pub const DELETE_LIST: &str = "deleted.txt";

#[derive(Debug, Clone)]
pub struct FileRecord {
    pub size: i64,
    pub mtime_ns: i64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BackupState {
    pub last_backup: chrono::DateTime<chrono::Utc>,
    pub files: BTreeMap<String, Option<FileRecord>>,
}

fn parse_moment(value: &str) -> Result<chrono::DateTime<chrono::Utc>> {
    let trimmed = value.trim().replace('Z', "+00:00");
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(&trimmed) {
        return Ok(parsed.with_timezone(&chrono::Utc));
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d") {
        if let Some(naive) = date.and_hms_opt(0, 0, 0) {
            return Ok(naive.and_utc());
        }
    }
    anyhow::bail!("--since must be a date or an ISO datetime, got {value:?}")
}

pub fn load_state(path: &Path) -> Result<Option<BackupState>> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("Corrupt backup state {}: {e}", path.display()))?;
    let last = value
        .get("last_backup")
        .and_then(|v| v.as_str())
        .map(parse_moment)
        .transpose()?
        .ok_or_else(|| {
            anyhow::anyhow!("Corrupt backup state {}: no last_backup", path.display())
        })?;
    let raw = value
        .get("files")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let mut files: BTreeMap<String, Option<FileRecord>> = BTreeMap::new();
    match raw {
        serde_json::Value::Array(list) => {
            for item in list {
                if let Some(name) = item.as_str() {
                    files.insert(name.to_string(), None);
                }
            }
        }
        serde_json::Value::Object(map) => {
            for (name, record) in map {
                files.insert(
                    name,
                    Some(FileRecord {
                        size: record.get("size").and_then(|v| v.as_i64()).unwrap_or(0),
                        mtime_ns: record.get("mtime_ns").and_then(|v| v.as_i64()).unwrap_or(0),
                        sha256: record
                            .get("sha256")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                    }),
                );
            }
        }
        _ => {}
    }
    Ok(Some(BackupState {
        last_backup: last,
        files,
    }))
}

fn now_iso(moment: chrono::DateTime<chrono::Utc>) -> String {
    moment.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn write_state(
    path: &Path,
    moment: chrono::DateTime<chrono::Utc>,
    files: &BTreeMap<String, FileRecord>,
) -> Result<()> {
    let mut map = serde_json::Map::new();
    for (name, record) in files {
        let mut item = serde_json::Map::new();
        item.insert("size".into(), record.size.into());
        item.insert("mtime_ns".into(), record.mtime_ns.into());
        item.insert(
            "sha256".into(),
            match &record.sha256 {
                Some(hash) => serde_json::Value::String(hash.clone()),
                None => serde_json::Value::Null,
            },
        );
        map.insert(name.clone(), serde_json::Value::Object(item));
    }
    let payload = serde_json::json!({
        "version": 2,
        "last_backup": now_iso(moment),
        "files": map,
    });
    let temporary = path.with_file_name(format!(
        ".{}.part",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::write(
        &temporary,
        format!("{}\n", serde_json::to_string_pretty(&payload)?),
    )?;
    std::fs::rename(&temporary, path)?;
    Ok(())
}

struct LibraryFile {
    path: PathBuf,
    size: i64,
    mtime_ns: i64,
}

fn library_files(root: &Path, backup_dir: &Path) -> BTreeMap<String, LibraryFile> {
    let mut files = BTreeMap::new();
    let skip = backup_dir
        .canonicalize()
        .unwrap_or_else(|_| backup_dir.to_path_buf());
    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut stack = vec![root_canon.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
                if canon == skip || canon.starts_with(&skip) {
                    continue;
                }
                stack.push(canon);
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !LIBRARY_EXTENSIONS.contains(&ext.as_str()) {
                continue;
            }
            let resolved = path.canonicalize().unwrap_or_else(|_| path.clone());
            if resolved.starts_with(&skip) {
                continue;
            }
            let posix = match path.strip_prefix(&root_canon) {
                Ok(rel) => rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/"),
                Err(_) => continue,
            };
            if posix.is_empty() {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i64)
                .unwrap_or(0);
            files.insert(
                posix,
                LibraryFile {
                    path,
                    size: meta.len() as i64,
                    mtime_ns,
                },
            );
        }
    }
    files
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(sha256_hex(&buf))
}

/// Minimal stored (uncompressed) ZIP writer.
struct ZipWriter {
    file: std::fs::File,
    entries: Vec<(String, u32, u32, u32, u32)>, // name, size, crc, offset, time<<16|date
    offset: u64,
}

fn dos_time(mtime_ns: i64) -> (u16, u16) {
    let secs = mtime_ns / 1_000_000_000;
    let dt = chrono::DateTime::from_timestamp(secs, 0)
        .unwrap_or_default()
        .naive_utc();
    use chrono::{Datelike, Timelike};
    let time = ((dt.hour() as u16) << 11) | ((dt.minute() as u16) << 5) | (dt.second() / 2) as u16;
    let date =
        (((dt.year() - 1980).max(0) as u16) << 9) | ((dt.month() as u16) << 5) | (dt.day() as u16);
    (time, date)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

impl ZipWriter {
    fn new(path: &Path) -> Result<ZipWriter> {
        Ok(ZipWriter {
            file: std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(path)?,
            entries: Vec::new(),
            offset: 0,
        })
    }

    fn add(&mut self, name: &str, data: &[u8], mtime_ns: i64) -> Result<()> {
        let (time, date) = dos_time(mtime_ns);
        let crc = crc32(data);
        let offset = self.offset;
        let size = data.len() as u32;
        let nlen = name.len() as u16;
        let mut h = [0u8; 30];
        h[0..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
        h[4..6].copy_from_slice(&20u16.to_le_bytes());
        h[6..8].copy_from_slice(&0u16.to_le_bytes());
        h[8..10].copy_from_slice(&0u16.to_le_bytes());
        h[10..12].copy_from_slice(&time.to_le_bytes());
        h[12..14].copy_from_slice(&date.to_le_bytes());
        h[14..18].copy_from_slice(&crc.to_le_bytes());
        h[18..22].copy_from_slice(&size.to_le_bytes());
        h[22..26].copy_from_slice(&size.to_le_bytes());
        h[26..28].copy_from_slice(&nlen.to_le_bytes());
        h[28..30].copy_from_slice(&0u16.to_le_bytes());
        self.file.write_all(&h)?;
        self.file.write_all(name.as_bytes())?;
        self.file.write_all(data)?;
        self.offset += 30 + name.len() as u64 + data.len() as u64;
        self.entries.push((
            name.to_string(),
            size,
            crc,
            offset as u32,
            ((time as u32) << 16) | date as u32,
        ));
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        let cd_start = self.offset as u32;
        for (name, size, crc, offset, time_date) in &self.entries {
            let time = (*time_date & 0xFFFF) as u16;
            let date = (*time_date >> 16) as u16;
            let mut rec = Vec::with_capacity(46 + name.len());
            rec.extend_from_slice(&0x0201_4b50u32.to_le_bytes()); // sig(4)
            rec.extend_from_slice(&20u16.to_le_bytes()); // version made(2)
            rec.extend_from_slice(&20u16.to_le_bytes()); // version needed(2)
            rec.extend_from_slice(&0u16.to_le_bytes()); // flags(2)
            rec.extend_from_slice(&0u16.to_le_bytes()); // method(2)
            rec.extend_from_slice(&time.to_le_bytes()); // time(2)
            rec.extend_from_slice(&date.to_le_bytes()); // date(2)
            rec.extend_from_slice(&crc.to_le_bytes()); // crc(4)
            rec.extend_from_slice(&size.to_le_bytes()); // csize(4)
            rec.extend_from_slice(&size.to_le_bytes()); // usize(4)
            rec.extend_from_slice(&(name.len() as u16).to_le_bytes()); // nlen(2)
            rec.extend_from_slice(&0u16.to_le_bytes()); // elen(2)
            rec.extend_from_slice(&0u16.to_le_bytes()); // clen(2)
            rec.extend_from_slice(&0u16.to_le_bytes()); // disk(2)
            rec.extend_from_slice(&0u16.to_le_bytes()); // internal attrs(2)
            rec.extend_from_slice(&0u32.to_le_bytes()); // external attrs(4)
            rec.extend_from_slice(&offset.to_le_bytes()); // local offset(4)
            rec.extend_from_slice(name.as_bytes());
            debug_assert_eq!(rec.len(), 46 + name.len());
            self.file.write_all(&rec)?;
            self.offset += rec.len() as u64;
        }
        let cd_size = self.offset as u32 - cd_start;
        self.file.write_all(&0x0605_4b50u32.to_le_bytes())?;
        self.file.write_all(&0u16.to_le_bytes())?;
        self.file.write_all(&0u16.to_le_bytes())?;
        self.file
            .write_all(&(self.entries.len() as u16).to_le_bytes())?;
        self.file
            .write_all(&(self.entries.len() as u16).to_le_bytes())?;
        self.file.write_all(&cd_size.to_le_bytes())?;
        self.file.write_all(&cd_start.to_le_bytes())?;
        self.file.write_all(&0u16.to_le_bytes())?;
        self.file.flush()?;
        Ok(())
    }
}

pub struct BackupOutcome {
    pub archive: Option<PathBuf>,
    pub changed: usize,
    pub deleted: usize,
}

pub fn run_backup(root: &Path, backup_dir: &Path, since: Option<&str>) -> Result<BackupOutcome> {
    if !root.is_dir() {
        bail!("Music directory does not exist: {}", root.display());
    }
    let state_path = backup_dir.join(STATE_FILE);
    let state = load_state(&state_path)?;
    let cutoff = match (&state, since) {
        (None, None) => bail!("The first backup needs --since YYYY-MM-DD"),
        (None, Some(value)) => parse_moment(value)?,
        (Some(_), Some(_)) => {
            bail!("A previous backup exists; --since is only used for the first backup")
        }
        (Some(state), None) => state.last_backup,
    };
    let started = chrono::Utc::now();
    std::fs::create_dir_all(backup_dir)?;
    let current = library_files(root, backup_dir);
    let first = state.is_none();
    let known = state.as_ref().map(|s| s.files.clone()).unwrap_or_default();
    let cutoff_ns = cutoff.timestamp_nanos_opt().unwrap_or(0);

    let mut changed: Vec<(String, &LibraryFile)> = Vec::new();
    let mut records: BTreeMap<String, FileRecord> = BTreeMap::new();
    for (name, item) in &current {
        if first {
            records.insert(
                name.clone(),
                FileRecord {
                    size: item.size,
                    mtime_ns: item.mtime_ns,
                    sha256: None,
                },
            );
            if item.mtime_ns > cutoff_ns {
                changed.push((name.clone(), item));
            }
            continue;
        }
        if !known.contains_key(name) {
            changed.push((name.clone(), item));
            continue;
        }
        let record = known.get(name).unwrap();
        let Some(record) = record else {
            records.insert(
                name.clone(),
                FileRecord {
                    size: item.size,
                    mtime_ns: item.mtime_ns,
                    sha256: None,
                },
            );
            if item.mtime_ns > cutoff_ns {
                changed.push((name.clone(), item));
            }
            continue;
        };
        if item.size == record.size && item.mtime_ns == record.mtime_ns {
            records.insert(name.clone(), record.clone());
            continue;
        }
        if let Some(hash) = &record.sha256 {
            if sha256_file(&item.path).ok().as_deref() == Some(hash.as_str()) {
                records.insert(
                    name.clone(),
                    FileRecord {
                        size: item.size,
                        mtime_ns: item.mtime_ns,
                        sha256: record.sha256.clone(),
                    },
                );
                continue;
            }
        }
        changed.push((name.clone(), item));
    }
    let deleted: Vec<String> = if first {
        Vec::new()
    } else {
        known
            .keys()
            .filter(|k| !current.contains_key(*k))
            .cloned()
            .collect()
    };

    let archive = if !changed.is_empty() || !deleted.is_empty() {
        let (time, _) = dos_time(started.timestamp() * 1_000_000_000);
        let date_str = started.format("%Y%m%dT%H%M%SZ").to_string();
        let _ = time;
        let mut path = backup_dir.join(format!("{date_str}.zip"));
        let mut suffix = 1;
        while path.exists() {
            path = backup_dir.join(format!("{date_str}-{suffix}.zip"));
            suffix += 1;
        }
        let temporary = path.with_file_name(format!(
            ".{}.part",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        let mut zip = ZipWriter::new(&temporary)?;
        let mut hashes = std::collections::BTreeMap::new();
        changed.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, item) in &changed {
            let data = std::fs::read(&item.path)
                .with_context(|| format!("cannot read {}", item.path.display()))?;
            hashes.insert(name.clone(), sha256_hex(&data));
            zip.add(name, &data, item.mtime_ns)?;
        }
        if !deleted.is_empty() {
            let text = format!("{}\n", deleted.join("\n"));
            zip.add(
                DELETE_LIST,
                text.as_bytes(),
                started.timestamp() * 1_000_000_000,
            )?;
        }
        zip.finish()?;
        std::fs::rename(&temporary, &path)?;
        for (name, hash) in hashes {
            if let Some(item) = current.get(&name) {
                records.insert(
                    name,
                    FileRecord {
                        size: item.size,
                        mtime_ns: item.mtime_ns,
                        sha256: Some(hash),
                    },
                );
            }
        }
        Some(path)
    } else {
        None
    };
    if first {
        // First run records every file even when nothing was packed.
        for (name, item) in &current {
            records.entry(name.clone()).or_insert(FileRecord {
                size: item.size,
                mtime_ns: item.mtime_ns,
                sha256: None,
            });
        }
    }
    write_state(&state_path, started, &records)?;
    Ok(BackupOutcome {
        archive,
        changed: changed.len(),
        deleted: deleted.len(),
    })
}
