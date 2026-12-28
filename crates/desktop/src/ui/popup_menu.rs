//! The system popup menu.

use windows::Win32::Foundation::HWND;

/// One line of a popup menu.
pub(super) struct MenuItem {
    pub(super) label: String,
    pub(super) enabled: bool,
    pub(super) checked: bool,
}

/// Show the system popup menu at screen (*x*, *y*) and return the index of the
/// picked item. None in *items* is a separator.
pub(super) fn popup_menu(hwnd: HWND, x: i32, y: i32, items: &[Option<MenuItem>]) -> Option<usize> {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenuEx, MF_CHECKED, MF_GRAYED,
        MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    };
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (index, item) in items.iter().enumerate() {
            let _ = match item {
                Some(item) => {
                    let mut flags = MF_STRING;
                    if !item.enabled {
                        flags |= MF_GRAYED;
                    }
                    if item.checked {
                        flags |= MF_CHECKED;
                    }
                    let label = windows::core::HSTRING::from(item.label.as_str());
                    AppendMenuW(menu, flags, index + 1, &label)
                }
                None => AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null()),
            };
        }
        let picked = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, x, y, hwnd, None);
        let _ = DestroyMenu(menu);
        usize::try_from(picked.0).ok()?.checked_sub(1)
    }
}
