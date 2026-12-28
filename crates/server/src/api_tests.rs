//! HTTP contract that the PWA, the Windows player and the Android client rely on.
//! Requests go straight to the router: a real connection would hide a body that
//! is longer than its `Content-Length`.

use super::*;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderMap;
use serde_json::{json, Value};
use soundmini_core::sync::TagSpec;
use std::path::{Path, PathBuf};
use tower::ServiceExt;

const COVER: &[u8] = include_bytes!("../../../static/icons/apple-touch-icon-180.png");
const AUDIO: &str = "/api/playlists/1/tracks/1/audio";

/// A library with one playlist `Rock` of two tracks; only the first has a cover.
struct Library {
    dir: PathBuf,
    state: Arc<AppState>,
}

impl Library {
    fn new(name: &str) -> Library {
        Library::with_env(name, "")
    }

    fn with_env(name: &str, env: &str) -> Library {
        let dir = std::env::temp_dir().join(format!("soundmini-api-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rock = dir.join("music").join("Rock");
        std::fs::create_dir_all(&rock).unwrap();
        write_track(&rock.join("0001. Кино - One.mp3"), "One", Some(COVER));
        write_track(&rock.join("0002. Кино - Two.mp3"), "Two", None);

        let env_file = dir.join(".env");
        let music = dir.join("music");
        std::fs::write(&env_file, format!("MUSIC_DIR={}\n{env}", music.display())).unwrap();
        let config = Config::load(Some(&env_file), true).unwrap();
        let settings = WebSettings::from_config(&config).unwrap();
        settings.ensure().unwrap();
        let store = LibraryStore::new(settings.db_path());
        store.init().unwrap();
        let scanner = LibraryScanner::new(settings.clone(), LibraryStore::new(settings.db_path()));
        scanner.reconcile(false, false).unwrap();
        let state = Arc::new(AppState {
            covers: Arc::new(CoverCache::new(settings.covers_dir()).unwrap()),
            settings,
            store: Arc::new(store),
            scanner: Arc::new(scanner),
            config,
            sync_available: false,
            jobs: Arc::default(),
            running: Arc::default(),
        });
        Library { dir, state }
    }

    fn track_file(&self) -> PathBuf {
        self.dir.join("music/Rock/0001. Кино - One.mp3")
    }

    async fn send(&self, method: &str, uri: &str, headers: &[(&str, &str)]) -> Reply {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::empty()).unwrap();
        let response = router(self.state.clone()).oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        Reply {
            status: parts.status.as_u16(),
            headers: parts.headers,
            body: axum::body::to_bytes(body, usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        }
    }

    async fn get(&self, uri: &str, headers: &[(&str, &str)]) -> Reply {
        self.send("GET", uri, headers).await
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// Status and the `detail` text that clients show to the user.
    fn error(&self) -> (u16, String) {
        let detail = self.json()["detail"].as_str().unwrap().to_string();
        (self.status, detail)
    }
}

/// An MP3 longer than two 64 KB stream chunks, with bytes that differ by position.
fn write_track(path: &Path, title: &str, cover: Option<&[u8]>) {
    let mut audio = Vec::new();
    for frame in 0..400 {
        audio.extend([0xFF, 0xFB, 0x90, 0x00]);
        audio.extend((4..417).map(|i| ((frame * 31 + i) % 251) as u8));
    }
    std::fs::write(path, audio).unwrap();
    let spec = TagSpec {
        title: title.into(),
        artists: vec!["Кино".into()],
        album: "Album".into(),
        album_artists: vec!["Кино".into()],
        date: Some("2001-05-15".into()),
        track_number: Some(1),
        url: String::new(),
        lyrics: None,
        cover: cover.map(|bytes| (bytes.to_vec(), "image/png".to_string())),
    };
    soundmini_core::tags::apply_sync_tags(path, &spec).unwrap();
}

/// Remove a value that depends on the run, after a check of its type.
fn take(value: &mut Value, key: &str, is_valid: fn(&Value) -> bool) -> Value {
    let taken = value.as_object_mut().unwrap().remove(key);
    let taken = taken.unwrap_or_else(|| panic!("no field {key}"));
    assert!(is_valid(&taken), "{key} = {taken}");
    taken
}

// Catches: a renamed or dropped JSON field, and a URL that no route serves.
#[tokio::test]
async fn playlists_and_tracks_keep_their_json() {
    let library = Library::new("json");
    let reply = library.get("/api/playlists", &[]).await;
    assert_eq!(
        (reply.status, reply.header("cache-control")),
        (200, "no-store")
    );
    let mut list = reply.json();
    take(
        &mut list["playlists"][0],
        "last_scanned_at",
        Value::is_string,
    );
    let playlist = json!({
        "id": 1,
        "name": "Rock",
        "folder_name": "Rock",
        "syncable": false,
        "readonly": true,
        "track_count": 2,
        "last_scan_error": null,
        "last_synced_at": null,
        "last_sync_status": null,
        "last_sync_error": null,
        "sync_available": false,
    });
    assert_eq!(
        list,
        json!({ "playlists": [playlist], "main_playlist": null, "sync_available": false })
    );

    let mut page = library.get("/api/playlists/1/tracks", &[]).await.json();
    take(&mut page["playlist"], "last_scanned_at", Value::is_string);
    let track = &mut page["tracks"][0];
    for key in ["duration_s", "bitrate_kbps", "size_bytes"] {
        take(track, key, Value::is_number);
    }
    take(track, "etag", Value::is_string);
    let audio_url = take(track, "audio_url", Value::is_string);
    let cover_url = take(track, "cover_url", Value::is_string);
    assert_eq!(
        *track,
        json!({
            "id": 1,
            "number": 1,
            "position": 1,
            "title": "One",
            "artists": ["Кино"],
            "artist": "Кино",
            "album": "Album",
            "year": 2001,
            "format": "MP3",
            "sample_rate_hz": 44100,
            "has_cover": true,
        })
    );
    assert_eq!(page["tracks"][1]["cover_url"], Value::Null);
    assert_eq!(page["playlist"], playlist);
    assert_eq!((&page["total"], &page["offset"]), (&json!(2), &json!(0)));

    let audio = library.get(audio_url.as_str().unwrap(), &[]).await;
    assert_eq!(
        (audio.status, audio.header("content-type")),
        (200, "audio/mpeg")
    );
    let cover = library.get(cover_url.as_str().unwrap(), &[]).await;
    assert_eq!(cover.status, 200);
    assert!(cover.header("content-type").starts_with("image/"));

    let page = library
        .get("/api/playlists/1/tracks?offset=1&limit=1", &[])
        .await
        .json();
    assert_eq!(page["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(page["tracks"][0]["title"], "Two");
    assert_eq!((&page["total"], &page["offset"]), (&json!(2), &json!(1)));
}

// Catches: an off-by-one range end, and a stream that reads past that end.
#[tokio::test]
async fn audio_range_returns_exactly_the_requested_bytes() {
    let library = Library::new("range");
    let file = std::fs::read(library.track_file()).unwrap();
    let size = file.len();
    assert!(size > 2 * 64 * 1024);

    let full = library.get(AUDIO, &[]).await;
    assert_eq!((full.status, full.header("accept-ranges")), (200, "bytes"));
    assert_eq!(full.header("content-length"), size.to_string());
    assert!(full.body == file, "the full body differs from the file");

    for (range, first, last) in [
        ("bytes=0-0".to_string(), 0, 0),
        ("bytes=0-99".to_string(), 0, 99),
        // One byte more than a stream chunk.
        ("bytes=10-65546".to_string(), 10, 65_546),
        ("bytes=70000-".to_string(), 70_000, size - 1),
        ("bytes=-10".to_string(), size - 10, size - 1),
        // More than the file has.
        (format!("bytes=100-{}", size + 5), 100, size - 1),
        (format!("bytes=-{}", size + 5), 0, size - 1),
    ] {
        let part = library.get(AUDIO, &[("range", &range)]).await;
        assert_eq!(part.status, 206, "{range}");
        assert_eq!(
            part.header("content-range"),
            format!("bytes {first}-{last}/{size}")
        );
        assert_eq!(
            part.header("content-length"),
            (last - first + 1).to_string()
        );
        assert_eq!(part.body.len(), last - first + 1, "{range}");
        assert!(part.body == file[first..=last], "{range}: other bytes");
    }

    let range = format!("bytes={size}-");
    let outside = library.get(AUDIO, &[("range", &range)]).await;
    assert_eq!((outside.status, outside.body.len()), (416, 0));
    assert_eq!(outside.header("content-range"), format!("bytes */{size}"));
}

// Catches: a resumed stream that mixes two versions of a file, and a download
// that is cut by a `Range` header.
#[tokio::test]
async fn audio_honours_validators_head_and_download() {
    let library = Library::new("validators");
    let size = std::fs::metadata(library.track_file()).unwrap().len();
    let etag = library.get(AUDIO, &[]).await.header("etag").to_string();

    let cached = library.get(AUDIO, &[("if-none-match", &etag)]).await;
    assert_eq!((cached.status, cached.body.len()), (304, 0));
    let changed = library.get(AUDIO, &[("if-none-match", "\"old\"")]).await;
    assert_eq!(changed.status, 200);

    let range = ("range", "bytes=0-99");
    let same = library.get(AUDIO, &[range, ("if-range", &etag)]).await;
    assert_eq!((same.status, same.body.len()), (206, 100));
    let other = library.get(AUDIO, &[range, ("if-range", "\"old\"")]).await;
    assert_eq!((other.status, other.body.len() as u64), (200, size));

    let head = library.send("HEAD", AUDIO, &[]).await;
    assert_eq!((head.status, head.body.len()), (200, 0));
    assert_eq!(head.header("content-length"), size.to_string());

    let download = library.get(&format!("{AUDIO}?download=1"), &[range]).await;
    assert_eq!((download.status, download.body.len() as u64), (200, size));
    assert_eq!(
        download.header("content-disposition"),
        "attachment; filename*=UTF-8''0001.%20%D0%9A%D0%B8%D0%BD%D0%BE%20-%20One.mp3"
    );
}

// Catches: a missing item reported as a server error or without `detail`.
#[tokio::test]
async fn missing_items_answer_404_with_a_reason() {
    let library = Library::new("missing");
    std::fs::remove_file(library.track_file()).unwrap();
    for (uri, detail) in [
        ("/api/playlists/99/tracks", "Playlist not found"),
        ("/api/playlists/99/sync", "Playlist not found"),
        ("/api/playlists/1/tracks/99/audio", "Track not found"),
        ("/api/playlists/1/tracks/2/cover", "No embedded cover"),
        ("/api/covers/unknown", "Cover not found"),
        ("/api/unknown", "Not found"),
    ] {
        let error = library.get(uri, &[]).await.error();
        assert_eq!(error, (404, detail.to_string()), "{uri}");
    }
    // The track is in the index, but its file is gone.
    assert_eq!(library.get(AUDIO, &[]).await.error().0, 404);
}

// Catches: a write route outside the protection, and an origin that is not compared.
#[tokio::test]
async fn writes_need_the_marker_and_the_same_origin() {
    let library = Library::new("writes");
    let marker = ("x-soundsave-request", "1");
    let host = ("host", "music.example");
    for uri in [
        "/api/diag",
        "/api/refresh",
        "/api/playlists/1/refresh",
        "/api/playlists/1/sync",
    ] {
        let plain = library.send("POST", uri, &[host]).await.error();
        assert_eq!(
            plain,
            (403, "Missing X-Soundsave-Request header".into()),
            "{uri}"
        );
        let foreign = [host, marker, ("origin", "https://evil.example")];
        let foreign = library.send("POST", uri, &foreign).await.error();
        assert_eq!(
            foreign,
            (403, "Cross-origin request rejected".into()),
            "{uri}"
        );
    }
    let own = [host, marker, ("origin", "https://music.example")];
    let reply = library.send("POST", "/api/refresh", &own).await;
    assert_eq!((reply.status, &reply.json()["ok"]), (200, &json!(true)));
    // Native clients send no `Origin`.
    let reply = library.send("POST", "/api/refresh", &[marker]).await;
    assert_eq!(reply.status, 200);
}

// Catches: a sync that starts for a read-only playlist, without a token, or twice.
#[tokio::test]
async fn sync_is_refused_when_it_cannot_run() {
    let marker = [("x-soundsave-request", "1")];
    let sync = "/api/playlists/1/sync";
    let library = Library::new("sync-readonly");
    let error = library.send("POST", sync, &marker).await.error();
    assert_eq!(error, (403, "This playlist is read-only".into()));

    let import = "MAIN_PLAYLIST=Rock\nPLAYLIST_URL=https://music.yandex.ru/users/u/playlists/3\n";
    let mut library = Library::with_env("sync-import", import);
    assert_eq!(library.send("POST", sync, &marker).await.error().0, 503);

    Arc::get_mut(&mut library.state).unwrap().sync_available = true;
    *library.state.running.lock().unwrap() = Some(2);
    let error = library.send("POST", sync, &marker).await.error();
    assert_eq!(error, (409, "Another sync is already running".into()));
    assert_eq!(library.get(sync, &[]).await.json()["state"], "idle");
}
