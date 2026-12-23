# Soundmini

Host utility and web server for a local music library.

- `soundmini` — Windows host utility: Yandex Music sync, YouTube Music
  playlist download, tags, scan, backup, install/uninstall, update.
- `soundmini-server` — web player API and PWA shell for the Docker image.
- SQLite index schema matches Soundsave (`DATA_DIR/library.sqlite3`).

## Releases

- `soundmini-host-installer-x86_64-pc-windows-msvc.exe` — the Windows host
  utility. The preferred way to use it is to run it and install it
  (`soundmini install`); the installed copy is `%LOCALAPPDATA%\Programs\Soundmini\soundmini.exe`,
  available as `soundmini` from PATH. The file can also be run as a portable
  exe next to `.env`.
- `soundmini-srv-x86_64-unknown-linux-musl` — the same code built as the
  Docker server binary (inside the image it is `/app/soundmini-server`).

## Build

```bash
cargo build --workspace --release
cargo test --workspace
```

## Install

```bash
soundmini install                  # %LOCALAPPDATA%\Programs\Soundmini, user PATH
soundmini install --allusers       # %ProgramFiles%\Soundmini, UAC, machine PATH
soundmini install --dir D:\Apps\Soundmini
soundmini uninstall [--allsettings] [--quiet]
```

`install` copies `soundmini.exe` and `.env` to the target folder (the `.env` is
optional: without it the first start asks for the settings), creates the
directories from `.env` if they are missing, writes the install marker
`.soundmini-install.json`, the `Software\Soundmini` registry key, the user
PATH entry and Start Menu shortcuts (plus an Uninstall shortcut).
`--allusers` uses the machine PATH and `%ProgramData%\Microsoft\Windows\Start
Menu\Programs\Soundmini`. `uninstall` removes them; `--allsettings` also
deletes `.env`.

If the exe is started without arguments and is not installed, it shows the
command list and offers to install itself. After installation it offers to
start the installed `soundmini.exe`.

## Configure

```bash
soundmini init                                 # wizard
soundmini init --set token                     # one value, secret input not echoed
soundmini init --set playlist --value "https://music.yandex.ru/users/USER/playlists/3"
soundmini init --set cookies                    # path to yt-dlp cookies.txt or 'bundle'
soundmini init --set token --value <token>     # unattended
soundmini init --set token --unset
```

Settings live in `.env` next to the exe (installed) or passed with
`--env-file`. Values may be quoted or not (`MUSIC_DIR="E:\!sound"` and
`MUSIC_DIR=E:/!sound` both work); paths with spaces set without quotes are kept
as one value. `init` writes paths with forward slashes inside quotes. If a command needs settings and `.env` is missing, it runs the
`init` wizard first. Console output uses colors (command names, statuses and
errors); `NO_COLOR` turns them off, `SOUNDMINI_FORCE_COLOR` forces them on. Secrets (`YANDEX_TOKEN`, `DISCOGS_TOKEN`, `YTDLP_COOKIES_BUNDLE`)
are stored as `dpapi:<base64>`: encrypted with DPAPI for the current user
(`%LOCALAPPDATA%\Programs` install) or machine-wide (`--allusers`,
`%ProgramData%\Soundmini\.env`). All paths in `.env` (`MUSIC_DIR`, `DATA_DIR`,
`BACKUP_DIR`) must be absolute. `yt-dlp` and `ffmpeg` must be on the host
`PATH` for the YouTube Music fallback (a lower-bitrate Yandex track); the
server container downloads from Yandex by itself and needs neither.

## Commands

```bash
soundmini                      # help, status, update check (keeps the window when double-clicked)
soundmini status               # install state, docker/ffmpeg/yt-dlp, service container
soundmini sync [--dry-run] [--limit N]
soundmini yt-playlist <url> [--format m4a|opus] [--out DIR]
soundmini tags [--playlist NAME] [--apply] [--no-search] [--no-lyrics]
soundmini scan [--playlist NAME] [--force] [--covers]
soundmini backup [--since YYYY-MM-DD] [--music-dir DIR] [--backup-dir DIR]
soundmini snapshot [--label NAME] [--keep N]
soundmini start [--tag vX.Y.Z] [--quiet]   # pull the version image and start the container
soundmini update [--rollback] [--force] [--port N] [--quiet]
```

`sync` downloads new playlist tracks from Yandex Music and uses YouTube Music
when Yandex gives less than 320 kbps. `backup` writes changed files into
`BACKUP_DIR` as stored ZIP archives (the first run needs `--since`).
`start` pulls `ghcr.io/northis/soundmini:v<program version>` (or `--tag`) and
starts the container with the settings from `.env`. The rendered compose file
in `%LOCALAPPDATA%\Soundmini` holds no secrets: it points `env_file` at the
real `.env`. `update` downloads the
latest host installer from GitHub Releases, replaces itself and recreates the
Docker container from `ghcr.io/northis/soundmini:<tag>` using the compose
template bundled in the exe. The container gets the `SOUNDSAVE_BIND_ADDR`
(host interface) and `SOUNDSAVE_PORT` from `.env`; `SOUNDMINI_IMAGE` and
`SOUNDMINI_TAG` override the image and its tag.

## Docker

```bash
docker build -f deploy/docker/Dockerfile -t ghcr.io/northis/soundmini:latest .
docker compose -f deploy/docker/docker-compose.yml up -d
```

The image contains only the static server binary and the PWA files. Version,
commit and description are in the OCI labels, `/etc/soundmini-release` and
`soundmini-server --version`. Releases run from `.github/workflows/release.yml`:
tests, Windows and Linux binaries in a GitHub Release, and the image in ghcr.
