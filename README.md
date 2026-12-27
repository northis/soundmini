<p align="center">
  <img src="static/favicon.svg" width="96" alt="Soundmini" />
</p>

<h1 align="center">Soundmini</h1>

<p align="center">
  Self-hosted home music library: listen from anywhere.
</p>

<p align="center">
  <a href="https://github.com/northis/soundmini/releases/latest"><img src="https://img.shields.io/github/v/release/northis/soundmini?label=release&color=7c3aed" alt="Latest release" /></a>
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-host-installer-x86_64-pc-windows-msvc.exe"><img src="https://img.shields.io/badge/download-host%20installer-facc15?labelColor=2e1065" alt="Download the host installer" /></a>
  <img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=host&label=host%20size&color=7c3aed" alt="Host installer size" />
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-player-installer-x86_64-pc-windows-msvc.exe"><img src="https://img.shields.io/badge/download-player%20installer-facc15?labelColor=2e1065" alt="Download the player installer" /></a>
  <img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=player&label=player%20size&color=7c3aed" alt="Player installer size" />
  <a href="https://github.com/northis/soundmini/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/northis/soundmini/ci.yml?branch=master&label=CI" alt="CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/northis/soundmini?color=7c3aed" alt="License: MIT" /></a>
</p>

<p align="center">
  <img src="docs/soundmini-overview.png" alt="Soundmini: one standalone exe, Docker runs the web app next to the SQLite index and music folders; listen from browser, PWA, Windows and Android apps" />
</p>

Everything starts from one standalone `.exe`. It needs no installer framework
and no runtime: run it and it sets itself up — copies the program to
`%LOCALAPPDATA%\Programs\Soundmini`, adds it to `PATH`, creates Start Menu
shortcuts, and offers to install itself. The service part is a Docker container:
the utility pulls the image from `ghcr.io/northis/soundmini` and starts it for
you, with settings taken from `.env` — there is no server to deploy by hand.

What the host needs:

- **Windows 10/11** — the utility is a native Windows `.exe`; the service runs
  in Docker.
- **Docker Desktop** (or Docker with Compose v2) — pulls and runs the server
  container.
- **`yt-dlp`** and **`ffmpeg`** on `PATH` — only for the optional YouTube Music
  fallback when Yandex Music serves a track below 320 kbps. The server
  downloads from Yandex Music by itself and needs neither.

## Features

- Play your home music library from the browser, an installable **PWA**, the
  **Windows** app or the **Android** app.
- Sync new tracks from a Yandex Music playlist; tag, cover and lyrics lookup;
  library scan; ZIP backups and snapshots.
- One command updates both the utility and the container image.
- All components are native Rust binaries: the server image is ~139 MB, static
  and runs with no Python, no `yt-dlp` and no `ffmpeg` inside the container.

## Get started

