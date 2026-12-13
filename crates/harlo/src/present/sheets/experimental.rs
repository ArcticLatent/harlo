//! Settings → Experimental's rows: a switch for each of the server's
//! features that are still being tried.

// Rust guideline compliant 2026-10-09

use harlo_core::config::Experiment;

use super::{heading, note, pair, switch};
use crate::app::{App, Load, Setting};
use crate::ui::SheetRow;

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
    rows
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
            "Notes chosen for the task",
            "With more notes than fit, a session gets the ones that bear on its task.",
        ),
        Experiment::ProgressUpdates => (
            "Progress notes",
            "Claude Opus and Sonnet 5.5, Fable 5 and later show short notes between tool calls instead of thought summaries.",
        ),
    }
}
