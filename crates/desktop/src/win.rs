//! Window class, message loop plumbing, DPI awareness, single instance and
//! the wake-up message the `--uri` callback sends to a running window.

use anyhow::Result;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, FindWindowW, GetMessageW, LoadCursorW, PostMessageW,
    RegisterClassExW, SetForegroundWindow, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    IDC_ARROW, SW_RESTORE, SW_SHOW, WM_APP, WNDCLASSEXW, WNDCLASS_STYLES, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowThreadProcessId};

pub const CLASS_NAME: PCWSTR = windows::core::w!("SoundminiPlayerWindow");
pub const WINDOW_TITLE: PCWSTR = windows::core::w!("Soundmini Player");
/// Posted by the second instance (the `--uri` callback) to wake the window.
pub const WM_SMP_WAKE: u32 = WM_APP + 1;
/// Posted by background threads when new data is ready to draw.
pub const WM_SMP_DATA: u32 = WM_APP + 2;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn use_per_monitor_dpi() {
    unsafe {
        // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 (-4).
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn module_handle() -> Result<HINSTANCE> {
    Ok(unsafe { GetModuleHandleW(None) }?.into())
}

/// Register the window class exactly once (also needed by the timer-only path).
pub fn register_class(module: HINSTANCE) -> Result<()> {
    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(crate::ui::wnd_proc),
            hInstance: module,
            hCursor: cursor,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            // Already registered is fine (a second window in the same process).
        }
    }
    Ok(())
}

pub fn create_window(module: HINSTANCE, width: i32, height: i32) -> Result<HWND> {
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            CLASS_NAME,
            WINDOW_TITLE,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            width,
            height,
            None,
            None,
            module,
            None,
        )?
    };
    MAIN_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    Ok(hwnd)
}

pub fn main_hwnd() -> Option<HWND> {
    let value = MAIN_HWND.load(Ordering::Relaxed);
    if value == 0 {
        None
    } else {
        Some(HWND(value as *mut _))
    }
}

/// Wake the UI from a background thread (the handle as a plain integer so the
/// value can cross the thread boundary).
pub fn wake(hwnd: isize, message: u32) {
    unsafe {
        let _ = PostMessageW(HWND(hwnd as *mut _), message, WPARAM(0), LPARAM(0));
    }
}

/// Single instance check: another copy may hold the mutex for a moment while
/// it exits (the installer handing over to the installed copy), so wait for it
/// instead of calling itself a duplicate.
pub fn is_second_instance_waiting() -> bool {
    use windows::Win32::System::Threading::CreateMutexW;
    let name = wide("Local\\SoundminiPlayerInstance");
    for _ in 0..25 {
        unsafe {
            let result = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
            if result.is_ok() && windows::Win32::Foundation::GetLastError().0 != 183 {
                return false;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    true
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Bring the existing window to the front; returns false when it is gone.
pub fn activate_existing() -> bool {
    let mut hwnd = unsafe { FindWindowW(CLASS_NAME, WINDOW_TITLE) };
    if let Ok(found) = hwnd {
        if !found.0.is_null() {
            unsafe {
                let _ = ShowWindow(found, SW_RESTORE);
                let _ = SetForegroundWindow(found);
                let _ = PostMessageW(found, WM_SMP_WAKE, WPARAM(0), LPARAM(0));
            }
            return true;
        }
    }
    // The class may not be found by title if a previous run crashed mid-start.
    hwnd = unsafe { FindWindowW(CLASS_NAME, PCWSTR::null()) };
    if let Ok(found) = hwnd {
        if !found.0.is_null() {
            unsafe {
                let _ = ShowWindow(found, SW_RESTORE);
                let _ = SetForegroundWindow(found);
            }
            return true;
        }
    }
    false
}

pub fn post_uri_received() -> Result<()> {
    if let Some(hwnd) = main_hwnd() {
        wake(hwnd.0 as isize, WM_SMP_WAKE);
    }
    Ok(())
}

/// Client area size in physical pixels.
pub fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut rect = Default::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rect);
    }
    (
        (rect.right - rect.left).max(1) as u32,
        (rect.bottom - rect.top).max(1) as u32,
    )
}

pub fn dpi_scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

#[allow(dead_code)]
pub fn thread_id(hwnd: HWND) -> u32 {
    unsafe { GetWindowThreadProcessId(hwnd, None) }
}

#[allow(dead_code)]
pub fn current_thread() -> u32 {
    unsafe { GetCurrentThreadId() }
}

#[allow(dead_code)]
pub fn run_loop() {
    let mut message = Default::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[allow(dead_code)]
pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

/// Guard for the main window handle type to silence unused imports on non-Windows.
#[allow(dead_code)]
fn _types(_: WNDCLASS_STYLES) {}
