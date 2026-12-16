//! Settings → Experimental's rows: a switch for each of the server's
//! features that are still being tried.

// Rust guideline compliant 2026-10-09

use harlo_core::config::Experiment;

use super::{heading, note, pair, switch};
use crate::app::browser::Getting;
use crate::app::{App, Load, Setting};
use crate::present::browser::getting_text;
use crate::ui::SheetRow;
use crate::window;

/// What the page is for, then a switch for each feature where Harlo may
/// change the server's config.
pub(super) fn experimental_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.experiments;
    let mut rows = vec![note(
        "Features still being tried. Changes apply to every session on this server.",
    )];
    match &page.on {
        // Another computer's server reads its own config.
        _ if app.global_config().is_none() => {
            rows.push(note(
                "Set under experimental in harlo.json on the server's computer.",
            ));
        }
        Load::Loaded(on) => {
            // What agents get to work with, then what a session is told.
            let mut context = false;
            rows.push(heading("Session tools"));
            for experiment in Experiment::ALL {
                let told = matches!(
                    experiment,
                    Experiment::CachedInstructions
                        | Experiment::RecentSessions
                        | Experiment::Recall
                        | Experiment::RankedNotes
                        | Experiment::ProgressUpdates
                );
                if told && !std::mem::replace(&mut context, true) {
                    rows.push(heading("Session context"));
                }
                let (name, what) = words(experiment);
                rows.push(switch(
                    Setting::Experiment(experiment),
                    name,
                    what,
                    on.contains(&experiment),
                ));
            }
        }
        Load::Failed(why) => rows.push(pair("harlo.json", why, 2)),
        Load::Idle | Load::Loading => rows.push(note("Checking…")),
    }
    if let Some(why) = &page.error {
        rows.push(pair("Not changed", why, 2));
    }
    browser_rows(app, &mut rows);
    rows
}

/// The browser beside the chat: this window's, whatever server it follows.
fn browser_rows(app: &App, rows: &mut Vec<SheetRow>) {
    let browser = &app.browser;
    if browser.places.is_none() {
        return;
    }
    rows.push(heading("This window"));
    let on = app.preferences.browser;
    rows.push(switch(
        Setting::Browser,
        "Browser panel",
        if browser.ready {
            "Web pages beside the chat, with their own tabs and sign-ins. Agents can't use it."
        } else {
            "Web pages beside the chat, with their own tabs and sign-ins. Agents can't use it. \
             Downloads Chromium: 333 MB, and 373 MB on disk."
        },
        on,
    ));
    let button = |mut row: SheetRow, action: &str, step| {
        row.action = action.into();
        row.setting = step;
        row
    };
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
            pair("Browser files", "373 MB on disk", 3),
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
}

/// A feature's name and what it does.
fn words(experiment: Experiment) -> (&'static str, &'static str) {
    match experiment {
        Experiment::Todo => (
            "Todo list",
            "Agents keep a list of a task's steps above the message box. Costs more tokens.",
        ),
        Experiment::Outline => (
            "File outlines",
            "Agents list what a source file declares and read only the part they need.",
        ),
        Experiment::ScriptTools => (
            "Session tools in scripts",
            "Scripts agents write can read, search, edit and run commands. Costs more tokens.",
        ),
        Experiment::CachedInstructions => (
            "Cached instructions",
            "For OpenAI's GPT-6.2 and later: instructions go where the cache keeps them.",
        ),
        Experiment::RecentSessions => (
            "Recent sessions",
            "A new session is told the titles of the project's last sessions. Costs more tokens.",
        ),
        Experiment::Recall => (
            "Recall",
            "A new session is shown what earlier ones said about its task. Costs more tokens.",
        ),
        Experiment::RankedNotes => (
            "Agent-marked conventions",
            "Let agents mark a rule as a standing convention when they save it.",
        ),
        Experiment::ProgressUpdates => (
            "Progress notes",
            "Claude Opus and Sonnet 5.5, Fable 5 and later show short notes between tool calls instead of thought summaries.",
        ),
    }
}
