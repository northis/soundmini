//! Small self-checks for the pure core logic (no network, no audio files).

use soundmini_core::covers::{cover_content_key, playlist_cover_scope, sha256_hex};
use soundmini_core::md5::md5_hex;
use soundmini_core::metadata::{etag_for_stat, natural_key, parse_library_filename, track_number};
use soundmini_core::sync::sanitize_component;

#[test]
fn sha256_and_md5_match_known_vectors() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(md5_hex(b"", b"", b""), "d41d8cd98f00b204e9800998ecf8427e");
}

#[test]
fn cover_keys_are_stable() {
    let scope = playlist_cover_scope("Library");
    assert_eq!(scope.len(), 12);
    let hash = sha256_hex(b"cover");
    let key = cover_content_key(&scope, &hash);
    assert_eq!(key, format!("p{scope}-{}", &hash[..24]));
}

#[test]
fn natural_sort_puts_02_before_10() {
    assert!(natural_key("02. Artist - A.mp3") < natural_key("10. Artist - B.mp3"));
    assert!(natural_key("Track 2") < natural_key("Track 10"));
}

#[test]
fn track_number_uses_the_leading_digits() {
    assert_eq!(track_number("1719. Adele - Skyfall.mp3"), Some(1719));
    assert_eq!(track_number("0007 - A - B.mp3"), Some(7));
    assert_eq!(track_number("Artist - Title.mp3"), None);
}

#[test]
fn filename_parser_splits_artist_and_title() {
    let (number, artist, title) = parse_library_filename("0007. Rammstein - Sonne (Remix).mp3");
    assert_eq!(number, Some(7));
    assert_eq!(artist, "Rammstein");
    assert_eq!(title, "Sonne (Remix)");
}

#[test]
fn etag_changes_with_size_and_mtime() {
    assert_ne!(etag_for_stat(1, 2), etag_for_stat(1, 3));
}

#[test]
fn filename_sanitizer_replaces_illegal_characters() {
    assert_eq!(sanitize_component("AC/DC: Back?"), "AC-DC- Back-");
}

