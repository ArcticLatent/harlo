//! Desktop control for Harlo's agents.
//!
//! An agent reads another app's windows as an outline of its controls, each
//! one it can act on numbered, and acts on a control by its number: press,
//! focus, set text and so on, through the system's accessibility API rather
//! than a mouse or keyboard. Where [`sees`] says so, it can also take a
//! picture of an app's window and use the mouse and keys in it, once the
//! window is in front: on X11 through `XTest`, on Wayland through the
//! compositor's own protocols, when the compositor also says which window is
//! where. Never through `/dev/uinput`, which would reach every app and the
//! person's own session.
//!
//! [`access`] says whether the desktop's accessibility service runs and asks
//! apps to show their controls.
//!
//! The work happens in a helper process of its own ([`run`]), so an app
//! whose accessibility tree hangs or crashes never stops the window, and
//! stopping the agent can end the helper at once. The window talks to it
//! through a [`Helper`], in [`Ask`] and [`Tell`] messages.
//!
//! The helper refuses, whatever it is asked:
//! - an app the chat has not been allowed ([`Refusal::NotAllowed`]);
//! - the desktop's shell, lock screen, sign-in and password dialogs, and
//!   Harlo itself ([`Refusal::OffLimits`]);
//! - password fields, which are shown without their contents and never
//!   acted on ([`Refusal::Secret`]);
//! - a control that is no longer the one the agent read
//!   ([`Refusal::Stale`]): each action reads the app again first.
//!
//! A hidden desktop is another matter: a screen nobody
//! sees, for the apps an agent opens to try them. Only what the agent opened
//! is there, so nothing is asked and nothing is off limits but terminals.

// Rust guideline compliant 2026-10-09

mod access;
#[cfg(target_os = "linux")]
mod desk;
#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod extents;
#[cfg(target_os = "linux")]
mod front;
#[cfg(target_os = "linux")]
mod helper;
#[cfg(target_os = "linux")]
mod hidden;
#[cfg(target_os = "linux")]
mod hyprland;
#[cfg(target_os = "linux")]
mod keymap;
#[cfg(target_os = "linux")]
mod kwin;
#[cfg(target_os = "linux")]
mod outline;
#[cfg(target_os = "linux")]
mod rules;
#[cfg(target_os = "linux")]
mod screen;
#[cfg(target_os = "linux")]
mod sway;
#[cfg(target_os = "linux")]
mod umbriel;
#[cfg(target_os = "linux")]
mod wayland;

pub use access::Access;
#[cfg(target_os = "linux")]
pub use access::{access, turn_on_access};
#[cfg(target_os = "linux")]
pub use desktop::{Desktop, sees};
#[doc(inline)]
pub use harlo_desktop_wire::{Action, AppInfo, AppKind, Ask, How, Outline, Over, Refusal, Tell};
#[cfg(unix)]
#[doc(inline)]
pub use harlo_desktop_wire::{Helper, HelperError, Stopper};
#[cfg(target_os = "linux")]
pub use helper::{run, serve};
#[cfg(target_os = "linux")]
pub use hidden::hidden_lacks;
