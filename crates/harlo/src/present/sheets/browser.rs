//! Settings → Browser's rows: the panel beside the chat, whether agents use
//! it, and what it keeps on this computer.

// Rust guideline compliant 2026-10-09

use harlo_browser::Runtime;

use super::{heading, note, pair, switch};
use crate::app::browser::Getting;
use crate::app::{App, Setting};
use crate::present::browser::getting_text;
use crate::ui::SheetRow;
use crate::window;

/// The room Chromium's files take.
fn on_disk() -> String {
    format!("{} MB on disk", Runtime::ON_DISK / 1_000_000)
}

/// The panel's switch, then the agents' while it's on, then what's stored.
pub(super) fn browser_rows(app: &App) -> Vec<SheetRow> {
    let browser = &app.browser;
    if browser.places.is_none() {
        return vec![note("This copy of Harlo has no browser.")];
    }
    let on = app.preferences.browser;
    let about = if browser.ready {
        "Web pages beside the chat, with their own tabs and sign-ins.".to_owned()
    } else {
        format!(
            "Web pages beside the chat, with their own tabs and sign-ins. \
             Downloads Chromium: {} MB, and {}.",
            Runtime::DOWNLOAD / 1_000_000,
            on_disk()
        )
    };
    let mut rows = vec![switch(Setting::Browser, "Browser panel", &about, on)];
    if on {
        rows.push(heading("Agents"));
        rows.push(switch(
            Setting::BrowserAgents,
            "Agents use the browser",
            if app.location.is_local() {
                "Agents open pages, read them, click and fill in forms. You're asked about each \
                 site in the chat, and agents never get passwords. Costs more tokens."
            } else {
                "Only agents of this computer's server can."
            },
            app.preferences.browser_agents,
        ));
    }
    let stored = stored_rows(app);
    if !stored.is_empty() {
        rows.push(heading("On this computer"));
        rows.extend(stored);
    }
    rows
}

/// Chromium's files and what it kept of the person's browsing.
fn stored_rows(app: &App) -> Vec<SheetRow> {
    let browser = &app.browser;
    let on = app.preferences.browser;
    let button = |mut row: SheetRow, action: &str, step| {
        row.action = action.into();
        row.setting = step;
        row
    };
    let mut rows = Vec::new();
    if let Some(getting) = browser.getting {
        let row = pair("Browser files", &getting_text(getting), 3);
        rows.push(match getting {
            Getting::Downloading(_) => button(row, "Stop", window::BROWSER_STOP),
            Getting::Unpacking(_) => row,
        });
    } else if let Some(why) = &browser.error {
        rows.push(button(
            pair("Browser files", why, 2),
            "Download again",
            window::BROWSER_DOWNLOAD,
        ));
    } else if on && !browser.ready {
        rows.push(button(
            pair("Browser files", "Not downloaded", 3),
            "Download",
            window::BROWSER_DOWNLOAD,
        ));
    } else if !on && browser.ready {
        rows.push(button(
            pair("Browser files", &on_disk(), 3),
            "Delete",
            window::BROWSER_DELETE,
        ));
    }
    if browser.ready {
        let (said, tone) = match &browser.cleared {
            None => ("Sign-ins, cookies and history. Closes its tabs.", 3),
            Some(Ok(())) => ("Cleared", 1),
            Some(Err(why)) => (why.as_str(), 2),
        };
        rows.push(button(
            pair("Browsing data", said, tone),
            "Clear",
            window::BROWSER_CLEAR,
        ));
    }
    rows
}
