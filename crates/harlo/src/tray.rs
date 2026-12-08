//! Harlo's tray icon: the logo with a dot while sessions work (blue) or
//! one needs you (amber), and a menu listing them.
//!
//! The logo is in its own colors, or its shape in white or black for a
//! panel whose icons are one color (Settings → General).
//!
//! On Linux the icon is a `StatusNotifierItem` on the session bus, which the
//! desktop's tray shows, on a thread of its own. On macOS it's an item in
//! the menu bar, on the window's thread. Either way what the user chooses
//! in it comes back through the callback given to [`Tray::start`].

// Rust guideline compliant 2026-10-09

use harlo_core::layout::TrayIcon;
use harlo_core::sessions::SessionSummary;
use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Transform};
use resvg::usvg;

use crate::app::App;

#[cfg_attr(target_os = "macos", path = "tray/mac.rs")]
#[cfg_attr(not(target_os = "macos"), path = "tray/linux.rs")]
mod platform;

pub use platform::Tray;

/// Harlo's logo, as the sidebar shows it.
const LOGO: &[u8] = include_bytes!("../ui/images/logo-mark.svg");

/// How much of the icon's square the logo takes. A panel's own icons keep
/// a margin (16 pixels of art in a 22 pixel square), and a logo drawn edge
/// to edge stands taller than its neighbors.
const MARK: f32 = 0.74;

/// The dot's colours: blue while sessions work, amber when one needs you.
const WORKING: [u8; 3] = [0x4c, 0x8d, 0xf6];
const WAITING: [u8; 3] = [0xf5, 0xa5, 0x24];

/// The ring around the dot, so it stands apart from the logo.
const RING: [u8; 3] = [0x1e, 0x1e, 0x22];

/// The dot's radius, and its ring's width, as parts of the icon's size.
const DOT: f32 = 0.24;
const RING_WIDTH: f32 = 0.07;

/// How many characters of a session's title the menu shows.
const TITLE_CHARS: usize = 48;

/// What the user chose in the tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Show the window.
    Show,
    /// Show the window on this session.
    Open(String),
    /// Quit Harlo.
    Quit,
}

/// A session the tray lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The server's session ID.
    pub id: String,
    /// Its title, as the sidebar shows it.
    pub title: String,
}

/// What the tray shows: the sessions that need the user, then those working.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Sessions waiting for an approval or an answer.
    pub waiting: Vec<Entry>,
    /// Sessions working, and not waiting.
    pub working: Vec<Entry>,
}

/// The sessions of every project, and of their worktrees, that need the
/// user or are working.
#[must_use]
pub fn summary(app: &App) -> Summary {
    let mut summary = Summary::default();
    let sessions = app.projects.iter().flat_map(|project| {
        project
            .sessions
            .iter()
            .chain(project.worktrees.iter().flat_map(|w| &w.sessions))
    });
    for session in sessions {
        let entry = || entry(session);
        if session.waiting {
            summary.waiting.push(entry());
        } else if session.busy {
            summary.working.push(entry());
        }
    }
    summary
}

/// A session as the tray lists it.
fn entry(session: &SessionSummary) -> Entry {
    let title = if session.title.is_empty() {
        "Untitled session".to_owned()
    } else {
        session.title.clone()
    };
    Entry {
        id: session.id.clone(),
        title,
    }
}

/// What the tray's tooltip says about `summary`.
#[must_use]
pub fn describe(summary: &Summary) -> String {
    let count = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    let mut parts = Vec::new();
    if !summary.waiting.is_empty() {
        parts.push(count(
            summary.waiting.len(),
            "session needs you",
            "sessions need you",
        ));
    }
    if !summary.working.is_empty() {
        parts.push(count(summary.working.len(), "working", "working"));
    }
    if parts.is_empty() {
        "Nothing running".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// The logo in the middle of a square of `size` pixels, drawn as `look`
/// says, with a dot of colour `dot` at the square's lower right; `None` when
/// the pixmap can't be made.
fn draw(
    logo: Option<&usvg::Tree>,
    size: u16,
    look: TrayIcon,
    dot: Option<[u8; 3]>,
) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(u32::from(size), u32::from(size))?;
    let extent = f32::from(size);
    if let Some(logo) = logo {
        let view = logo.size();
        let scale = extent * MARK / view.width().max(view.height());
        let left = (extent - view.width() * scale) / 2.0;
        let top = (extent - view.height() * scale) / 2.0;
        resvg::render(
            logo,
            Transform::from_row(scale, 0.0, 0.0, scale, left, top),
            &mut pixmap.as_mut(),
        );
    }
    // One color keeps the logo's shape: each pixel as opaque as it was.
    let shade = match look {
        TrayIcon::Color => None,
        TrayIcon::White => Some(u8::MAX),
        TrayIcon::Black => Some(0),
    };
    if let Some(shade) = shade {
        for pixel in pixmap.pixels_mut() {
            let alpha = pixel.alpha();
            // Premultiplied: a channel is the shade times the alpha.
            let channel = if shade == 0 { 0 } else { alpha };
            if let Some(one) = PremultipliedColorU8::from_rgba(channel, channel, channel, alpha) {
                *pixel = one;
            }
        }
    }
    if let Some(colour) = dot {
        let radius = extent * DOT;
        let centre = extent - radius;
        for (colour, r) in [(RING, radius), (colour, radius - extent * RING_WIDTH)] {
            let circle = PathBuilder::from_circle(centre, centre, r)?;
            let mut paint = Paint::default();
            paint.set_color_rgba8(colour[0], colour[1], colour[2], u8::MAX);
            paint.anti_alias = true;
            pixmap.fill_path(
                &circle,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    Some(pixmap)
}

/// `text` as a menu shows a session's title: long ones are cut.
fn titled(text: &str) -> String {
    let mut cut: String = text.chars().take(TITLE_CHARS).collect();
    if text.chars().nth(TITLE_CHARS).is_some() {
        cut.push('…');
    }
    cut
}
