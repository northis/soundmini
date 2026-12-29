//! `soundmini doctor`: check the installed copy and restore what is missing.

/// After every update: check that the installed copy is still whole — the
/// shortcut folder, the uninstall registry entry, the marker and the folders
/// from `.env` — and put back whatever is missing. A user who deletes a
/// shortcut by hand (or an antivirus that does it for them) gets it back on
/// the next update.
pub(crate) fn verify_install(quiet: bool) {
    #[cfg(windows)]
    {
        let Some((dir, mode, _)) = crate::install::find_install() else {
            if !quiet {
                eprintln!("Soundmini is not installed; nothing to verify.");
            }
            return;
        };
        let exe = dir.join("soundmini.exe");
        if !exe.is_file() {
            if !quiet {
                eprintln!(
                    "warning: {} is missing; run `soundmini install` to restore the program.",
                    exe.display()
                );
            }
            return;
        }
        let env = dir.join(".env");
        let version = crate::VERSION;
        let mut restored: Vec<String> = Vec::new();

        // The marker may have been deleted while the exe stayed: write it back.
        if !dir.join(crate::install::MARKER_NAME).is_file()
            && crate::install::marker_write(&dir, &mode, version, &env).is_ok()
        {
            restored.push("install marker".to_string());
        }
        // The uninstall entry is what Windows shows in Apps & features and reads
        // for the Start Menu "Uninstall" item.
        let registry_ok = soundmini_platform::registry::get(
            mode.root(),
            crate::install::UNINSTALL_KEY,
            "UninstallString",
        )
        .is_some();
        if !registry_ok
            && crate::install::write_install_registry(&mode, &dir, version, &exe).is_ok()
        {
            restored.push("uninstall registry entry".to_string());
        }
        // Shortcuts are rewritten every time: a .lnk can exist yet point nowhere
        // (an older build wrote the `\\?\` path, which Explorer shows as an empty
        // Target and the shell refuses to run). Writing them again is cheap.
        let shortcuts_missing = match mode.start_menu_dir() {
            Ok(group) => {
                !group.join("Soundmini.lnk").is_file()
                    || !group.join("Uninstall Soundmini.lnk").is_file()
            }
            Err(_) => true,
        };
        match crate::install::create_shortcuts(&mode, &dir, &exe, &env) {
            Ok(()) => {
                if shortcuts_missing {
                    restored.push("Start Menu shortcuts".to_string());
                }
            }
            Err(err) => {
                if !quiet {
                    eprintln!(
                        "warning: cannot recreate Start Menu shortcuts: {}",
                        soundmini_platform::os_error::english(err.as_ref())
                    );
                }
            }
        }
        // Folders from `.env` (music, data, backups) must exist for the container.
        if env.is_file() {
            if let Ok(created) = crate::install::ensure_config_dirs(&env) {
                for path in created {
                    restored.push(format!("folder {}", path.display()));
                }
            }
        }
        if !quiet {
            if restored.is_empty() {
                eprintln!("Install check: everything is in place.");
            } else {
                eprintln!("Install check restored: {}", restored.join(", "));
            }
        }
    }
    #[cfg(unix)]
    crate::unix_install::verify(quiet);
}