#[test]
fn backup_writes_stored_zip() {
    let dir = std::env::temp_dir().join(format!("soundmini-backup-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let music = dir.join("music");
    std::fs::create_dir_all(music.join("Main")).unwrap();
    std::fs::write(music.join("Main").join("a.mp3"), b"abc").unwrap();
    let backup = dir.join("bk");
    let outcome = soundmini_core::backup::run_backup(&music, &backup, Some("2020-01-01")).unwrap();
    let archive = outcome.archive.expect("archive");
    let bytes = std::fs::read(&archive).unwrap();
    assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]);
    assert!(bytes.windows(10).any(|w| w == b"Main/a.mp3"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quoted_windows_path_is_normalized() {
    use soundmini_core::config::normalize_value;
    assert_eq!(normalize_value("\"E:\\!sound\""), "E:\\!sound");
    assert_eq!(normalize_value("\"E:\\My Music\""), "E:\\My Music");
    assert_eq!(normalize_value("E:\\!sound"), "E:\\!sound");
    assert_eq!(normalize_value("E:/!sound"), "E:/!sound");
    assert_eq!(normalize_value("  \"E:\\!sound\"  "), "E:\\!sound");
}

#[test]
fn load_env_reads_quoted_windows_path() {
    let dir = std::env::temp_dir().join(format!("soundmini-env-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(".env");
    std::fs::write(&file, "MUSIC_DIR=\"E:\\!sound\"\nMAIN_PLAYLIST=Library\n").unwrap();
    let map = soundmini_core::config::load_env(Some(&file));
    let raw = map.get("MUSIC_DIR").cloned().unwrap_or_default();
    eprintln!("raw = {raw:?}");
    assert_eq!(soundmini_core::config::normalize_value(&raw), "E:\\!sound");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sync_date_tag_roundtrips_for_mp3() {
    use soundmini_core::metadata::read_library_metadata;
    use soundmini_core::sync::TagSpec;

    let dir = std::env::temp_dir().join(format!("soundmini-tags-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("0001. Artist - Title.mp3");
    // Two minimal MPEG1 Layer III frames so lofty detects the stream.
    let mut frame = vec![0u8; 417];
    frame[0] = 0xFF;
    frame[1] = 0xFB;
    frame[2] = 0x90;
    frame[3] = 0x00;
    let mut audio = frame.clone();
    audio.extend_from_slice(&frame);
    std::fs::write(&path, &audio).unwrap();

    let spec = TagSpec {
        title: "Title".into(),
        artists: vec!["Artist".into()],
        album: "Album".into(),
        album_artists: vec!["Artist".into()],
        date: Some("2001-05-15".into()),
        track_number: Some(1),
        url: String::new(),
        lyrics: None,
        cover: None,
    };
    soundmini_core::tags::apply_sync_tags(&path, &spec).unwrap();
    assert_eq!(read_library_metadata(&path).year, Some(2001));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn folders_are_playlists_without_the_yandex_import() {
    use soundmini_core::config::Config;
    use soundmini_core::db::LibraryStore;
    use soundmini_core::library::LibraryScanner;
    use soundmini_core::settings::WebSettings;

    let dir = std::env::temp_dir().join(format!("soundmini-folders-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let music = dir.join("music");
    for folder in ["Rock", "Jazz"] {
        std::fs::create_dir_all(music.join(folder)).unwrap();
    }
    let env = dir.join(".env");
    let scan = |extra: &str| {
        let text = format!("MUSIC_DIR={}\nMAIN_PLAYLIST=Main\n{extra}", music.display());
        std::fs::write(&env, text).unwrap();
        let config = Config::load(Some(&env), true).unwrap();
        let settings = WebSettings::from_config(&config).unwrap();
        settings.ensure().unwrap();
        let store = LibraryStore::new(settings.db_path());
        store.init().unwrap();
        let scanner = LibraryScanner::new(settings, store);
        scanner.reconcile(false, false).unwrap();
        let rows = scanner.store.list_playlists(false).unwrap();
        let rows = rows.into_iter().map(|p| (p.folder_name, p.syncable));
        rows.collect::<Vec<_>>()
    };
    let row = |name: &str, syncable| (name.to_string(), syncable);
    assert_eq!(scan(""), [row("Jazz", false), row("Rock", false)]);
    assert!(!music.join("Main").exists());
    // Tracks beside the folders are not lost.
    std::fs::write(music.join("a.mp3"), b"abc").unwrap();
    assert!(scan("").contains(&row(".", false)));
    let import = "PLAYLIST_URL=https://music.yandex.ru/users/u/playlists/3\n";
    assert_eq!(
        scan(import),
        [row("Main", true), row("Jazz", false), row("Rock", false)]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tracks_with_one_picture_share_the_cover() {
    use soundmini_core::db::LibraryStore;
    use soundmini_core::library::LibraryScanner;
    use soundmini_core::settings::WebSettings;
    use soundmini_core::sync::TagSpec;

    let dir = std::env::temp_dir().join(format!("soundmini-covers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let music = dir.join("music");
    let mut frame = vec![0u8; 417];
    frame[..3].copy_from_slice(&[0xFF, 0xFB, 0x90]);
    let png = |shade: u8| {
        let mut out = std::io::Cursor::new(Vec::new());
        let image = image::RgbImage::from_pixel(2, 2, image::Rgb([shade; 3]));
        image.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    for (folder, name, cover) in [
        ("A", "1. X - One.mp3", Some(png(1))),
        ("A", "2. X - Two.mp3", Some(png(2))),
        ("A", "3. X - Three.mp3", None),
        ("B", "1. X - Four.mp3", Some(png(1))),
    ] {
        let path = music.join(folder).join(name);
        std::fs::create_dir_all(music.join(folder)).unwrap();
        std::fs::write(&path, frame.repeat(2)).unwrap();
        let spec = TagSpec {
            title: name.into(),
            artists: vec!["X".into()],
            album: "Album".into(),
            album_artists: vec!["X".into()],
            date: None,
            track_number: Some(1),
            url: String::new(),
            lyrics: None,
            cover: cover.map(|bytes| (bytes, "image/png".to_string())),
        };
        soundmini_core::tags::apply_sync_tags(&path, &spec).unwrap();
    }
    let env = dir.join(".env");
    std::fs::write(&env, format!("MUSIC_DIR={}\n", music.display())).unwrap();
    let config = soundmini_core::config::Config::load(Some(&env), true).unwrap();
    let settings = WebSettings::from_config(&config).unwrap();
    settings.ensure().unwrap();
    let store = LibraryStore::new(settings.db_path());
    store.init().unwrap();
    let scanner = LibraryScanner::new(settings, store);
    let hashes = || {
        let playlists = scanner.store.list_playlists(false).unwrap();
        let tracks = playlists
            .iter()
            .flat_map(|p| scanner.store.tracks_for_playlist(p.id).unwrap());
        tracks.map(|t| (t.id, t.cover_hash)).collect::<Vec<_>>()
    };
    scanner.reconcile(false, false).unwrap();
    let first = hashes();
    let hash = first[0].1.clone().unwrap();
    assert_eq!(first[3].1.as_ref(), Some(&hash));
    assert!(first[1].1.is_some() && first[1].1.as_ref() != Some(&hash));
    assert_eq!(first[2].1, None);
    assert_eq!(scanner.store.tracks_with_cover(&hash).unwrap().len(), 2);

    // A library of an older version has no hashes: one scan adds them.
    let db = rusqlite::Connection::open(&scanner.store.path).unwrap();
    db.execute("UPDATE tracks SET cover_hash = NULL", [])
        .unwrap();
    assert_eq!(scanner.reconcile(false, false).unwrap().updated, 3);
    assert_eq!(hashes(), first);
    assert_eq!(scanner.reconcile(false, false).unwrap().updated, 0);

    // An index with covers that an older version read wrong is repaired once.
    assert!(!scanner.store.expire_old_tags().unwrap());
    db.execute("DELETE FROM meta", []).unwrap();
    db.execute("UPDATE tracks SET cover_hash = 'broken'", [])
        .unwrap();
    assert!(scanner.store.expire_old_tags().unwrap());
    assert_eq!(scanner.reconcile(false, false).unwrap().updated, 4);
    assert_eq!(hashes(), first);
    assert!(!scanner.store.expire_old_tags().unwrap());
    assert_eq!(scanner.reconcile(false, false).unwrap().updated, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_artist_of_a_track_is_kept() {
    use soundmini_core::metadata::read_library_metadata;
    use soundmini_core::sync::TagSpec;
    use soundmini_core::tags::{apply_sync_tags, tag_with_number, update_missing_tags};

    let dir = std::env::temp_dir().join(format!("soundmini-artists-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut frame = vec![0u8; 417];
    frame[..3].copy_from_slice(&[0xFF, 0xFB, 0x90]);
    let mp3 = frame.repeat(2);
    let m4a = include_bytes!("../../desktop/tests/data/tone.m4a");
    let ogg = include_bytes!("../../desktop/tests/data/tone.ogg");
    let spec = TagSpec {
        title: "Title".into(),
        artists: vec!["First".into(), "Second".into(), "Third".into()],
        album: String::new(),
        album_artists: vec![],
        date: None,
        track_number: None,
        // The URL makes an MP3 tag go through one more conversion.
        url: "https://music.yandex.ru/track/1".into(),
        lyrics: Some("Song words".into()),
        cover: None,
    };
    // Catches: each artist replaces the one before it, so only the last is left.
    for (ext, audio) in [("mp3", &mp3[..]), ("m4a", &m4a[..]), ("ogg", &ogg[..])] {
        let synced = dir.join(format!("synced.{ext}"));
        std::fs::write(&synced, audio).unwrap();
        apply_sync_tags(&synced, &spec).unwrap();
        // A second sync replaces the artists and does not add them again.
        apply_sync_tags(&synced, &spec).unwrap();
        // A change of another tag keeps them.
        tag_with_number(&synced, 7).unwrap();
        assert_eq!(
            read_library_metadata(&synced).artists,
            spec.artists,
            "{ext}"
        );

        // The rest of the tag is still there. Only MP3 has a field for the URL.
        let bytes = std::fs::read(&synced).unwrap();
        let url = if ext == "mp3" { spec.url.as_str() } else { "" };
        for text in ["Song words", url].into_iter().filter(|t| !t.is_empty()) {
            let found = bytes.windows(text.len()).any(|w| w == text.as_bytes());
            assert!(found, "{ext}: {text}");
        }

        let filled = dir.join(format!("filled.{ext}"));
        std::fs::write(&filled, audio).unwrap();
        assert!(update_missing_tags(&filled, &spec).unwrap());
        assert_eq!(
            read_library_metadata(&filled).artists,
            spec.artists,
            "{ext}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// ID3v2.4 unsynchronisation: a zero after each `FF` that looks like a sync.
fn unsynchronise(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (index, byte) in data.iter().enumerate() {
        out.push(*byte);
        let next = data.get(index + 1).copied().unwrap_or(0);
        if *byte == 0xFF && (next == 0 || next >= 0xE0) {
            out.push(0);
        }
    }
    out
}

// Catches: `FF 00` of a JPEG read as `FF`, which leaves a grey picture, and a
// tag that becomes unreadable when the flag stays after a rewrite.
#[test]
fn an_unsynchronised_cover_is_read_and_rewritten_without_damage() {
    use soundmini_core::metadata::{read_cover, read_library_metadata};

    let dir = std::env::temp_dir().join(format!("soundmini-unsync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut cover = vec![0xFF, 0xD8, 0xFF, 0xE0];
    for byte in 0..=255 {
        cover.extend([0xFF, 0x00, byte, 0xFF, 0x00, 0x00]);
    }
    let synchsafe = |size: usize| [21, 14, 7, 0].map(|shift| (size >> shift) as u8 & 0x7F);
    let mut audio = vec![0u8; 417];
    audio[..3].copy_from_slice(&[0xFF, 0xFB, 0x90]);

    for (tag_flag, frame_flag) in [(0x80, 0x02), (0x80, 0), (0, 0x02)] {
        let mut frames = Vec::new();
        let picture = [b"\0image/jpeg\0\x03\0", &cover[..]].concat();
        for (id, content) in [(b"APIC", picture), (b"TIT2", b"\0Song".to_vec())] {
            let content = unsynchronise(&content);
            frames.extend(id);
            frames.extend(synchsafe(content.len()));
            frames.extend([0, frame_flag]);
            frames.extend(content);
        }
        let mut file = vec![b'I', b'D', b'3', 4, 0, tag_flag];
        file.extend(synchsafe(frames.len()));
        file.extend(frames);
        file.extend(audio.repeat(2));
        let path = dir.join("1. X - Y.mp3");
        std::fs::write(&path, file).unwrap();

        for step in ["read", "rewritten"] {
            let case = format!("{step}: tag {tag_flag:#x}, frame {frame_flag:#x}");
            let (bytes, _) = read_cover(&path).unwrap().expect(&case);
            assert!(bytes == cover, "{case}: other picture bytes");
            assert_eq!(read_library_metadata(&path).title, "Song", "{case}");
            soundmini_core::tags::tag_with_number(&path, 7).unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// Catches: a FLAC cover that is lost because it is in an ID3 tag before the
// stream, and the main tag of the file has none.
#[test]
fn a_cover_in_a_secondary_tag_is_found() {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{Tag, TagExt, TagType};
    use soundmini_core::covers::sha256_hex;
    use soundmini_core::metadata::{read_cover, read_library_metadata};

    let dir = std::env::temp_dir().join(format!("soundmini-second-tag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1. X - Y.flac");
    let cover = b"\x89PNG\r\n\x1a\n picture".to_vec();
    let mut id3 = Tag::new(TagType::Id3v2);
    id3.push_picture(
        Picture::unchecked(cover.clone())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    let mut file = Vec::new();
    id3.dump_to(&mut file, WriteOptions::default()).unwrap();
    // STREAMINFO: 44100 Hz, stereo, 16 bits.
    let mut info = [0u8; 34];
    info[10..14].copy_from_slice(&[0x0A, 0xC4, 0x42, 0xF0]);
    file.extend(b"fLaC\0\0\0\x22");
    file.extend(info);
    // The last block: a Vorbis comment with one field.
    file.extend(b"\x84\0\0\x16\0\0\0\0\x01\0\0\0\x0A\0\0\0TITLE=Song");
    std::fs::write(&path, file).unwrap();

    let meta = read_library_metadata(&path);
    assert_eq!(meta.title, "Song");
    assert_eq!(meta.cover_hash, Some(sha256_hex(&cover)));
    assert_eq!(read_cover(&path).unwrap().unwrap().0, cover);
    let _ = std::fs::remove_dir_all(&dir);
}
