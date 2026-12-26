//! Folder choice through the standard "Open file" dialog.
//!
//! The dialog shows files and folders as usual (no `FOS_PICKFOLDERS`). The
//! name field holds a placeholder, so the OK button accepts the open folder.

use std::path::{Path, PathBuf};
use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NOVALIDATE, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
};

/// Show the dialog at *initial* or its nearest existing parent. Returns the
/// chosen folder, or None when the user cancelled.
pub fn pick_folder(owner: HWND, initial: &str) -> Result<Option<PathBuf>> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = show_dialog(owner, initial);
        if init.is_ok() {
            CoUninitialize();
        }
        result
    }
}

unsafe fn show_dialog(owner: HWND, initial: &str) -> Result<Option<PathBuf>> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    let options = dialog.GetOptions()? & !FOS_FILEMUSTEXIST;
    dialog.SetOptions(
        options | FOS_NOVALIDATE | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR,
    )?;
    dialog.SetTitle(&HSTRING::from(
        "Откройте папку установки и нажмите «Выбрать папку»",
    ))?;
    dialog.SetOkButtonLabel(&HSTRING::from("Выбрать папку"))?;
    dialog.SetFileName(&HSTRING::from("Текущая папка"))?;
    let start = Path::new(initial.trim()).ancestors().find(|p| p.is_dir());
    if let Some(start) = start {
        let item: Result<IShellItem> =
            SHCreateItemFromParsingName(&HSTRING::from(start.as_os_str()), None);
        if let Ok(item) = item {
            let _ = dialog.SetFolder(&item);
        }
    }
    if let Err(err) = dialog.Show(owner) {
        return if err.code() == ERROR_CANCELLED.to_hresult() {
            Ok(None)
        } else {
            Err(err)
        };
    }
    let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let path = name.to_string();
    CoTaskMemFree(Some(name.0 as *const _));
    Ok(Some(folder_of(PathBuf::from(path?))))
}

/// The dialog returns a file path (the placeholder or a real file): keep its folder.
fn folder_of(path: PathBuf) -> PathBuf {
    if path.is_dir() {
        return path;
    }
    path.parent().map(Path::to_path_buf).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_or_placeholder_resolves_to_its_folder() {
        let dir = std::env::temp_dir();
        assert_eq!(folder_of(dir.clone()), dir);
        assert_eq!(
            folder_of(PathBuf::from("C:\\x\\Текущая папка")),
            Path::new("C:\\x")
        );
        assert_eq!(
            folder_of(PathBuf::from("C:\\Текущая папка")),
            Path::new("C:\\")
        );
    }
}
