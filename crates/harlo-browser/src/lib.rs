//! The browser beside Harlo's chat, from the window's side.
//!
//! Chromium runs in a process of its own, `harlo-browser-helper`, and shows
//! nothing itself: it lends each frame to the window, which draws it as part
//! of its own content. This crate gets Chromium's files ([`Runtime`]),
//! starts and ends that process ([`Browser`]), and copies its frames on the
//! window's GPU ([`Gpu`]).
//!
//! It works on Linux; elsewhere [`SUPPORTED`] is `false` and nothing starts.

// Rust guideline compliant 2026-10-09

mod runtime;

#[cfg(target_os = "linux")]
mod browser;
#[cfg(not(target_os = "linux"))]
#[path = "elsewhere.rs"]
mod browser;
#[cfg(target_os = "linux")]
mod gpu;

use std::path::PathBuf;

#[doc(inline)]
pub use browser::{Browser, Lent, clear, keeps_keys};
#[cfg(target_os = "linux")]
#[doc(inline)]
pub use gpu::Gpu;
#[doc(inline)]
pub use harlo_browser_wire as wire;
#[doc(inline)]
pub use runtime::{Archive, Runtime};

use harlo_browser_wire::{Outcome, Tell};

/// Whether the browser works on this system.
pub const SUPPORTED: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

/// The browser's own program.
pub const PROGRAM: &str = "harlo-browser-helper";

/// How to start a browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The folder with Chromium's files: [`Runtime::folder`].
    pub runtime: PathBuf,
    /// The browser's own program, wherever it was installed.
    pub program: PathBuf,
    /// Where sign-ins and history stay; `None` keeps them only while the
    /// browser is open.
    pub profile: Option<PathBuf>,
    /// Where downloads are saved.
    pub downloads: PathBuf,
}

/// Something the browser said.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// A message of its own.
    Told(Tell),
    /// The text that's selected now.
    Selected(String),
    /// How what an agent did went, by the number it was asked with.
    Acted(u64, Outcome),
    /// What the person pointed at, by the number it was asked with.
    Picked(u64, Box<harlo_browser_wire::Picked>),
    /// Its process is gone, asked to or not; and why, when this system
    /// didn't let it start.
    Gone(Option<Why>),
}

/// What a browser that can't start here lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// A library of the system's, by its file's name.
    Library(String),
    /// Leave to shut its pages in, which it doesn't run without.
    Sandbox,
}
