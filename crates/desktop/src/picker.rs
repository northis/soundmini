//! Native folder picker: the modern "Open file" dialog restricted to folders
//! (`IFileOpenDialog` with `FOS_PICKFOLDERS`).
//!
//! The shell dialog class is a COM class in the registry, and third-party
//! tools can replace it (this machine: `rustyfiles_dialog.dll` is registered
//! as `InprocServer32` for `CLSID_FileOpenDialog` and hangs inside its own
//! message loop without ever showing a window). When the registration points
//! at a non-system DLL, the standard dialog cannot be trusted, and the
//! in-app folder picker is used instead.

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
pub fn pick_folder(
    owner: windows::Win32::Foundation::HWND,
    title: &str,
    initial: &str,
) -> Option<PathBuf> {
    if file_dialog_is_native() {
        pick_standard(owner, title, initial)
    } else {
        crate::folderpicker::pick_folder(owner, initial)
    }
}

/// Is `CLSID_FileOpenDialog` served by the system's own `comdlg32.dll`?
///
/// The per-user class registration overrides the machine one, so a
/// third-party `InprocServer32` path here means the standard dialog has been
/// replaced. The system component lives under `System32`; anything else (e.g.
/// `C:\Users\...\AppData\Local\...`) is a foreign implementation.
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
