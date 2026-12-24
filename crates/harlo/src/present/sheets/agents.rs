//! Settings → Agents' rows: The server's agents in the open project, the
//! sandbox their commands run in, what is kept from models, what a session
//! may cost, and the approvals it saved when someone chose "Always allow".

// Rust guideline compliant 2026-10-09

use harlo_core::claude::INTEGRATION;
use harlo_core::server::{Agent, Catalog};
use lucide_icons::Icon;

use super::{field, heading, int, note, opens_under, pair, switch};
use crate::app::{App, Field, Load, Setting, Status, Under};
use crate::present::glyph;
use crate::ui::SheetRow;
use crate::window;

/// The agents, the sandbox for their commands, then the saved approvals.
pub(super) fn agent_rows(app: &App, under: Option<Under>) -> Vec<SheetRow> {
    let mut rows = Vec::new();
    if under == Some(Under::Approvals) {
        approvals(app, &mut rows);
        return rows;
    }
    rows.push(note("These apply to every session on this server."));
    agents(app, &mut rows);
    commands(app, &mut rows);
    let saved = match &app.sheets.approvals.list {
        Load::Loaded(list) if list.is_empty() => "None saved".to_owned(),
        Load::Loaded(list) => format!("{} saved", list.len()),
        _ => "Remove an approval to be asked again.".to_owned(),
    };
    rows.push(opens_under("Saved approvals", &saved, Under::Approvals));
    rows
}

/// Whether agents' commands run in the sandbox, with its switch where
/// Harlo may change the server's config.
fn commands(app: &App, rows: &mut Vec<SheetRow>) {
    rows.push(heading("Permissions"));
    let page = &app.sheets.approvals;
    match &page.sandbox {
        _ if app.global_config().is_none() => {
            rows.push(note("Set in harlo.json on the server's computer."));
        }
        Load::Loaded(on) => rows.push(switch(
            Setting::Sandbox,
            "Sandbox commands",
            "Limits agent commands to the project and protects sign-ins.",
            *on,
        )),
        Load::Failed(why) => rows.push(pair("Sandbox", why, 2)),
        Load::Idle | Load::Loading => rows.push(pair("Sandbox", "Checking…", 3)),
    }
    if let Some(why) = &page.sandbox_error {
        rows.push(pair("Not changed", why, 2));
    }
    safeguards(app, rows);
}

/// What's kept from models and what a session may cost, where Harlo may
/// change the server's config.
fn safeguards(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.approvals;
    let set = match &page.session_config {
        _ if app.global_config().is_none() => return,
        Load::Loaded(set) => set,
        Load::Failed(why) => {
            rows.push(pair("Secrets and spending", why, 2));
            return;
        }
        Load::Idle | Load::Loading => return,
    };
    // (Claude Code reads what a failed command printed by itself.)
    let claude = app.catalog().is_some_and(|catalog| {
        let mut models = catalog.models.iter();
        models.any(|model| model.provider_id == INTEGRATION)
    });
    rows.push(switch(
        Setting::HideSecrets,
        "Hide secrets",
        if claude {
            "Keeps keys and passwords from models. Claude still sees those a failed command prints."
        } else {
            "Keeps keys and passwords from models. Files and commands still get the real ones."
        },
        set.hide_secrets,
    ));
    rows.push(heading("Spending"));
    rows.push(switch(
        Setting::SpendingLimit,
        "Spending limit",
        "A session asks you before it costs more. Plans count at API prices.",
        set.spending_limit.is_some(),
    ));
    if let Some(limit) = set.spending_limit {
        rows.push(field(
            Field::SpendingLimit,
            "Dollars per session",
            &limit.to_string(),
            "5",
        ));
    }
    if let Some(why) = &page.session_config_error {
        rows.push(pair("Not changed", why, 2));
    }
}

/// The open project's agents, as the server defines them.
fn agents(app: &App, rows: &mut Vec<SheetRow>) {
    rows.push(heading("Available agents"));
    rows.push(note(
        "Tab in the composer switches primary agents. Add your own in an agents folder.",
    ));
    match app.catalog() {
        Some(catalog) if catalog.agents.is_empty() => rows.push(note("No agents.")),
        Some(catalog) => {
            for agent in &catalog.agents {
                // A primary agent's kind stands out; a subagent's stays quiet.
                let tone = if agent.primary { 0 } else { 3 };
                rows.push(SheetRow {
                    glyph: glyph(if agent.read_only {
                        Icon::Eye
                    } else {
                        Icon::Bot
                    }),
                    ..pair(&agent.name, &agent_words(agent, catalog), tone)
                });
                if let Some(what) = agent.description.as_deref().and_then(first_sentence) {
                    rows.push(note(what));
                }
            }
        }
        None if matches!(app.status, Status::Connected { .. }) => rows.push(note("Loading…")),
        None => rows.push(note("Connect to a server to see its agents.")),
    }
}

/// The first sentence of `text`, or none when it's blank: an agent's
/// description often goes on to tell other agents how to call it.
fn first_sentence(text: &str) -> Option<&str> {
    let text = text.trim();
    let end = text.find(". ").map_or(text.len(), |at| at + 1);
    Some(&text[..end]).filter(|first| !first.is_empty())
}

/// How `agent` runs: as a session's agent, a subagent or both, with the
/// model it always uses and whether it can edit files.
fn agent_words(agent: &Agent, catalog: &Catalog) -> String {
    let mut words = vec![match (agent.primary, agent.subagent) {
        (true, true) => "Primary and subagent".to_owned(),
        (false, true) => "Subagent".to_owned(),
        (_, false) => "Primary".to_owned(),
    }];
    if let Some((provider, id)) = &agent.model {
        words.push(
            catalog
                .model(provider, id)
                .map_or_else(|| id.clone(), |model| model.name.clone()),
        );
    }
    if agent.read_only {
        words.push("Read-only".to_owned());
    }
    words.join(" · ")
}

/// What "Always allow" saved, each with its project and Remove.
fn approvals(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.approvals;
    rows.push(note(
        "From \u{201c}Always allow\u{201d}. Remove one to be asked again.",
    ));
    if let Some(why) = &page.error {
        rows.push(pair("Not removed", why, 2));
    }
    match &page.list {
        Load::Loaded(list) if list.is_empty() => rows.push(note("No saved approvals.")),
        Load::Loaded(list) => {
            for (index, approval) in list.iter().enumerate() {
                let project = app
                    .project_name_by_id(&approval.project_id)
                    .unwrap_or_else(|| approval.project_id.clone());
                let mut row = pair(
                    &format!("{}: {}", action_name(&approval.action), approval.resource),
                    &project,
                    3,
                );
                row.action = "Remove".into();
                row.setting = window::REMOVE_APPROVAL;
                row.choice = int(index);
                rows.push(row);
            }
        }
        Load::Failed(why) => rows.push(pair("Couldn't list them", why, 2)),
        Load::Loading => rows.push(note("Loading…")),
        Load::Idle => rows.push(note("Connect to a server to see them.")),
    }
}

/// `action` as a label: in words, with a capital first letter.
fn action_name(action: &str) -> String {
    if action == "outside_sandbox" {
        return "Shell, outside the sandbox".to_owned();
    }
    let words = action.replace('_', " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::action_name;

    #[test]
    fn a_saved_approvals_action_is_named_in_words() {
        assert_eq!(action_name("shell"), "Shell");
        assert_eq!(action_name("external_directory"), "External directory");
        assert_eq!(action_name("outside_sandbox"), "Shell, outside the sandbox");
        assert_eq!(action_name(""), "");
    }
}
