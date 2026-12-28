//! Start of the player, the message loop and the window procedure.

use super::actions::DeferredAction;
use super::existing_install::offer_existing;
use super::field::show_field_menu;
use super::frame::brand_icon;
use super::install_screen::default_install_dir_text;
use super::layout::{is_field, is_link, Layout};
use super::popup_menu::{popup_menu, MenuItem};
use super::self_update::UpdateState;
use super::settings::THEMES;
use super::{App, Screen};
use crate::api::Api;
use crate::audio::AudioEngine;
use crate::config::Config;
use crate::covers::Covers;
use crate::paint::Paint;
use crate::{install, theme, update, validate, widgets, win};
use anyhow::Result;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetMessageW, LoadCursorW, PostQuitMessage, SetCursor,
    TranslateMessage, HTCLIENT, IDC_ARROW, IDC_HAND, IDC_IBEAM, MSG,
};

/// Raw pointer to the single live `App` and the `Rc` that keeps it alive.
type AppPointer = *const App;

type AppKeep = Rc<RefCell<App>>;

thread_local! {
    static APP: std::cell::RefCell<Option<AppPointer>> = const { std::cell::RefCell::new(None) };
    static APP_KEEP: std::cell::RefCell<Option<AppKeep>> = const { std::cell::RefCell::new(None) };
}

pub fn run(version: &str, commit: &str) -> Result<()> {
    let _ = brand_icon();
    // A `.old` from the previous update is free to go now; a leftover `.new`
    // from an interrupted start is applied and the new exe takes over.
    update::cleanup_old_exe();
    update::resume_pending_swap();
    if !install::is_installed_copy() {
        if let Some(existing) = install::find_install() {
            offer_existing(&existing);
            return Ok(());
        }
    }
    if win::is_second_instance_waiting() {
        // The callback (`--uri`) or a user launch found a running copy.
        for _ in 0..10 {
            if win::activate_existing() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        return Ok(());
    }
    let module = win::module_handle()?;
    win::register_class(module)?;
    let config = Config::load_default();
    let installed = install::is_installed_copy();
    if installed {
        crate::log::init(config.logs);
        crate::log::write(&format!("start: v{version} ({commit})"));
    }
    let screen = if installed {
        Screen::Login
    } else {
        Screen::Install
    };
    // The install dialog is fixed-size (no maximize/resize); the installed app
    // is a normal resizable window. The title carries the build version.
    let title = format!("Soundmini Player {version}");
    let title_wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let (w, h) = (1280, 820);
    let hwnd = win::create_window(
        module,
        w,
        h,
        windows::core::PCWSTR(title_wide.as_ptr()),
        installed,
    )?;
    let scale = win::dpi_scale(hwnd);
    // Title bar in the app's own colours (Win11) or the dark-mode attribute
    // (Win10), the same pair of attributes mainstream apps set.
    let (dark_now, caption, caption_text) = theme::titlebar_colors(&config.theme);
    win::apply_titlebar_theme(hwnd, dark_now, caption, caption_text);

    let api = Arc::new(Api::new(&config));
    let audio = AudioEngine::new();
    audio.set_volume(if config.muted { 0.0 } else { config.volume });

    let app = App {
        hwnd,
        paint: Paint::new()?,
        config: config.clone(),
        api,
        audio,
        screen,
        install_dir: default_install_dir_text(),
        install_cursor: widgets::TextCursor::new(),
        text_select_drag: false,
        last_field_click: None,
        install_path_check: validate::validate(&default_install_dir_text()),
        desktop_shortcut: true,
        installing: false,
        install_error: None,
        hover_control: None,
        pressed_control: None,
        hover_since: std::time::Instant::now(),
        focus: None,
        focus_visible: false,
        caret_blink: None,
        pending_browse: false,
        domain_input: config.domain.clone(),
        domain_cursor: widgets::TextCursor::new(),
        login_pending: false,
        connecting: false,
        logged_in_email: None,
        login_error: None,
        playlists: Vec::new(),
        playlist_id: config.last_playlist.unwrap_or(0),
        tracks: Vec::new(),
        sorted: Vec::new(),
        selected: None,
        hover: None,
        pressed_row: None,
        scroll: 0.0,
        loaded: false,
        loading: false,
        error: None,
        playing: false,
        current_track: None,
        volume_drag: false,
        seek_drag: None,
        cache_busy: None,
        sync: None,
        preview_open: false,
        scroll_drag: None,
        settings_open: false,
        playlist_menu: None,
        update_available: None,
        update_checked: false,
        update_state: UpdateState::Idle,
        toasts: Vec::new(),
        version: (version.to_string(), commit.to_string()),
        server_version: None,
        covers: Covers::default(),
        mouse: (0.0, 0.0),
        layout: Layout::new(),
        scale,
        last_reload: std::time::Instant::now(),
        last_update_check: std::time::Instant::now() - std::time::Duration::from_secs(3600),
    };
    // The wnd_proc reaches the app through a global raw pointer set here.
    let app = Rc::new(RefCell::new(app));
    APP.with(|slot| {
        *slot.borrow_mut() = Some(Rc::as_ptr(&app) as *const App);
    });
    APP_KEEP.with(|slot| {
        *slot.borrow_mut() = Some(app.clone());
    });

    // A 200 ms timer drives job draining, the position probe and the hourly
    // update check; the window also wakes immediately on background jobs.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetTimer(hwnd, 1, 200, None);
    }

    if installed {
        app.borrow_mut().after_install_or_login();
    }

    // The message loop.
    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            let _ = DispatchMessageW(&message);
            // The folder picker is a modal shell dialog: show it here, with no
            // window procedure frame on the stack.
            let pending = app.borrow_mut().take_pending_browse();
            if let Some((hwnd, initial)) = pending {
                let picked = crate::picker::pick_folder(hwnd, &initial);
                app.borrow_mut().browse_for_folder(picked);
            }
        }
    }
    // Free Direct2D here: released by the thread-local destructors at process
    // exit it raises 0x87a, and the crash report delays the exit by seconds.
    APP.with(|slot| slot.borrow_mut().take());
    APP_KEEP.with(|slot| slot.borrow_mut().take());
    Ok(())
}

