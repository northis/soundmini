//! Native folder picker.
//!
//! Primary path is the classic shell tree dialog (`SHBrowseForFolderW` with
//! `BIF_NEWDIALOGSTYLE`): it does not load common-file-dialog shell
//! extensions, and third-party file managers that hook `IFileOpenDialog`
//! (seen here: rustyfiles_dialog.dll spinning in its own message loop) cannot
//! hang it. `SMP_USE_FILE_DIALOG=1` opts into the modern `IFileOpenDialog`
//! with `FOS_PICKFOLDERS` (the "Open file" dialog restricted to folders) for
//! machines whose shell does not break it.

use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::core::{Interface, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHBrowseForFolderW, SHGetPathFromIDListW,
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
    FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

/// Show the folder picker for *initial* folder (may be empty). Returns the
/// chosen directory, or None when the user cancelled.
pub fn pick_folder(
    owner: windows::Win32::Foundation::HWND,
    title: &str,
    initial: &str,
) -> Option<PathBuf> {
    let modern = std::env::var("SMP_USE_FILE_DIALOG")
        .map(|v| v == "1")
        .unwrap_or(false);
    if modern {
        pick_with_file_dialog(owner, title, initial)
    } else {
        pick_with_tree(owner, title, initial)
    }
}

/// Classic folder tree dialog (the shell's own "Browse for folder").
fn pick_with_tree(
    owner: windows::Win32::Foundation::HWND,
    title: &str,
    initial: &str,
) -> Option<PathBuf> {
    unsafe {
        let title_wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let mut info = BROWSEINFOW {
            hwndOwner: owner,
            lpszTitle: PCWSTR(title_wide.as_ptr()),
            // BIF_NEWDIALOGSTYLE gives the resizable dialog with a place bar.
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            ..Default::default()
        };
        // Point the tree at the current path when it already exists.
        let mut initial_pidl: Option<Vec<u16>> = None;
        if let Ok(abs) = std::fs::canonicalize(initial.trim()) {
            if abs.is_dir() {
                let wide: Vec<u16> = abs
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                initial_pidl = Some(wide);
            }
        }
        if let Some(wide) = &initial_pidl {
            info.pidlRoot =
                windows::Win32::UI::Shell::SHSimpleIDListFromPath(PCWSTR(wide.as_ptr()));
        }
        let pidl = SHBrowseForFolderW(&info);
        if pidl.is_null() {
            return None;
        }
        let mut buffer = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut buffer);
        CoTaskMemFree(Some(pidl as *const _));
        if !ok.as_bool() {
            return None;
        }
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        if len == 0 {
            return None;
        }
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])))
    }
}

/// The modern "Open file" dialog restricted to folders.
fn pick_with_file_dialog(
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
