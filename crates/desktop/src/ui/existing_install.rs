//! Dialogs about the installed copy: start, update or remove it.

use crate::i18n::{t, tf};
use crate::{install, paths, update, win};
use soundmini_platform::version::is_newer;
use std::fmt::Display;

/// The installer runs, but the player is already installed: start that copy when
/// it is not older, else update or remove it.
pub(super) fn offer_existing(existing: &install::Install) {
    use crate::dialog::{choose, info, Answer};
    let fail = |title: &str, err: String| {
        info(None, title, &err, t("dialog.ok"));
    };
    let launch = |exe: &std::path::Path| {
        if let Err(err) = std::process::Command::new(exe).spawn() {
            fail(t("existing.start_failed"), err.to_string());
        }
    };
    let ours = update::current_version();
    let installed = install::installed_version(existing);
    let versions: [(&str, &dyn Display); 2] = [("installed", &installed), ("ours", &ours)];
    if !is_newer(ours, &installed) {
        let message = if is_newer(&installed, ours) {
            tf("existing.newer", &versions)
        } else {
            tf("existing.same", &versions)
        };
        let (start, close) = (t("existing.start"), t("dialog.close"));
        if choose(t("existing.title"), &message, start, close) == Answer::Primary {
            launch(&existing.exe);
        }
        return;
    }
    let message = tf("existing.older", &versions);
    match choose(
        t("existing.title"),
        &message,
        t("existing.update"),
        t("existing.remove"),
    ) {
        Answer::Primary => {
            win::close_running();
            match install::install_into(&existing.dir, ours) {
                Ok(exe) => launch(&exe),
                Err(err) => fail(t("existing.update_failed"), err.to_string()),
            }
        }
        // Asks to confirm and what to do with the settings.
        Answer::Secondary => {
            run_uninstall(false, false);
        }
        Answer::Closed => {}
    }
}

/// Uninstall from the command line (`soundmini-player uninstall`).
/// Returns an exit code; the window is never created.
pub fn run_uninstall(quiet: bool, yes: bool) -> i32 {
    let Some(install) = install::find_install() else {
        if !quiet {
            crate::dialog::info(
                None,
                "Soundmini Player",
                t("uninstall.not_installed"),
                t("dialog.ok"),
            );
        }
        return 0;
    };
    // A confirm dialog in the app's own theme (no system MessageBox).
    let remove_settings = if yes {
        true
    } else {
        let mut remove = false;
        if !quiet {
            if crate::dialog::confirm(
                None,
                t("uninstall.title"),
                t("uninstall.message"),
                t("uninstall.confirm"),
                t("dialog.cancel"),
            ) != crate::dialog::Answer::Primary
            {
                return 0;
            }
            // Ask the user: keep or delete settings.
            remove = crate::dialog::confirm(
                None,
                t("uninstall.settings_title"),
                t("uninstall.settings_message"),
                t("uninstall.settings_delete"),
                t("uninstall.settings_keep"),
            ) == crate::dialog::Answer::Primary;
        }
        remove
    };

    win::close_running();
    install::remove_registry();
    if remove_settings {
        for dir in [paths::appdata(), paths::local_appdata()] {
            let _ = dir.map(std::fs::remove_dir_all);
        }
    }
    match install::remove_files_after_exit(&install) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}
