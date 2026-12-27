//! Window class, message loop plumbing, DPI awareness, single instance and
//! the wake-up message the `--uri` callback sends to a running window.

use anyhow::Result;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, FindWindowW, GetMessageW, IsIconic, LoadCursorW,
    PostMessageW, RegisterClassExW, SetForegroundWindow, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, IDC_ARROW, SW_RESTORE, SW_SHOW, WM_APP, WNDCLASSEXW, WNDCLASS_STYLES, WS_CAPTION,
    WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_SYSMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowThreadProcessId};

pub const CLASS_NAME: PCWSTR = windows::core::w!("SoundminiPlayerWindow");
pub const WINDOW_TITLE: PCWSTR = windows::core::w!("Soundmini Player");
/// Posted by the second instance (the `--uri` callback) to wake the window.
pub const WM_SMP_WAKE: u32 = WM_APP + 1;
/// Posted by background threads when new data is ready to draw.
pub const WM_SMP_DATA: u32 = WM_APP + 2;

/// The browser returned from the login without a token.
pub const WM_SMP_LOGIN_FAILED: u32 = WM_APP + 3;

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

/// Create the main window. `resizable` = false for the fixed-size install
/// screen (no maximize button, no resize frame); the installed app is a normal
/// resizable window.
pub fn create_window(
    module: HINSTANCE,
    width: i32,
    height: i32,
    title: PCWSTR,
    resizable: bool,
) -> Result<HWND> {
    let style = if resizable {
        WS_OVERLAPPEDWINDOW
    } else {
        // No WS_THICKFRAME/WS_MAXIMIZEBOX: a fixed-size dialog, like installers do.
        WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
    };
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            CLASS_NAME,
            title,
            style,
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
    let size = if resizable {
        let scale = dpi_scale(hwnd);
        ((1180.0 * scale) as i32, (740.0 * scale) as i32)
    } else {
        (width, height)
    };
    center_in_work_area(hwnd, size);
    set_window_icon(hwnd);
    // Shown only now, so it does not jump from its first position.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    Ok(hwnd)
}

/// Smallest client layout of the library screen, in DIPs.
const MIN_SIZE: (f32, f32) = (960.0, 480.0);

/// Give the window its *size* in pixels, or less when the screen is smaller,
/// and centre it on the screen without the taskbar.
fn center_in_work_area(hwnd: HWND, size: (i32, i32)) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SystemParametersInfoW, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER,
    };
    let mut area = windows::Win32::Foundation::RECT::default();
    unsafe {
        let found = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut area as *mut _ as *mut _),
            Default::default(),
        );
        if found.is_err() {
            return;
        }
        let (area_w, area_h) = (area.right - area.left, area.bottom - area.top);
        let w = size.0.min(area_w);
        let h = size.1.min(area_h);
        let _ = SetWindowPos(
            hwnd,
            None,
            area.left + (area_w - w) / 2,
            area.top + (area_h - h) / 2,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Answer WM_GETMINMAXINFO of a resizable window.
pub fn limit_min_size(hwnd: HWND, lparam: LPARAM) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, GWL_STYLE, MINMAXINFO, WS_THICKFRAME,
    };
    unsafe {
        if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 == 0 {
            return;
        }
        let scale = dpi_scale(hwnd);
        let info = &mut *(lparam.0 as *mut MINMAXINFO);
        info.ptMinTrackSize.x = (MIN_SIZE.0 * scale) as i32;
        info.ptMinTrackSize.y = (MIN_SIZE.1 * scale) as i32;
    }
}

/// Move the window to the size Windows suggests for the new monitor DPI.
pub fn apply_suggested_rect(hwnd: HWND, lparam: LPARAM) {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
    unsafe {
        let rect = *(lparam.0 as *const windows::Win32::Foundation::RECT);
        let _ = SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Ask for one WM_MOUSELEAVE when the pointer leaves the window.
pub fn track_mouse_leave(hwnd: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    };
    let mut event = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut event);
    }
}

/// Does this window have the keyboard focus?
pub fn has_focus(hwnd: HWND) -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == hwnd }
}

/// The small icon the class draws in the title bar and the taskbar button:
/// the same `.ico` the linker embedded in the exe.
pub fn set_window_icon(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SendMessageW, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, WM_SETICON,
    };
    let module = match module_handle() {
        Ok(module) => module,
        Err(_) => return,
    };
    unsafe {
        // MAKEINTRESOURCE(1): the resource id of the first icon in the exe.
        #[allow(clippy::manual_dangling_ptr)]
        let res_id = PCWSTR(1usize as *const u16);
        let small = windows::Win32::UI::WindowsAndMessaging::LoadImageW(
            module,
            res_id,
            windows::Win32::UI::WindowsAndMessaging::IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CXSMICON),
            windows::Win32::UI::WindowsAndMessaging::LR_SHARED,
        );
        let big = windows::Win32::UI::WindowsAndMessaging::LoadImageW(
            module,
            res_id,
            windows::Win32::UI::WindowsAndMessaging::IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CXICON),
            windows::Win32::UI::WindowsAndMessaging::LR_SHARED,
        );
        if let Ok(icon) = small {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_SMALL as usize),
                LPARAM(icon.0 as isize),
            );
        }
        if let Ok(icon) = big {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_BIG as usize),
                LPARAM(icon.0 as isize),
            );
        }
    }
}

