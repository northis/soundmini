//! Folder picker.
//!
//! The standard shell dialog is used when it is healthy: `IFileOpenDialog`
//! with `FOS_PICKFOLDERS` (the "Open file" dialog restricted to folders).
//!
//! On some machines the system dialog cannot be used at all:
//! - a third-party tool may replace the COM class (`HKCU\Software\Classes\
//!   CLSID\{DC1C5A9C-…}\InprocServer32` pointing at its own DLL) — seen here
//!   with `rustyfiles_dialog.dll`, whose dialog hangs in its own message loop
//!   without ever showing a window;
//! - `comdlg32!CFileOpenSave::HideControlsForHostedPickerProviderApp` can
//!   crash with an access violation (0xC0000005) on some Windows builds —
//!   reproduced with a bare `CoCreateInstance` + `Show`, no app code involved.
//!
//! Both cases are detected before the dialog is opened, and the in-app folder
//! picker is used instead. `SMP_USE_FILE_DIALOG=1` forces the standard dialog
//! even when the class looks replaced.

use std::path::PathBuf;
use windows::core::{Interface, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
    FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

/// Show the folder picker for *initial* folder (may be empty). Returns the
/// chosen directory, or None when the user cancelled.
///
/// The standard dialog is opened in a short-lived helper process (this same
/// exe with `--pick-folder`): when the system dialog is broken (a crashing
/// `comdlg32`, a replaced COM class) the helper dies with it, and the in-app
/// folder picker takes over instead of taking the app down.
pub fn pick_folder(
    owner: windows::Win32::Foundation::HWND,
    title: &str,
    initial: &str,
) -> Option<PathBuf> {
    let _ = title;
    if file_dialog_is_native() {
        match run_dialog_helper_process(initial) {
            Some(HelperResult::Picked(path)) => return Some(path),
            Some(HelperResult::Cancelled) => return None,
            // The system dialog crashed or failed: use the in-app picker.
            Some(HelperResult::Failed) | None => {}
        }
    }
    crate::folderpicker::pick_folder(owner, initial)
}

/// What the helper process reported.
enum HelperResult {
    Picked(PathBuf),
    Cancelled,
    Failed,
}

/// Run the standard dialog in a helper process and read its answer.
fn run_dialog_helper_process(initial: &str) -> Option<HelperResult> {
    let exe = crate::paths::exe_path().ok()?;
    let out_file = std::env::temp_dir().join(format!(
        "soundmini-pick-{}-{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let status = std::process::Command::new(&exe)
        .arg("--pick-folder")
        .arg(initial)
        .arg(&out_file)
        .status()
        .ok()?;
    let text = std::fs::read_to_string(&out_file);
    let _ = std::fs::remove_file(&out_file);
    if let Ok(text) = text {
        let text = text.trim().trim_matches('"').to_string();
        if text.is_empty() {
            return Some(HelperResult::Cancelled);
        }
        return Some(HelperResult::Picked(PathBuf::from(text)));
    }
    if status.success() || status.code() == Some(2) {
        Some(HelperResult::Cancelled)
    } else {
        Some(HelperResult::Failed)
    }
}

/// Helper process entry: show the standard dialog and write the result.
/// Exit code: 0 = picked (path in the file), 2 = cancelled, 1 = dialog failed.
pub fn run_dialog_helper(initial: &str, out_file: &str) -> i32 {
    let picked = pick_standard(
        windows::Win32::Foundation::HWND(std::ptr::null_mut()),
        "Выберите папку установки",
        initial,
    );
    match picked {
        Some(path) => {
            let _ = std::fs::write(out_file, path.to_string_lossy().as_bytes());
            0
        }
        None => 2,
    }
}

/// Is `CLSID_FileOpenDialog` served by the system's own `comdlg32.dll`?
///
/// The per-user class registration overrides the machine one, so a
/// third-party `InprocServer32` path here means the standard dialog has been
/// replaced. The system component lives under `SystemRoot`; anything else is
/// a foreign implementation.
fn file_dialog_is_native() -> bool {
    let Some(dll) = crate::install::reg_get(
        "Software\\Classes\\CLSID\\{DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}\\InprocServer32",
        "",
    ) else {
        // No per-user override: the system class is in effect.
        return true;
    };
    let lower = dll.to_lowercase();
    let system_root = std::env::var("SystemRoot")
        .unwrap_or_else(|_| "C:\\Windows".to_string())
        .to_lowercase();
    lower.starts_with(&system_root) || lower.contains("\\windows\\system32\\")
}

/// The standard "Open file" dialog restricted to folders.
fn pick_standard(
    owner: windows::Win32::Foundation::HWND,
    title: &str,
    initial: &str,
) -> Option<PathBuf> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        // The dialog runs its own message loop; COM must be on this thread.
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = init.is_ok();
        let result = pick_folder_inner(owner, title, initial);
        if should_uninit {
            CoUninitialize();
        }
        result
    }))
    .unwrap_or(None)
}

unsafe fn pick_folder_inner(
    owner: windows::Win32::Foundation::HWND,
    title: &str,
    initial: &str,
) -> Option<PathBuf> {
    let dialog: IFileOpenDialog =
        CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let options = dialog.GetOptions().ok()?;
    dialog
        .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
        .ok()?;
    let wide_title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let _ = dialog.SetTitle(PCWSTR(wide_title.as_ptr()));
    if !initial.trim().is_empty() {
        let initial_dir = std::path::Path::new(initial.trim());
        if initial_dir.is_dir() {
            let text = initial_dir.to_string_lossy();
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            if let Ok(folder) =
                windows::Win32::UI::Shell::SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)
                    as windows::core::Result<IShellItem>
            {
                let _ = dialog.SetFolder(&folder);
            }
        }
    }
    // `Show` (IModalWindow) is modal and blocks until the user picks or cancels.
    let modal: windows::Win32::UI::Shell::IModalWindow = dialog.cast().ok()?;
    if modal.Show(owner).is_err() {
        return None;
    }
    let item: IShellItem = dialog.GetResult().ok()?;
    let display = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let wide = display.to_string().ok()?;
    CoTaskMemFree(Some(display.0 as *const _));
    let text = wide.trim_matches('\0').to_string();
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text))
    }
}
