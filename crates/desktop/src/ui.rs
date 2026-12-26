//! The window: state machine over screens (install / login / library /
//! settings), the D2D layout following the PWA, and the background jobs.

use crate::api::{Api, Playlist, Track};
use crate::audio::AudioEngine;
use crate::auth;
use crate::config::Config;
use crate::install;
use crate::paint::{Color, Paint, Rect};
use crate::paths;
use crate::theme::{self, Palette};
use crate::update;
use crate::win;
use crate::{validate, widgets};
use anyhow::Result;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetMessageW, PostQuitMessage, TranslateMessage, MSG,
};

const ROW_H: f32 = 52.0;
const TOPBAR_H: f32 = 48.0;
const PLAYER_H: f32 = 84.0;
const HEAD_H: f32 = 30.0;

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
    UpdateCheck(Option<update::Release>),
    UpdateError(String),
    UpdateDownloaded,
    UpdateFailed(String),
    CacheDone(Track, Result<u64>),
    /// The audio file is on disk now; the UI starts playback on its own thread.
    TrackReady(PathBuf, f64),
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
    install_dir_focused: bool,
    /// Mouse drag inside the focused path field selects text.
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
    caret_blink: Option<std::time::Instant>,
    /// A system modal dialog is open on this thread: do not present frames,
    /// the nested dialog loop repaints us and a D2D Present would block the
    /// dialog (and the dialog's own swapchain).
    modal_open: bool,
    /// The Browse button was pressed: the folder picker runs from the
    /// message loop, not from inside the window procedure (a modal shell
    /// dialog shown from a WndProc re-enters the window code on the stack).
    pending_browse: bool,

    // login screen
    domain_input: String,
    login_pending: bool,
    logged_in_email: Option<String>,
    login_error: Option<String>,

    // library
    playlists: Vec<Playlist>,
    playlist_id: i64,
    tracks: Vec<Track>,
    sorted: Vec<usize>,
    selected: Option<i64>,
    hover: Option<i64>,
    scroll: f32,
    loaded: bool,
    loading: bool,
    error: Option<String>,

    // player
    playing: bool,
    current_track: Option<i64>,
    volume_drag: bool,
    seek_drag: bool,
    cache_busy: Option<i64>,

    // ui bits
    settings_open: bool,
    update_available: Option<update::Release>,
    update_state: UpdateState,
    toasts: Vec<(String, std::time::Instant)>,
    version: (String, String),
    cover_keys: HashMap<String, u64>,
    next_cover_key: u64,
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

#[derive(Clone)]
struct Layout {
    topbar: Rect,
    list: Rect,
    head: Rect,
    player: Rect,
    seek: Rect,
    volume: Rect,
    buttons: HashMap<&'static str, Rect>,
    rows: Vec<(i64, Rect)>,
    settings: Rect,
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
            buttons: HashMap::new(),
            rows: Vec::new(),
            settings: Layout::empty(),
        }
    }
}

