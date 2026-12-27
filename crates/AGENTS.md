# Rust Rules

Read [the common rules](../AGENTS.md) first. The rules below take priority over
the external guides:

1. [Rust Style Guide](https://doc.rust-lang.org/style-guide/) and
   [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/checklist.html): the base.
2. [Microsoft Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/guidelines/checklist/index.html):
   modules, errors, `unsafe` and tests. Do not add `mimalloc` or a custom
   `target-cpu` without a measured need.
3. [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html): for questions the others leave open.

## Files and Modules

- Put a large type and its `impl` in its own file. Keep small, closely related
  types together. One type per file is not a goal in Rust.
- Above 400 lines without tests, look for a split. Above 600 lines, split the
  file or state the reason in the change description. CI does not enforce this.
- Do not add a new responsibility to a file above 600 lines. Put it in a new module.
- Split by responsibility, not by line count. Moving `impl` blocks is not enough
  when one struct holds unrelated state: split the state too.
- Group modules by feature: `player/`, `library/`, `install/`.
- Keep only startup and wiring in `main.rs`.
- Start each module with a `//!` line that states its purpose.
- Keep items private by default. Use `pub(crate)` inside a crate and `pub` only
  for other crates.

## Dependencies Between Crates

```text
server  -> core -> ytmusic
desktop -> core
cli     -> core, ytmusic
```

- `core` MUST NOT depend on `server`, `cli` or `desktop`.
- Put Windows code that two or more crates need in `crates/platform`. Create the
  crate with the first extraction. It MUST NOT depend on other workspace crates.
- Declare a dependency in the root `Cargo.toml` when two or more crates use it.

## Logic and I/O

- Separate decisions from network, disk, window and WinAPI calls. Pass data in
  and return a result, so that a test needs no window or server.
- Do not add a trait only for tests when a plain function is enough.
- Do not block the async runtime or the UI thread with long work.

## Errors

- Return `anyhow::Result` and add context that names the failed operation.
  Use a typed error only when the caller handles its cases differently.
- Do not use `unwrap()` or `expect()` for input, network, disk or OS errors.
  Use `expect("reason")` only for an invariant that the code guarantees.
- Release builds use `panic = "abort"`: a panic stops the whole program.
- Ignore an error with `let _ =` only when failure is acceptable. Comment on the
  reason if it is not obvious.

## Windows API and `unsafe`

- Use the `windows` crate for new WinAPI code. Do not add manual `extern "system"`
  blocks or COM vtable calls. Replace the old ones when you change that code.
- Enable only the `windows` features that you use. Compare the release size of
  the `.exe` before and after you add the crate to another binary.
- Keep `unsafe` in small platform functions with a safe interface.
- Write a `// SAFETY:` comment for each new or changed `unsafe` block. State why
  the call is valid.
- Release handles and OS memory on every path, including errors. Prefer `Drop`.
- Keep the workspace buildable on Linux. Put Windows code behind `#[cfg(windows)]`.

## Lints and Tests

- Do not disable a lint to pass CI. For a justified exception, use
  `#[expect(lint, reason = "...")]` on the smallest item.
- Put unit tests in the same file, and public API tests in `crates/<name>/tests/`.
- Name a test after the behavior: `swap_keeps_the_old_exe_when_there_is_nothing_to_swap`.
- Tests MUST NOT use the internet, real user settings or the real registry.

## Known Exceptions

Old code does not follow all the rules yet. Do not copy these patterns. Delete a
line when it is fixed.

- Oversized files: first `desktop/src/ui.rs`, `server/src/main.rs`,
  `cli/src/main.rs` and `cli/src/update.rs`.
- Base64 decoding and DPAPI decryption: copies in `cli`, `core` and `ytmusic`.
- Registry, shortcuts, UTF-16 conversion, `.exe` replacement and release checks:
  copies in `cli` and `desktop`.
- `plain_path` in `cli` and `desktop`, `strip_verbatim` in `core`: copies that
  break UNC paths.
- `unsafe` blocks without `// SAFETY:` comments.
