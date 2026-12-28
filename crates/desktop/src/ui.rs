//! The window: one state (`App`) with the screens install, login and library.
//! Each child module holds one part of its behavior and drawing.

mod actions;
mod catalog;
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
mod player;
mod player_bar;
mod playlist_menu;
mod pointer;
mod popup_menu;
mod scroll;
mod self_update;
mod settings;
mod sync;
mod track_list;
mod window;

pub use existing_install::run_uninstall;
pub use window::{run, wnd_proc};

use crate::api::{Api, ServerVersion};
use crate::config::Config;
use crate::covers::Covers;
use crate::paint::Paint;
use crate::{validate, widgets};
use catalog::Catalog;
use layout::Layout;
use player::Player;
use playlist_menu::PlaylistMenu;
use pointer::Pointer;
use self_update::Updater;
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
    screen: Screen,

    // install screen
    install_dir: String,
    install_cursor: widgets::TextCursor,
    install_path_check: validate::PathCheck,
    desktop_shortcut: bool,
    installing: bool,
    install_error: Option<String>,

    pointer: Pointer,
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
    catalog: Catalog,
    scroll: f32,

    player: Player,
    sync: Option<Sync>,
    /// The cover of the current track is shown over the list.
    preview_open: bool,

    // ui bits
    settings_open: bool,
    playlist_menu: Option<PlaylistMenu>,
    updater: Updater,
    toasts: Vec<(String, std::time::Instant)>,
    version: (String, String),
    server_version: Option<ServerVersion>,
    covers: Covers,
    layout: Layout,
    scale: f32,
    last_reload: std::time::Instant,
}
