# AGENTS.md

Soundmini is a self-hosted music library. A Docker service serves the web player
and the API, a host utility for Windows and Linux manages it, and native players for
Windows and Android connect to it.

Before you change code, you MUST also read the rules for that code:

- Rust: [crates/AGENTS.md](crates/AGENTS.md)
- Android and Kotlin: [android/AGENTS.md](android/AGENTS.md)

## Project Structure

```text
crates/
  platform/   # Shared code: registry, shortcuts, DPAPI, paths, exe swap, versions
  core/       # Library logic: config, SQLite index, sync, covers, tags, backups
  server/     # Axum web server: JSON API, audio streaming, PWA files
  cli/        # Host utility `soundmini`: setup, sync, install, update
  desktop/    # Windows player `soundmini-player`: Direct2D UI, rodio audio;
              # `locales/` has the interface texts, one JSON file per language
  ytmusic/    # YouTube Music search and download through yt-dlp
android/      # Android client in Kotlin
static/       # PWA: plain JavaScript, CSS and HTML, no build step
deploy/
  docker/     # Dockerfile and compose files
  install.sh  # Installs the host utility on Linux; a release asset
docs/         # Requirements and images
```

## Commands

CI runs these commands on Windows and Linux. Run them before you report a Rust
change as done:

```shell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Rules for All Code

- Search for an existing implementation before you write a new one. Keep shared
  logic in one place.
- Merge duplicates only when they must behave the same. Compare edge cases and
  error handling first.
- Give each file one responsibility. Group files in folders by feature, not by
  kind. Do not create `utils`, `helpers` or `common`.
- Apply these rules to the code you change. Do not refactor unrelated code in
  the same task.
- Do not mix a refactoring and a behavior change in one commit.
- Before a refactoring, cover the current behavior with tests. If the current
  behavior is a bug, report it. Do not lock it in with a test.
- Add a test for each bug fix and for new logic with branches. Test behavior,
  not private structure.
- Add a dependency only when the platform and the existing dependencies do not
  solve the task. State the reason and the effect on the binary size.
- Write all log and console messages in English, also in localized programs. For
  system errors use `soundmini_platform::os_error::english`.
- Never log tokens or cookies, and never store them as plain text on a client.
  One exception: the host utility on Linux keeps them in files with mode `0600`.

## API Contract

All clients use the API in `crates/server`. When you change a route, a JSON field,
a status code or a header:

- Keep existing clients working. Prefer to add fields, not to rename or remove them.
- Check the clients in `static/` and `crates/desktop/src/api.rs`.
- Add or update a server test for the contract.

Requests other than `GET` and `HEAD` need the header `X-Soundsave-Request: 1`.

## Documentation

- Update `README.md` and `README.ru.md` together.
- Update `docs/desktop-client-spec.md` when the behavior of the Windows player changes.
- Update these files when the structure, commands or agreed rules change.
- A push to `master` starts a release. Its notes come from `RELEASE_NOTES.md`,
  which CI then deletes.
