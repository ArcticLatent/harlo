//! What a Wayland compositor tells of the desktop: which window is where,
//! which has the keyboard, and what is drawn over it.
//!
//! No protocol says so to every client, so each compositor is asked in its
//! own way. One that doesn't say is one where nothing is clicked.

// Rust guideline compliant 2026-10-09

use std::ffi::OsStr;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::net::sockopt::socket_peercred;
use rustix::process::Pid;
use xa11y::{Point, Rect, Screenshot};

use crate::hyprland::Hyprland;
use crate::kwin::Kwin;
use crate::screen::contains;
use crate::sway::Sway;
use crate::umbriel::Umbriel;
use crate::wayland::{Unseen, Wayland};

/// How long a compositor has to answer. It answers between two frames, so
/// this only ends the wait for one that hangs.
const ANSWER: Duration = Duration::from_secs(2);

/// More than any desktop covers.
pub(crate) const EVERYWHERE: Rect = Rect {
    x: i32::MIN,
    y: i32::MIN,
    width: u32::MAX,
    height: u32::MAX,
};

/// A window, as the compositor tells of it.
#[derive(Debug, Clone)]
pub(crate) struct Window {
    /// What the compositor's own requests call it.
    pub(crate) id: String,
    /// What it is called when its picture is asked for.
    pub(crate) capture: String,
    /// The process it is of, when that is known.
    pub(crate) pid: Option<u32>,
    pub(crate) title: String,
    /// Whether it has the keyboard. No window does while the screen is
    /// locked or a panel has it.
    pub(crate) active: bool,
    /// Whether it shows: on a workspace on screen, not minimized or behind
    /// another tab.
    pub(crate) visible: bool,
    /// Where its contents are on the desktop.
    pub(crate) place: Option<Rect>,
    /// Whether the compositor may show it at another size than the app
    /// drew it, as it may an X11 app's.
    pub(crate) stretched: bool,
}

impl Window {
    /// Whether it is a window of one of the processes `pids`.
    pub(crate) fn is_of(&self, pids: &[u32]) -> bool {
        self.pid.is_some_and(|pid| pids.contains(&pid))
    }
}

/// The desktop at one moment, as seen from one of its windows.
#[derive(Debug)]
pub(crate) struct View {
    pub(crate) windows: Vec<Window>,
    /// The monitors.
    pub(crate) screens: Vec<Rect>,
    /// What is drawn over that window, or may be.
    pub(crate) over: Vec<Rect>,
}

impl View {
    /// The area all monitors span, when `point` is on one of them.
    pub(crate) fn span_at(&self, point: Point) -> Option<Rect> {
        if !self.screens.iter().any(|&screen| contains(screen, point)) {
            return None;
        }
        let left = self.screens.iter().map(|screen| screen.x).min()?;
        let top = self.screens.iter().map(|screen| screen.y).min()?;
        let right = self.screens.iter().map(|&screen| far(screen).0).max()?;
        let bottom = self.screens.iter().map(|&screen| far(screen).1).max()?;
        rect(left, top, right - left, bottom - top)
    }

    /// Whether something else shows, or may, at `point`.
    pub(crate) fn covered(&self, point: Point) -> bool {
        self.over.iter().any(|&place| contains(place, point))
    }
}

/// A compositor that tells which window is where.
#[derive(Debug)]
pub(crate) enum Desk {
    Umbriel(Umbriel),
    Hyprland(Hyprland),
    Sway(Sway),
    Kwin(Kwin),
}

impl Desk {
    /// The compositor of the Wayland display this process is on, when it is
    /// one of these.
    pub(crate) fn here() -> Option<Self> {
        Umbriel::here()
            .map(Self::Umbriel)
            .or_else(|| Hyprland::here().map(Self::Hyprland))
            .or_else(|| Sway::here().map(Self::Sway))
            .or_else(|| Kwin::here().map(Self::Kwin))
    }

    /// Whether it lets Harlo take pictures, click and press keys.
    pub(crate) fn able(&self) -> bool {
        Wayland::connect().is_ok_and(|wayland| match self {
            Self::Umbriel(_) | Self::Hyprland(_) => wayland.able(),
            Self::Sway(_) => wayland.able() && wayland.shows_screens(),
            Self::Kwin(_) => wayland.has_fake_input(),
        })
    }

    /// The windows there are now.
    pub(crate) fn windows(&self) -> Result<Vec<Window>, String> {
        match self {
            Self::Umbriel(umbriel) => umbriel.windows(),
            Self::Hyprland(hyprland) => hyprland.windows(),
            Self::Sway(sway) => sway.windows(),
            Self::Kwin(kwin) => kwin.windows(),
        }
    }

    /// The desktop now, as seen from the window `id`.
    pub(crate) fn view(&self, id: &str) -> Result<View, String> {
        match self {
            Self::Umbriel(umbriel) => umbriel.view(id),
            Self::Hyprland(hyprland) => hyprland.view(id),
            Self::Sway(sway) => sway.view(),
            Self::Kwin(kwin) => kwin.view(id),
        }
    }

