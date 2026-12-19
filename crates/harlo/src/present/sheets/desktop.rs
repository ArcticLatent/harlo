//! Settings → Desktop control's rows: whether agents use the desktop's
//! apps, what they may and may not do, and the desktop Harlo runs on.

// Rust guideline compliant 2026-10-09

use super::{heading, note, pair, switch};
use harlo_desktop::Access;

use crate::app::desktop_agents::{SUPPORTED, on_x11};
use crate::app::{App, Setting};
use crate::ui::SheetRow;
use crate::window::TURN_ON_ACCESSIBILITY;

/// The switch, what it allows, and the kind of desktop.
pub(super) fn desktop_rows(app: &App) -> Vec<SheetRow> {
    if !SUPPORTED {
        return vec![note("Desktop control works on Linux so far.")];
    }
    let about = if app.location.is_local() {
        "Agents read other apps' windows, press their buttons and fill in their fields. You're \
         asked about each app in the chat, and you can stop an agent above the chat's message \
         box. Costs more tokens."
    } else {
        "Only agents of this computer's server can."
    };
    let mut rows = vec![switch(
        Setting::DesktopAgents,
        "Agents use desktop apps",
        about,
        app.preferences.desktop_agents,
    )];
    rows.push(heading("Never"));
    rows.push(note(
        "Password fields, Harlo itself, the desktop's panels and lock screen, and sign-in or \
         password prompts.",
    ));
    rows.push(heading("This desktop"));
    rows.push(pair("Session", session_kind(), 3));
    access_rows(app, &mut rows);
    rows.push(note(if on_x11() {
        "Agents can also see an app's window, click and press keys in it. Its window comes to \
         the front first, and keys never go into password fields."
    } else {
        "Agents read apps and use their controls. Pictures, clicks and keys work on X11 only, \
         so far."
    }));
    rows
}

/// Whether apps show their controls, and the button that has them all do.
fn access_rows(app: &App, rows: &mut Vec<SheetRow>) {
    const NAME: &str = "Accessibility";
    match app.desktop.access {
        None => rows.push(pair(NAME, "Checking…", 3)),
        Some(Access::On) => rows.push(pair(NAME, "On for every app", 1)),
        Some(Access::Off) => {
            rows.push(SheetRow {
                setting: TURN_ON_ACCESSIBILITY,
                action: "Turn on".into(),
                ..pair(NAME, "On for GTK apps only", 4)
            });
            rows.push(note(
                "Apps on Qt, Chromium, Electron or Firefox show their controls only when it's \
                 on for every app. It's the switch screen readers use, and it stays on. Apps \
                 already open see it when they start again.",
            ));
        }
        Some(Access::Missing) => {
            rows.push(pair(NAME, "Not running", 2));
            rows.push(note(
                "Agents find no apps without it. Install at-spi2-core from your system's \
                 packages, then sign out and in again.",
            ));
        }
    }
    if let Some(failed) = &app.desktop.access_failed {
        rows.push(note(&format!("It couldn't be turned on: {failed}")));
    }
}

/// The kind of desktop session Harlo runs in, as people know it.
fn session_kind() -> &'static str {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("wayland") => "Wayland",
        Ok("x11") => "X11",
        _ if std::env::var_os("WAYLAND_DISPLAY").is_some() => "Wayland",
        _ if std::env::var_os("DISPLAY").is_some() => "X11",
        _ => "Unknown",
    }
}