pub fn run(version: &str, commit: &str) -> Result<()> {
    win::use_per_monitor_dpi();
    let _ = brand_icon();
    // A `.old` from the previous update is free to go now; a leftover `.new`
    // from an interrupted start is applied and the new exe takes over.
    update::cleanup_old_exe();
    update::resume_pending_swap();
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
    let _ = &config;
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
    win::set_window_icon(hwnd);
    // Title bar in the app's own colours (Win11) or the dark-mode attribute
    // (Win10), the same pair of attributes mainstream apps set.
    let (dark_now, caption, caption_text) = theme::titlebar_colors(&config.theme);
    win::apply_titlebar_theme(hwnd, dark_now, caption, caption_text);

    let api = Arc::new(Api::new(&config));
    let audio = AudioEngine::new();
    audio.set_volume(config.volume);

    let app = App {
        hwnd,
        paint: Paint::new()?,
        config: config.clone(),
        api,
        audio,
        screen,
        install_dir: default_install_dir_text(),
        install_cursor: widgets::TextCursor::new(),
        install_dir_focused: false,
        text_select_drag: false,
        last_field_click: None,
        install_path_check: validate::validate(&default_install_dir_text()),
        desktop_shortcut: true,
        installing: false,
        install_error: None,
        hover_control: None,
        pressed_control: None,
        caret_blink: None,
        modal_open: false,
        pending_browse: false,
        domain_input: config.domain.clone(),
        login_pending: false,
        logged_in_email: None,
        login_error: None,
        playlists: Vec::new(),
        playlist_id: config.last_playlist.unwrap_or(0),
        tracks: Vec::new(),
        sorted: Vec::new(),
        selected: None,
        hover: None,
        scroll: 0.0,
        loaded: false,
        loading: false,
        error: None,
        playing: false,
        current_track: None,
        volume_drag: false,
        seek_drag: false,
        cache_busy: None,
        settings_open: false,
        update_available: None,
        update_state: UpdateState::Idle,
        toasts: Vec::new(),
        version: (version.to_string(), commit.to_string()),
        cover_keys: HashMap::new(),
        next_cover_key: 1,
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
                app.borrow_mut().modal_open = true;
                let picked = crate::picker::pick_folder(hwnd, "Выберите папку установки", &initial);
                app.borrow_mut().modal_open = false;
                app.borrow_mut().browse_for_folder(picked);
            }
        }
    }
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
            app.borrow_mut().paint_frame();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_SIZE => {
            let mut app = app.borrow_mut();
            let (w, h) = win::client_size(hwnd);
            app.paint.resize(w, h);
            app.layout = Layout::new();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE => {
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
            app.borrow_mut().on_mouse_move(x, y);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lparam);
            app.borrow_mut().on_click(x, y);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK => {
            let (x, y) = lparam_xy(lparam);
            app.borrow_mut().on_click(x, y);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP => {
            let deferred = app.borrow_mut().on_mouse_up();
            if let Some(DeferredAction::BrowseFolder) = deferred {
                app.borrow_mut().pending_browse = true;
            }
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xffff) as i16 as f32;
            app.borrow_mut().on_wheel(delta / 120.0);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_CHAR => {
            let ch = char::from_u32(wparam.0 as u32);
            app.borrow_mut().on_char(ch, lparam);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            let over_field = app.borrow_mut().on_right_click(x, y);
            if over_field {
                let hwnd_main = app.borrow().hwnd;
                // lparam is already in physical client pixels, which is what
                // ClientToScreen and the popup menu expect on a DPI-aware window.
                let point = win::client_to_screen(hwnd_main, x as i32, y as i32);
                let command = show_field_menu(hwnd_main, point.0, point.1);
                if let Some(command) = command {
                    app.borrow_mut().apply_field_command(command);
                }
            }
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN => {
            app.borrow_mut().on_key(wparam.0 as u16);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMER => {
            app.borrow_mut().on_timer();
            LRESULT(0)
        }
        win::WM_SMP_WAKE | win::WM_SMP_DATA => {
            app.borrow_mut().on_timer();
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_DPICHANGED => {
            app.borrow_mut().scale = win::dpi_scale(hwnd);
            app.borrow_mut().paint.drop_target();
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

/// Commands of the text field's right-click menu.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FieldCommand {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Show the native text-field context menu at screen (*x*, *y*). The menu is
/// the standard Windows popup; the caller applies the chosen command.
fn show_field_menu(hwnd: HWND, x: i32, y: i32) -> Option<FieldCommand> {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenuEx, MF_SEPARATOR, MF_STRING,
        TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    };
    const ID_CUT: usize = 1;
    const ID_COPY: usize = 2;
    const ID_PASTE: usize = 3;
    const ID_SELECT_ALL: usize = 4;
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, ID_CUT, windows::core::w!("Вырезать"));
        let _ = AppendMenuW(menu, MF_STRING, ID_COPY, windows::core::w!("Копировать"));
        let _ = AppendMenuW(menu, MF_STRING, ID_PASTE, windows::core::w!("Вставить"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            ID_SELECT_ALL,
            windows::core::w!("Выделить всё"),
        );
        let command = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN).0,
            x,
            y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        match command.0 as usize {
            ID_CUT => Some(FieldCommand::Cut),
            ID_COPY => Some(FieldCommand::Copy),
            ID_PASTE => Some(FieldCommand::Paste),
            ID_SELECT_ALL => Some(FieldCommand::SelectAll),
            _ => None,
        }
    }
}

/// Actions that cannot run while the `App` is borrowed (they open modal
/// system dialogs with their own message loop).
#[derive(Clone, Copy, PartialEq)]
enum DeferredAction {
    BrowseFolder,
}

/// The default install folder as text for the field.
fn default_install_dir_text() -> String {
    paths::default_install_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Decoded cover pixels (width, height, RGBA).
type CoverImage = (u32, u32, Vec<u8>);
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
            self.screen = Screen::Login;
            return;
        }
        self.screen = Screen::Library;
        if let Some(token) = self.config.plain_token() {
            if let Some(claims) = auth::decode_claims(&token) {
                if auth::is_expired(&claims, chrono::Utc::now().timestamp()) {
                    self.login_error = Some("Сессия истекла. Войдите снова.".to_string());
                    self.screen = Screen::Login;
                    return;
                }
                self.logged_in_email = claims.email;
            }
        }
        self.api.apply(&self.config);
        self.start_reload();
        self.start_version_fetch();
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
                .map(|r| Job::Playlists(r.playlists, r.sync_available, r.main_playlist))
                .unwrap_or_else(|e| Job::Playlists(Vec::new(), false, Some(e.to_string())));
            send_job(hwnd, payload);
            win::wake(hwnd, win::WM_SMP_DATA);
        });
    }

    fn start_version_fetch(&mut self) {
        // Own build: the server's /api/version is the container version, so
        // the badge shows this exe's build, like the host utility.
        self.version = (
            update::current_version().to_string(),
            update::commit().to_string(),
        );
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
                    if let Some(message) = err {
                        if message.contains("UNAUTHORIZED") {
                            self.require_login();
                            continue;
                        }
                    }
                    self.playlists = list;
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
                    if id == self.playlist_id {
                        self.tracks = tracks;
                        self.rebuild_sorted();
                        self.restore_position();
                    }
                }
                Job::TracksFailed(message) => {
                    self.loading = false;
                    if message.contains("UNAUTHORIZED") {
                        self.require_login();
                    } else {
                        self.error = Some(message);
                    }
                }
                Job::TokenChanged => {
                    self.config = Config::load_default();
                    self.api.apply(&self.config);
                    self.after_install_or_login();
                }
                Job::UpdateCheck(release) => {
                    self.update_state = UpdateState::Idle;
                    self.last_update_check = std::time::Instant::now();
                    match release {
                        Some(release)
                            if update::is_newer(&release.version, update::current_version()) =>
                        {
                            self.update_available = Some(release);
                        }
                        _ => self.update_available = None,
                    }
                }
                Job::UpdateError(message) => {
                    self.update_state = UpdateState::Idle;
                    self.toast(format!("Не удалось проверить обновления: {message}"));
                }
                Job::UpdateDownloaded => {
                    self.update_state = UpdateState::Idle;
                    self.restart_into_update();
                }
                Job::UpdateFailed(message) => {
                    self.update_state = UpdateState::Idle;
                    self.toast(format!("Не удалось скачать обновление: {message}"));
                }
                Job::CacheDone(track, result) => {
                    self.cache_busy = None;
                    if let Err(err) = result {
                        self.toast(format!("Не удалось сохранить трек: {err}"));
                    } else {
                        let _ = &track;
                    }
                }
                Job::TrackReady(path, start_s) => {
                    self.audio.play(path, start_s);
                    self.playing = true;
                }
            }
        }
        if need_reload {
            self.load_tracks();
        }
    }

    fn require_login(&mut self) {
        self.config.clear_token();
        let _ = self.config.save();
        self.api.apply(&self.config);
        self.logged_in_email = None;
        self.screen = Screen::Login;
        self.login_error = Some("Сессия истекла. Войдите снова.".to_string());
        self.login_pending = false;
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
        let mut order: Vec<usize> = (0..self.tracks.len()).collect();
        let asc = self.config.sort_dir != "desc";
        let key = self.config.sort.as_str();
        order.sort_by(|&a, &b| {
            let ord = match key {
                "title" => {
                    let x = self.tracks[a].title.to_lowercase();
                    let y = self.tracks[b].title.to_lowercase();
                    x.cmp(&y)
                }
                "artist" => {
                    let x = self.tracks[a].artist.to_lowercase();
                    let y = self.tracks[b].artist.to_lowercase();
                    x.cmp(&y)
                }
                _ => self.tracks[a].number.cmp(&self.tracks[b].number),
            };
            if asc {
                ord
            } else {
                ord.reverse()
            }
        });
        self.sorted = order;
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
        // Remember where the user stopped before the window goes away.
        self.persist_playback();
        let _ = self.config.save();
        if self.playing {
            self.audio.stop();
        }
    }

    fn persist_playback(&mut self) {
        if let Some(track_id) = self.current_track {
            let position = self.audio.shared.position_s();
            self.config
                .remember_playback(self.playlist_id, track_id, position);
        }
    }

    // ---------------- input ----------------

    fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.mouse = (x / self.scale, y / self.scale);
        let (mx, my) = self.mouse;
        if self.seek_drag {
            if let Some(track) = self.current() {
                let duration = track
                    .duration_s
                    .unwrap_or_else(|| self.audio.shared.duration_s());
                if duration > 0.0 && self.layout.seek.w() > 0.0 {
                    let ratio = ((mx - self.layout.seek.l) / self.layout.seek.w()).clamp(0.0, 1.0);
                    let at = ratio as f64 * duration;
                    let path = self.cache_path_for(&track);
                    self.audio.seek(path, at);
                }
            }
        }
        if self.volume_drag && self.layout.volume.w() > 0.0 {
            let ratio = ((mx - self.layout.volume.l) / self.layout.volume.w()).clamp(0.0, 1.0);
            self.set_volume(ratio);
        }
        // Dragging inside the focused path field extends the selection.
        if self.text_select_drag && self.install_dir_focused {
            let text_rect = self
                .layout
                .buttons
                .get("install_dir_text")
                .copied()
                .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
            let rel_x = mx - text_rect.l + self.install_cursor.scroll_x;
            self.install_cursor.drag_to(
                &self.paint,
                &self.install_dir,
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                rel_x,
            );
            self.caret_blink = Some(std::time::Instant::now());
        }
        // Hover row.
        self.hover = None;
        for (id, rect) in &self.layout.rows {
            if rect.contains(mx, my) {
                self.hover = Some(*id);
                break;
            }
        }
        // Hover control: the topmost named button under the pointer.
        self.hover_control = self
            .layout
            .buttons
            .iter()
            .find(|(_, rect)| rect.contains(mx, my))
            .map(|(id, _)| *id);
        self.invalidate();
    }

    /// Mouse button pressed: remember what was hit so the control draws pressed.
    fn on_mouse_down(&mut self) {
        let (mx, my) = self.mouse;
        self.pressed_control = self
            .layout
            .buttons
            .iter()
            .find(|(_, rect)| rect.contains(mx, my))
            .map(|(id, _)| *id);
        if self.screen == Screen::Install {
            let over_field = self
                .layout
                .buttons
                .get("install_dir")
                .map(|r| r.contains(mx, my))
                .unwrap_or(false);
            if over_field {
                self.install_dir_focused = true;
                self.caret_blink = Some(std::time::Instant::now());
                // Caret goes to the clicked character; a second press within
                // the double-click time selects the word under the pointer.
                let text_rect = self
                    .layout
                    .buttons
                    .get("install_dir_text")
                    .copied()
                    .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
                let rel_x = mx - text_rect.l + self.install_cursor.scroll_x;
                let double = self
                    .last_field_click
                    .map(|at| at.elapsed().as_millis() <= 400)
                    .unwrap_or(false);
                self.last_field_click = Some(std::time::Instant::now());
                if double {
                    let index = self.install_cursor.index_from_x(
                        &self.paint,
                        &self.install_dir,
                        13.0,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        rel_x,
                    );
                    self.install_cursor.select_word_at(&self.install_dir, index);
                    self.text_select_drag = false;
                } else {
                    let mut cursor = self.install_cursor.clone();
                    cursor.set_from_click(
                        &self.paint,
                        &self.install_dir,
                        13.0,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        rel_x,
                    );
                    cursor.begin_selection();
                    self.install_cursor = cursor;
                    self.text_select_drag = true;
                }
                self.invalidate();
                return;
            }
            // Any other press on the dialog blurs the field.
            self.install_dir_focused = false;
            self.text_select_drag = false;
        }
        self.invalidate();
    }

    /// Take the pending Browse request (cleared when read).
    fn take_pending_browse(&mut self) -> Option<(HWND, String)> {
        if !self.pending_browse {
            return None;
        }
        self.pending_browse = false;
        Some((self.hwnd, self.install_dir.clone()))
    }

    /// Right-click in a text field: focus it and report whether the click was
    /// inside one (the caller then shows the context menu).
    fn on_right_click(&mut self, x: f32, y: f32) -> bool {
        let (mx, my) = (x / self.scale, y / self.scale);
        self.mouse = (mx, my);
        if self.screen == Screen::Install {
            let over_field = self
                .layout
                .buttons
                .get("install_dir")
                .map(|r| r.contains(mx, my))
                .unwrap_or(false);
            if over_field {
                self.install_dir_focused = true;
                self.caret_blink = Some(std::time::Instant::now());
                self.invalidate();
                return true;
            }
        }
        false
    }

    /// Apply a command picked in the text field's context menu.
    fn apply_field_command(&mut self, command: FieldCommand) {
        if self.screen != Screen::Install || !self.install_dir_focused {
            return;
        }
        let selection = self.install_cursor.selection(&self.install_dir);
        match command {
            FieldCommand::Cut => {
                copy_selection(&self.install_dir, selection);
                if self.install_cursor.delete_selection(&mut self.install_dir) {
                    self.revalidate_install_path();
                }
            }
            FieldCommand::Copy => copy_selection(&self.install_dir, selection),
            FieldCommand::Paste => {
                if let Some(text) = read_clipboard_text() {
                    self.install_cursor.insert_str(&mut self.install_dir, &text);
                    self.revalidate_install_path();
                }
            }
            FieldCommand::SelectAll => self.install_cursor.select_all(&self.install_dir),
        }
        self.caret_blink = Some(std::time::Instant::now());
        self.invalidate();
    }

    /// Mouse button released: fire the control's action at release time, the
    /// way native buttons do, so a press can be cancelled by dragging off.
    /// Returns an action that must run after the App borrow is released (the
    /// modal folder picker pumps messages, and a borrowed App would panic
    /// when the window repaints inside the dialog).
    fn on_mouse_up(&mut self) -> Option<DeferredAction> {
        let released = self.pressed_control.take();
        let (mx, my) = self.mouse;
        let mut deferred = None;
        if let Some(id) = released {
            if let Some(rect) = self.layout.buttons.get(id).copied() {
                if rect.contains(mx, my) {
                    deferred = self.activate_control(id);
                }
            }
        }
        self.seek_drag = false;
        self.volume_drag = false;
        self.text_select_drag = false;
        self.invalidate();
        deferred
    }

    /// Fire the action of a named control (shared by click and release paths).
    fn activate_control(&mut self, id: &'static str) -> Option<DeferredAction> {
        let mut deferred = None;
        match self.screen {
            Screen::Install => match id {
                "dialog_ok" => {
                    if !self.installing && self.install_path_check.is_ok() {
                        self.do_install();
                    }
                }
                "browse" => {
                    if !self.installing {
                        deferred = Some(DeferredAction::BrowseFolder);
                    }
                }
                "desktop_toggle" => {
                    if !self.installing {
                        self.desktop_shortcut = !self.desktop_shortcut;
                    }
                }
                "install_dir" => {
                    self.install_dir_focused = true;
                    self.caret_blink = Some(std::time::Instant::now());
                }
                _ => {}
            },
            Screen::Login => {
                if id == "login_submit" {
                    self.do_login();
                }
            }
            Screen::Library => self.activate_library_control(id),
        }
        self.invalidate();
        deferred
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
            if self.current_track.is_some() {
                self.audio.resume();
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
        let len = self.sorted.len() as i32;
        let next = match current_index {
            Some(index) => (index as i32 + direction + len) % len,
            None => 0,
        };
        let id = self.tracks[self.sorted[next as usize]].id;
        self.play_track(id, 0.0);
    }

    fn on_click(&mut self, x: f32, y: f32) {
        let (mx, my) = (x / self.scale, y / self.scale);
        self.mouse = (mx, my);
        // On the library screen the clickable surface is a mix of rows,
        // sliders and small buttons, so it keeps the direct click path; the
        // install/login screens go through the press/release control flow.
        if self.screen == Screen::Library {
            self.click_library(mx, my);
        } else {
            self.on_mouse_down();
        }
        self.invalidate();
    }

    /// Actions of the named controls on the library screen (the rest of the
    /// library interactions stay in `click_library`).
    fn activate_library_control(&mut self, id: &'static str) {
        match id {
            "settings" => self.settings_open = true,
            "theme" => self.toggle_theme(),
            "update" => self.click_update(),
            _ => {}
        }
    }

    /// Show the native folder picker and sync the result back into the field.
    /// Called without an active App borrow: the dialog pumps messages, and a
    /// borrow held across it would panic when the window repaints.
    fn browse_for_folder(&mut self, picked: Option<PathBuf>) {
        if let Some(dir) = picked {
            self.install_dir = dir.to_string_lossy().to_string();
            self.install_cursor.clamp_to(&self.install_dir);
            self.install_path_check = validate::validate(&self.install_dir);
            self.install_error = None;
        }
    }

    /// Re-run the validation after the field text changed.
    fn revalidate_install_path(&mut self) {
        self.install_path_check = validate::validate(&self.install_dir);
    }

    fn do_install(&mut self) {
        self.installing = true;
        if self.install_dir.trim().is_empty() {
            self.install_dir = paths::default_install_dir()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
        }
        let dir = paths::tidy_path(&self.install_dir);
        let version = update::current_version().to_string();
        match install::install_into(&dir, &version) {
            Ok(exe) => {
                if self.desktop_shortcut {
                    let _ = install::create_desktop_shortcut(&dir, &exe);
                }
                self.toast("Soundmini Player установлен".to_string());
                // Restart from the installed folder once this process is gone:
                // the new copy would otherwise hit the single-instance mutex.
                spawn_after_exit(&exe);
                self.on_close();
                unsafe { PostQuitMessage(0) };
            }
            Err(err) => {
                self.installing = false;
                self.install_error = Some(err.to_string());
            }
        }
    }

    fn do_login(&mut self) {
        let domain = self
            .domain_input
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        if domain.is_empty() {
            self.login_error = Some("Укажите домен сервиса".to_string());
            return;
        }
        self.config.domain = domain.clone();
        let _ = self.config.save();
        self.api.apply(&self.config);
        self.login_error = None;
        self.login_pending = true;

        // The browser opens the sitehub callback; Access returns the token
        // through `soundmini://callback`, handled by `--uri`.
        let state = nonce();
        let url = auth::login_url(&domain, &state);
        let _ = unsafe {
            windows::Win32::UI::Shell::ShellExecuteW(
                None,
                windows::core::w!("open"),
                windows::core::PCWSTR(wide_u16(&url).as_ptr()),
                windows::core::PCWSTR::null(),
                windows::core::PCWSTR::null(),
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            )
        };
        self.swing_to_login();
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

    fn click_library(&mut self, mx: f32, my: f32) {
        // Settings panel overlay first.
        if self.settings_open {
            if let Some(rect) = self.layout.buttons.get("settings_close") {
                if rect.contains(mx, my) {
                    self.settings_open = false;
                    return;
                }
            }
            if let Some(rect) = self.layout.buttons.get("logout") {
                if rect.contains(mx, my) {
                    self.logout();
                    return;
                }
            }
            if let Some(rect) = self.layout.buttons.get("clear_cache") {
                if rect.contains(mx, my) {
                    if let Ok(dir) = paths::cache_dir() {
                        let _ = crate::api::clear_cache(&dir);
                    }
                    self.toast("Кэш очищен".to_string());
                    return;
                }
            }
            if let Some(rect) = self.layout.buttons.get("theme_cycle") {
                if rect.contains(mx, my) {
                    self.toggle_theme();
                    return;
                }
            }
            if let Some(rect) = self.layout.buttons.get("domain_edit") {
                if rect.contains(mx, my) {
                    // Changing the domain requires a re-login.
                    self.screen = Screen::Login;
                    self.settings_open = false;
                    self.domain_input = self.config.domain.clone();
                    return;
                }
            }
            return;
        }

        // Top bar buttons.
        if let Some(rect) = self.layout.buttons.get("settings") {
            if rect.contains(mx, my) {
                self.settings_open = true;
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("theme") {
            if rect.contains(mx, my) {
                self.toggle_theme();
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("refresh") {
            if rect.contains(mx, my) {
                self.start_reload();
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("update") {
            if rect.contains(mx, my) {
                self.click_update();
                return;
            }
        }
        for (key, sort) in [
            ("sort_number", "number"),
            ("sort_title", "title"),
            ("sort_artist", "artist"),
        ] {
            if let Some(rect) = self.layout.buttons.get(key) {
                if rect.contains(mx, my) {
                    self.config.sort = sort.to_string();
                    let _ = self.config.save();
                    self.rebuild_sorted();
                    return;
                }
            }
        }
        if let Some(rect) = self.layout.buttons.get("sort_dir") {
            if rect.contains(mx, my) {
                self.config.sort_dir = if self.config.sort_dir == "asc" {
                    "desc".into()
                } else {
                    "asc".into()
                };
                let _ = self.config.save();
                self.rebuild_sorted();
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("playlist") {
            if rect.contains(mx, my) {
                // Cycle playlists with the picker.
                if !self.playlists.is_empty() {
                    let index = self
                        .playlists
                        .iter()
                        .position(|p| p.id == self.playlist_id)
                        .unwrap_or(0);
                    let next = self.playlists[(index + 1) % self.playlists.len()].id;
                    self.switch_playlist(next);
                }
                return;
            }
        }

        // Player bar.
        if let Some(rect) = self.layout.buttons.get("play") {
            if rect.contains(mx, my) {
                self.toggle_play();
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("prev") {
            if rect.contains(mx, my) {
                self.next_track(-1);
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("next") {
            if rect.contains(mx, my) {
                self.next_track(1);
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("repeat") {
            if rect.contains(mx, my) {
                self.config.repeat = match self.config.repeat.as_str() {
                    "off" => "all".into(),
                    "all" => "one".into(),
                    _ => "off".into(),
                };
                let _ = self.config.save();
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("shuffle") {
            if rect.contains(mx, my) {
                self.config.shuffle = !self.config.shuffle;
                let _ = self.config.save();
                return;
            }
        }
        if let Some(rect) = self.layout.buttons.get("mute") {
            if rect.contains(mx, my) {
                if self.config.muted || self.config.volume <= 0.001 {
                    self.config.muted = false;
                    if self.config.volume <= 0.001 {
                        self.config.volume = 1.0;
                    }
                } else {
                    self.config.muted = true;
                }
                self.audio.set_volume(if self.config.muted {
                    0.0
                } else {
                    self.config.volume
                });
                let _ = self.config.save();
                return;
            }
        }
        if self.layout.seek.contains(mx, my) {
            self.seek_drag = true;
            if let Some(track) = self.current() {
                let duration = track
                    .duration_s
                    .unwrap_or_else(|| self.audio.shared.duration_s());
                if duration > 0.0 {
                    let ratio = ((mx - self.layout.seek.l) / self.layout.seek.w()).clamp(0.0, 1.0);
                    let at = ratio as f64 * duration;
                    let path = self.cache_path_for(&track);
                    self.audio.seek(path, at);
                }
            }
            return;
        }
        if self.layout.volume.contains(mx, my) {
            self.volume_drag = true;
            let ratio = ((mx - self.layout.volume.l) / self.layout.volume.w()).clamp(0.0, 1.0);
            self.set_volume(ratio);
            return;
        }

        // Rows.
        for (id, rect) in &self.layout.rows {
            if rect.contains(mx, my) {
                let id = *id;
                let same = self.current_track == Some(id);
                if same && self.playing {
                    self.toggle_play();
                } else if same {
                    self.playing = true;
                    self.audio.resume();
                } else {
                    self.play_track(id, 0.0);
                }
                return;
            }
        }
    }

    fn click_update(&mut self) {
        if self.update_state != UpdateState::Idle {
            return;
        }
        let Some(release) = self.update_available.clone() else {
            self.start_update_check();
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
        self.settings_open = false;
        self.screen = Screen::Login;
        self.login_error = None;
        self.domain_input = self.config.domain.clone();
    }

    fn run_update(&mut self) {
        // Downloaded and swapped: restart. Music stops exactly here (a pause
        // before closing), the new exe starts and restores the position.
        self.persist_playback();
        let _ = self.config.save();
        self.audio.stop();
        if update::swap_in_new_exe() {
            let _ = update::restart();
        } else {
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
        self.scroll = 0.0;
        self.load_tracks();
    }

    fn toggle_theme(&mut self) {
        let next = theme::cycle(&self.config.theme);
        self.config.theme = next.to_string();
        let _ = self.config.save();
        self.apply_titlebar_theme();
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
        let list_h = self.layout.list.h();
        let content_h = self.sorted.len() as f32 * ROW_H;
        let max_scroll = (content_h - list_h).max(0.0);
        self.scroll = (self.scroll - lines * (ROW_H * 0.8)).clamp(0.0, max_scroll);
        self.invalidate();
    }

    fn on_char(&mut self, ch: Option<char>, _lparam: LPARAM) {
        let Some(ch) = ch else { return };
        if ch.is_control() {
            return;
        }
        if self.screen == Screen::Install && self.install_dir_focused {
            self.install_cursor.insert_char(&mut self.install_dir, ch);
            self.revalidate_install_path();
            self.caret_blink = Some(std::time::Instant::now());
            self.invalidate();
            return;
        }
        if self.screen == Screen::Login {
            if ch == '\u{8}' {
                self.domain_input.pop();
            } else {
                self.domain_input.push(ch);
            }
            self.invalidate();
        }
    }

    fn on_key(&mut self, vk: u16) {
        // Keyboard editing for the focused path field (cursor keys, selection,
        // Ctrl+A/C/V, Backspace/Delete).
        if self.screen == Screen::Install && self.install_dir_focused && self.edit_field_key(vk) {
            self.invalidate();
            return;
        }
        match vk {
            0x0D => {
                if self.screen == Screen::Login {
                    self.do_login();
                } else if self.screen == Screen::Install
                    && !self.install_dir_focused
                    && self.install_path_check.is_ok()
                {
                    self.do_install();
                }
            }
            0x1B => {
                if self.settings_open {
                    self.settings_open = false;
                } else if self.install_dir_focused {
                    self.install_dir_focused = false;
                }
            }
            0x09 => {
                if self.screen == Screen::Install {
                    self.install_dir_focused = !self.install_dir_focused;
                }
            }
            0x20 if self.screen == Screen::Library && !self.settings_open => {
                self.toggle_play();
            }
            _ => {}
        }
        self.invalidate();
    }

    /// Handle a key while the install path field is focused. Returns true when
    /// the key was consumed.
    fn edit_field_key(&mut self, vk: u16) -> bool {
        let ctrl = key_down(0x11);
        let shift = key_down(0x10);
        let mut changed = false;
        match vk {
            0x08 => changed = self.install_cursor.backspace(&mut self.install_dir, ctrl),
            0x2E => changed = self.install_cursor.delete_forward(&mut self.install_dir),
            0x25 => self.install_cursor.move_left(&self.install_dir, shift),
            0x27 => self.install_cursor.move_right(&self.install_dir, shift),
            0x24 => self.install_cursor.move_home(shift),
            0x23 => self.install_cursor.move_end(&self.install_dir, shift),
            _ if ctrl && vk == b'A' as u16 => self.install_cursor.select_all(&self.install_dir),
            _ if ctrl && vk == b'C' as u16 => copy_selection(
                &self.install_dir,
                self.install_cursor.selection(&self.install_dir),
            ),
            _ if ctrl && vk == b'X' as u16 => {
                copy_selection(
                    &self.install_dir,
                    self.install_cursor.selection(&self.install_dir),
                );
                changed = self.install_cursor.delete_selection(&mut self.install_dir);
            }
            _ if ctrl && vk == b'V' as u16 => {
                if let Some(text) = read_clipboard_text() {
                    self.install_cursor.insert_str(&mut self.install_dir, &text);
                    changed = true;
                }
            }
            _ => return false,
        }
        if changed {
            self.revalidate_install_path();
        }
        self.caret_blink = Some(std::time::Instant::now());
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
        if self.modal_open {
            // A modal system dialog owns the screen: keep our frame as it is.
            return;
        }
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
        self.paint.end();
    }

    /// State of one named control for the current hover/pressed flags.
    fn control_state(&self, id: &'static str, enabled: bool) -> widgets::State {
        widgets::State::from_flags(
            self.hover_control == Some(id),
            self.pressed_control == Some(id),
            enabled,
        )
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
        self.paint.text(
            "Установка только для текущего пользователя, без прав администратора",
            Rect::new(card.l + 78.0, card.t + 48.0, card.r - 24.0, card.t + 70.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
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
        let browse_w = 92.0;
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
        let blink_on = self
            .caret_blink
            .map(|at| at.elapsed().as_millis() % 1060 < 620)
            .unwrap_or(true);
        let text_rect = widgets::text_field(
            &self.paint,
            &p,
            field_rect,
            &widgets::FieldState {
                text: &self.install_dir,
                placeholder: "C:\\Users\\Имя\\AppData\\Local\\Programs\\Soundmini Player",
                focused: self.install_dir_focused,
                error: path_error,
                blink_on,
                font_size: 13.0,
            },
            &mut self.install_cursor,
        );
        self.layout.buttons.insert("install_dir", field_rect);
        self.layout.buttons.insert("install_dir_text", text_rect);

        let browse_state = self.control_state("browse", !self.installing);
        widgets::button(
            &self.paint,
            &p,
            browse_rect,
            "Обзор…",
            widgets::Variant::Default,
            browse_state,
            13.0,
        );
        self.layout.buttons.insert("browse", browse_rect);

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
        self.layout.buttons.insert("desktop_toggle", checkbox_rect);
        self.paint.text(
            "Ярлыки в меню «Пуск» и деинсталлятор создаются всегда.",
            Rect::new(card.l + 24.0, card.t + 240.0, card.r - 24.0, card.t + 260.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );

        // Install button: disabled while installing or while the path is bad.
        let can_install = !self.installing && self.install_path_check.is_ok();
        let ok_rect = Rect::new(card.r - 194.0, card.b - 60.0, card.r - 24.0, card.b - 20.0);
        let ok_state = self.control_state("dialog_ok", can_install);
        let ok_label = if self.installing {
            "Установка…"
        } else {
            "Установить"
        };
        widgets::button(
            &self.paint,
            &p,
            ok_rect,
            ok_label,
            widgets::Variant::Accent,
            ok_state,
            14.0,
        );
        if can_install {
            self.layout.buttons.insert("dialog_ok", ok_rect);
        }
        if self.installing {
            let bar = Rect::new(card.l + 24.0, card.b - 54.0, card.r - 214.0, card.b - 46.0);
            self.paint.fill_round(bar, 4.0, p.track);
            let t = (std::time::Instant::now().elapsed().as_secs_f32() * 0.8).fract();
            let fill = Rect::new(
                bar.l + (bar.w() - 80.0) * t,
                bar.t,
                bar.l + (bar.w() - 80.0) * t + 80.0,
                bar.b,
            );
            self.paint.fill_round(fill, 4.0, p.accent);
        }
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
        self.paint.text(
            "Войдите через браузер, чтобы получить доступ к библиотеке",
            Rect::new(card.l + 76.0, card.t + 48.0, card.r - 24.0, card.t + 70.0),
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let label = Rect::new(card.l + 24.0, card.t + 96.0, card.r - 24.0, card.t + 116.0);
        self.paint.text(
            "Домен сервиса",
            label,
            12.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let field = Rect::new(card.l + 24.0, card.t + 120.0, card.r - 24.0, card.t + 158.0);
        self.paint.fill_round(field, 8.0, p.panel2);
        self.paint.stroke_round(field, 8.0, p.accent, 1.0);
        self.paint.text(
            if self.domain_input.is_empty() {
                "sound.example.com"
            } else {
                &self.domain_input
            },
            field.inset(12.0, 0.0),
            14.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            if self.domain_input.is_empty() {
                p.muted
            } else {
                p.text
            },
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.layout.buttons.insert("domain_field", field);
        if let Some(err) = self.login_error.clone() {
            self.paint.text(
                &err,
                Rect::new(card.l + 24.0, card.t + 166.0, card.r - 24.0, card.t + 186.0),
                12.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.danger,
                DWRITE_TEXT_ALIGNMENT_LEADING,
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
        self.paint.fill_round(ok, 8.0, p.accent);
        self.paint.text_center(
            "Войти через браузер",
            ok,
            14.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Color::hex(0xffffff),
        );
        self.layout.buttons.insert("login_submit", ok);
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
        let mut x = 210.0;
        // Playlist picker.
        let current_name = self
            .playlists
            .iter()
            .find(|pl| pl.id == self.playlist_id)
            .map(|pl| format!("{} ({})", pl.name, pl.track_count))
            .unwrap_or_else(|| "Плейлист".to_string());
        let picker = Rect::new(x, 9.0, x + 200.0, TOPBAR_H - 9.0);
        self.paint.fill_round(picker, 8.0, p.panel2);
        self.paint.stroke_round(picker, 8.0, p.border, 1.0);
        self.paint.text(
            &current_name,
            picker.inset(10.0, 0.0),
            12.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.layout.buttons.insert("playlist", picker);
        x = picker.r + 8.0;
        // Refresh.
        let refresh = Rect::new(x, 9.0, x + 34.0, TOPBAR_H - 9.0);
        self.draw_icon_button("refresh", refresh, "⟳", p, false);
        self.layout.buttons.insert("refresh", refresh);
        x = refresh.r + 8.0;
        // Sort buttons.
        for (label, key) in [
            ("#", "sort_number"),
            ("Название", "sort_title"),
            ("Исполнитель", "sort_artist"),
        ] {
            let active = rect_str(key) == self.config.sort;
            let width = 34.0 + label.len() as f32 * 7.4;
            let rect = Rect::new(x, 11.0, x + width, TOPBAR_H - 11.0);
            self.paint
                .fill_round(rect, 7.0, if active { p.accent_soft } else { p.panel2 });
            self.paint.text_center(
                label,
                rect,
                12.0,
                if active {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                if active { p.accent } else { p.text },
            );
            self.layout.buttons.insert(key, rect);
            x = rect.r + 4.0;
        }
        let dir = Rect::new(x, 11.0, x + 30.0, TOPBAR_H - 11.0);
        self.paint.fill_round(dir, 7.0, p.panel2);
        self.paint.text_center(
            if self.config.sort_dir == "asc" {
                "↑"
            } else {
                "↓"
            },
            dir,
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.text,
        );
        self.layout.buttons.insert("sort_dir", dir);

        // Right side: badge, update, theme, settings.
        let mut rx = w - 12.0;
        let settings = Rect::new(rx - 34.0, 9.0, rx, TOPBAR_H - 9.0);
        self.draw_icon_button("settings", settings, "⚙", p, self.settings_open);
        self.layout.buttons.insert("settings", settings);
        rx = settings.l - 8.0;
        let sun_moon = if theme::is_dark(&self.config.theme) {
            "☀"
        } else {
            "☾"
        };
        let theme_btn = Rect::new(rx - 34.0, 9.0, rx, TOPBAR_H - 9.0);
        self.draw_icon_button("theme", theme_btn, sun_moon, p, false);
        self.layout.buttons.insert("theme", theme_btn);
        rx = theme_btn.l - 8.0;
        // Update button.
        match (&self.update_available, self.update_state) {
            (_, UpdateState::Checking) => {
                let rect = Rect::new(rx - 110.0, 9.0, rx, TOPBAR_H - 9.0);
                self.draw_button_disabled(rect, "Проверка…", p);
                rx = rect.l - 8.0;
            }
            (_, UpdateState::Downloading) => {
                let rect = Rect::new(rx - 130.0, 9.0, rx, TOPBAR_H - 9.0);
                self.draw_button_disabled(rect, "Обновление…", p);
                rx = rect.l - 8.0;
            }
            (Some(release), _) => {
                let label = format!("Обновить до {}", release.version);
                let rect = Rect::new(rx - 160.0, 9.0, rx, TOPBAR_H - 9.0);
                self.paint.fill_round(rect, 8.0, p.accent);
                self.paint.text_center(
                    &label,
                    rect,
                    12.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    Color::hex(0xffffff),
                );
                self.layout.buttons.insert("update", rect);
                rx = rect.l - 8.0;
            }
            _ => {
                let rect = Rect::new(rx - 110.0, 9.0, rx, TOPBAR_H - 9.0);
                self.draw_icon_button("update", rect, "Проверить обновления", p, false);
                self.layout.buttons.insert("update", rect);
                rx = rect.l - 8.0;
            }
        }
        // Build badge: own version and commit, links to the repo.
        let repo_url = format!("https://github.com/{}", update::repo());
        let short_commit: String = self.version.1.chars().take(7).collect();
        let badge = format!("v{} · {}", self.version.0, short_commit);
        let badge_rect = Rect::new(rx - 150.0, 0.0, rx, TOPBAR_H);
        self.paint
            .text_right(&badge, badge_rect, 11.5, DWRITE_FONT_WEIGHT_NORMAL, p.muted);
        let _ = repo_url;

        // Sync banner: show when the active playlist syncs.
        let player_top = h - PLAYER_H;
        let list_top = HEAD_H;
        let list_bottom = player_top - 0.0;
        self.layout.head = Rect::new(0.0, TOPBAR_H, w, TOPBAR_H + HEAD_H);
        self.paint
            .fill_rect(Rect::new(0.0, TOPBAR_H, w, TOPBAR_H + HEAD_H), p.panel);
        self.paint.line(
            0.0,
            TOPBAR_H + HEAD_H,
            w,
            TOPBAR_H + HEAD_H,
            p.border_soft,
            1.0,
        );
        let columns = self.column_x(w);
        self.draw_header(p, columns);
        self.layout.list = Rect::new(0.0, list_top, w, list_bottom);
        self.paint.fill_rect(self.layout.list, p.bg);
        self.draw_rows(p, columns);
        self.layout.player = Rect::new(0.0, player_top, w, h);
        self.draw_player(p, w, player_top);
        if self.settings_open {
            self.draw_settings(p, w, h);
        }
        self.draw_toasts(p, w, h);
        let _ = size;
    }

    fn column_x(&self, w: f32) -> Columns {
        // Mirror the PWA grid: number, cover/title+artist, album, year,
        // format, bitrate, sample, time, then the action column.
        let left = 12.0;
        let number_w = 40.0;
        let title_x = left + number_w;
        let time_r = w - 44.0;
        let sample_r = time_r - 58.0;
        let bitrate_r = sample_r - 62.0;
        let format_r = bitrate_r - 74.0;
        let year_r = format_r - 56.0;
        let album_r = year_r - 70.0;
        Columns {
            left,
            number_r: left + number_w,
            title_l: title_x,
            title_r: album_r - 10.0,
            album_l: album_r - 60.0,
            album_r,
            year_l: year_r - 46.0,
            year_r,
            format_l: format_r - 60.0,
            format_r,
            bitrate_l: bitrate_r - 60.0,
            bitrate_r,
            sample_l: sample_r - 70.0,
            sample_r,
            time_l: time_r - 48.0,
            time_r,
        }
    }

    fn draw_header(&self, p: Palette, c: Columns) {
        let y = TOPBAR_H;
        let rect = |l: f32, r: f32| Rect::new(l, y, r, y + HEAD_H);
        let style = (11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, p.muted);
        self.paint.text(
            "Название",
            rect(c.title_l, c.title_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            "Альбом",
            rect(c.album_l, c.album_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            "Год",
            rect(c.year_l, c.year_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            "Формат",
            rect(c.format_l, c.format_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            "Битрейт",
            rect(c.bitrate_l, c.bitrate_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint.text(
            "Частота",
            rect(c.sample_l, c.sample_r),
            style.0,
            style.1,
            style.2,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        self.paint
            .text_right("Время", rect(c.time_l, c.time_r), style.0, style.1, style.2);
    }

    fn draw_rows(&mut self, p: Palette, c: Columns) {
        if self.tracks.is_empty() {
            if self.loaded {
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
            if is_current {
                self.paint.fill_rect(row, p.accent_soft);
            } else if self.hover == Some(track.id) {
                self.paint.fill_rect(row, p.panel2);
            }
            self.paint
                .line(0.0, row.b, row.r, row.b, p.border_soft, 1.0);
            self.layout.rows.push((track.id, row));
            self.draw_row(p, row, &track, c, is_current);
        }
        self.paint.pop_clip();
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
        self.paint.fill_round(cover, 8.0, p.panel2);
        self.paint.stroke_round(cover, 8.0, p.border, 1.0);
        if let Some(track) = self.current() {
            self.draw_cover(p, &track, cover);
        }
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
        let sizes = [
            ("prev", "⏮"),
            ("play", if self.playing { "⏸" } else { "▶" }),
            ("next", "⏭"),
            ("repeat", "⟳"),
            ("shuffle", "⇄"),
        ];
        let mut cx = controls_center - sizes.len() as f32 * 18.0;
        for (key, icon) in sizes {
            let r = 16.0;
            let rect = Rect::new(cx - r, cy - r, cx + r, cy + r);
            let active = match key {
                "repeat" => self.config.repeat != "off",
                "shuffle" => self.config.shuffle,
                _ => false,
            };
            if key == "play" {
                self.paint
                    .fill_round(rect.inset(-2.0, -2.0), 20.0, p.accent);
                self.paint.text_center(
                    icon,
                    rect,
                    15.0,
                    DWRITE_FONT_WEIGHT_BOLD,
                    Color::hex(0xffffff),
                );
            } else {
                self.paint.text_center(
                    icon,
                    rect,
                    15.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    if active { p.accent } else { p.text },
                );
            }
            self.layout.buttons.insert(key, rect);
            cx += 36.0;
        }
        // Seek bar.
        let duration = self
            .current()
            .and_then(|t| t.duration_s)
            .unwrap_or_else(|| self.audio.shared.duration_s());
        let position = self.audio.shared.position_s();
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
        self.paint.fill_round(
            Rect::new(seek.l, seek.t + 8.0, seek.r, seek.t + 12.0),
            2.0,
            p.track,
        );
        let ratio = if duration > 0.0 {
            (position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let fill = Rect::new(
            seek.l,
            seek.t + 8.0,
            seek.l + seek.w() * ratio,
            seek.t + 12.0,
        );
        self.paint.fill_round(fill, 2.0, p.accent);
        self.paint
            .circle(seek.l + seek.w() * ratio, seek.t + 10.0, 6.0, p.accent);
        // Volume.
        let vol_r = w - 24.0;
        let mute = Rect::new(vol_r - 34.0, top + 20.0, vol_r, top + 54.0);
        self.paint.text_center(
            if self.config.muted || self.config.volume <= 0.001 {
                "🔇"
            } else {
                "🔊"
            },
            mute,
            15.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.text,
        );
        self.layout.buttons.insert("mute", mute);
        let volume = Rect::new(mute.l - 100.0, top + 30.0, mute.l - 10.0, top + 44.0);
        self.layout.volume = volume;
        self.paint.fill_round(
            Rect::new(volume.l, volume.t + 5.0, volume.r, volume.t + 9.0),
            2.0,
            p.track,
        );
        self.paint.fill_round(
            Rect::new(
                volume.l,
                volume.t + 5.0,
                volume.l + volume.w() * self.config.volume,
                volume.t + 9.0,
            ),
            2.0,
            p.accent,
        );
        let _ = &bar;
    }

    fn draw_settings(&mut self, p: Palette, w: f32, h: f32) {
        // Scrim.
        self.paint
            .fill_rect(Rect::new(0.0, 0.0, w, h), Color(0.0, 0.0, 0.0, 0.35));
        let pw = 440.0f32.min(w - 40.0);
        let ph = 560.0f32.min(h - 40.0);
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
        self.paint
            .text_center("✕", close, 15.0, DWRITE_FONT_WEIGHT_NORMAL, p.muted);
        self.layout.buttons.insert("settings_close", close);

        let mut y = panel.t + 56.0;
        // Theme row: cycles like the corner button, "system" available here.
        let theme_label = match self.config.theme.as_str() {
            "light" => "Тема: светлая",
            "dark" => "Тема: тёмная",
            _ => "Тема: системная",
        };
        let theme_row = Rect::new(panel.l + 20.0, y, panel.r - 20.0, y + 34.0);
        self.draw_setting_row(theme_row, theme_label, p);
        self.layout.buttons.insert("theme_cycle", theme_row);
        y += 42.0;
        // Cache.
        let usage = paths::cache_dir()
            .map(|d| crate::api::cache_usage(&d))
            .unwrap_or(0);
        let cache_row = Rect::new(panel.l + 20.0, y, panel.r - 20.0, y + 34.0);
        self.draw_setting_row(
            cache_row,
            &format!("Кэш музыки: {}", format_bytes(usage)),
            p,
        );
        self.layout.buttons.insert("clear_cache", cache_row);
        y += 42.0;
        // Domain.
        let domain_row = Rect::new(panel.l + 20.0, y, panel.r - 20.0, y + 34.0);
        self.draw_setting_row(domain_row, &format!("Домен: {}", self.config.domain), p);
        self.layout.buttons.insert("domain_edit", domain_row);
        y += 42.0;
        // Login status.
        let status = match &self.logged_in_email {
            Some(email) if !email.is_empty() => format!("Вошёл как {email}"),
            _ => match self.config.token {
                Some(_) => "Вошёл".to_string(),
                None => "Не вошёл".to_string(),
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
        self.paint.fill_round(logout, 8.0, p.panel2);
        self.paint.stroke_round(logout, 8.0, p.border, 1.0);
        self.paint.text_center(
            "Выйти",
            logout,
            13.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            p.danger,
        );
        self.layout.buttons.insert("logout", logout);
        y += 48.0;
        self.paint.text(
            &format!("Soundmini Player v{} ({})", self.version.0, self.version.1),
            Rect::new(
                panel.l + 20.0,
                panel.b - 34.0,
                panel.r - 20.0,
                panel.b - 14.0,
            ),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.muted,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        let _ = y;
    }

    fn draw_setting_row(&self, rect: Rect, label: &str, p: Palette) {
        self.paint.fill_round(rect, 8.0, p.panel2);
        self.paint.stroke_round(rect, 8.0, p.border_soft, 1.0);
        self.paint.text(
            label,
            rect.inset(12.0, 0.0),
            13.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            p.text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
    }

    fn draw_toasts(&mut self, p: Palette, w: f32, h: f32) {
        self.toasts.retain(|(_, at)| at.elapsed().as_secs() < 4);
        let mut y = h - PLAYER_H - 12.0;
        for (text, _) in self.toasts.iter().rev() {
            let rect = Rect::new(w - 320.0, y - 36.0, w - 16.0, y);
            self.paint.fill_round(rect, 8.0, p.panel);
            self.paint.stroke_round(rect, 8.0, p.border, 1.0);
            self.paint.text(
                text,
                rect.inset(12.0, 0.0),
                12.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                p.text,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            y -= 44.0;
        }
    }

    fn draw_icon_button(
        &mut self,
        id: &'static str,
        rect: Rect,
        label: &str,
        p: Palette,
        active: bool,
    ) {
        let state = self.control_state(id, true);
        let fill = match state {
            widgets::State::Hover => p.border_soft,
            widgets::State::Pressed => p.track,
            _ => {
                if active {
                    p.accent_soft
                } else {
                    p.panel2
                }
            }
        };
        self.paint.fill_round(rect, 8.0, fill);
        self.paint
            .stroke_round(rect, 8.0, if active { p.accent } else { p.border }, 1.0);
        let color = if active { p.accent } else { p.text };
        if label.chars().count() <= 2 {
            self.paint
                .text_center(label, rect, 15.0, DWRITE_FONT_WEIGHT_NORMAL, color);
        } else {
            self.paint
                .text_center(label, rect, 11.5, DWRITE_FONT_WEIGHT_NORMAL, color);
        }
    }

    fn draw_button_disabled(&self, rect: Rect, label: &str, p: Palette) {
        self.paint.fill_round(rect, 8.0, p.track);
        self.paint
            .text_center(label, rect, 12.0, DWRITE_FONT_WEIGHT_NORMAL, p.muted);
    }

    fn draw_clef(&mut self, rect: Rect, _p: Palette) {
        // The brand mark is the PWA icon embedded in the exe — the same art the
        // window icon and the .ico resource come from.
        const BRAND_KEY: u64 = 0;
        if let Some((w, h, rgba)) = brand_icon() {
            self.paint.draw_rgba(BRAND_KEY, rect, w, h, &rgba);
        }
    }

    fn draw_cover(&mut self, p: Palette, track: &Track, rect: Rect) {
        let _ = p;
        let Some(url) = track.cover_url.clone() else {
            return;
        };
        // Cache a decoded cover per URL; the network fetch is done once.
        let key = match self.cover_keys.get(&url) {
            Some(k) => *k,
            None => {
                let key = self.next_cover_key;
                self.next_cover_key += 1;
                self.cover_keys.insert(url.clone(), key);
                key
            }
        };
        if let Some(dims) = self.cover_dims(key) {
            // Uploaded already: repaint without re-reading the file.
            let bytes = COVER_RAW.with(|raw| raw.borrow().get(&key).cloned());
            if let Some((w, h, rgba)) = bytes {
                let _ = dims;
                self.paint.draw_rgba(key, rect, w, h, &rgba);
                return;
            }
        }
        let dir = paths::cache_dir()
            .map(|d| d.join("covers"))
            .unwrap_or_default();
        let file = dir.join(format!("{key}.img"));
        let bytes = if file.is_file() {
            std::fs::read(&file).ok()
        } else {
            let fetched = self.api.fetch_cover(&self.config, &url).ok();
            if let Some(data) = &fetched {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(&file, data);
            }
            fetched
        };
        let Some(bytes) = bytes else { return };
        if let Ok(decoded) = image::load_from_memory(&bytes) {
            let rgba = decoded.to_rgba8();
            let (w, h) = (rgba.width(), rgba.height());
            if w > 0 && h > 0 {
                self.paint.draw_rgba(key, rect, w, h, rgba.as_raw());
                COVER_DIMS.with(|dims| dims.borrow_mut().insert(key, (w, h)));
                COVER_RAW.with(|raw| raw.borrow_mut().insert(key, (w, h, rgba.into_raw())));
            }
        }
    }

    fn cover_dims(&self, key: u64) -> Option<(u32, u32)> {
        COVER_DIMS.with(|dims| dims.borrow().get(&key).copied())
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
    static COVER_DIMS: std::cell::RefCell<HashMap<u64, (u32, u32)>> =
        std::cell::RefCell::new(HashMap::new());
    static COVER_RAW: std::cell::RefCell<HashMap<u64, CoverImage>> =
        std::cell::RefCell::new(HashMap::new());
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

/// Start *exe* one second after this process exits (cmd without a window).
/// Used to hand over to the installed copy without tripping the single
/// instance mutex of the installer process.
fn spawn_after_exit(exe: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = format!(
        "ping -n 2 127.0.0.1 >nul & start \"\" \"{}\"",
        exe.to_string_lossy()
    );
    // raw_arg: the script contains quotes, and cmd.exe reads the command line
    // verbatim (the CRT escaping of a normal arg would break it).
    let _ = std::process::Command::new("cmd")
        .raw_arg("/C")
        .raw_arg(&script)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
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

fn nonce() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{millis:x}")
}

fn wide_u16(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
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
    let exe = install.exe.clone();
    let dir = install.dir.clone();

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

    install::remove_registry();
    let _ = std::fs::remove_file(install::marker_path(&dir));
    if remove_settings {
        if let Ok(app) = paths::appdata() {
            let _ = std::fs::remove_dir_all(&app);
        }
        if let Ok(cache) = paths::cache_dir() {
            let _ = std::fs::remove_dir_all(&cache);
        }
    }
    // The running exe cannot delete itself: ask cmd.exe after exit.
    let current = paths::exe_path().unwrap_or_default();
    if paths::plain_path(&current) != paths::plain_path(&exe) {
        let _ = std::fs::remove_file(&exe);
    } else {
        let exe_s = exe.to_string_lossy().to_string();
        let _ = std::process::Command::new("cmd")
            .args([
                "/C",
                "ping",
                "-n",
                "2",
                "127.0.0.1",
                ">nul",
                "&",
                "del",
                "/f",
                "/q",
                &exe_s,
            ])
            .spawn();
        // And the install folder itself once the exe is gone.
        let dir_s = dir.to_string_lossy().to_string();
        let _ = std::process::Command::new("cmd")
            .args([
                "/C",
                "ping",
                "-n",
                "4",
                "127.0.0.1",
                ">nul",
                "&",
                "rmdir",
                "/q",
                &dir_s,
            ])
            .spawn();
    }
    if !quiet {
        // A short notice so the user knows the uninstall finished; the app has
        // closed and the cmd helper takes a moment to remove the exe.
        // (GUI subsystem: a console print would be invisible.)
    }
    0
}

#[derive(Clone, Copy)]
struct Columns {
    left: f32,
    number_r: f32,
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