/// Window procedure: every message is routed to the global `App`.
pub extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app_ptr = APP.with(|slot| *slot.borrow());
    let Some(app_ptr) = app_ptr else {
        return unsafe {
            windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
        };
    };
    if app_ptr.is_null() {
        return unsafe {
            windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
        };
    }
    let app = unsafe { &*(app_ptr as *const RefCell<App>) };
    match msg {
        windows::Win32::UI::WindowsAndMessaging::WM_PAINT => {
            // Without this Windows sends WM_PAINT again at once, and the timer,
            // which has the lowest priority, almost never fires.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ValidateRect(hwnd, None);
            }
            app.borrow_mut().paint_frame();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_SIZE => {
            let mut app = app.borrow_mut();
            let (w, h) = win::client_size(hwnd);
            app.paint.resize(w, h);
            app.layout = Layout::new();
            app.invalidate();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE => {
            // Closing now would leave a half-copied program.
            if app.borrow().installing {
                return LRESULT(0);
            }
            app.borrow_mut().on_close();
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lparam);
            win::track_mouse_leave(hwnd);
            app.borrow_mut().on_mouse_move(x, y);
            LRESULT(0)
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            app.borrow_mut().on_mouse_leave();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN
        | windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK => {
            let (x, y) = lparam_xy(lparam);
            // The release must arrive here even outside the window.
            unsafe { SetCapture(hwnd) };
            app.borrow_mut().on_mouse_down(x, y);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            let deferred = app.borrow_mut().on_mouse_up(x, y);
            // Sends WM_CAPTURECHANGED at once, so the App must not be borrowed.
            let _ = unsafe { ReleaseCapture() };
            run_deferred(app, hwnd, deferred);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_CAPTURECHANGED => {
            app.borrow_mut().cancel_press();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_SETCURSOR
            if (lparam.0 & 0xffff) as u32 == HTCLIENT =>
        {
            let shape = match app.borrow().hover_control {
                Some(id) if is_field(id) => IDC_IBEAM,
                Some(id) if is_link(id) => IDC_HAND,
                _ => IDC_ARROW,
            };
            unsafe {
                if let Ok(cursor) = LoadCursorW(None, shape) {
                    SetCursor(cursor);
                }
            }
            LRESULT(1)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_SETFOCUS
        | windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS => {
            let mut app = app.borrow_mut();
            app.playlist_menu = None;
            app.invalidate();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_GETMINMAXINFO => {
            win::limit_min_size(hwnd, lparam);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xffff) as i16 as f32;
            app.borrow_mut().on_wheel(delta / 120.0);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_CHAR => {
            let ch = char::from_u32(wparam.0 as u32);
            app.borrow_mut().on_char(ch);
            LRESULT(0)
        }
        // Right click, the Menu key and Shift+F10 all arrive here.
        windows::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU => {
            let request = app.borrow_mut().field_menu_at(lparam);
            let Some((x, y, enabled)) = request else {
                return unsafe {
                    windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(
                        hwnd, msg, wparam, lparam,
                    )
                };
            };
            if let Some(command) = show_field_menu(hwnd, x, y, enabled) {
                app.borrow_mut().apply_field_command(command);
            }
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN => {
            let repeat = lparam.0 & (1 << 30) != 0;
            let deferred = app.borrow_mut().on_key(wparam.0 as u16, repeat);
            run_deferred(app, hwnd, deferred);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMER => {
            app.borrow_mut().on_timer();
            LRESULT(0)
        }
        win::WM_SMP_LOGIN_FAILED => {
            app.borrow_mut().login_returned_nothing();
            LRESULT(0)
        }
        win::WM_SMP_WAKE | win::WM_SMP_DATA => {
            app.borrow_mut().on_timer();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_DPICHANGED => {
            app.borrow_mut().scale = win::dpi_scale(hwnd);
            app.borrow_mut().paint.drop_target();
            win::apply_suggested_rect(hwnd, lparam);
            LRESULT(0)
        }
        _ => unsafe {
            windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
        },
    }
}

pub(super) fn lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xffff) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
    (x, y)
}

/// Run an action that opens a menu or a dialog, with the `App` not borrowed.
fn run_deferred(app: &RefCell<App>, hwnd: HWND, action: Option<DeferredAction>) {
    match action {
        None => {}
        Some(DeferredAction::BrowseFolder) => app.borrow_mut().pending_browse = true,
        Some(DeferredAction::ThemeMenu) => {
            let (x, y) = app.borrow().menu_origin("theme_menu");
            let current = app.borrow().config.theme.clone();
            let items = THEMES.map(|(value, label)| {
                Some(MenuItem {
                    label: label.to_string(),
                    enabled: true,
                    checked: value == current,
                })
            });
            if let Some(index) = popup_menu(hwnd, x, y, &items) {
                app.borrow_mut().set_theme(THEMES[index].0);
            }
        }
    }
}
