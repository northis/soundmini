# Soundmini

Host utility and web server for a local music library.

- `soundmini` — Windows host utility: Yandex Music sync, YouTube Music
  playlist download, tag fill, library scan, database snapshot, host update.
- `soundmini-server` — web player API and PWA shell for the Docker image.
- The SQLite library index schema is the same as in Soundsave (`DATA_DIR/library.sqlite3`).

## Build

```bash
cargo build --workspace --release
cargo test --workspace
```

## Host commands

```bash
soundmini --env-file .env sync [--dry-run] [--limit N]
soundmini yt-playlist <url> [--format m4a|opus] [--out DIR]
soundmini tags [--playlist NAME] [--apply] [--no-search] [--no-lyrics]
soundmini scan [--playlist NAME] [--force] [--covers]
soundmini snapshot [--label NAME] [--keep N]
soundmini update [--branch master] [--rollback] [--force]
```

Settings live in `.env`: `MUSIC_DIR`, `MAIN_PLAYLIST`, `DATA_DIR`,
`YANDEX_TOKEN`/`API_KEY`, `PLAYLIST_URL`, `MAX_DOWNLOADS`, `SOUNDSAVE_DELAY`,
`YTDLP_COOKIES`/`YTDLP_COOKIES_FROM_BROWSER`. `yt-dlp` and `ffmpeg` must be on
`PATH` for YouTube Music downloads.

## Docker

```bash
docker build -f deploy/docker/Dockerfile -t ghcr.io/northis/soundmini:latest .
docker compose -f deploy/docker/docker-compose.yml up -d
```

Releases run from `.github/workflows/release.yml`: tests, Windows and Linux
binaries in a GitHub Release, and the server image in ghcr.
