<p align="center">
  <img src="static/favicon.svg" width="96" alt="Soundmini" />
</p>

<h1 align="center">Soundmini</h1>

<p align="center">
  Self-hosted home music library: listen from anywhere.
</p>

<p align="center">
  <b>English</b> | <a href="README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/northis/soundmini/releases/latest"><img src="https://img.shields.io/github/v/release/northis/soundmini?label=release&color=7c3aed" alt="Latest release" /></a>
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-host-installer-x86_64-pc-windows-msvc.exe"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=host&label=win%20host&labelColor=2e1065&color=facc15" alt="Download the Windows host installer" /></a>
  <a href="#linux"><img src="https://img.shields.io/badge/linux%20host-curl%20%7C%20sh-facc15?labelColor=2e1065" alt="Install the Linux host with a script" /></a>
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-player-installer-x86_64-pc-windows-msvc.exe"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=player&label=win%20player&labelColor=2e1065&color=facc15" alt="Download the Windows player installer" /></a>
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-player-android.apk"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=android&label=android&labelColor=2e1065&color=facc15" alt="Download the Android player" /></a>
  <a href="https://github.com/northis/soundmini/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/northis/soundmini/ci.yml?branch=master&label=CI" alt="CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/northis/soundmini?color=7c3aed" alt="License: MIT" /></a>
</p>

<p align="center">
  <img src="docs/soundmini-overview.png" alt="Soundmini: a Docker container on a Windows (x64) or Linux (x64, arm64) host runs the web app next to the SQLite index and music folders; listen from browser, PWA, Windows and Android apps" />
</p>

Soundmini plays the music folders of your computer or home server in a browser
and in apps for Windows and Android. Each folder is a playlist. The server is one Docker
container: it needs no account, no domain and no login in a network that you
trust.

## Features

- Play your home music library from the browser, an installable **PWA**, the
  **Windows** app or the **Android** app.
- Make playlists from folders: put the tracks into a folder and scan the library.
- Optional: import new tracks from a Yandex Music playlist; tag, cover and lyrics
  lookup.
- ZIP backups and snapshots.
- One command updates both the utility and the container image.
- The server, the utility and the Windows player are native Rust binaries: the server image is ~139 MB and runs
  with no Python, no `yt-dlp` and no `ffmpeg` inside the container.

## Quick start

The result is a player at `http://<computer address>:8765` for all devices in
your local network or VPN.