    /// Whether what shows at `point` is `window`'s own, on a compositor
    /// that doesn't tell what is drawn over it. The others said so already.
    pub(crate) fn shows(&self, window: &Window, point: Point) -> Result<bool, String> {
        match self {
            Self::Sway(sway) => sway.shows(window, point),
            Self::Umbriel(_) | Self::Hyprland(_) | Self::Kwin(_) => Ok(true),
        }
    }

    /// Whether something has the keyboard, as nothing does while the screen
    /// is locked.
    pub(crate) fn awake(&self) -> Result<bool, String> {
        match self {
            Self::Umbriel(umbriel) => umbriel.awake(),
            Self::Hyprland(hyprland) => hyprland.awake(),
            Self::Sway(sway) => sway.awake(),
            Self::Kwin(kwin) => kwin.awake(),
        }
    }

    /// Brings the window `id` to the front with the keyboard, from wherever
    /// it is: another workspace, minimized or behind a tab.
    pub(crate) fn focus(&self, id: &str) -> Result<(), String> {
        match self {
            Self::Umbriel(umbriel) => umbriel.focus(id),
            Self::Hyprland(hyprland) => hyprland.focus(id),
            Self::Sway(sway) => sway.focus(id),
            Self::Kwin(kwin) => kwin.focus(id),
        }
    }

    /// A picture of `window`, whatever covers it.
    pub(crate) fn picture(&self, window: &Window) -> Result<Screenshot, Unseen> {
        match self {
            Self::Umbriel(_) | Self::Hyprland(_) | Self::Sway(_) => {
                Wayland::connect()?.picture(&window.capture)
            }
            Self::Kwin(kwin) => kwin.picture(&window.capture),
        }
    }
}

/// The socket of the Wayland display this process is on. The display is a
/// name in the session's folder, or a whole path.
pub(crate) fn display() -> Option<PathBuf> {
    let display = std::env::var_os("WAYLAND_DISPLAY")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    Some(Path::new(&runtime).join(display))
}

/// A connection to `socket` that doesn't wait long.
pub(crate) fn connect(socket: &Path) -> std::io::Result<UnixStream> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(ANSWER))?;
    Ok(stream)
}

/// A connection to the `socket` a compositor said is its own, when the
/// Wayland display this process is on is that compositor's too.
///
/// A program started inside a compositor that runs in a window of another
/// may have been told the other's socket, where the same place on the
/// screen is another app's.
pub(crate) fn same_session(socket: &Path) -> Option<()> {
    let pid = listener(&connect(socket).ok()?)?;
    is_display(pid).then_some(())
}

/// Whether the process `pid` runs the Wayland display this process is on.
pub(crate) fn is_display(pid: Pid) -> bool {
    display()
        .and_then(|display| listener(&connect(&display).ok()?))
        // Some are handed their sockets by a small program that starts them.
        .is_some_and(|listens| listens == pid || parent(pid) == Some(listens))
}

/// The process that opened the socket at the other end of `stream`.
fn listener(stream: &UnixStream) -> Option<Pid> {
    Some(socket_peercred(stream).ok()?.pid)
}

/// The process that started `pid`.
fn parent(pid: Pid) -> Option<Pid> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The program's name comes before it, in brackets, and may hold any.
    let (_, rest) = stat.rsplit_once(')')?;
    Pid::from_raw(rest.split_whitespace().nth(1)?.parse().ok()?)
}

/// The file name of `path`, when it is text.
pub(crate) fn name_of(path: &Path) -> Option<&str> {
    path.file_name().and_then(OsStr::to_str)
}

/// The rectangle at `x`, `y`, unless it is empty.
pub(crate) fn rect(x: i32, y: i32, width: i32, height: i32) -> Option<Rect> {
    Some(Rect {
        x,
        y,
        width: u32::try_from(width).ok().filter(|&width| width > 0)?,
        height: u32::try_from(height).ok().filter(|&height| height > 0)?,
    })
}

/// The corner of `rect` away from its origin.
fn far(rect: Rect) -> (i32, i32) {
    (
        rect.x.saturating_add_unsigned(rect.width),
        rect.y.saturating_add_unsigned(rect.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_knows_what_started_it() {
        let own = rustix::process::getpid();
        assert_eq!(parent(own), rustix::process::getppid());
    }

    #[test]
    fn the_monitors_span_what_is_between_them() {
        let screens = [rect(-1280, 0, 1280, 720), rect(0, 200, 2560, 1440)];
        let view = View {
            windows: Vec::new(),
            screens: screens.into_iter().flatten().collect(),
            over: vec![rect(10, 210, 5, 5).expect("a rectangle")],
        };
        assert_eq!(view.span_at(Point::new(5, 300)), rect(-1280, 0, 3840, 1640));
        // Between the monitors is no place to click.
        assert_eq!(view.span_at(Point::new(5, 100)), None);
        assert!(view.covered(Point::new(14, 214)));
        assert!(!view.covered(Point::new(15, 214)));
    }
}