1. Download the installer:
   [`soundmini-host-installer-x86_64-pc-windows-msvc.exe`](https://github.com/northis/soundmini/releases/latest/download/soundmini-host-installer-x86_64-pc-windows-msvc.exe).
2. Run it and choose **Install** (or run `soundmini install` from a terminal).
3. On the first start it asks for the settings (Yandex Music token, playlist,
   music folder) with `soundmini init`.
4. `soundmini start` pulls the server image and starts the container; open
   `http://127.0.0.1:8765`.

```bash
soundmini init            # settings wizard
soundmini start           # pull and run the Docker service
soundmini status          # install, tools, container
soundmini update          # update the utility and the container image
```

## Windows client

Soundmini Player is a native Windows app for the library. It does not use a
browser engine and needs no administrator rights.

1. Download and run
   [`soundmini-player-installer-x86_64-pc-windows-msvc.exe`](https://github.com/northis/soundmini/releases/latest/download/soundmini-player-installer-x86_64-pc-windows-msvc.exe).
   It installs the player for the current user.
2. Enter the domain of your Soundmini server. If Cloudflare Access protects the
   server, the login opens in a private browser window and the player keeps the
   token encrypted with DPAPI.
3. Select a playlist and play. The player saves each played track to a local
   cache and remembers the track and its position.

The player checks GitHub Releases every hour. The **Update** button downloads
the new version and restarts the player at the same position.

If the program is already installed, its installer compares the versions. For
the same version it offers to start the installed copy. For an older version it
offers to update or remove it. The host installer does the same.

## Configure

Settings live in `.env` next to the exe (installed) or passed with
`--env-file`. Values may be quoted or not (`MUSIC_DIR="E:\!sound"` and
`MUSIC_DIR=E:/!sound` both work). `init` writes paths with forward slashes inside
quotes. Secrets (`YANDEX_TOKEN`, `DISCOGS_TOKEN`, `YTDLP_COOKIES_BUNDLE`) are
stored as `dpapi:<base64>`, encrypted with DPAPI. Cookies are imported into an
encrypted bundle, so the original cookies file can be deleted afterwards.
`soundmini check-keys` verifies the Yandex Music token and the YouTube Music
cookies and offers to replace only the expired ones. All paths in `.env`
(`MUSIC_DIR`, `DATA_DIR`, `BACKUP_DIR`) must be absolute. `yt-dlp` and `ffmpeg`
are needed on the host `PATH` only for the YouTube Music fallback; the server
container downloads from Yandex Music by itself.

```bash
soundmini init                                 # wizard
soundmini init --set token                     # secret input, not echoed
soundmini init --set playlist --value "https://music.yandex.ru/users/USER/playlists/3"
soundmini init --set cookies                   # path to yt-dlp cookies.txt
soundmini check-keys                           # verify keys, replace expired
```

## Commands

```bash
soundmini                      # help, status, update check
soundmini status               # install state, docker/ffmpeg/yt-dlp, service container
soundmini doctor               # check the installation and restore what is missing
soundmini sync [--dry-run] [--limit N]
soundmini yt-playlist <url> [--format m4a|opus] [--out DIR]
soundmini tags [--playlist NAME] [--apply] [--no-search] [--no-lyrics]
soundmini scan [--playlist NAME] [--force] [--covers]
soundmini backup [--since YYYY-MM-DD] [--music-dir DIR] [--backup-dir DIR]
soundmini snapshot [--label NAME] [--keep N]
soundmini start [--tag vX.Y.Z] [--quiet]   # pull the version image and start the container
soundmini update [--rollback] [--force] [--port N] [--quiet]
soundmini install / uninstall
```

`install` copies the exe and `.env`, creates the missing directories from
`.env`, writes the install marker, the registry entry, the PATH entry and Start
Menu shortcuts; `install --allusers` uses the machine PATH and
`%ProgramData%\Microsoft\Windows\Start Menu\Programs\Soundmini`. `start` pulls
`ghcr.io/northis/soundmini:v<program version>` (or `--tag`) and starts the
container with the settings from `.env`. The rendered compose file in
`%LOCALAPPDATA%\Soundmini` holds no secrets; the token reaches the container as
a Docker secret. `update` downloads the latest host installer, replaces itself
and recreates the container from the image for that tag. `SOUNDSAVE_BIND_ADDR`
and `SOUNDSAVE_PORT` from `.env` set the host interface and port; `SOUNDMINI_IMAGE`
and `SOUNDMINI_TAG` override the image and its tag.

## Build

```bash
cargo build --workspace --release
cargo test --workspace
```

Releases run from `.github/workflows/release.yml`: tests, Windows and Linux
binaries in a GitHub Release, and the image in ghcr.

## Documentation

- [LICENSE](LICENSE) — MIT.
- [`docs/desktop-client-spec.md`](docs/desktop-client-spec.md) - requirements for
  the Windows client (in Russian).
- [`deploy/docker`](deploy/docker) — Dockerfile and compose files for the
  server image.