> **Warning:** Soundmini has no login of its own. Everyone who can reach the port
> can use the library. Do not open the port to the internet; for access from
> outside, use a VPN or [your own domain](#your-own-domain-with-sitehub).

Put the music into folders. Each folder in the music directory is a playlist:

```text
Music/
  Rock/
  Jazz/
```

### Windows

You need Windows 10/11 and Docker Desktop.

1. Download and run
   [`soundmini-host-installer-x86_64-pc-windows-msvc.exe`](https://github.com/northis/soundmini/releases/latest/download/soundmini-host-installer-x86_64-pc-windows-msvc.exe),
   then choose **Install**.
2. Answer the questions of the wizard. Only the music directory is necessary:
   press Enter to keep the other values, also for the import from Yandex Music.
3. Run `soundmini start`. It pulls the server image and starts the container.
4. Open `http://127.0.0.1:8765` on this computer or, for example,
   `http://192.168.0.1:8765` on another device. If it does not open there, allow
   the port in Windows Firewall.

### Linux

You need a 64-bit Linux on x64 or ARM64, for example Ubuntu, and
[Docker Engine](https://docs.docker.com/engine/install/) with Compose v2. Your user
must be able to run `docker` without `sudo`. Do not use Docker from snap: it cannot
read the settings folder.

1. Install the utility into `~/.local/bin`. This needs no root:

   ```bash
   curl -fsSL https://github.com/northis/soundmini/releases/latest/download/install.sh | sh
   ```

2. Run `soundmini init` and answer the questions. If the command is not found, log
   in again: the shell adds `~/.local/bin` to `PATH` at login.
3. Run `soundmini start` and open `http://<computer address>:8765`.

If you already run the server with your own compose file, stop it first with
`docker compose down` in its folder. Its database belongs to root, so the new
container also runs as root. To run it as your user, change the owner before
`soundmini start`:

```bash
sudo chown -R "$(id -u):$(id -g)" /srv/music
```

If `DATA_DIR` is another folder, change its owner too.

### NAS or any other Docker host

Use this way when you do not want to install the utility.


You need Docker with Compose v2.

1. Download the compose file to an empty directory:

   ```bash
   curl -O https://raw.githubusercontent.com/northis/soundmini/master/deploy/docker/docker-compose.yml
   ```

2. Create `.env` next to it:

   ```ini
   MUSIC_DIR=/srv/music
   SOUNDSAVE_PORT=8765
   ```

3. Start the container and open `http://<computer address>:8765`:

   ```bash
   docker compose up -d
   ```

To use another port, for example 8080, change `SOUNDSAVE_PORT` and start the
container again. To listen on one address only, for example the VPN address, set
`SOUNDSAVE_BIND_ADDR`.

`docker logs -t soundmini` shows the requests of the apps, the library scans and
the errors. Docker keeps up to 30 MB of this log.

Over plain HTTP the player works in the browser, but browsers install a PWA and
keep tracks offline only over HTTPS or on `localhost`.

## Windows player

Soundmini Player is a native Windows app for the library. It does not use a
browser engine and needs no administrator rights.

1. Download and run
   [`soundmini-player-installer-x86_64-pc-windows-msvc.exe`](https://github.com/northis/soundmini/releases/latest/download/soundmini-player-installer-x86_64-pc-windows-msvc.exe).
   It installs the player for the current user.
2. Enter the address of your server: `192.168.0.1:8765` in a local network or
   `music.example.com` for a domain. The player connects at once if the server
   needs no login. If Cloudflare Access protects the server, the login opens in a
   private browser window and the player keeps the token encrypted with DPAPI.
3. Select a playlist and play. The player saves each played track to a local
   cache and remembers the track and its position.

The player checks GitHub Releases every hour. You can also start the check in the
settings. When a new version is available, a button with its number appears in
the top bar and in the settings. The button downloads the new version and restarts
the player at the same position.

The interface is in English or Russian. The player uses the Windows display
language, and English for all other languages. You can change the language and the
theme in the installer and in the settings.

The player writes its main events to a log in
`%LOCALAPPDATA%\Soundmini Player\logs` and deletes log files older than a week.
The settings have a button that opens this folder and a checkbox that turns the
log off.

If the program is already installed, its installer compares the versions. For
the same version it offers to start the installed copy. For an older version it
offers to update or remove it. The host installer does the same.

## Android player

Soundmini for Android plays with the screen off and keeps the played tracks on the
phone. You need Android 10 or newer.

1. Download
   [`soundmini-player-android.apk`](https://github.com/northis/soundmini/releases/latest/download/soundmini-player-android.apk)
   on the phone and open it. Android asks once to allow the installation from the
   browser.
2. Enter the address of your server, as in the Windows player. If Cloudflare Access
   protects the server, the login opens in the browser. The app keeps the token
   encrypted with a key from Android Keystore.
3. Select a playlist and play. When the app asks for the work in the background,
   allow it: without it Android can stop the music.

Some phones close apps by their own rules. If the music stops with the screen off,
see [dontkillmyapp.com](https://dontkillmyapp.com/).

The app looks for a new version on GitHub, also while it is closed. The launcher
can then show a dot on the icon, and an update line appears over the track list.
The app downloads the new version by itself, and Android asks you to confirm it.

The settings have the theme, the language, the size limit of the cache and the
event log.

## Import from Yandex Music

This part is optional. Without it, the library has only your folders and the
sync button does not appear.

With a playlist URL and a token, the sync button downloads the new tracks of the
playlist into one folder of the music directory (`MAIN_PLAYLIST`, by default
`Main`). The other folders stay ordinary playlists.

On Windows, answer `y` to the import question of `soundmini init`, then run
`soundmini start`. With Docker only, add the values to `.env` and start the
container again:

```ini
PLAYLIST_URL=https://music.yandex.ru/users/USER/playlists/3
YANDEX_TOKEN=...
```

The server downloads from Yandex Music by itself. `yt-dlp` and `ffmpeg` on the
Windows `PATH` are necessary only for `soundmini sync`, which can take a track
from YouTube Music when Yandex Music serves it below 320 kbps.

## Your own domain with SiteHub

This is an alternative to the local network: `https://music.example.com` opens
from anywhere, the browser can install the PWA, and Cloudflare Access lets in
only the people from your list. [SiteHub](https://github.com/northis/sitehub) is a
gateway that adds HTTPS and the domain; Soundmini itself stays as in the quick
start.

You need an Ubuntu server with a public IP address and a domain that uses
Cloudflare DNS.

1. Install SiteHub on the server:
   [Quick start](https://github.com/northis/sitehub#quick-start).
2. Connect Soundmini to it:

   | Where Soundmini runs | Method |
   | --- | --- |
   | On the same server | [Container](https://github.com/northis/sitehub/blob/master/docs/sites.md#1-container-on-the-same-server), port `8765` |
   | On a machine that the server reaches by IP | [IP address](https://github.com/northis/sitehub/blob/master/docs/sites.md#2-site-at-an-ip-address), for example `http://192.168.1.50:8765` |
   | On a Windows machine behind NAT | [SoftEther VPN](https://github.com/northis/sitehub/blob/master/docs/vpn.md) |

3. Close the site with a login:
   [Private sites](https://github.com/northis/sitehub/blob/master/docs/access.md).
   Without this step, everyone on the internet can open your library.
4. Open `https://music.example.com`. In the Windows player, enter
   `music.example.com`: the login opens in the browser.

## Configure

`soundmini init` keeps the settings in `.env`; another file can be passed with
`--env-file`. Paths must be absolute. The cookies are copied, so the original
cookies file can be deleted afterwards.

- **Windows:** `.env` is next to the installed exe. Secrets (`YANDEX_TOKEN`,
  `DISCOGS_TOKEN`, `YTDLP_COOKIES_BUNDLE`) are stored as `dpapi:<base64>`,
  encrypted with DPAPI.
- **Linux:** `.env`, the compose file and the cookies are in `~/.config/soundmini`.
  Secrets are **not encrypted**: only your user and root can read the files. Do not
  copy this folder to a place that others can read.

```bash
soundmini init                                 # wizard
soundmini init --set music-dir --value "D:/Music"
soundmini init --set site-port --value 8080
soundmini init --set token                     # secret input, not echoed
soundmini init --set playlist --value "https://music.yandex.ru/users/USER/playlists/3"
soundmini init --set cookies                   # path to yt-dlp cookies.txt
soundmini check-keys                           # verify keys, replace expired
```

Run `soundmini start` after a change to apply it to the container.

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

On Windows, `install` copies the exe and `.env`, creates the missing directories from
`.env`, writes the install marker, the registry entry, the PATH entry and Start
Menu shortcuts; `install --allusers` uses the machine PATH and
`%ProgramData%\Microsoft\Windows\Start Menu\Programs\Soundmini`. `start` pulls
`ghcr.io/northis/soundmini:v<program version>` (or `--tag`) and starts the
container with the settings from `.env`. The rendered compose file in
`%LOCALAPPDATA%\Soundmini` or `~/.config/soundmini` holds no secrets; the token reaches the container as
a Docker secret. `update` downloads the latest version, replaces itself
and recreates the container from the image for that tag. `update --rollback`
returns the container, not the utility, to the previous image until the next
`start` or `update`. `SOUNDSAVE_BIND_ADDR`
and `SOUNDSAVE_PORT` from `.env` set the host interface and port; `SOUNDMINI_IMAGE`
and `SOUNDMINI_TAG` override the image and its tag.

On Linux, `install.sh` installs the utility, and `uninstall` removes it;
`--allsettings` also removes the settings. The music and the database stay. The
container runs as the owner of the music directory when the data and the settings
belong to the same user, otherwise as root.

## Build

```bash
cargo build --workspace --release
cargo test --workspace
```

Releases run from `.github/workflows/release.yml`: tests, Windows and Linux
binaries and the Android app in a GitHub Release, and the image in ghcr.

### Android app in a fork

To build the app on your computer, use the commands from
[android/AGENTS.md](android/AGENTS.md). A release needs your own signing key:

1. Create the key. `keytool` is a part of any JDK and asks for a new password:

   ```bash
   keytool -genkeypair -keystore soundmini.p12 -storetype PKCS12 -alias soundmini -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=soundmini"
   ```

2. Add two secrets to the repository on GitHub: `ANDROID_KEYSTORE_BASE64` with the
   file in Base64 and `ANDROID_KEYSTORE_PASSWORD` with the password.
3. Keep the file and the password outside the repository. Without them you cannot
   update an installed app.

Without the secrets the release has no Android app. The app gets its id from the
owner of the repository: `io.github.<owner>.soundmini`. It can be installed next to
the original one and updates itself from the releases of the fork. For Android, a
new owner name means a new app.

Soundmini is available under the [MIT License](LICENSE).
