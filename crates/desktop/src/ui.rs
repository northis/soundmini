//! The window: state machine over screens (install / login / library /
//! settings), the D2D layout following the PWA, and the background jobs.

use crate::api::{Api, Playlist, ServerVersion, SyncJob, Track};
use crate::audio::AudioEngine;
use crate::auth;
use crate::config::{self, Config};
use crate::covers::{self, Cover, CoverImage, Covers, Kind};
use crate::install;
use crate::paint::{Color, Paint, Rect};
use crate::paths;
use crate::theme::{self, Palette};
use crate::update;
use crate::widgets::{icon, Variant};
use crate::win;
use crate::{validate, widgets};
use anyhow::Result;
use soundmini_platform::version::is_newer;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetMessageW, LoadCursorW, PostQuitMessage, SetCursor,
    TranslateMessage, HTCLIENT, IDC_ARROW, IDC_HAND, IDC_IBEAM, MSG,
};

const ROW_H: f32 = 52.0;
const TOPBAR_H: f32 = 48.0;
const PLAYER_H: f32 = 84.0;
const HEAD_H: f32 = 30.0;
const SYNC_H: f32 = 28.0;
const SCROLLBAR_W: f32 = 12.0;
/// The playlist menu: a longer list scrolls.
const MENU_ROWS: usize = 20;
const MENU_ROW_H: f32 = 28.0;
const MENU_W: f32 = 340.0;

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Install,
    Login,
    Library,
}

/// What the background job hands back to the UI thread.
enum Job {
    Playlists(Vec<Playlist>, bool, Option<String>),
    Tracks(i64, Vec<Track>),
    TracksFailed(String),
    TokenChanged,
    /// Does the server at this address open without a login?
    ServerOpen(String, Result<bool>),
    UpdateCheck(Option<update::Release>),
    UpdateError(String),
    UpdateDownloaded,
    UpdateFailed(String),
    CacheDone(Track, Result<u64>),
    /// The audio file is on disk now; the UI starts playback on its own thread.
    TrackReady(PathBuf, f64),
    /// The files are in place; holds the installed exe.
    Installed(Result<PathBuf>),
    Cover(String, Kind, Option<CoverImage>),
    /// The sync started, moved on or ended.
    Sync(Result<SyncJob>),
    ServerVersion(ServerVersion),
}

/// The playlist sync and its banner.
struct Sync {
    running: bool,
    hidden: bool,
    text: String,
    progress: f32,
    /// When the banner goes away by itself.
    until: Option<std::time::Instant>,
}

/// The open playlist menu.
struct PlaylistMenu {
    /// The highlighted row, moved by the pointer and the arrow keys.
    at: usize,
    scroll: f32,
}

pub struct App {
    hwnd: HWND,
    paint: Paint,
    config: Config,
    api: Arc<Api>,
    audio: AudioEngine,
    screen: Screen,

    // install screen
    install_dir: String,
    install_cursor: widgets::TextCursor,
    /// Mouse drag inside the focused text field selects text.
    text_select_drag: bool,
    /// Time of the last press in the field, to detect a double-click word.
    last_field_click: Option<std::time::Instant>,
    install_path_check: validate::PathCheck,
    desktop_shortcut: bool,
    installing: bool,
    install_error: Option<String>,

    /// The control under the pointer and the one currently held down (if any);
    /// these drive hover/pressed states everywhere so every control behaves the
    /// same way.
    hover_control: Option<&'static str>,
    pressed_control: Option<&'static str>,
    /// Since when the pointer rests on `hover_control` (delays the tooltip).
    hover_since: std::time::Instant,
    /// The control that takes the keyboard. The ring is drawn only after
    /// keyboard use, a mouse click moves the focus without it.
    focus: Option<&'static str>,
    focus_visible: bool,
    caret_blink: Option<std::time::Instant>,
    /// The Browse button was pressed: the folder picker runs from the
    /// message loop, not from inside the window procedure (a modal shell
    /// dialog shown from a WndProc re-enters the window code on the stack).
    pending_browse: bool,

    // login screen
    domain_input: String,
    domain_cursor: widgets::TextCursor,
    login_pending: bool,
    /// The first request to the server is on its way.
    connecting: bool,
    logged_in_email: Option<String>,
    login_error: Option<String>,

    // library
    playlists: Vec<Playlist>,
    playlist_id: i64,
    tracks: Vec<Track>,
    sorted: Vec<usize>,
    /// Row the keyboard acts on.
    selected: Option<i64>,
    hover: Option<i64>,
    pressed_row: Option<i64>,
    scroll: f32,
    loaded: bool,
    loading: bool,
    error: Option<String>,

    // player
    playing: bool,
    current_track: Option<i64>,
    volume_drag: bool,
    /// Position (0..1) under the held seek thumb, applied on release.
    seek_drag: Option<f32>,
    cache_busy: Option<i64>,
    sync: Option<Sync>,
    /// The cover of the current track is shown over the list.
    preview_open: bool,
    /// Where the held scroll bar thumb was grabbed, from its top.
    scroll_drag: Option<f32>,

