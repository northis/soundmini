//! State shared by all request handlers.

use crate::sync::SyncJob;
use soundmini_core::config::Config;
use soundmini_core::covers::CoverCache;
use soundmini_core::db::LibraryStore;
use soundmini_core::library::LibraryScanner;
use soundmini_core::settings::WebSettings;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) settings: WebSettings,
    pub(crate) store: Arc<LibraryStore>,
    pub(crate) scanner: Arc<LibraryScanner>,
    pub(crate) covers: Arc<CoverCache>,
    pub(crate) config: Config,
    pub(crate) sync_available: bool,
    pub(crate) jobs: Arc<Mutex<HashMap<i64, SyncJob>>>,
    pub(crate) running: Arc<Mutex<Option<i64>>>,
}
