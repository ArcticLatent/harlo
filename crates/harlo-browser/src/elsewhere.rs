//! Where there's no browser: the same names, and nothing starts.

// Rust guideline compliant 2026-10-09

use std::convert::Infallible;
use std::io;
use std::path::Path;
use std::thread::JoinHandle;

use harlo_browser_wire::Ask;

use crate::{Heard, Options};

/// A running browser; there is none on this system.
#[derive(Debug)]
pub struct Browser(Infallible);

/// A frame lent by the browser; there is none on this system.
#[derive(Debug)]
pub struct Lent(#[expect(dead_code, reason = "never made")] Infallible);

impl Browser {
    /// Starts a browser, which this system can't.
    ///
    /// # Errors
    ///
    /// Always returns an error.
    pub fn start(
        _options: &Options,
        _hear: impl FnMut(Heard) + Send + 'static,
        _see: impl FnMut(Lent) + Send + 'static,
    ) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Asks the browser for something.
    pub fn ask(&self, _ask: &Ask) {
        match self.0 {}
    }

    /// Gives a page files.
    pub fn choose(&self, _tab: crate::wire::Tab, _paths: &[String]) {
        match self.0 {}
    }

    /// Puts `text` in the page's field.
    pub fn paste(&self, _text: &str) {
        match self.0 {}
    }

    /// Closes the browser.
    #[must_use]
    pub fn close(self) -> JoinHandle<()> {
        match self.0 {}
    }
}

/// Whether the desktop keeps keys to seal sign-ins with.
#[must_use]
pub fn keeps_keys() -> bool {
    false
}

/// Removes all that a profile holds.
///
/// # Errors
///
/// Always returns an error.
pub fn clear(_profile: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
