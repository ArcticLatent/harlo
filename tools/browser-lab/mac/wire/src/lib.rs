//! What the window and its browser say to each other on a Mac.
//!
//! Messages are JSON lines over a pair of connected sockets. A frame comes
//! another way: its surface is a Mach port, which only a Mach message can
//! carry to another process. See [`surface`].

// Rust guideline compliant 2026-10-09

#![cfg(target_os = "macos")]

pub mod surface;

use std::io::{self, BufRead, Write};
use std::os::unix::net::UnixStream;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// What the window asks of the browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// The browser may reuse the surface of the frame with this number.
    Done(u64),
    /// The view's size in logical pixels, and the display's scale.
    Size { width: i32, height: i32, scale: f32 },
    /// Whether the view is out of sight and needn't draw.
    Hidden(bool),
    /// The pointer moved.
    Move { x: i32, y: i32 },
    /// The main button went down or up.
    Button { x: i32, y: i32, down: bool },
    /// The wheel turned.
    Wheel { x: i32, y: i32, by: i32 },
    /// A character was typed.
    Char(char),
    /// Ends the page's own process, to see what that looks like.
    CrashPage,
    /// Closes the browser and ends its process.
    Quit,
}

/// What the browser tells the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tell {
    /// The browser is there.
    Ready,
    /// The browser drew on the CPU: its frames can't be shared.
    NoGpu,
    /// The page's title changed.
    Title(String),
    /// The page's own process ended.
    PageGone(String),
    /// The browser closed in good order; its process is about to end.
    Closed,
}

/// Sends one message.
///
/// # Errors
///
/// Returns an error when the other side is gone.
pub fn send(mut socket: &UnixStream, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    socket.write_all(&line)
}

/// Waits for the next message; `None` once the other side is gone.
///
/// # Errors
///
/// Returns an error when reading fails or the line isn't a message.
pub fn receive<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = String::new();
    if from.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&line)?))
}
