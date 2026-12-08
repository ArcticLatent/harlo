//! The folders Harlo's own files are in: the XDG ones, on every system.
//!
//! The server and the window both ask here, so they always agree: config in
//! `$XDG_CONFIG_HOME` (or `~/.config`), data in `$XDG_DATA_HOME` (or
//! `~/.local/share`), state in `$XDG_STATE_HOME` (or `~/.local/state`) and
//! caches in `$XDG_CACHE_HOME` (or `~/.cache`). That holds on macOS too,
//! where a system's own answer would be `~/Library`: the server's config,
//! its documentation and the scripts that install it on another computer
//! all name the XDG folders.

// Rust guideline compliant 2026-10-09

use std::path::PathBuf;

use etcetera::BaseStrategy as _;
use etcetera::base_strategy::Xdg;

/// The name of Harlo's folder in each of them.
const HARLO: &str = "harlo";

/// The folder Harlo's config folder is in.
///
/// `None` when the user has no home folder.
#[must_use]
pub fn config_home() -> Option<PathBuf> {
    Some(Xdg::new().ok()?.config_dir())
}

/// The folder Harlo's data folder is in.
///
/// `None` when the user has no home folder.
#[must_use]
pub fn data_home() -> Option<PathBuf> {
    Some(Xdg::new().ok()?.data_dir())
}

/// The folder Harlo's state folder is in.
///
/// `None` when the user has no home folder.
#[must_use]
pub fn state_home() -> Option<PathBuf> {
    Xdg::new().ok()?.state_dir()
}

/// The folder Harlo's cache folder is in.
///
/// `None` when the user has no home folder.
#[must_use]
pub fn cache_home() -> Option<PathBuf> {
    Some(Xdg::new().ok()?.cache_dir())
}

/// Harlo's config folder, such as `~/.config/harlo`.
#[must_use]
pub fn config() -> Option<PathBuf> {
    Some(config_home()?.join(HARLO))
}

/// Harlo's data folder, such as `~/.local/share/harlo`.
#[must_use]
pub fn data() -> Option<PathBuf> {
    Some(data_home()?.join(HARLO))
}

/// Harlo's state folder, such as `~/.local/state/harlo`.
#[must_use]
pub fn state() -> Option<PathBuf> {
    Some(state_home()?.join(HARLO))
}

/// Harlo's cache folder, such as `~/.cache/harlo`.
#[must_use]
pub fn cache() -> Option<PathBuf> {
    Some(cache_home()?.join(HARLO))
}