    // ui bits
    settings_open: bool,
    playlist_menu: Option<PlaylistMenu>,
    update_available: Option<update::Release>,
    update_state: UpdateState,
    /// The last update check got an answer.
    update_checked: bool,
    toasts: Vec<(String, std::time::Instant)>,
    version: (String, String),
    server_version: Option<ServerVersion>,
    covers: Covers,
    mouse: (f32, f32),
    layout: Layout,
    scale: f32,
    last_reload: std::time::Instant,
    last_update_check: std::time::Instant,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum UpdateState {
    #[default]
    Idle,
    Checking,
    Downloading,
}

/// The enabled controls of the current frame. A disabled control is not here,
/// so it takes no pointer, focus or key.
#[derive(Clone, Default)]
struct Controls(Vec<(&'static str, Rect)>);

impl Controls {
    fn insert(&mut self, id: &'static str, rect: Rect) {
        self.0.push((id, rect));
    }
    fn clear(&mut self) {
        self.0.clear();
    }
    fn get(&self, id: &str) -> Option<Rect> {
        self.0.iter().find(|(key, _)| *key == id).map(|(_, r)| *r)
    }
    /// The topmost control at a point.
    fn at(&self, x: f32, y: f32) -> Option<&'static str> {
        let hit = self.0.iter().rev().find(|(_, r)| r.contains(x, y));
        hit.map(|(id, _)| *id)
    }
    /// The control after (or before) *id* in the Tab order, wrapping around.
    fn next(&self, id: Option<&'static str>, back: bool) -> Option<&'static str> {
        let len = self.0.len();
        if len == 0 {
            return None;
        }
        let at = self.0.iter().position(|(key, _)| Some(*key) == id);
        let index = match (at, back) {
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        // The arrow keys scroll the list, so its bar takes no focus.
        match self.0[index].0 {
            "scrollbar" if len > 1 => self.next(Some("scrollbar"), back),
            id => Some(id),
        }
    }
}

/// Column headers of the track list.
const HEADERS: [&str; 7] = [
    "Название",
    "Альбом",
    "Год",
    "Формат",
    "Битрейт",
    "Частота",
    "Время",
];

/// Font size of the text fields.
const FIELD_FONT: f32 = 13.0;

fn is_field(id: &str) -> bool {
    matches!(id, "install_dir" | "domain_field")
}

/// Text links to GitHub.
fn is_link(id: &str) -> bool {
    matches!(
        id,
        "version" | "app_version" | "app_commit" | "server_version" | "server_commit"
    )
}

#[derive(Clone)]
struct Layout {
    topbar: Rect,
    list: Rect,
    head: Rect,
    player: Rect,
    seek: Rect,
    volume: Rect,
    /// Enabled controls in drawing order, which is also the Tab order.
    buttons: Controls,
    /// Text area of the text field on the screen.
    field_text: Rect,
    rows: Vec<(i64, Rect)>,
    settings: Rect,
    playlist_menu: Rect,
    /// Picture and text of the cover view.
    preview: Rect,
}

impl Layout {
    fn empty() -> Rect {
        Rect::new(0.0, 0.0, 0.0, 0.0)
    }
    fn new() -> Layout {
        Layout {
            topbar: Layout::empty(),
            list: Layout::empty(),
            head: Layout::empty(),
            player: Layout::empty(),
            seek: Layout::empty(),
            volume: Layout::empty(),
            buttons: Controls::default(),
            field_text: Layout::empty(),
            rows: Vec::new(),
            settings: Layout::empty(),
            playlist_menu: Layout::empty(),
            preview: Layout::empty(),
        }
    }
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

fn lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xffff) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as f32;
    (x, y)
}

/// Commands of the text field's context menu.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FieldCommand {
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

/// Which commands of the field menu apply right now; the rest are greyed out.
#[derive(Clone, Copy)]
struct FieldMenuState {
    selection: bool,
    paste: bool,
    select_all: bool,
}

/// One line of a popup menu.
struct MenuItem {
    label: String,
    enabled: bool,
    checked: bool,
}

/// Show the system popup menu at screen (*x*, *y*) and return the index of the
/// picked item. None in *items* is a separator.
fn popup_menu(hwnd: HWND, x: i32, y: i32, items: &[Option<MenuItem>]) -> Option<usize> {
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

/// The menu of a text field, with the items and order of the Windows edit control.
fn show_field_menu(hwnd: HWND, x: i32, y: i32, enabled: FieldMenuState) -> Option<FieldCommand> {
    let commands = [
        Some((FieldCommand::Cut, "Вырезать\tCtrl+X", enabled.selection)),
        Some((FieldCommand::Copy, "Копировать\tCtrl+C", enabled.selection)),
        Some((FieldCommand::Paste, "Вставить\tCtrl+V", enabled.paste)),
        Some((FieldCommand::Delete, "Удалить\tDel", enabled.selection)),
        None,
        Some((
            FieldCommand::SelectAll,
            "Выделить все\tCtrl+A",
            enabled.select_all,
        )),
    ];
    let items = commands.map(|command| {
        command.map(|(_, label, enabled)| MenuItem {
            label: label.to_string(),
            enabled,
            checked: false,
        })
    });
    let index = popup_menu(hwnd, x, y, &items)?;
    commands[index].map(|command| command.0)
}

/// Values and labels of the theme setting.
const THEMES: [(&str, &str); 3] = [
    ("system", "Системная"),
    ("light", "Светлая"),
    ("dark", "Тёмная"),
];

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

/// Actions that cannot run while the `App` is borrowed (they open modal
/// system dialogs with their own message loop).
#[derive(Clone, Copy, PartialEq)]
enum DeferredAction {
    BrowseFolder,
    ThemeMenu,
}

/// The default install folder as text for the field.
fn default_install_dir_text() -> String {
    paths::default_install_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Raw pointer to the single live `App` and the `Rc` that keeps it alive.
type AppPointer = *const App;
type AppKeep = Rc<RefCell<App>>;

thread_local! {
    static APP: std::cell::RefCell<Option<AppPointer>> = const { std::cell::RefCell::new(None) };
    static APP_KEEP: std::cell::RefCell<Option<AppKeep>> = const { std::cell::RefCell::new(None) };
}

impl App {
    /// After install or a successful login: ask the server what it has.
    fn after_install_or_login(&mut self) {
        self.login_pending = false;
        self.login_error = None;
        if self.config.domain.trim().is_empty() {
            self.show_login();
            return;
        }
        self.screen = Screen::Library;
        self.focus = None;
        if let Some(token) = self.config.plain_token() {
            if let Some(claims) = auth::decode_claims(&token) {
                if auth::is_expired(&claims, chrono::Utc::now().timestamp()) {
                    self.show_login();
                    self.login_error = Some("Сессия истекла. Войдите снова.".to_string());
                    return;
                }
                self.logged_in_email = claims.email;
            }
        }
        self.api.apply(&self.config);
        self.start_reload();
        self.server_version = None;
        self.fetch_server_version();
    }

    /// Open the login screen with the caret in the domain field.
    fn show_login(&mut self) {
        self.screen = Screen::Login;
        self.settings_open = false;
        self.playlist_menu = None;
        self.login_pending = false;
        self.login_error = None;
        self.domain_input = self.config.domain.clone();
        self.domain_cursor.move_end(&self.domain_input, false);
        self.focus = Some("domain_field");
        self.caret_blink = Some(std::time::Instant::now());
    }

    fn start_reload(&mut self) {
        if self.loading {
            return;
        }
        self.loading = true;
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = api
                .playlists()
                .map(|r| Job::Playlists(r.playlists, r.sync_available, None))
                .unwrap_or_else(|e| Job::Playlists(Vec::new(), false, Some(e.to_string())));
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    /// The container can have another version than this program.
    fn fetch_server_version(&self) {
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            if let Ok(version) = api.server_version() {
                send_job(hwnd, Job::ServerVersion(version));
                win::wake(hwnd, win::WM_SMP_DATA);
            }
        });
    }

    fn current_playlist(&self) -> Option<&Playlist> {
        self.playlists.iter().find(|pl| pl.id == self.playlist_id)
    }

    fn syncing(&self) -> bool {
        self.sync.as_ref().is_some_and(|sync| sync.running)
    }

    /// Ask the server to load the new tracks of the playlist, then follow it.
    fn start_sync(&mut self) {
        let id = self.playlist_id;
        self.sync = Some(Sync {
            running: true,
            hidden: false,
            text: "Синхронизация…".to_string(),
            progress: 0.0,
            until: None,
        });
        crate::log::write(&format!("sync: started for playlist {id}"));
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut job = api.start_sync(id);
            loop {
                let running = job.as_ref().is_ok_and(|job| job.state == "running");
                send_job(hwnd, Job::Sync(job));
                win::wake(hwnd, win::WM_SMP_DATA);
                if !running {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(900));
                job = api.sync_status(id);
            }
        });
    }

    fn sync_progress(&mut self, job: Result<SyncJob>) {
        let job = job.unwrap_or_else(|err| SyncJob {
            state: "error".to_string(),
            error: Some(err.to_string()),
            ..Default::default()
        });
        let Some(sync) = self.sync.as_mut() else {
            return;
        };
        if job.total > 0 {
            sync.progress = job.completed as f32 / job.total as f32;
        }
        if job.state == "running" {
            let names = [job.current_artist.as_str(), job.current_title.as_str()];
            let names = names.map(str::trim).into_iter().filter(|n| !n.is_empty());
            let current = names.collect::<Vec<_>>().join(" — ");
            if !current.is_empty() {
                sync.text = format!("{} из {} · {current}", job.completed, job.total);
            }
            return;
        }
        sync.running = false;
        if job.state == "error" {
            let error = job.error.unwrap_or_default();
            crate::log::write(&format!("sync: failed: {error}"));
            if error.contains("UNAUTHORIZED") {
                self.sync = None;
                self.require_login();
                return;
            }
            sync.hidden = false;
            sync.text = format!("Ошибка синхронизации: {error}");
            return;
        }
        crate::log::write(&format!("sync: finished, {} tracks added", job.added));
        sync.hidden = false;
        sync.progress = 1.0;
        sync.text = if job.limit_reached {
            format!(
                "Добавлено {}. Достигнут MAX_DOWNLOADS: нажмите «Синхронизировать» ещё раз",
                job.added
            )
        } else {
            format!("Готово: добавлено {}", job.added)
        };
        sync.until = Some(std::time::Instant::now() + std::time::Duration::from_secs(8));
        self.start_reload();
    }

    /// Address behind a text link.
    fn link_url(&self, id: &str) -> Option<String> {
        let server = self.server_version.as_ref();
        let url = match id {
            "version" | "app_version" => update::release_url(),
            "app_commit" if update::commit() != "dev" => update::commit_url(),
            "server_version" => server?.tag_url.clone(),
            "server_commit" => server?.commit_url.clone(),
            _ => return None,
        };
        // The server sends two of them, and the shell also starts programs.
        url.starts_with("https://").then_some(url)
    }
    fn start_update_check(&mut self) {
        if self.update_state != UpdateState::Idle {
            return;
        }
        self.update_state = UpdateState::Checking;
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match update::latest_release() {
                Ok(release) => Job::UpdateCheck(Some(release)),
                Err(err) => Job::UpdateError(err.to_string()),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    fn on_timer(&mut self) {
        self.drain_jobs();
        self.poll_auth_callback();
        let finished = &self.audio.shared.finished;
        if self.playing && finished.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.track_finished();
        }
        // Keep drawing alive while the player bar updates.
        self.invalidate();
    }

    fn drain_jobs(&mut self) {
        let mut jobs = Vec::new();
        if let Ok(receiver) = JOB_QUEUE.1.lock() {
            while let Ok(job) = receiver.try_recv() {
                jobs.push(job);
            }
        }
        let mut need_reload = false;
        for job in jobs {
            match job {
                Job::Playlists(list, _sync, err) => {
                    self.loading = false;
                    if err.as_deref().is_some_and(|m| m.contains("UNAUTHORIZED")) {
                        self.require_login();
                        continue;
                    }
                    if let Some(err) = &err {
                        crate::log::write(&format!("library: playlists failed: {err}"));
                    }
                    self.error = err;
                    self.playlists = list;
                    self.covers.retry_failed();
                    if !self.playlists.is_empty() {
                        let exists = self.playlists.iter().any(|p| p.id == self.playlist_id);
                        if !exists {
                            let fallback = self
                                .playlists
                                .iter()
                                .find(|p| p.syncable)
                                .or_else(|| self.playlists.first())
                                .map(|p| p.id)
                                .unwrap_or(0);
                            self.playlist_id = fallback;
                        }
                        need_reload = true;
                    } else {
                        self.loaded = true;
                        self.tracks.clear();
                        self.sorted.clear();
                    }
                }
                Job::Tracks(id, tracks) => {
                    self.loading = false;
                    self.loaded = true;
                    self.error = None;
                    crate::log::write(&format!(
                        "library: playlist {id} has {} tracks",
                        tracks.len()
                    ));
                    if id == self.playlist_id {
                        self.tracks = tracks;
                        self.rebuild_sorted();
                        self.restore_position();
                    }
                }
                Job::TracksFailed(message) => {
                    self.loading = false;
                    crate::log::write(&format!("library: tracks failed: {message}"));
                    if message.contains("UNAUTHORIZED") {
                        self.require_login();
                    } else {
                        self.error = Some(message);
                    }
                }
                Job::Cover(url, kind, image) => {
                    if self.covers.finish(url, kind, image) {
                        self.paint.drop_bitmaps();
                    }
                }
                Job::Sync(job) => self.sync_progress(job),
                Job::ServerVersion(version) => self.server_version = Some(version),
                Job::ServerOpen(domain, open) => self.server_answered(&domain, open),
                Job::TokenChanged => {
                    crate::log::write("login: done");
                    self.config = Config::load_default();
                    self.api.apply(&self.config);
                    self.after_install_or_login();
                }
                Job::UpdateCheck(release) => {
                    self.update_state = UpdateState::Idle;
                    self.update_checked = true;
                    self.last_update_check = std::time::Instant::now();
                    match release {
                        Some(release) if is_newer(&release.version, update::current_version()) => {
                            crate::log::write(&format!("update: {} is available", release.tag));
                            self.update_available = Some(release);
                        }
                        _ => self.update_available = None,
                    }
                }
                Job::UpdateError(message) => {
                    self.update_state = UpdateState::Idle;
                    self.update_checked = false;
                    // Else the timer repeats the failed check every second.
                    self.last_update_check = std::time::Instant::now();
                    crate::log::write(&format!("update: check failed: {message}"));
                    self.toast(format!("Не удалось проверить обновления: {message}"));
                }
                Job::UpdateDownloaded => {
                    self.update_state = UpdateState::Idle;
                    self.restart_into_update();
                }
                Job::UpdateFailed(message) => {
                    self.update_state = UpdateState::Idle;
                    crate::log::write(&format!("update: download failed: {message}"));
                    self.toast(format!("Не удалось скачать обновление: {message}"));
                }
                Job::CacheDone(track, result) => {
                    self.cache_busy = None;
                    if let Err(err) = result {
                        crate::log::write(&format!("track {}: download failed: {err}", track.id));
                        self.toast(format!("Не удалось сохранить трек: {err}"));
                    }
                }
                Job::Installed(Ok(exe)) => {
                    // The installed copy waits until this process is gone.
                    let _ = std::process::Command::new(&exe).spawn();
                    self.on_close();
                    unsafe { PostQuitMessage(0) };
                }
                Job::Installed(Err(err)) => {
                    self.installing = false;
                    self.install_error = Some(err.to_string());
                }
                Job::TrackReady(path, start_s) => {
                    // Another track may be chosen, or pause pressed, meanwhile.
                    let wanted = self.current().map(|track| self.cache_path_for(&track));
                    if self.playing && wanted.as_ref() == Some(&path) {
                        self.audio.play(path, start_s);
                    }
                }
            }
        }
        if need_reload {
            self.load_tracks();
        }
    }

    fn require_login(&mut self) {
        crate::log::write("login: the session ended");
        self.config.clear_token();
        let _ = self.config.save();
        self.api.apply(&self.config);
        self.logged_in_email = None;
        self.show_login();
        self.login_error = Some("Сессия истекла. Войдите снова.".to_string());
    }

    fn load_tracks(&mut self) {
        if self.playlist_id == 0 || self.loading {
            return;
        }
        self.loading = true;
        self.loaded = false;
        let api = self.api.clone();
        let id = self.playlist_id;
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match api.tracks(id) {
                Ok(response) => Job::Tracks(id, response.tracks),
                Err(err) => Job::TracksFailed(err.to_string()),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    fn rebuild_sorted(&mut self) {
        let asc = self.config.sort_dir != "desc";
        self.sorted = track_order(&self.tracks, &self.config.sort, asc);
    }

    /// Restore the current track/position remembered for this playlist.
    fn restore_position(&mut self) {
        if let Some(saved) = self.config.playback(self.playlist_id).cloned() {
            if self.tracks.iter().any(|t| t.id == saved.track_id) {
                self.current_track = Some(saved.track_id);
            }
        }
    }

    fn poll_auth_callback(&mut self) {
        if self.last_reload.elapsed().as_secs() < 1 {
            return;
        }
        self.last_reload = std::time::Instant::now();
        if self.config.reload_token() {
            self.api.apply(&self.config);
            if self.screen == Screen::Login && !self.config.domain.trim().is_empty() {
                self.after_install_or_login();
            }
        }
        // Hourly update check, plus a pending poll soon after start.
        if self.update_available.is_none()
            && self.update_state == UpdateState::Idle
            && self.last_update_check.elapsed().as_secs() >= 3600
        {
            self.start_update_check();
        }
    }

    fn invalidate(&mut self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
        }
    }

    fn toast(&mut self, text: String) {
        self.toasts.push((text, std::time::Instant::now()));
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn on_close(&mut self) {
        crate::log::write("exit");
        // Remember where the user stopped before the window goes away.
        self.persist_playback();
        let _ = self.config.save();
        if self.playing {
            self.audio.stop();
        }
    }

    fn persist_playback(&mut self) {
        if let Some(track_id) = self.current_track {
            let position = self.position();
            self.config
                .remember_playback(self.playlist_id, track_id, position);
        }
    }

    // ---------------- input ----------------

    /// The focused text field with its caret.
    fn focused_field(&mut self) -> Option<(&mut String, &mut widgets::TextCursor, &Paint)> {
        match (self.screen, self.focus) {
            (Screen::Install, Some("install_dir")) => {
                Some((&mut self.install_dir, &mut self.install_cursor, &self.paint))
            }
            (Screen::Login, Some("domain_field")) => {
                Some((&mut self.domain_input, &mut self.domain_cursor, &self.paint))
            }
            _ => None,
        }
    }

    /// The text of the focused field changed: refresh what depends on it.
    fn field_changed(&mut self) {
        if self.screen == Screen::Install {
            self.install_error = None;
            self.revalidate_install_path();
        } else {
            self.login_error = None;
        }
    }

    /// Restart the blink with the caret visible.
    fn show_caret(&mut self) {
        self.caret_blink = Some(std::time::Instant::now());
        self.invalidate();
    }

    fn slider_ratio(rect: Rect, x: f32) -> f32 {
        ((x - rect.l) / rect.w().max(1.0)).clamp(0.0, 1.0)
    }

    fn row_at(&self, x: f32, y: f32) -> Option<i64> {
        let hit = self.layout.rows.iter().find(|(_, r)| r.contains(x, y));
        hit.map(|(id, _)| *id)
    }

    fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.mouse = (x / self.scale, y / self.scale);
        let (mx, my) = self.mouse;
        if self.seek_drag.is_some() {
            self.seek_drag = Some(Self::slider_ratio(self.layout.seek, mx));
        }
        if self.volume_drag {
            self.set_volume(Self::slider_ratio(self.layout.volume, mx));
        }
        if let Some(grab) = self.scroll_drag {
            self.drag_scrollbar(my - grab);
        }
        // Dragging inside a text field extends the selection.
        if self.text_select_drag {
            let left = self.layout.field_text.l;
            if let Some((text, cursor, paint)) = self.focused_field() {
                let rel_x = mx - left + cursor.scroll_x;
                cursor.drag_to(paint, text, FIELD_FONT, DWRITE_FONT_WEIGHT_NORMAL, rel_x);
            }
            self.show_caret();
        }
        self.point_playlist_menu();
        let over = self.layout.buttons.at(mx, my);
        if over != self.hover_control {
            self.hover_since = std::time::Instant::now();
        }
        self.hover_control = over;
        self.hover = if over == Some("tracks") {
            self.row_at(mx, my)
        } else {
            None
        };
        self.invalidate();
    }

    fn on_mouse_leave(&mut self) {
        self.hover_control = None;
        self.hover = None;
        self.invalidate();
    }

    /// Forget a press that will get no release (the capture went elsewhere).
    fn cancel_press(&mut self) {
        self.pressed_control = None;
        self.pressed_row = None;
        self.seek_drag = None;
        self.volume_drag = false;
        self.scroll_drag = None;
        self.text_select_drag = false;
        self.invalidate();
    }

    /// Mouse button pressed: focus the control and draw it pressed. Buttons act
    /// on release, sliders and text fields follow the pointer from here.
    fn on_mouse_down(&mut self, x: f32, y: f32) {
        self.mouse = (x / self.scale, y / self.scale);
        let (mx, my) = self.mouse;
        let hit = self.layout.buttons.at(mx, my);
        if self.settings_open && !self.layout.settings.contains(mx, my) {
            self.close_settings();
            self.focus_visible = false;
            return;
        }
        if self.playlist_menu.is_some() {
            if !self.layout.playlist_menu.contains(mx, my) {
                self.playlist_menu = None;
                self.invalidate();
                return;
            }
            self.point_playlist_menu();
        }
        self.pressed_control = hit;
        // The focus stays on the button that opened the menu.
        if self.playlist_menu.is_none() {
            self.focus = hit;
        }
        self.focus_visible = false;
        match hit {
            Some("seek") => self.seek_drag = Some(Self::slider_ratio(self.layout.seek, mx)),
            Some("volume") => {
                self.volume_drag = true;
                self.set_volume(Self::slider_ratio(self.layout.volume, mx));
            }
            Some("scrollbar") => {
                if let Some(thumb) = self.scroll_thumb(self.playlist_menu.is_some()) {
                    // A press beside the thumb brings its middle to the pointer.
                    let grab = if thumb.contains(mx, my) {
                        my - thumb.t
                    } else {
                        thumb.h() / 2.0
                    };
                    self.scroll_drag = Some(grab);
                    self.drag_scrollbar(my - grab);
                }
            }
            Some("tracks") => {
                self.pressed_row = self.row_at(mx, my);
                self.selected = self.pressed_row.or(self.selected);
            }
            Some(id) if is_field(id) => self.press_field(mx),
            _ => {}
        }
        self.invalidate();
    }

    /// Put the caret at the clicked character. A second press within the
    /// double-click time selects the word, a press with Shift extends.
    fn press_field(&mut self, mx: f32) {
        let double = self
            .last_field_click
            .is_some_and(|at| at.elapsed().as_millis() <= 400);
        self.last_field_click = Some(std::time::Instant::now());
        self.text_select_drag = !double;
        let left = self.layout.field_text.l;
        if let Some((text, cursor, paint)) = self.focused_field() {
            let rel_x = mx - left + cursor.scroll_x;
            let weight = DWRITE_FONT_WEIGHT_NORMAL;
            if double {
                let index = cursor.index_from_x(paint, text, FIELD_FONT, weight, rel_x);
                cursor.select_word_at(text, index);
            } else if key_down(0x10) {
                cursor.drag_to(paint, text, FIELD_FONT, weight, rel_x);
            } else {
                cursor.set_from_click(paint, text, FIELD_FONT, weight, rel_x);
                cursor.begin_selection();
            }
        }
        self.show_caret();
    }

    /// Take the pending Browse request (cleared when read).
    fn take_pending_browse(&mut self) -> Option<(HWND, String)> {
        if !self.pending_browse {
            return None;
        }
        self.pending_browse = false;
        Some((self.hwnd, self.install_dir.clone()))
    }

    /// Where to open the text field menu for a WM_CONTEXTMENU, in screen pixels,
    /// and which commands apply. None when the request is not for a field.
    fn field_menu_at(&mut self, lparam: LPARAM) -> Option<(i32, i32, FieldMenuState)> {
        use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
        let origin = win::client_to_screen(self.hwnd, 0, 0);
        let (x, y) = if lparam.0 == -1 {
            // From the keyboard: open under the field that has the focus.
            self.focus
                .filter(|id| is_field(id))
                .map(|id| self.menu_origin(id))?
        } else {
            let (x, y) = lparam_xy(lparam);
            let id = self.layout.buttons.at(
                (x - origin.0 as f32) / self.scale,
                (y - origin.1 as f32) / self.scale,
            );
            self.focus = Some(id.filter(|id| is_field(id))?);
            (x as i32, y as i32)
        };
        self.show_caret();
        let (text, cursor, _) = self.focused_field()?;
        let selection = cursor.selection(text);
        let len = text.chars().count();
        let unicode = windows::Win32::System::Ole::CF_UNICODETEXT.0 as u32;
        let state = FieldMenuState {
            selection: selection.is_some(),
            paste: unsafe { IsClipboardFormatAvailable(unicode) }.is_ok(),
            select_all: len > 0 && selection != Some((0, len)),
        };
        Some((x, y, state))
    }

    /// Apply a command of the text field menu or its shortcut.
    fn apply_field_command(&mut self, command: FieldCommand) {
        let Some((text, cursor, _)) = self.focused_field() else {
            return;
        };
        let selection = cursor.selection(text);
        let changed = match command {
            FieldCommand::Cut => {
                copy_selection(text, selection);
                cursor.delete_selection(text)
            }
            FieldCommand::Copy => {
                copy_selection(text, selection);
                false
            }
            FieldCommand::Paste => match read_clipboard_text() {
                Some(input) => {
                    cursor.insert_str(text, input.trim());
                    true
                }
                None => false,
            },
            FieldCommand::Delete => cursor.delete_selection(text),
            FieldCommand::SelectAll => {
                cursor.select_all(text);
                false
            }
        };
        if changed {
            self.field_changed();
        }
        self.show_caret();
    }

    /// Screen point under the left edge of a control, where its menu opens.
    fn menu_origin(&self, id: &str) -> (i32, i32) {
        let rect = self.layout.buttons.get(id).unwrap_or_default();
        win::client_to_screen(
            self.hwnd,
            (rect.l * self.scale) as i32,
            ((rect.b + 2.0) * self.scale) as i32,
        )
    }

    /// Mouse button released: fire the control's action at release time, the
    /// way native buttons do, so a press can be cancelled by dragging off.
    /// Returns an action that must run after the App borrow is released (a menu
    /// or a dialog pumps messages, and a borrowed App would panic when the
    /// window repaints meanwhile).
    fn on_mouse_up(&mut self, x: f32, y: f32) -> Option<DeferredAction> {
        self.mouse = (x / self.scale, y / self.scale);
        let (mx, my) = self.mouse;
        let pressed = self.pressed_control.take();
        let row = self.pressed_row.take();
        if let Some(ratio) = self.seek_drag.take() {
            self.seek_to(ratio as f64 * self.duration());
        }
        if self.volume_drag {
            let _ = self.config.save();
        }
        self.cancel_press();
        let id = pressed.filter(|id| self.layout.buttons.at(mx, my) == Some(*id))?;
        if id == "tracks" && (row.is_none() || row != self.row_at(mx, my)) {
            return None;
        }
        // Only a click beside the cover closes it.
        if id == "preview" && self.layout.preview.contains(mx, my) {
            return None;
        }
        self.activate_control(id)
    }

    /// Fire the action of an enabled control (a click, Enter or Space).
    fn activate_control(&mut self, id: &'static str) -> Option<DeferredAction> {
        self.invalidate();
        match id {
            // Install and login screens.
            "dialog_ok" => self.do_install(),
            "browse" => return Some(DeferredAction::BrowseFolder),
            "desktop_toggle" => self.desktop_shortcut = !self.desktop_shortcut,
            "login_submit" => self.do_login(),
            // Top bar.
            "playlist" => self.open_playlist_menu(),
            "playlist_menu" => self.pick_playlist(),
            "refresh" => self.start_reload(),
            "sync" => self.start_sync(),
            "sync_hide" => {
                if let Some(sync) = &mut self.sync {
                    sync.hidden = true;
                }
            }
            "sort_number" | "sort_title" | "sort_artist" => {
                self.config.sort = rect_str(id).to_string();
                let _ = self.config.save();
                self.rebuild_sorted();
            }
            "sort_dir" => {
                let next = if self.config.sort_dir == "asc" {
                    "desc"
                } else {
                    "asc"
                };
                self.config.sort_dir = next.to_string();
                let _ = self.config.save();
                self.rebuild_sorted();
            }
            "update" => self.click_update(),
            "update_check" => self.start_update_check(),
            "theme" => self.set_theme(theme::cycle(&self.config.theme)),
            "settings" => {
                self.settings_open = true;
                self.focus = Some("settings_close");
                self.fetch_server_version();
            }
            // Settings panel.
            "settings_close" => self.close_settings(),
            "theme_menu" => return Some(DeferredAction::ThemeMenu),
            "clear_cache" => {
                if let Ok(dir) = paths::cache_dir() {
                    let _ = crate::api::clear_cache(&dir);
                }
                if let Ok(dir) = paths::covers_dir() {
                    let _ = crate::api::clear_cache(&dir);
                }
                self.toast("Кэш очищен".to_string());
            }
            "logs_toggle" => {
                self.config.logs = !self.config.logs;
                let _ = self.config.save();
                crate::log::set_enabled(self.config.logs);
            }
            "logs_open" => {
                if let Ok(dir) = paths::logs_dir() {
                    let _ = std::fs::create_dir_all(&dir);
                    std::thread::spawn(move || win::shell_open(&dir.to_string_lossy()));
                }
            }
            // Another server can need another login.
            "domain_edit" => self.show_login(),
            "logout" => self.logout(),
            // Track list and player bar.
            "tracks" => {
                if let Some(id) = self.selected {
                    if self.current_track == Some(id) && self.playing {
                        self.preview_open = true;
                    } else if self.current_track == Some(id) {
                        self.toggle_play();
                    } else {
                        self.play_track(id, 0.0);
                    }
                }
            }
            "preview" => self.preview_open = false,
            "prev" => self.next_track(-1),
            "play" => self.toggle_play(),
            "next" => self.next_track(1),
            "repeat" => {
                let next = match self.config.repeat.as_str() {
                    "off" => "all",
                    "all" => "one",
                    _ => "off",
                };
                self.config.repeat = next.to_string();
                let _ = self.config.save();
            }
            "shuffle" => {
                self.config.shuffle = !self.config.shuffle;
                let _ = self.config.save();
            }
            "mute" => {
                self.config.muted = !self.is_muted();
                if !self.config.muted && self.config.volume <= 0.001 {
                    self.config.volume = 1.0;
                }
                self.audio.set_volume(if self.config.muted {
                    0.0
                } else {
                    self.config.volume
                });
                let _ = self.config.save();
            }
            _ => {
                if let Some(url) = self.link_url(id) {
                    std::thread::spawn(move || win::shell_open(&url));
                }
            }
        }
        None
    }

    fn close_settings(&mut self) {
        self.settings_open = false;
        self.focus = Some("settings");
        self.invalidate();
    }

    fn is_muted(&self) -> bool {
        self.config.muted || self.config.volume <= 0.001
    }

    /// Length of the current track in seconds.
    fn duration(&self) -> f64 {
        self.current().map_or(0.0, |track| {
            track
                .duration_s
                .unwrap_or_else(|| self.audio.shared.duration_s())
        })
    }

    /// Has the audio worker got the current track? Not after a restart: the
    /// track is remembered, but nothing is loaded yet.
    fn audio_loaded(&self) -> bool {
        let started = &self.audio.shared.started;
        started.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Play position in seconds, or the remembered one before the first play.
    fn position(&self) -> f64 {
        if self.audio_loaded() {
            return self.audio.shared.position_s();
        }
        let saved = self.config.playback(self.playlist_id);
        saved
            .filter(|saved| Some(saved.track_id) == self.current_track)
            .map_or(0.0, |saved| saved.position_s)
    }

    fn seek_to(&mut self, at: f64) {
        let Some(track) = self.current() else { return };
        let at = at.clamp(0.0, self.duration());
        if self.audio_loaded() {
            self.audio.seek(self.cache_path_for(&track), at);
        } else {
            self.play_track(track.id, at);
        }
    }

    /// The track played to its end: go on as repeat and shuffle say.
    fn track_finished(&mut self) {
        let last = self.sorted.last().map(|&i| self.tracks[i].id);
        match self.current_track {
            Some(id) if self.config.repeat == "one" => self.play_track(id, 0.0),
            Some(id) if self.config.repeat == "off" && !self.config.shuffle && last == Some(id) => {
                self.playing = false;
                self.audio.stop();
                self.config.remember_playback(self.playlist_id, id, 0.0);
            }
            _ => self.next_track(1),
        }
    }

    fn set_volume(&mut self, ratio: f32) {
        let volume = ratio.clamp(0.0, 1.0);
        self.config.volume = volume;
        self.config.muted = volume <= 0.001;
        self.audio.set_volume(volume);
    }

    fn current(&self) -> Option<Track> {
        self.current_track
            .and_then(|id| self.tracks.iter().find(|t| t.id == id).cloned())
    }

    fn cache_path_for(&self, track: &Track) -> PathBuf {
        crate::api::cache_path(track).unwrap_or_else(|_| PathBuf::from("."))
    }

    fn play_track(&mut self, track_id: i64, start_s: f64) {
        let Some(track) = self.tracks.iter().find(|t| t.id == track_id).cloned() else {
            return;
        };
        self.current_track = Some(track_id);
        self.selected = Some(track_id);
        self.playing = true;
        crate::log::write(&format!("track {track_id}: play ({})", track.format));
        let cached = self.cache_path_for(&track);
        if cached.is_file() {
            self.audio.play(cached, start_s);
            self.config
                .remember_playback(self.playlist_id, track_id, start_s);
            let _ = self.config.save();
            return;
        }
        // Not cached yet: download into the cache, then the worker reports
        // TrackReady and playback starts from there.
        self.audio.stop();
        self.cache_and_play(track, start_s);
    }

    fn cache_and_play(&mut self, track: Track, start_s: f64) {
        if self.cache_busy == Some(track.id) {
            return;
        }
        self.cache_busy = Some(track.id);
        self.toast("Загрузка трека…".to_string());
        let api = self.api.clone();
        let config = self.config.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let dest = crate::api::cache_path(&track).unwrap_or_else(|_| PathBuf::from("."));
            let result = api.download_audio(&config, &track, &dest);
            if result.is_ok() {
                if let Ok(dir) = paths::cache_dir() {
                    let _ = crate::api::enforce_cache_limit(&dir, config.cache_limit_mb);
                }
            }
            let ready = result.is_ok();
            send_job(hwnd, Job::CacheDone(track, result));
            if ready {
                send_job(hwnd, Job::TrackReady(dest, start_s));
            }
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    fn toggle_play(&mut self) {
        if self.playing {
            self.playing = false;
            self.audio.pause();
        } else {
            self.playing = true;
            if let Some(id) = self.current_track {
                if self.audio_loaded() {
                    self.audio.resume();
                } else {
                    self.play_track(id, self.position());
                }
            } else if let Some(&first) = self.sorted.first() {
                let id = self.tracks[first].id;
                self.play_track(id, 0.0);
            }
        }
        self.persist_playback();
    }

    fn next_track(&mut self, direction: i32) {
        if self.sorted.is_empty() {
            return;
        }
        let current_index = self
            .current_track
            .and_then(|id| self.sorted.iter().position(|&i| self.tracks[i].id == id));
        // The clock is random enough for shuffle.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let ticks = now.map_or(0, |d| d.subsec_nanos() / 100) as i32;
        let shuffle = self.config.shuffle.then_some(ticks);
        let next = next_index(current_index, self.sorted.len(), direction, shuffle);
        let id = self.tracks[self.sorted[next]].id;
        self.play_track(id, 0.0);
    }

    /// Sync the folder dialog result back into the field.
    fn browse_for_folder(&mut self, picked: windows::core::Result<Option<PathBuf>>) {
        match picked {
            Ok(Some(dir)) => {
                self.install_dir = paths::install_dir_in(dir).to_string_lossy().to_string();
                self.install_cursor.clamp_to(&self.install_dir);
                self.install_path_check = validate::validate(&self.install_dir);
                self.install_error = None;
            }
            Ok(None) => {}
            Err(err) => {
                self.install_error = Some(format!("Не удалось открыть диалог: {err}"));
            }
        }
    }

    /// Re-run the validation after the field text changed.
    fn revalidate_install_path(&mut self) {
        self.install_path_check = validate::validate(&self.install_dir);
    }

    fn do_install(&mut self) {
        // The validated path has its `%VAR%` parts expanded, the field text does not.
        let validate::PathCheck::Ok(dir) = self.install_path_check.clone() else {
            return;
        };
        self.installing = true;
        self.focus = None;
        self.install_error = None;
        let desktop = self.desktop_shortcut;
        let hwnd = self.hwnd.0 as isize;
        // Off the UI thread, so the window shows the progress at once.
        std::thread::spawn(move || {
            let result = install::install_into(&dir, update::current_version());
            if let (Ok(exe), true) = (&result, desktop) {
                let _ = install::create_desktop_shortcut(&dir, exe);
            }
            send_job(hwnd, Job::Installed(result));
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    fn do_login(&mut self) {
        let domain = config::server_address(&self.domain_input);
        if domain.is_empty() {
            self.login_error = Some("Укажите адрес сервера".to_string());
            return;
        }
        self.config.domain = domain.clone();
        // Wait for a new token; an old one may belong to another domain.
        self.config.clear_token();
        let _ = self.config.save();
        self.api.apply(&self.config);
        self.login_error = None;
        self.connecting = true;
        let api = self.api.clone();
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            send_job(hwnd, Job::ServerOpen(domain, api.is_open()));
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    /// A server in a trusted network has no login; else the browser opens it.
    fn server_answered(&mut self, domain: &str, open: Result<bool>) {
        self.connecting = false;
        if self.screen != Screen::Login || domain != self.config.domain {
            return;
        }
        match open {
            Ok(true) => self.after_install_or_login(),
            // The token must not travel without HTTPS.
            Ok(false) if self.config.base_url().starts_with("http://") => {
                self.login_error = Some("По этому адресу нет сервера Soundmini.".to_string());
            }
            Ok(false) => self.login_in_browser(),
            Err(err) => self.login_error = Some(format!("Нет связи с сервером. {err}")),
        }
    }

    fn login_in_browser(&mut self) {
        let waiting = std::mem::replace(&mut self.login_pending, true);

        // The browser returns the token through `soundmini://callback`, handled
        // by `--uri`.
        let url = auth::login_url(&self.config.base_url());
        // Off the UI thread: the shell may pump messages while the App is borrowed.
        std::thread::spawn(move || auth::open_login(&url));
        if !waiting {
            self.swing_to_login();
        }
    }

    /// The browser called the app back, but without a token.
    fn login_returned_nothing(&mut self) {
        if self.screen == Screen::Login {
            self.login_pending = false;
            self.login_error = Some(
                "Браузер не передал данные входа. Возможно, сервер Soundmini нужно обновить."
                    .to_string(),
            );
            self.invalidate();
        }
    }

    /// Wait in the background for the token to land in the config file.
    fn swing_to_login(&mut self) {
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            for _ in 0..600 {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                let config = Config::load_default();
                if config.token.is_some() {
                    send_job(hwnd, Job::TokenChanged);
                    win::wake(hwnd, win::WM_SMP_DATA);
                    return;
                }
            }
        });
    }

    fn click_update(&mut self) {
        if self.update_state != UpdateState::Idle {
            return;
        }
        let Some(release) = self.update_available.clone() else {
            return;
        };
        self.update_state = UpdateState::Downloading;
        let hwnd: isize = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let payload = match update::download_into_place(&release) {
                Ok(()) => Job::UpdateDownloaded,
                Err(err) => Job::UpdateFailed(err.to_string()),
            };
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    fn logout(&mut self) {
        crate::log::write("login: logged out");
        self.config.clear_token();
        self.config.remember_playback(
            self.playlist_id,
            self.current_track.unwrap_or(0),
            self.audio.shared.position_s(),
        );
        let _ = self.config.save();
        self.audio.stop();
        self.playing = false;
        self.current_track = None;
        self.logged_in_email = None;
        self.api.apply(&self.config);
        self.show_login();
    }

    fn run_update(&mut self) {
        // Downloaded and swapped: restart. Music stops exactly here (a pause
        // before closing), the new exe starts and restores the position.
        self.persist_playback();
        let _ = self.config.save();
        self.audio.stop();
        if update::swap_in_new_exe() {
            crate::log::write("update: installed, restarting");
            let _ = update::restart();
        } else {
            crate::log::write("update: cannot replace the exe");
            self.toast("Не удалось заменить exe".to_string());
        }
        unsafe { PostQuitMessage(0) };
    }

    fn restart_into_update(&mut self) {
        self.run_update();
    }

    fn switch_playlist(&mut self, id: i64) {
        if id == self.playlist_id {
            return;
        }
        self.persist_playback();
        let _ = self.config.save();
        self.playlist_id = id;
        self.config.last_playlist = Some(id);
        let _ = self.config.save();
        self.tracks.clear();
        self.sorted.clear();
        self.current_track = None;
        self.playing = false;
        self.audio.stop();
        self.scroll = 0.0;
        self.load_tracks();
    }

    fn open_playlist_menu(&mut self) {
        let current = self.playlists.iter().map(|pl| pl.id);
        let at = current.clone().position(|id| id == self.playlist_id);
        self.playlist_menu = Some(PlaylistMenu {
            at: at.unwrap_or(0),
            scroll: 0.0,
        });
        self.move_playlist_menu(0);
    }

    /// Highlight the row *step* rows away and keep it in view.
    fn move_playlist_menu(&mut self, step: i32) {
        let last = self.playlists.len().saturating_sub(1) as i32;
        let Some(menu) = &mut self.playlist_menu else {
            return;
        };
        menu.at = (menu.at as i32).saturating_add(step).clamp(0, last) as usize;
        let top = menu.at as f32 * MENU_ROW_H;
        let lowest = top + MENU_ROW_H - self.layout.playlist_menu.h();
        let scroll = menu.scroll.min(top).max(lowest);
        self.scroll_to(true, scroll);
    }

    /// Highlight the row of the playlist menu under the pointer.
    fn point_playlist_menu(&mut self) {
        let (rect, (x, y)) = (self.layout.playlist_menu, self.mouse);
        let Some(menu) = &mut self.playlist_menu else {
            return;
        };
        if self.scroll_drag.is_none() && rect.contains(x, y) {
            let row = ((y - rect.t + menu.scroll) / MENU_ROW_H) as usize;
            menu.at = row.min(self.playlists.len().saturating_sub(1));
        }
    }

    /// Close the playlist menu and switch to its highlighted row.
    fn pick_playlist(&mut self) {
        let menu = self.playlist_menu.take();
        let id = menu.and_then(|menu| self.playlists.get(menu.at).map(|pl| pl.id));
        if let Some(id) = id {
            self.switch_playlist(id);
        }
    }

    fn set_theme(&mut self, theme: &str) {
        self.config.theme = theme.to_string();
        let _ = self.config.save();
        self.apply_titlebar_theme();
        self.invalidate();
    }

    /// Keep the native title bar in tone with the app theme.
    fn apply_titlebar_theme(&self) {
        let (dark, caption, text) = theme::titlebar_colors(&self.config.theme);
        win::apply_titlebar_theme(self.hwnd, dark, caption, text);
    }

    fn on_wheel(&mut self, lines: f32) {
        if self.screen != Screen::Library || self.settings_open {
            return;
        }
        if let Some(menu) = &self.playlist_menu {
            self.scroll_to(true, menu.scroll - lines * MENU_ROW_H * 3.0);
            self.point_playlist_menu();
            self.invalidate();
            return;
        }
        let over_volume = matches!(self.hover_control, Some("volume" | "mute"));
        if self.preview_open && !over_volume {
            return;
        }
        if over_volume {
            self.set_volume(self.config.volume + lines * 0.05);
        } else {
            self.scroll_to(false, self.scroll - lines * (ROW_H * 0.8));
        }
        self.invalidate();
    }

    /// Visible area, content height and scroll position of the playlist menu
    /// or of the track list.
    fn scroll_view(&self, in_menu: bool) -> (Rect, f32, f32) {
        match self.playlist_menu.as_ref().filter(|_| in_menu) {
            Some(menu) => (
                self.layout.playlist_menu,
                self.playlists.len() as f32 * MENU_ROW_H,
                menu.scroll,
            ),
            None => (
                self.layout.list,
                self.sorted.len() as f32 * ROW_H,
                self.scroll,
            ),
        }
    }

    fn scroll_to(&mut self, in_menu: bool, top: f32) {
        let (view, content_h, _) = self.scroll_view(in_menu);
        let scroll = top.clamp(0.0, (content_h - view.h()).max(0.0));
        match self.playlist_menu.as_mut().filter(|_| in_menu) {
            Some(menu) => menu.scroll = scroll,
            None => self.scroll = scroll,
        }
    }

    /// The scroll bar thumb, None when every row fits.
    fn scroll_thumb(&self, in_menu: bool) -> Option<Rect> {
        let (list, content_h, scroll) = self.scroll_view(in_menu);
        thumb_rect(list, content_h, scroll)
    }

    /// Scroll so that the thumb starts at *top*.
    fn drag_scrollbar(&mut self, top: f32) {
        let in_menu = self.playlist_menu.is_some();
        let Some(thumb) = self.scroll_thumb(in_menu) else {
            return;
        };
        let (list, content_h, _) = self.scroll_view(in_menu);
        let hidden = content_h - list.h();
        let ratio = (top - list.t) / (list.h() - thumb.h()).max(1.0);
        self.scroll_to(in_menu, ratio * hidden);
    }

    /// Move the selected row by *step* rows and keep it in view.
    fn move_selection(&mut self, step: i32) {
        let Some(last) = self.sorted.len().checked_sub(1) else {
            return;
        };
        let at = self
            .sorted
            .iter()
            .position(|&i| Some(self.tracks[i].id) == self.selected);
        let index = match at {
            Some(at) => (at as i32).saturating_add(step).clamp(0, last as i32) as usize,
            None if step == i32::MAX => last,
            None => 0,
        };
        self.selected = Some(self.tracks[self.sorted[index]].id);
        let top = index as f32 * ROW_H;
        let lowest = top + ROW_H - self.layout.list.h();
        self.scroll_to(false, self.scroll.min(top).max(lowest));
    }

    fn on_char(&mut self, ch: Option<char>) {
        let Some(ch) = ch.filter(|ch| !ch.is_control()) else {
            return;
        };
        if let Some((text, cursor, _)) = self.focused_field() {
            cursor.insert_char(text, ch);
            self.field_changed();
            self.show_caret();
        }
    }

    /// Handle a key press. *repeat* is true while the key is held down.
    fn on_key(&mut self, vk: u16, repeat: bool) -> Option<DeferredAction> {
        self.invalidate();
        if self.playlist_menu.is_some() {
            self.playlist_menu_key(vk, repeat);
            return None;
        }
        if self.edit_field_key(vk) {
            return None;
        }
        let library = self.screen == Screen::Library && !self.settings_open;
        let focus = self
            .focus
            .filter(|id| self.layout.buttons.get(id).is_some() && !is_field(id));
        // In the player a clicked button does not keep Space and Enter.
        let button = focus.filter(|_| self.focus_visible || !library);
        match vk {
            // Tab.
            0x09 => {
                self.focus = self.layout.buttons.next(self.focus, key_down(0x10));
                self.focus_visible = true;
                if let Some((text, cursor, _)) = self.focused_field() {
                    cursor.select_all(text);
                    self.show_caret();
                }
            }
            // Enter: the focused button, else the main button of the screen.
            0x0D if !repeat => {
                let main = match self.screen {
                    Screen::Install => "dialog_ok",
                    Screen::Login => "login_submit",
                    Screen::Library => "tracks",
                };
                let id = button.unwrap_or(main);
                if self.layout.buttons.get(id).is_some() {
                    return self.activate_control(id);
                }
            }
            // Space.
            0x20 if !repeat => match button {
                Some(id) if id != "tracks" => return self.activate_control(id),
                _ if library => self.toggle_play(),
                _ => {}
            },
            // Escape.
            0x1B => {
                if self.settings_open {
                    self.close_settings();
                } else if self.preview_open {
                    self.preview_open = false;
                } else {
                    self.focus = None;
                }
            }
            // Left, Right on a slider.
            0x25 | 0x27 => {
                let sign = if vk == 0x25 { -1.0 } else { 1.0 };
                match focus {
                    Some("seek") => self.seek_to(self.position() + sign * 5.0),
                    Some("volume") => self.set_volume(self.config.volume + sign as f32 * 0.05),
                    _ => {}
                }
            }
            // Page Up, Page Down, End, Home, Up, Down in the track list.
            0x21..=0x24 | 0x26 | 0x28 if library && !self.preview_open => {
                let page = (self.layout.list.h() / ROW_H).max(1.0) as i32;
                self.focus = Some("tracks");
                self.focus_visible = true;
                self.move_selection(match vk {
                    0x21 => -page,
                    0x22 => page,
                    0x23 => i32::MAX,
                    0x24 => -i32::MAX,
                    0x26 => -1,
                    _ => 1,
                });
            }
            _ => {}
        }
        None
    }

    fn playlist_menu_key(&mut self, vk: u16, repeat: bool) {
        let page = (self.layout.playlist_menu.h() / MENU_ROW_H).max(1.0) as i32;
        match vk {
            // Enter, Space.
            0x0D | 0x20 if !repeat => self.pick_playlist(),
            // Tab, Escape.
            0x09 | 0x1B => self.playlist_menu = None,
            // Page Up, Page Down, End, Home, Up, Down.
            0x21 => self.move_playlist_menu(-page),
            0x22 => self.move_playlist_menu(page),
            0x23 => self.move_playlist_menu(i32::MAX),
            0x24 => self.move_playlist_menu(-i32::MAX),
            0x26 => self.move_playlist_menu(-1),
            0x28 => self.move_playlist_menu(1),
            _ => {}
        }
    }

    /// Handle an editing key of the focused text field. Returns true when the
    /// key was consumed.
    fn edit_field_key(&mut self, vk: u16) -> bool {
        let ctrl = key_down(0x11);
        let shift = key_down(0x10);
        let Some((text, cursor, _)) = self.focused_field() else {
            return false;
        };
        let mut changed = false;
        match vk {
            0x08 => changed = cursor.backspace(text, ctrl),
            0x2E => changed = cursor.delete_forward(text),
            0x25 => cursor.move_left(text, shift, ctrl),
            0x27 => cursor.move_right(text, shift, ctrl),
            0x24 => cursor.move_home(shift),
            0x23 => cursor.move_end(text, shift),
            0x41 | 0x43 | 0x56 | 0x58 if ctrl => {
                self.apply_field_command(match vk {
                    0x41 => FieldCommand::SelectAll,
                    0x43 => FieldCommand::Copy,
                    0x56 => FieldCommand::Paste,
                    _ => FieldCommand::Cut,
                });
                return true;
            }
            _ => return false,
        }
        if changed {
            self.field_changed();
        }
        self.show_caret();
        true
    }

    // ---------------- drawing ----------------

    fn palette(&self) -> Palette {
        if theme::is_dark(&self.config.theme) {
            theme::dark()
        } else {
            theme::light()
        }
    }

    fn paint_frame(&mut self) {
        let (w, h) = win::client_size(self.hwnd);
        let scale = self.scale;
        if !self.paint.ensure_target(self.hwnd, w, h, 96.0 * scale) {
            return;
        }
        let p = self.palette();
        self.paint.begin(w as f32 / scale, h as f32 / scale, p.bg);
        let size = (w as f32 / scale, h as f32 / scale);
        match self.screen {
            Screen::Install => self.draw_install(p, size),
            Screen::Login => self.draw_login(p, size),
            Screen::Library => self.draw_library(p, size),
        }
        self.draw_focus_ring(p);
        self.draw_tooltip(p, size);
        self.paint.end();
    }

    /// State of one named control for the current hover/pressed flags. While a
    /// control is held, only that one reacts to the pointer.
    fn control_state(&self, id: &'static str, enabled: bool) -> widgets::State {
        let held = self.pressed_control;
        let over = self.hover_control == Some(id);
        widgets::State::from_flags(
            over && held.is_none(),
            held == Some(id) && (over || matches!(id, "seek" | "volume" | "scrollbar")),
            enabled,
        )
    }

    /// Draw a button and, when it is enabled, make it a control.
    fn draw_button(
        &mut self,
        id: &'static str,
        rect: Rect,
        label: &str,
        style: (Variant, f32),
        enabled: bool,
        p: Palette,
    ) {
        let state = self.control_state(id, enabled);
        widgets::button(&self.paint, &p, rect, label, style.0, state, style.1);
        if enabled {
            self.layout.buttons.insert(id, rect);
        }
    }

    /// Draw a text link from *left* and return its right edge.
    fn draw_link(
        &mut self,
        id: &'static str,
        text: &str,
        (left, top, bottom): (f32, f32, f32),
        p: Palette,
    ) -> f32 {
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let right = left + self.paint.measure_text(text, 11.5, weight).ceil() + 1.0;
        let rect = Rect::new(left, top, right, bottom);
        let enabled = self.link_url(id).is_some();
        let state = self.control_state(id, enabled);
        let over = matches!(state, widgets::State::Hover | widgets::State::Pressed);
        let color = if over { p.accent } else { p.muted };
        let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
        self.paint.text(text, rect, 11.5, weight, color, leading);
        if enabled {
            let y = (top + bottom) / 2.0 + 8.0;
            let line = if over { color } else { p.border };
            self.paint.line(left, y, right - 1.0, y, line, 1.0);
            self.layout.buttons.insert(id, rect);
        }
        right
    }

    fn draw_field(
        &mut self,
        id: &'static str,
        rect: Rect,
        placeholder: &str,
        error: bool,
        p: Palette,
    ) {
        let blink_on = self
            .caret_blink
            .is_none_or(|at| at.elapsed().as_millis() % 1060 < 620);
        let (text, cursor) = if id == "install_dir" {
            (&self.install_dir, &mut self.install_cursor)
        } else {
            (&self.domain_input, &mut self.domain_cursor)
        };
        self.layout.field_text = widgets::text_field(
            &self.paint,
            &p,
            rect,
            &widgets::FieldState {
                text,
                placeholder,
                focused: self.focus == Some(id) && win::has_focus(self.hwnd),
                hovered: self.hover_control == Some(id),
                error,
                blink_on,
                font_size: FIELD_FONT,
            },
            cursor,
        );
        if !self.installing {
            self.layout.buttons.insert(id, rect);
        }
    }

    /// The ring around the control that takes the keyboard. A text field shows
    /// the focus with its border and caret instead.
    fn draw_focus_ring(&self, p: Palette) {
        let Some(id) = self.focus.filter(|id| !is_field(id)) else {
            return;
        };
        let Some(rect) = self.layout.buttons.get(id) else {
            return;
        };
        if !self.focus_visible || !win::has_focus(self.hwnd) {
            return;
        }
        if id == "tracks" {
            let row = self.layout.rows.iter();
            let row = row.clone().find(|(id, _)| Some(*id) == self.selected);
            let ring = row.map_or(rect, |(_, row)| *row).inset(2.0, 2.0);
            self.paint.push_clip(rect);
            self.paint.stroke_round(ring, 6.0, p.accent, 2.0);
            self.paint.pop_clip();
            return;
        }
        let radius = if id == "play" { rect.h() / 2.0 } else { 8.0 };
        self.paint
            .stroke_round(rect.inset(-3.0, -3.0), radius + 3.0, p.accent, 2.0);
    }

    /// What an icon button does, for the tooltip.
    fn tooltip(&self, id: &str) -> Option<String> {
        let text = match id {
            "refresh" => "Обновить список",
            "sync" => "Синхронизировать: скачать новые треки из плейлиста",
            "sync_hide" => "Скрыть",
            "version" | "app_version" | "server_version" => "Открыть релиз на GitHub",
            "app_commit" | "server_commit" => "Открыть коммит на GitHub",
            "update" => {
                let release = self.update_available.as_ref()?;
                return Some(format!("Обновить до версии {}", release.version));
            }
            "sort_number" => "Сортировать по номеру",
            "sort_dir" if self.config.sort_dir == "asc" => "По возрастанию",
            "sort_dir" => "По убыванию",
            "theme" if theme::is_dark(&self.config.theme) => "Светлая тема",
            "theme" => "Тёмная тема",
            "settings" => "Настройки",
            "settings_close" => "Закрыть (Esc)",
            "prev" => "Предыдущий трек",
            "play" if self.playing => "Пауза (пробел)",
            "play" => "Воспроизвести (пробел)",
            "next" => "Следующий трек",
            "repeat" => match self.config.repeat.as_str() {
                "all" => "Повтор: все треки",
                "one" => "Повтор: один трек",
                _ => "Повтор выключен",
            },
            "shuffle" if self.config.shuffle => "Случайный порядок включён",
            "shuffle" => "Случайный порядок выключен",
            "mute" if self.is_muted() => "Включить звук",
            "mute" => "Выключить звук",
            _ => return None,
        };
        Some(text.to_string())
    }

    fn draw_tooltip(&self, p: Palette, size: (f32, f32)) {
        if self.pressed_control.is_some() || self.hover_since.elapsed().as_millis() < 600 {
            return;
        }
        let Some((rect, text)) = self
            .hover_control
            .and_then(|id| Some((self.layout.buttons.get(id)?, self.tooltip(id)?)))
        else {
            return;
        };
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let w = self.paint.measure_text(&text, 12.0, weight) + 20.0;
        let l = ((rect.l + rect.r - w) / 2.0).clamp(8.0, (size.0 - w - 8.0).max(8.0));
        // Under the control, or above it near the bottom of the window.
        let t = if rect.b + 40.0 < size.1 {
            rect.b + 8.0
        } else {
            rect.t - 36.0
        };
        let tip = Rect::new(l, t, l + w, t + 28.0);
        self.paint.fill_round(tip, 6.0, p.panel);
        self.paint.stroke_round(tip, 6.0, p.border, 1.0);
        self.paint.text_center(&text, tip, 12.0, weight, p.text);
    }

    fn draw_install(&mut self, p: Palette, size: (f32, f32)) {
        let (w, h) = size;
        self.layout.buttons.clear();
        let card_w = 600.0f32.min(w - 40.0);
        let card_h = 440.0f32.min(h - 40.0);
        let card = Rect::new(
            (w - card_w) / 2.0,
            (h - card_h) / 2.0,
            (w + card_w) / 2.0,
            (h + card_h) / 2.0,
        );
        self.paint.fill_round(card, 14.0, p.panel);
        self.paint.stroke_round(card, 14.0, p.border, 1.0);
        self.draw_clef(
            Rect::new(card.l + 24.0, card.t + 24.0, card.l + 66.0, card.t + 66.0),
            p,
        );
        self.paint.text(
            "Soundmini Player",
            Rect::new(card.l + 78.0, card.t + 22.0, card.r - 24.0, card.t + 50.0),
            20.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_wrap(
            "Установка только для текущего пользователя, без прав администратора",
            Rect::new(card.l + 78.0, card.t + 51.0, card.r - 24.0, card.t + 86.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );

        // Install path: label, editable field, browse button, inline error.
        let dir_label = Rect::new(card.l + 24.0, card.t + 92.0, card.r - 24.0, card.t + 112.0);
        self.paint.text(
            "Папка установки",
            dir_label,
            12.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let browse_w = widgets::button_width(&self.paint, &["Обзор…"], 13.0, 92.0);
        let field_rect = Rect::new(
            card.l + 24.0,
            card.t + 114.0,
            card.r - 24.0 - browse_w - 8.0,
            card.t + 150.0,
        );
        let browse_rect = Rect::new(
            field_rect.r + 8.0,
            field_rect.t,
            card.r - 24.0,
            field_rect.b,
        );
        let path_error = matches!(
            self.install_path_check,
            validate::PathCheck::Invalid(_)
                | validate::PathCheck::NeedsElevation(_)
                | validate::PathCheck::NotAFolder
                | validate::PathCheck::NotWritable(_)
                | validate::PathCheck::Empty
        );
        self.draw_field(
            "install_dir",
            field_rect,
            "C:\\Users\\Имя\\AppData\\Local\\Programs\\SoundminiPlayer",
            path_error,
            p,
        );
        self.draw_button(
            "browse",
            browse_rect,
            "Обзор…",
            (Variant::Default, 13.0),
            !self.installing,
            p,
        );

        // Inline validation message under the field, wrapped over two lines.
        let error_text = self
            .install_error
            .clone()
            .or_else(|| self.install_path_check.message());
        if let Some(message) = error_text {
            self.paint.text_wrap(
                &message,
                Rect::new(card.l + 24.0, card.t + 156.0, card.r - 24.0, card.t + 200.0),
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.danger,
            );
        }

        // Desktop shortcut checkbox.
        let checkbox_rect = Rect::new(card.l + 24.0, card.t + 212.0, card.r - 24.0, card.t + 240.0);
        let toggle_state = self.control_state("desktop_toggle", !self.installing);
        widgets::checkbox(
            &self.paint,
            &p,
            checkbox_rect,
            self.desktop_shortcut,
            toggle_state,
        );
        self.paint.text(
            "Ярлык на рабочем столе",
            Rect::new(
                card.l + 24.0 + 26.0,
                card.t + 212.0,
                card.r - 24.0,
                card.t + 240.0,
            ),
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            if toggle_state == widgets::State::Disabled {
                p.muted
            } else {
                p.text
            },
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        if !self.installing {
            self.layout.buttons.insert("desktop_toggle", checkbox_rect);
        }
        self.paint.text_wrap(
            "Ярлыки в меню «Пуск» и деинсталлятор создаются всегда.",
            Rect::new(card.l + 24.0, card.t + 242.0, card.r - 24.0, card.t + 274.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );

        // Install button: disabled while installing or while the path is bad.
        let can_install = !self.installing && self.install_path_check.is_ok();
        let ok_labels = ["Установить", "Установка…"];
        let ok_w = widgets::button_width(&self.paint, &ok_labels, 14.0, 170.0);
        let ok_r = card.r - 24.0;
        let ok_rect = Rect::new(ok_r - ok_w, card.b - 60.0, ok_r, card.b - 20.0);
        let ok_label = ok_labels[usize::from(self.installing)];
        self.draw_button(
            "dialog_ok",
            ok_rect,
            ok_label,
            (Variant::Accent, 14.0),
            can_install,
            p,
        );
    }

    fn draw_login(&mut self, p: Palette, size: (f32, f32)) {
        let (w, h) = size;
        self.layout.buttons.clear();
        let card_w = 460.0f32.min(w - 40.0);
        let card_h = 300.0f32.min(h - 40.0);
        let card = Rect::new(
            (w - card_w) / 2.0,
            (h - card_h) / 2.0,
            (w + card_w) / 2.0,
            (h + card_h) / 2.0,
        );
        self.paint.fill_round(card, 14.0, p.panel);
        self.paint.stroke_round(card, 14.0, p.border, 1.0);
        self.draw_clef(
            Rect::new(card.l + 24.0, card.t + 24.0, card.l + 64.0, card.t + 64.0),
            p,
        );
        self.paint.text(
            "Soundmini Player",
            Rect::new(card.l + 76.0, card.t + 22.0, card.r - 24.0, card.t + 48.0),
            19.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_wrap(
            "Укажите адрес сервера. Если нужен вход, откроется браузер",
            Rect::new(card.l + 76.0, card.t + 51.0, card.r - 24.0, card.t + 86.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        let label = Rect::new(card.l + 24.0, card.t + 96.0, card.r - 24.0, card.t + 116.0);
        self.paint.text(
            "Адрес сервера",
            label,
            12.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let field = Rect::new(card.l + 24.0, card.t + 120.0, card.r - 24.0, card.t + 158.0);
        self.draw_field("domain_field", field, "192.168.0.1:8765", false, p);
        if let Some(err) = self.login_error.clone() {
            self.paint.text_wrap(
                &err,
                Rect::new(card.l + 24.0, card.t + 166.0, card.r - 24.0, card.b - 66.0),
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.danger,
            );
        } else if self.login_pending {
            self.paint.text(
                "Ожидаем вход в браузере…",
                Rect::new(card.l + 24.0, card.t + 166.0, card.r - 24.0, card.t + 186.0),
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.muted,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
        }
        let ok = Rect::new(card.l + 24.0, card.b - 60.0, card.r - 24.0, card.b - 20.0);
        // The browser window may be closed without a login, so the button stays
        // enabled while the app waits.
        let label = if self.connecting {
            "Подключение…"
        } else if self.login_pending {
            "Открыть браузер ещё раз"
        } else {
            "Подключиться"
        };
        self.draw_button(
            "login_submit",
            ok,
            label,
            (Variant::Accent, 14.0),
            !self.connecting && !self.domain_input.trim().is_empty(),
            p,
        );
    }

    fn draw_library(&mut self, p: Palette, size: (f32, f32)) {
        let (w, h) = size;
        self.layout.buttons.clear();
        self.layout.rows.clear();
        // Top bar.
        self.layout.topbar = Rect::new(0.0, 0.0, w, TOPBAR_H);
        self.paint.fill_rect(self.layout.topbar, p.panel);
        self.paint.line(0.0, TOPBAR_H, w, TOPBAR_H, p.border, 1.0);
        self.draw_clef(Rect::new(12.0, 12.0, 36.0, 36.0), p);
        self.paint.text(
            "Soundmini Player",
            Rect::new(42.0, 0.0, 200.0, TOPBAR_H),
            14.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let syncable = self.current_playlist().filter(|pl| pl.syncable);
        let sync_ready = syncable.map(|pl| pl.sync_available);
        let current_name = self
            .current_playlist()
            .map(|pl| format!("{} ({})", pl.name, pl.track_count))
            .unwrap_or_else(|| "Плейлист".to_string());
        let bar_button = |l: f32, w: f32| Rect::new(l, 9.0, l + w, TOPBAR_H - 9.0);
        let sorts = [
            ("#", "sort_number"),
            ("Название", "sort_title"),
            ("Исполнитель", "sort_artist"),
        ];
        // Right side: version, update, theme, settings.
        let downloading = self.update_state == UpdateState::Downloading;
        let update_label = self.update_available.as_ref().map(|release| {
            if downloading {
                "Обновление…".to_string()
            } else {
                format!("{} ↓", release.version)
            }
        });
        let settings = bar_button(w - 12.0 - 34.0, 34.0);
        let theme_btn = bar_button(settings.l - 8.0 - 34.0, 34.0);
        // Labels keep their full width; in a narrow window the playlist shrinks.
        let picker_l = 186.0;
        let version = format!("v{}", self.version.0);
        let version_w = self
            .paint
            .measure_text(&version, 11.5, DWRITE_FONT_WEIGHT_NORMAL)
            .ceil()
            + 1.0;
        let sorts_w: f32 = sorts.iter().map(|s| self.label_width(s.0) + 4.0).sum();
        let fixed = 8.0 + 34.0 + 8.0 + sorts_w + 34.0 + 8.0;
        let mut room = theme_btn.l - 8.0 - picker_l - fixed - version_w - 12.0;
        if sync_ready.is_some() {
            room -= 34.0 + 8.0;
        }
        let mut version_r = theme_btn.l - 12.0;
        if let Some(label) = update_label {
            let update_w = self.label_width(&label);
            let update = bar_button(theme_btn.l - 8.0 - update_w, update_w);
            let idle = self.update_state == UpdateState::Idle;
            self.draw_button("update", update, &label, (Variant::Accent, 12.0), idle, p);
            room -= update_w;
            version_r = update.l - 12.0;
        }
        let picker = bar_button(picker_l, room.clamp(120.0, 200.0));
        let menu_t = picker.b + 8.0;
        let fit = ((h - 8.0 - menu_t) / MENU_ROW_H).max(1.0) as usize;
        let menu_h = self.playlists.len().min(MENU_ROWS).min(fit) as f32 * MENU_ROW_H;
        self.layout.playlist_menu = Rect::new(picker.l, menu_t, picker.l + MENU_W, menu_t + menu_h);
        let can_pick = !self.playlists.is_empty();
        self.draw_button(
            "playlist",
            picker,
            "",
            (Variant::Default, 12.5),
            can_pick,
            p,
        );
        let color = if can_pick {
            p.text
        } else {
            p.muted.with_alpha(0.5)
        };
        self.paint.text(
            &current_name,
            Rect::new(picker.l + 10.0, picker.t, picker.r - 30.0, picker.b),
            12.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            color,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let chevron = Rect::new(picker.r - 28.0, picker.t, picker.r - 6.0, picker.b);
        self.paint.icon(icon::CHEVRON_DOWN, chevron, 10.0, color);
        let mut x = picker.r + 8.0;
        let icon_style = (Variant::Default, 14.0);
        if let Some(ready) = sync_ready {
            let sync = bar_button(x, 34.0);
            let enabled = ready && !self.syncing();
            let style = (Variant::Accent, 15.0);
            self.draw_button("sync", sync, icon::SYNC, style, enabled, p);
            x = sync.r + 8.0;
        }
        let refresh = bar_button(x, 34.0);
        self.draw_button(
            "refresh",
            refresh,
            icon::REFRESH,
            icon_style,
            !self.loading,
            p,
        );
        x = refresh.r + 8.0;
        // Sort buttons.
        for (label, key) in sorts {
            let variant = if rect_str(key) == self.config.sort {
                Variant::Selected
            } else {
                Variant::Default
            };
            let rect = bar_button(x, self.label_width(label));
            self.draw_button(key, rect, label, (variant, 12.0), true, p);
            x = rect.r + 4.0;
        }
        let dir = bar_button(x, 34.0);
        let arrow = if self.config.sort_dir == "asc" {
            icon::UP
        } else {
            icon::DOWN
        };
        self.draw_button("sort_dir", dir, arrow, (Variant::Default, 12.0), true, p);

        let sun_moon = if theme::is_dark(&self.config.theme) {
            icon::SUN
        } else {
            icon::MOON
        };
        self.draw_button("theme", theme_btn, sun_moon, icon_style, true, p);
        self.draw_button("settings", settings, icon::SETTINGS, icon_style, true, p);
        let version_l = version_r - version_w;
        self.draw_link("version", &version, (version_l, 9.0, TOPBAR_H - 9.0), p);

        let expired = |sync: &Sync| sync.until.is_some_and(|at| at <= std::time::Instant::now());
        if self.sync.as_ref().is_some_and(expired) {
            self.sync = None;
        }
        let mut head_top = TOPBAR_H;
        if self.sync.as_ref().is_some_and(|sync| !sync.hidden) {
            self.draw_sync_banner(p, Rect::new(0.0, TOPBAR_H, w, TOPBAR_H + SYNC_H));
            head_top += SYNC_H;
        }
        let player_top = h - PLAYER_H;
        let list_top = head_top + HEAD_H;
        let list_bottom = player_top;
        self.layout.head = Rect::new(0.0, head_top, w, list_top);
        self.paint.fill_rect(self.layout.head, p.panel);
        self.paint
            .line(0.0, list_top, w, list_top, p.border_soft, 1.0);
        let columns = self.column_x(w);
        self.draw_header(p, columns);
        self.layout.list = Rect::new(0.0, list_top, w, list_bottom);
        self.paint.fill_rect(self.layout.list, p.bg);
        self.draw_rows(p, columns);
        match self.current().filter(|_| self.preview_open) {
            Some(track) => self.draw_preview(p, &track, h),
            None => self.preview_open = false,
        }
        self.layout.player = Rect::new(0.0, player_top, w, h);
        self.draw_player(p, w, player_top);
        if self.settings_open {
            // The panel is modal: the controls under it do not react.
            self.layout.buttons.clear();
            self.draw_settings(p, w, h);
        }
        if self.playlist_menu.is_some() {
            self.layout.buttons.clear();
            self.draw_playlist_menu(p);
        }
        self.draw_toasts(p, w, h);
        let _ = size;
    }

    fn draw_playlist_menu(&mut self, p: Palette) {
        // The window or the list may have changed.
        self.scroll_to(true, self.scroll_view(true).2);
        let Some(menu) = &self.playlist_menu else {
            return;
        };
        let rect = self.layout.playlist_menu;
        let frame = rect.inset(-4.0, -4.0);
        self.paint.fill_round(frame, 8.0, p.panel);
        self.paint.stroke_round(frame, 8.0, p.border, 1.0);
        self.paint.push_clip(rect);
        let first = (menu.scroll / MENU_ROW_H) as usize;
        let rows = self.playlists.iter().enumerate();
        for (index, playlist) in rows.skip(first).take(MENU_ROWS + 1) {
            let t = rect.t + index as f32 * MENU_ROW_H - menu.scroll;
            let row = Rect::new(rect.l, t, rect.r - SCROLLBAR_W, t + MENU_ROW_H);
            if index == menu.at {
                self.paint.fill_round(row, 5.0, p.border_soft);
            }
            let (weight, color) = if playlist.id == self.playlist_id {
                (DWRITE_FONT_WEIGHT_SEMI_BOLD, p.accent)
            } else {
                (DWRITE_FONT_WEIGHT_NORMAL, p.text)
            };
            let name = Rect::new(row.l + 8.0, row.t, row.r - 60.0, row.b);
            let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
            self.paint
                .text(&playlist.name, name, 12.5, weight, color, leading);
            let count = Rect::new(name.r, row.t, row.r - 8.0, row.b);
            let normal = DWRITE_FONT_WEIGHT_NORMAL;
            self.paint.text_right(
                &playlist.track_count.to_string(),
                count,
                12.0,
                normal,
                p.muted,
            );
        }
        self.layout.buttons.insert("playlist_menu", rect);
        self.draw_scrollbar(p, true);
        self.paint.pop_clip();
    }

    fn draw_sync_banner(&mut self, p: Palette, rect: Rect) {
        let Some(sync) = &self.sync else { return };
        let (text, progress) = (sync.text.clone(), sync.progress.clamp(0.0, 1.0));
        self.paint.fill_rect(rect, p.panel2);
        self.paint
            .line(0.0, rect.b, rect.r, rect.b, p.border_soft, 1.0);
        let mid = (rect.t + rect.b) / 2.0;
        self.paint.circle(17.0, mid, 3.5, p.accent);
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let hide = Rect::new(rect.r - 34.0, rect.t + 2.0, rect.r - 10.0, rect.b - 2.0);
        let text_w = self.paint.measure_text(&text, 11.5, weight).ceil() + 1.0;
        let text_r = (28.0 + text_w).min(hide.l - 90.0);
        self.paint.text(
            &text,
            Rect::new(28.0, rect.t, text_r, rect.b),
            11.5,
            weight,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let mut bar = Rect::new(text_r + 10.0, mid - 1.5, hide.l - 10.0, mid + 1.5);
        self.paint.fill_round(bar, 1.5, p.track);
        bar.r = bar.l + bar.w() * progress;
        self.paint.fill_round(bar, 1.5, p.accent);
        let style = (Variant::Ghost, 10.0);
        self.draw_button("sync_hide", hide, icon::CLOSE, style, true, p);
    }

    /// The cover of the current track over the list, as in the PWA.
    fn draw_preview(&mut self, p: Palette, track: &Track, window_h: f32) {
        // Modal for the list: its rows and scroll bar do not react.
        let controls = &mut self.layout.buttons.0;
        controls.retain(|(id, _)| !matches!(*id, "tracks" | "scrollbar"));
        let list = self.layout.list;
        let center = (list.l + list.r) / 2.0;
        self.paint.push_clip(list);
        self.paint.fill_rect(list, Color::hex(0x040509).alpha(0.94));
        if let Some(blur) = self.cover(track, Kind::Blur) {
            let half = list.w().max(list.h()) / 2.0 + 40.0;
            let mid = (list.t + list.b) / 2.0;
            let rect = Rect::new(center - half, mid - half, center + half, mid + half);
            self.draw_cover_image(&blur, rect, 0.22);
        }
        let side = (window_h * 0.58).min(420.0).min(list.h() - 100.0).max(40.0);
        let top = list.t + (list.h() - side - 60.0) / 2.0;
        let art = Rect::new(center - side / 2.0, top, center + side / 2.0, top + side);
        self.draw_cover(p, track, Kind::Full, art);
        // The scrim is dark in both themes, so the text is always light.
        let text = Color::hex(0xf4f4f5);
        let half = ((list.w() - 40.0) / 2.0).min(280.0);
        let line = |t: f32, h: f32| Rect::new(center - half, t, center + half, t + h);
        let title = line(art.b + 10.0, 28.0);
        let bold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        self.paint
            .text_center(&track.title, title, 18.0, bold, text);
        let artist = match track.year {
            Some(year) => format!("{} · {year}", track.artist),
            None => track.artist.clone(),
        };
        let weight = DWRITE_FONT_WEIGHT_NORMAL;
        let muted = text.alpha(0.72);
        let artist_rect = line(title.b, 22.0);
        self.paint
            .text_center(&artist, artist_rect, 12.5, weight, muted);
        self.paint.pop_clip();
        self.layout.preview = Rect::new(art.l, art.t, art.r, artist_rect.b);
        self.layout.buttons.insert("preview", list);
    }

    /// Width of a top bar button with a text label.
    fn label_width(&self, label: &str) -> f32 {
        let weight = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        self.paint.measure_text(label, 12.0, weight) + 24.0
    }

    fn column_x(&self, w: f32) -> Columns {
        // Mirror the PWA grid: number, cover/title+artist, album, year,
        // format, bitrate, sample, time, then the action column.
        let cover_l = 52.0;
        let title_l = cover_l + 34.0 + 10.0;
        let gap = 14.0;
        // A column fits its values (*min*) and its translated header.
        let column = |right: f32, label: &str, min: f32| {
            let weight = DWRITE_FONT_WEIGHT_SEMI_BOLD;
            right - min.max(self.paint.measure_text(label, 11.5, weight) + 2.0)
        };
        let time_r = w - 44.0;
        let time_l = column(time_r, HEADERS[6], 44.0);
        let sample_r = time_l - gap;
        let sample_l = column(sample_r, HEADERS[5], 60.0);
        let bitrate_r = sample_l - gap;
        let bitrate_l = column(bitrate_r, HEADERS[4], 62.0);
        let format_r = bitrate_l - gap;
        let format_l = column(format_r, HEADERS[3], 44.0);
        let year_r = format_l - gap;
        let year_l = column(year_r, HEADERS[2], 34.0);
        let album_r = year_l - gap;
        let album_l = album_r - ((album_r - title_l) * 0.35).min(320.0);
        Columns {
            left: 12.0,
            number_r: cover_l - 12.0,
            cover_l,
            title_l,
            title_r: album_l - gap,
            album_l,
            album_r,
            year_l,
            year_r,
            format_l,
            format_r,
            bitrate_l,
            bitrate_r,
            sample_l,
            sample_r,
            time_l,
            time_r,
        }
    }

    fn draw_header(&self, p: Palette, c: Columns) {
        let y = self.layout.head.t;
        let rect = |l: f32, r: f32| Rect::new(l, y, r, y + HEAD_H);
        let style = (11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, p.muted);
        self.paint.text(
            HEADERS[0],
            rect(c.title_l, c.title_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[1],
            rect(c.album_l, c.album_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[2],
            rect(c.year_l, c.year_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[3],
            rect(c.format_l, c.format_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[4],
            rect(c.bitrate_l, c.bitrate_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            HEADERS[5],
            rect(c.sample_l, c.sample_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_right(
            HEADERS[6],
            rect(c.time_l, c.time_r),
            style.0,
            style.1,
            style.2,
        );
    }

    fn draw_rows(&mut self, p: Palette, c: Columns) {
        if self.tracks.is_empty() {
            if let Some(error) = self.error.as_ref().filter(|_| !self.loading) {
                let list = self.layout.list;
                self.paint.text_center(
                    "Не удалось загрузить библиотеку",
                    Rect::new(0.0, list.t + 40.0, list.r, list.t + 80.0),
                    18.0,
                    DWRITE_FONT_WEIGHT_BOLD,
                    p.text,
                );
                self.paint.text_center(
                    error,
                    Rect::new(20.0, list.t + 82.0, list.r - 20.0, list.t + 110.0),
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    p.danger,
                );
            } else if self.loaded {
                self.paint.text_center(
                    "Библиотека пуста",
                    Rect::new(
                        0.0,
                        self.layout.list.t,
                        self.layout.list.r,
                        self.layout.list.t + 120.0,
                    ),
                    18.0,
                    DWRITE_FONT_WEIGHT_BOLD,
                    p.text,
                );
                self.paint.text_center(
                    "Добавьте треки в папку библиотеки на сервере.",
                    Rect::new(
                        0.0,
                        self.layout.list.t + 122.0,
                        self.layout.list.r,
                        self.layout.list.t + 150.0,
                    ),
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    p.muted,
                );
            } else {
                self.paint.text_center(
                    "Загрузка…",
                    Rect::new(
                        0.0,
                        self.layout.list.t,
                        self.layout.list.r,
                        self.layout.list.t + 80.0,
                    ),
                    14.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    p.muted,
                );
            }
            return;
        }
        // The window may have grown.
        self.scroll_to(false, self.scroll);
        self.layout.buttons.insert("tracks", self.layout.list);
        self.paint.push_clip(self.layout.list);
        let list_top = self.layout.list.t;
        let list_bottom = self.layout.list.b;
        let first = (self.scroll / ROW_H).floor() as usize;
        let visible = (self.layout.list.h() / ROW_H).ceil() as usize + 2;
        for index in first..(first + visible).min(self.sorted.len()) {
            let track = self.tracks[self.sorted[index]].clone();
            let top = list_top + index as f32 * ROW_H - self.scroll;
            if top + ROW_H < list_top || top > list_bottom {
                continue;
            }
            let row = Rect::new(0.0, top, self.layout.list.r, top + ROW_H);
            let is_current = self.current_track == Some(track.id);
            let over = self.hover == Some(track.id);
            if self.pressed_row == Some(track.id) && over {
                self.paint.fill_rect(row, p.border);
            } else if over && self.pressed_control.is_none() {
                self.paint.fill_rect(row, p.border_soft);
            }
            if is_current {
                self.paint.fill_rect(row, p.accent_soft);
            }
            self.paint
                .line(0.0, row.b, row.r, row.b, p.border_soft, 1.0);
            self.layout.rows.push((track.id, row));
            self.draw_row(p, row, &track, c, is_current);
        }
        self.draw_scrollbar(p, false);
        self.paint.pop_clip();
    }

    fn draw_scrollbar(&mut self, p: Palette, in_menu: bool) {
        if let Some(thumb) = self.scroll_thumb(in_menu) {
            let (inset, color) = match self.control_state("scrollbar", true) {
                widgets::State::Normal => (3.0, p.border),
                widgets::State::Hover => (2.0, p.muted.with_alpha(0.7)),
                _ => (2.0, p.muted),
            };
            let bar = thumb.inset(inset, 2.0);
            self.paint.fill_round(bar, bar.w() / 2.0, color);
            let (list, ..) = self.scroll_view(in_menu);
            let track = Rect::new(thumb.l, list.t, list.r, list.b);
            self.layout.buttons.insert("scrollbar", track);
        }
    }

    fn draw_row(&mut self, p: Palette, row: Rect, track: &Track, c: Columns, is_current: bool) {
        let mid = 13.0;
        let name_color = if is_current { p.accent } else { p.text };
        self.paint.text_right(
            &track.number.to_string(),
            Rect::new(c.left, row.t, c.number_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        let cover_t = row.t + (ROW_H - 34.0) / 2.0;
        let cover = Rect::new(c.cover_l, cover_t, c.cover_l + 34.0, cover_t + 34.0);
        self.draw_cover(p, track, Kind::Thumb, cover);
        // Title and artist.
        self.paint.text(
            &track.title,
            Rect::new(c.title_l, row.t + 8.0, c.title_r, row.t + 30.0),
            mid,
            if is_current {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            name_color,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track.artist,
            Rect::new(c.title_l, row.t + 29.0, c.title_r, row.t + 48.0),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            track.album.as_deref().unwrap_or("-"),
            Rect::new(c.album_l, row.t, c.album_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track
                .year
                .map(|y| y.to_string())
                .unwrap_or_else(|| "-".to_string()),
            Rect::new(c.year_l, row.t, c.year_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track.format,
            Rect::new(c.format_l, row.t, c.format_r, row.b),
            11.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track
                .bitrate_kbps
                .map(|b| format!("{b} kbps"))
                .unwrap_or_else(|| "-".to_string()),
            Rect::new(c.bitrate_l, row.t, c.bitrate_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &track
                .sample_rate_hz
                .map(|s| format!("{:.1} kHz", s as f64 / 1000.0))
                .unwrap_or_else(|| "-".to_string()),
            Rect::new(c.sample_l, row.t, c.sample_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text_right(
            &format_time(track.duration_s.unwrap_or(0.0)),
            Rect::new(c.time_l, row.t, c.time_r, row.b),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        // Cache button marks whether the track is on disk.
        if let Ok(path) = crate::api::cache_path(track) {
            if path.is_file() {
                self.paint
                    .circle(c.time_r + 14.0, row.t + ROW_H / 2.0, 4.0, p.accent);
            }
        }
    }

    fn draw_player(&mut self, p: Palette, w: f32, top: f32) {
        let bar = Rect::new(0.0, top, w, top + PLAYER_H);
        self.paint.fill_rect(bar, p.panel);
        self.paint.line(0.0, top, w, top, p.border, 1.0);
        // Cover.
        let cover = Rect::new(16.0, top + 12.0, 16.0 + 60.0, top + 12.0 + 60.0);
        let track = self.current().unwrap_or_default();
        self.draw_cover(p, &track, Kind::Thumb, cover);
        let info_l = cover.r + 14.0;
        let (title, artist) = self
            .current()
            .map(|t| (t.title, t.artist))
            .unwrap_or_else(|| ("Ничего не играет".to_string(), String::new()));
        self.paint.text(
            &title,
            Rect::new(info_l, top + 14.0, info_l + 240.0, top + 38.0),
            14.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            &artist,
            Rect::new(info_l, top + 38.0, info_l + 240.0, top + 60.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        // Controls.
        let controls_center = w / 2.0;
        let cy = top + 30.0;
        let any = !self.sorted.is_empty();
        let toggle = |on: bool| {
            if on {
                Variant::GhostSelected
            } else {
                Variant::Ghost
            }
        };
        let play = if self.playing {
            icon::PAUSE
        } else {
            icon::PLAY
        };
        let repeat = if self.config.repeat == "one" {
            icon::REPEAT_ONE
        } else {
            icon::REPEAT_ALL
        };
        let repeat_on = toggle(self.config.repeat != "off");
        let shuffle_on = toggle(self.config.shuffle);
        let controls = [
            ("shuffle", icon::SHUFFLE, shuffle_on, true),
            ("prev", icon::PREVIOUS, Variant::Ghost, any),
            ("play", play, Variant::AccentRound, any),
            ("next", icon::NEXT, Variant::Ghost, any),
            ("repeat", repeat, repeat_on, true),
        ];
        let mut cx = controls_center - 2.0 * 44.0;
        for (key, glyph, variant, enabled) in controls {
            let r = if key == "play" { 18.0 } else { 16.0 };
            let rect = Rect::new(cx - r, cy - r, cx + r, cy + r);
            self.draw_button(key, rect, glyph, (variant, 15.0), enabled, p);
            cx += 44.0;
        }
        // Seek bar.
        let duration = self.duration();
        let position = match self.seek_drag {
            Some(ratio) => ratio as f64 * duration,
            None => self.position(),
        };
        let seek = Rect::new(
            controls_center - 180.0,
            top + 52.0,
            controls_center + 180.0,
            top + 70.0,
        );
        self.layout.seek = seek;
        self.paint.text_right(
            &format_time(position),
            Rect::new(seek.l - 52.0, seek.t, seek.l - 8.0, seek.b),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
        );
        self.paint.text(
            &format_time(duration),
            Rect::new(seek.r + 8.0, seek.t, seek.r + 52.0, seek.b),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let ratio = if duration > 0.0 {
            (position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let can_seek = self.current_track.is_some() && duration > 0.0;
        let state = self.control_state("seek", can_seek);
        widgets::slider(&self.paint, &p, seek, ratio, state);
        if can_seek {
            self.layout.buttons.insert("seek", seek);
        }
        // Volume.
        let vol_r = w - 24.0;
        let mute = Rect::new(vol_r - 34.0, top + 25.0, vol_r, top + 59.0);
        let volume = Rect::new(mute.l - 110.0, top + 33.0, mute.l - 12.0, top + 51.0);
        self.layout.volume = volume;
        let level = if self.config.muted {
            0.0
        } else {
            self.config.volume
        };
        let state = self.control_state("volume", true);
        widgets::slider(&self.paint, &p, volume, level, state);
        self.layout.buttons.insert("volume", volume);
        let speaker = if self.is_muted() {
            icon::MUTE
        } else {
            icon::VOLUME
        };
        self.draw_button("mute", mute, speaker, (Variant::Ghost, 15.0), true, p);
        let _ = &bar;
    }

    fn draw_settings(&mut self, p: Palette, w: f32, h: f32) {
        // Scrim.
        self.paint
            .fill_rect(Rect::new(0.0, 0.0, w, h), Color(0.0, 0.0, 0.0, 0.35));
        let pw = 440.0f32.min(w - 40.0);
        let ph = 440.0f32.min(h - 40.0);
        let panel = Rect::new(
            (w - pw) / 2.0,
            (h - ph) / 2.0,
            (w + pw) / 2.0,
            (h + ph) / 2.0,
        );
        self.layout.settings = panel;
        self.paint.fill_round(panel, 14.0, p.panel);
        self.paint.stroke_round(panel, 14.0, p.border, 1.0);
        self.paint.text(
            "Настройки",
            Rect::new(
                panel.l + 20.0,
                panel.t + 14.0,
                panel.r - 60.0,
                panel.t + 40.0,
            ),
            17.0,
            DWRITE_FONT_WEIGHT_BOLD,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let close = Rect::new(
            panel.r - 48.0,
            panel.t + 12.0,
            panel.r - 16.0,
            panel.t + 44.0,
        );
        self.draw_button(
            "settings_close",
            close,
            icon::CLOSE,
            (Variant::Ghost, 13.0),
            true,
            p,
        );

        let mut y = panel.t + 56.0;
        let theme_label = THEMES
            .iter()
            .find(|(value, _)| *value == self.config.theme)
            .map_or(THEMES[0].1, |(_, label)| label);
        let usage = paths::cache_dir()
            .map(|d| crate::api::cache_usage(&d) + crate::api::cache_usage(&d.join("covers")))
            .unwrap_or(0);
        let updates = match (&self.update_available, self.update_state) {
            (_, UpdateState::Checking) => "Обновления: проверка…".to_string(),
            (_, UpdateState::Downloading) => "Обновления: загрузка…".to_string(),
            (Some(release), _) => format!("Обновления: есть версия {}", release.version),
            _ if self.update_checked => "Обновления: новых версий нет".to_string(),
            _ => "Обновления".to_string(),
        };
        let rows = [
            (
                "theme_menu",
                format!("Тема: {theme_label}"),
                "Выбрать",
                true,
            ),
            (
                "clear_cache",
                format!("Кэш музыки: {}", format_bytes(usage)),
                "Очистить",
                usage > 0,
            ),
            (
                "domain_edit",
                format!("Сервер: {}", self.config.domain),
                "Изменить",
                true,
            ),
            (
                "update_check",
                updates,
                "Проверить",
                self.update_state == UpdateState::Idle,
            ),
        ];
        let open_logs = "Открыть папку";
        let actions = [rows[0].2, rows[1].2, rows[2].2, rows[3].2, open_logs];
        let action_w = widgets::button_width(&self.paint, &actions, 12.5, 100.0);
        for (id, label, action, enabled) in rows {
            let button = Rect::new(panel.r - 20.0 - action_w, y, panel.r - 20.0, y + 34.0);
            self.paint.text(
                &label,
                Rect::new(panel.l + 20.0, y, button.l - 12.0, y + 34.0),
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.text,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            self.draw_button(id, button, action, (Variant::Default, 12.5), enabled, p);
            y += 42.0;
        }
        let button = Rect::new(panel.r - 20.0 - action_w, y, panel.r - 20.0, y + 34.0);
        let style = (Variant::Default, 12.5);
        let toggle = Rect::new(panel.l + 20.0, y, button.l - 12.0, y + 34.0);
        let state = self.control_state("logs_toggle", true);
        widgets::checkbox(&self.paint, &p, toggle, self.config.logs, state);
        self.paint.text(
            "Вести журнал событий",
            Rect::new(toggle.l + 26.0, toggle.t, toggle.r, toggle.b),
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.layout.buttons.insert("logs_toggle", toggle);
        self.draw_button("logs_open", button, open_logs, style, true, p);
        y += 42.0;
        // Login status.
        let status = match &self.logged_in_email {
            Some(email) if !email.is_empty() => format!("Вошёл как {email}"),
            _ => match self.config.token {
                Some(_) => "Вошёл".to_string(),
                None => "Вход не нужен".to_string(),
            },
        };
        self.paint.text(
            &status,
            Rect::new(panel.l + 20.0, y, panel.r - 20.0, y + 24.0),
            12.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        y += 32.0;
        let logout = Rect::new(panel.l + 20.0, y, panel.r - 20.0, y + 34.0);
        self.draw_button(
            "logout",
            logout,
            "Выйти",
            (Variant::Danger, 13.0),
            self.config.token.is_some(),
            p,
        );
        // The player and the container are updated separately.
        let (version, commit) = &self.version;
        let short: String = commit.chars().take(7).collect();
        let player = (format!("v{version}"), short);
        let server = self.server_version.clone();
        let server = server.map_or(
            ("нет данных".to_string(), String::new()),
            |server| (server.tag, server.short),
        );
        let builds = [
            ("Плеер", player, "app_version", "app_commit"),
            ("Сервер", server, "server_version", "server_commit"),
        ];
        let mut top = panel.b - 60.0;
        for (name, (version, commit), version_id, commit_id) in builds {
            let bottom = top + 22.0;
            self.paint.text(
                name,
                Rect::new(panel.l + 20.0, top, panel.l + 76.0, bottom),
                11.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.muted,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let left = panel.l + 76.0;
            let right = self.draw_link(version_id, &version, (left, top, bottom), p);
            if !commit.is_empty() {
                self.draw_link(commit_id, &commit, (right + 12.0, top, bottom), p);
            }
            top = bottom;
        }
    }
    fn draw_toasts(&mut self, p: Palette, w: f32, h: f32) {
        self.toasts.retain(|(_, at)| at.elapsed().as_secs() < 4);
        let mut y = h - PLAYER_H - 12.0;
        for (text, _) in self.toasts.iter().rev() {
            let weight = DWRITE_FONT_WEIGHT_NORMAL;
            // One line when it fits, else wrapped.
            let text_w = self.paint.measure_text(text, 12.5, weight).ceil() + 1.0;
            let text_w = text_w.clamp(180.0, 380.0);
            let text_h = self.paint.wrapped_height(text, text_w, 12.5).ceil();
            let rect = Rect::new(w - 16.0 - text_w - 24.0, y - text_h - 20.0, w - 16.0, y);
            self.paint.fill_round(rect, 8.0, p.panel);
            self.paint.stroke_round(rect, 8.0, p.border, 1.0);
            self.paint
                .text_wrap(text, rect.inset(12.0, 10.0), 12.5, weight, p.text);
            y = rect.t - 8.0;
        }
    }

    fn draw_clef(&mut self, rect: Rect, _p: Palette) {
        // The brand mark is the PWA icon embedded in the exe — the same art the
        // window icon and the .ico resource come from.
        const BRAND_KEY: u64 = 0;
        if let Some((w, h, rgba)) = brand_icon() {
            self.paint.draw_rgba(BRAND_KEY, rect, (w, h, &rgba), 1.0);
        }
    }

    /// The cover of a track if it is loaded, else start to load it.
    fn cover(&mut self, track: &Track, kind: Kind) -> Option<Cover> {
        let url = track.cover_url.as_deref()?;
        let cover = self.covers.get(url, kind);
        if cover.is_none() && self.covers.begin(url, kind) {
            let (api, config, url) = (self.api.clone(), self.config.clone(), url.to_string());
            let hwnd: isize = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                let image = covers::load(&api, &config, &url, kind).ok();
                send_job(hwnd, Job::Cover(url, kind, image));
                win::wake(hwnd, win::WM_SMP_DATA);
            });
        }
        cover
    }

    fn draw_cover_image(&self, cover: &Cover, rect: Rect, opacity: f32) {
        let (w, h, rgba) = &*cover.image;
        self.paint
            .draw_rgba(cover.key, rect, (*w, *h, rgba), opacity);
    }

    /// Draw the cover, or a note when there is none.
    fn draw_cover(&mut self, p: Palette, track: &Track, kind: Kind, rect: Rect) {
        // The thumbnail stands in until the full cover comes.
        let cover = self.cover(track, kind);
        let cover = cover.or_else(|| self.cover(track, Kind::Thumb));
        if let Some(cover) = cover {
            self.draw_cover_image(&cover, rect, 1.0);
            return;
        }
        self.paint.fill_round(rect, 4.0, p.border_soft);
        let color = p.muted.with_alpha(0.6);
        self.paint.icon(icon::NOTE, rect, rect.w() * 0.42, color);
    }
}
/// Jobs from background threads; drained by the UI timer.
static JOB_QUEUE: std::sync::LazyLock<(
    std::sync::mpsc::Sender<Job>,
    std::sync::Mutex<std::sync::mpsc::Receiver<Job>>,
)> = std::sync::LazyLock::new(|| {
    let (tx, rx) = std::sync::mpsc::channel();
    (tx, std::sync::Mutex::new(rx))
});

fn send_job(_target: isize, job: Job) {
    let _ = JOB_QUEUE.0.send(job);
}

thread_local! {
    /// The PWA icon, decoded once and reused by every brand mark.
    static BRAND_ICON: std::cell::RefCell<Option<CoverImage>> = const { std::cell::RefCell::new(None) };
}

/// The 512 px PWA icon compiled into the exe (same art as the window icon).
static BRAND_PNG: &[u8] = include_bytes!("../../../static/icons/icon-512.png");

fn brand_icon() -> Option<CoverImage> {
    BRAND_ICON.with(|icon| {
        let cached = icon.borrow().clone();
        if cached.is_some() {
            return cached;
        }
        let decoded = image::load_from_memory(BRAND_PNG).ok()?.to_rgba8();
        let (w, h) = (decoded.width(), decoded.height());
        let image = (w, h, decoded.into_raw());
        *icon.borrow_mut() = Some(image.clone());
        Some(image)
    })
}

/// Is the key (virtual-key code) held down right now?
fn key_down(vk: u16) -> bool {
    unsafe {
        windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk as i32) as u16 & 0x8000 != 0
    }
}

/// Copy the selected slice of *text* to the clipboard.
fn copy_selection(text: &str, range: Option<(usize, usize)>) {
    let Some((start, end)) = range else { return };
    let selected: String = text.chars().skip(start).take(end - start).collect();
    write_clipboard_text(&selected);
}

fn write_clipboard_text(text: &str) {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * 2;
        if let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let ptr = GlobalLock(handle) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                let _ = GlobalUnlock(handle);
                let _ = SetClipboardData(
                    CF_UNICODETEXT.0 as u32,
                    windows::Win32::Foundation::HANDLE(handle.0),
                );
            }
        }
        let _ = CloseClipboard();
    }
}

fn read_clipboard_text() -> Option<String> {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
            return None;
        }
        if OpenClipboard(None).is_err() {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok();
        let text = handle.and_then(|handle| {
            let raw = windows::Win32::Foundation::HGLOBAL(handle.0);
            let ptr = GlobalLock(raw) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 4096 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice).replace(['\r', '\n'], " ");
            let _ = GlobalUnlock(raw);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

fn rect_str(key: &str) -> &'static str {
    match key {
        "sort_number" => "number",
        "sort_title" => "title",
        "sort_artist" => "artist",
        _ => "number",
    }
}

/// Track indexes in the order of the list.
fn track_order(tracks: &[Track], key: &str, asc: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&tracks[a], &tracks[b]);
        let ord = match key {
            "title" => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            "artist" => a.artist.to_lowercase().cmp(&b.artist.to_lowercase()),
            _ => a.number.cmp(&b.number),
        };
        if asc {
            ord
        } else {
            ord.reverse()
        }
    });
    order
}

/// Place in the list of the track to play after *current*. *shuffle* is a random
/// number: with it the next track is any one but the current. *len* is not 0.
fn next_index(current: Option<usize>, len: usize, direction: i32, shuffle: Option<i32>) -> usize {
    let len = len as i32;
    let next = match (current, shuffle) {
        (Some(index), Some(random)) if direction > 0 && len > 1 => {
            (index as i32 + 1 + random % (len - 1)) % len
        }
        (Some(index), _) => (index as i32 + direction + len) % len,
        (None, _) => 0,
    };
    next as usize
}

/// The scroll bar thumb of the area *view*, None when the content fits.
fn thumb_rect(view: Rect, content_h: f32, scroll: f32) -> Option<Rect> {
    if content_h <= view.h() {
        return None;
    }
    let h = (view.h() * view.h() / content_h).max(32.0).min(view.h());
    let t = view.t + scroll / (content_h - view.h()) * (view.h() - h);
    Some(Rect::new(view.r - SCROLLBAR_W, t, view.r, t + h))
}

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn format_bytes(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes < MB {
        format!("{} КБ", (bytes / 1024).max(1))
    } else if bytes < 1024 * MB {
        format!("{:.1} МБ", bytes as f64 / MB as f64)
    } else {
        format!("{:.2} ГБ", bytes as f64 / (1024 * MB) as f64)
    }
}

/// The installer runs, but the player is already installed: start that copy when
/// it is not older, else update or remove it.
fn offer_existing(existing: &install::Install) {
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

#[derive(Clone, Copy)]
struct Columns {
    left: f32,
    number_r: f32,
    cover_l: f32,
    title_l: f32,
    title_r: f32,
    album_l: f32,
    album_r: f32,
    year_l: f32,
    year_r: f32,
    format_l: f32,
    format_r: f32,
    bitrate_l: f32,
    bitrate_r: f32,
    sample_l: f32,
    sample_r: f32,
    time_l: f32,
    time_r: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_order_wraps_and_the_topmost_control_gets_the_pointer() {
        let mut controls = Controls::default();
        assert_eq!(controls.next(None, false), None);
        controls.insert("list", Rect::new(0.0, 0.0, 100.0, 100.0));
        controls.insert("button", Rect::new(10.0, 10.0, 20.0, 20.0));
        assert_eq!(controls.at(15.0, 15.0), Some("button"));
        assert_eq!(controls.at(50.0, 50.0), Some("list"));
        assert_eq!(controls.next(Some("button"), false), Some("list"));
        assert_eq!(controls.next(Some("list"), true), Some("button"));
        // The focused control became disabled: start over.
        assert_eq!(controls.next(Some("gone"), false), Some("list"));
    }

    // Catches: a case-sensitive sort, and a wrong order of equal keys.
    #[test]
    fn tracks_sort_by_the_chosen_column_and_keep_the_order_of_equal_ones() {
        let track = |number, title: &str, artist: &str| Track {
            number,
            title: title.to_string(),
            artist: artist.to_string(),
            ..Default::default()
        };
        let tracks = [
            track(3, "весна", "B"),
            track(1, "Arc", "a"),
            track(2, "Бор", "b"),
        ];
        assert_eq!(track_order(&tracks, "number", true), [1, 2, 0]);
        assert_eq!(track_order(&tracks, "number", false), [0, 2, 1]);
        assert_eq!(track_order(&tracks, "title", true), [1, 2, 0]);
        assert_eq!(track_order(&tracks, "artist", true), [1, 0, 2]);
        assert_eq!(track_order(&tracks, "artist", false), [0, 2, 1]);
    }

    #[test]
    fn the_next_track_wraps_and_shuffle_never_repeats_the_current_one() {
        assert_eq!(next_index(None, 3, -1, None), 0);
        assert_eq!(next_index(Some(2), 3, 1, None), 0);
        assert_eq!(next_index(Some(0), 3, -1, None), 2);
        for random in 0..10 {
            assert_ne!(next_index(Some(1), 3, 1, Some(random)), 1);
            // Back goes back also in shuffle.
            assert_eq!(next_index(Some(1), 3, -1, Some(random)), 0);
            assert_eq!(next_index(Some(0), 1, 1, Some(random)), 0);
        }
    }

    #[test]
    fn the_scroll_thumb_stays_inside_the_view() {
        let view = Rect::new(0.0, 100.0, 50.0, 300.0);
        assert!(thumb_rect(view, 200.0, 0.0).is_none());
        let top = thumb_rect(view, 400.0, 0.0).expect("a thumb");
        assert_eq!((top.t, top.b), (100.0, 200.0));
        let end = thumb_rect(view, 400.0, 200.0).expect("a thumb");
        assert_eq!((end.t, end.b), (200.0, 300.0));
        // A very long list: the thumb is still big enough to grab.
        let long = thumb_rect(view, 100_000.0, 99_800.0).expect("a thumb");
        assert_eq!((long.h(), long.b), (32.0, 300.0));
    }

    #[test]
    fn times_and_sizes_are_readable() {
        assert_eq!(format_time(-1.0), "0:00");
        assert_eq!(format_time(65.9), "1:05");
        assert_eq!(format_time(3661.0), "61:01");
        assert_eq!(format_bytes(0), "1 КБ");
        assert_eq!(format_bytes(1024 * 1024 * 3 / 2), "1.5 МБ");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 ГБ");
    }
}
