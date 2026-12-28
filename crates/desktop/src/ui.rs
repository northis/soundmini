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
use crate::win_frame::Frame;
use catalog::Catalog;
use install_screen::InstallForm;
use layout::Layout;
use login::LoginForm;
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

impl Screen {
    fn frame(self) -> Frame {
        match self {
            Screen::Install => Frame::Form(600.0, 360.0),
            Screen::Login => Frame::Form(460.0, 300.0),
            Screen::Library => Frame::Library,
        }
    }
}

pub struct App {
    hwnd: HWND,
    paint: Paint,
    config: Config,
    api: Arc<Api>,
    screen: Screen,
    install: InstallForm,
    login: LoginForm,
    /// Who is logged in, when the token says it.
    logged_in_email: Option<String>,
    catalog: Catalog,
    player: Player,
    pointer: Pointer,
    /// The control that takes the keyboard. The ring is drawn only after
    /// keyboard use, a mouse click moves the focus without it.
    focus: Option<&'static str>,
    focus_visible: bool,
    caret_blink: Option<std::time::Instant>,
    /// Scroll position of the track list.
    scroll: f32,
    sync: Option<Sync>,
    /// The cover of the current track is shown over the list.
    preview_open: bool,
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
