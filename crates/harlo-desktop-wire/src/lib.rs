//! What Harlo and its desktop helper say to each other.
//!
//! The helper is a process of its own that reads other apps' windows and
//! acts in them (the crate `harlo-desktop`). Two start one: the window, for
//! the apps on the person's desktop, and the server, for a session's hidden
//! desktop. Either talks to it through a [`Helper`], one [`Ask`] at a time,
//! each answered with a [`Tell`].
//!
//! This crate is apart from the helper's own so that the server doesn't
//! link the system's desktop libraries, which a computer without a desktop
//! doesn't have.

// Rust guideline compliant 2026-10-09

#[cfg(unix)]
mod helper;
mod messages;

#[cfg(unix)]
#[doc(inline)]
pub use helper::{Helper, HelperError, Stopper};
#[doc(inline)]
pub use messages::{Action, AppInfo, AppKind, Ask, How, Outline, Over, Refusal, Tell};