/// Let the system round the corners of a window without a caption. Returns
/// false where it cannot (Windows 10): the window stays square there.
pub fn round_corners(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    let round = DWMWCP_ROUND;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const _,
            std::mem::size_of_val(&round) as u32,
        )
        .is_ok()
    }
}

/// Colour the title bar to match the app theme: Windows 11 takes the colours
/// directly (`DWMWA_CAPTION_COLOR`), Windows 10 uses the dark-mode attribute
/// (`DWMWA_USE_IMMERSIVE_DARK_MODE`) and gets the system accent for the text.
/// This is the same pair of attributes VS Code, Windows Terminal and GitHub
/// Desktop use so the caption blends with a dark UI on both systems.
pub fn apply_titlebar_theme(hwnd: HWND, dark: bool, bg: u32, text: u32) {
    use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20; // 18985 on pre-20H1 builds
    const DWMWA_USE_IMMERSIVE_DARK_MODE_OLD: u32 = 19;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    const DWMWA_BORDER_COLOR: u32 = 34;
    apply_menu_theme(dark);
    unsafe {
        let flag: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_USE_IMMERSIVE_DARK_MODE as i32),
            &flag as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(
                DWMWA_USE_IMMERSIVE_DARK_MODE_OLD as i32,
            ),
            &flag as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        // Windows 11 (22000+) honours of the caption colour; older builds ignore
        // these attributes, so the dark-mode flag above is the Win10 path.
        if windows_build() >= 22000 {
            let _ = DwmSetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_CAPTION_COLOR as i32),
                &bg as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_TEXT_COLOR as i32),
                &text as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(DWMWA_BORDER_COLOR as i32),
                &bg as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

/// Draw the system popup menus of this process dark or light.
///
/// Windows has no public API for this. These uxtheme exports have no names;
/// Explorer and Notepad++ use them too. Without them the menu stays light.
fn apply_menu_theme(dark: bool) {
    use windows::core::{w, PCSTR};
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    // Ordinal 135 has another signature before Windows 10 1903.
    if windows_build() < 18362 {
        return;
    }
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;
    unsafe {
        let Ok(uxtheme) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        else {
            return;
        };
        let set_mode = GetProcAddress(uxtheme, PCSTR(135 as *const u8));
        let flush = GetProcAddress(uxtheme, PCSTR(136 as *const u8));
        if let (Some(set_mode), Some(flush)) = (set_mode, flush) {
            // SetPreferredAppMode, FlushMenuThemes.
            let set_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            let flush: extern "system" fn() = std::mem::transmute(flush);
            set_mode(if dark { FORCE_DARK } else { FORCE_LIGHT });
            flush();
        }
    }
}

fn windows_build() -> u32 {
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }
    let mut info = OsVersionInfo {
        size: std::mem::size_of::<OsVersionInfo>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        csd: [0; 128],
    };
    unsafe {
        let _ = RtlGetVersion(&mut info);
    }
    info.build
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
    for _ in 0..100 {
        unsafe {
            if let Ok(mutex) = CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
                if windows::Win32::Foundation::GetLastError().0 != 183 {
                    return false;
                }
                // An open handle would keep the mutex alive after the other
                // copy is gone, and this one would never start.
                let _ = windows::Win32::Foundation::CloseHandle(mutex);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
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
                if IsIconic(found).as_bool() {
                    let _ = ShowWindow(found, SW_RESTORE);
                }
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
                if IsIconic(found).as_bool() {
                    let _ = ShowWindow(found, SW_RESTORE);
                }
                let _ = SetForegroundWindow(found);
            }
            return true;
        }
    }
    false
}

/// Close the running player and wait until its window is gone, so it neither
/// holds its exe nor writes its settings again after the uninstall.
pub fn close_running() {
    for attempt in 0..100 {
        match unsafe { FindWindowW(CLASS_NAME, PCWSTR::null()) } {
            Ok(found) if !found.0.is_null() => {
                if attempt == 0 {
                    wake(
                        found.0 as isize,
                        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                    );
                }
            }
            _ => return,
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The browser called back in a separate process: bring the running window to
/// the front and tell it whether a token came.
pub fn post_uri_received(token_saved: bool) {
    activate_existing();
    if let Ok(found) = unsafe { FindWindowW(CLASS_NAME, PCWSTR::null()) } {
        let message = if token_saved {
            WM_SMP_WAKE
        } else {
            WM_SMP_LOGIN_FAILED
        };
        wake(found.0 as isize, message);
    }
}

/// Open a page or a folder with the program Windows has for it. The shell may
/// pump messages, so call this off the UI thread.
pub fn shell_open(target: &str) {
    let target = windows::core::HSTRING::from(target);
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            &target,
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

/// Client-relative point → screen coordinates.
pub fn client_to_screen(hwnd: HWND, x: i32, y: i32) -> (i32, i32) {
    let mut point = windows::Win32::Foundation::POINT { x, y };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut point);
    }
    (point.x, point.y)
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
