//! The window: one state (`App`) with the screens install, login and library.
//! Each child module holds one part of its behavior and drawing.

mod actions;
mod clipboard;
mod covers;
mod existing_install;
mod field;
mod frame;
mod install_screen;
mod jobs;
mod keyboard;
mod layout;
mod library;
mod login;
mod mouse;
mod playback;
mod player_bar;
mod playlist_menu;
mod popup_menu;
mod scroll;
mod self_update;
mod settings;
mod sync;
mod track_list;
mod window;

pub use existing_install::run_uninstall;
pub use window::{run, wnd_proc};

use crate::api::{Api, Playlist, ServerVersion, Track};
use crate::audio::AudioEngine;
use crate::config::Config;
use crate::covers::Covers;
use crate::paint::Paint;
use crate::{update, validate, widgets};
use layout::Layout;
use playlist_menu::PlaylistMenu;
use self_update::UpdateState;
use std::sync::Arc;
use sync::Sync;
use windows::Win32::Foundation::HWND;

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Install,
    Login,
    Library,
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
