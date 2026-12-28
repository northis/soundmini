//! Dialogs about the installed copy: start, update or remove it.

use crate::{install, paths, update, win};
use soundmini_platform::version::is_newer;

/// The installer runs, but the player is already installed: start that copy when
/// it is not older, else update or remove it.
pub(super) fn offer_existing(existing: &install::Install) {
    use crate::dialog::{choose, info, Answer};
    let fail = |title: &str, err: String| {
        info(None, title, &err, "ОК");
    };
    let launch = |exe: &std::path::Path| {
        if let Err(err) = std::process::Command::new(exe).spawn() {
            fail("Не удалось запустить Soundmini Player", err.to_string());
        }
    };
    let ours = update::current_version();
    let installed = install::installed_version(existing);
    if !is_newer(ours, &installed) {
        let message = if is_newer(&installed, ours) {
            format!("Установлена версия {installed}. Она новее версии установщика ({ours}). Запустить установленную версию?")
        } else {
            format!("Эта версия ({installed}) уже установлена. Запустить её?")
        };
        let title = "Soundmini Player уже установлен";
        if choose(title, &message, "Запустить", "Закрыть") == Answer::Primary {
            launch(&existing.exe);
        }
        return;
    }
    let message = format!("Установлена версия {installed}. Версия установщика: {ours}.");
    match choose(
        "Soundmini Player уже установлен",
        &message,
        "Обновить",
        "Удалить",
    ) {
        Answer::Primary => {
            win::close_running();
            match install::install_into(&existing.dir, ours) {
                Ok(exe) => launch(&exe),
                Err(err) => fail("Не удалось обновить Soundmini Player", err.to_string()),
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
                "Soundmini Player не установлен.",
                "ОК",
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
                "Удалить Soundmini Player?",
                "Программа, ярлыки и записи в системе будут удалены.",
                "Удалить",
                "Отмена",
            ) != crate::dialog::Answer::Primary
            {
                return 0;
            }
            // Ask the user: keep or delete settings.
            remove = crate::dialog::confirm(
                None,
                "Удалить настройки и кэш?",
                "Настройки, кэш музыки и cookie можно удалить вместе с программой.",
                "Удалить всё",
                "Сохранить настройки",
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
