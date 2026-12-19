//! The open session's header and the lines above its composer.

// Rust guideline compliant 2026-10-09

use harlo_core::server::{Delivery, Goal, GoalStatus, Job, JobKind};
use harlo_core::theme::Tokens;
use harlo_core::timeline::{TodoStatus, todo_counts};
use lucide_icons::Icon;
use slint::SharedString;

use super::glyph;
use crate::app::{App, Panel};
use crate::model::ChildState;
use crate::theme::color;
use crate::ui::{InboxRow, State};

/// The kind of queued item the server adds itself, as a note to the agent.
const SYNTHETIC: &str = "synthetic";

/// What the composer says while the session works, and while it waits.
const PLACEHOLDER_BUSY: &str = "Queue a message…";
const PLACEHOLDER: &str = "Send a message to continue this session…";

/// Where the open session works, as the footer and its heading say it:
/// its project, then the branch checked out there, as `webapp / main`.
///
/// Empty with no session open; the folder's name where it's no project,
/// and no branch outside a repository.
#[must_use]
pub fn place(app: &App) -> String {
    let Some(folder) = app.active.as_deref().and_then(|id| app.session_folder(id)) else {
        return String::new();
    };
    let project = app
        .projects
        .iter()
        .find(|p| p.directory == folder)
        .map(|p| p.name.clone())
        .or_else(|| {
            std::path::Path::new(&folder)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or(folder);
    match app
        .changes
        .status
        .as_ref()
        .and_then(|s| s.branch.as_deref())
    {
        Some(branch) if !branch.is_empty() => format!("{project} / {branch}"),
        _ => project,
    }
}

/// Shows session `id`'s header and composer placeholder.
pub fn header(app: &App, id: &str, state: &State<'_>) {
    let t = &app.tokens;
    let title = app.title(id);
    state.set_session_id(id.into());
    state.set_session_title(if title.is_empty() {
        "Untitled session".into()
    } else {
        title.into()
    });
    if let Some(parent) = app.parent_of(id) {
        let name = parent
            .title
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Untitled session".to_owned());
        state.set_session_parent(name.into());
        state.set_session_parent_id(parent.id.as_str().into());
    } else {
        state.set_session_parent(SharedString::new());
        state.set_session_parent_id(SharedString::new());
    }
    // The agent by name, with its colour and whether it leaves files alone;
    // a subagent's session runs one the picker doesn't offer.
    let current = app.current_agent();
    let agent = current.as_deref().and_then(|id| app.agent(id));
    let read_only = agent.as_ref().is_some_and(|a| a.read_only);
    state.set_session_agent_glyph(glyph(if read_only { Icon::Eye } else { Icon::Bot }));
    state.set_session_agent_color(color(
        agent
            .as_ref()
            .and_then(|a| a.color)
            .map_or(t.text_accent, |c| t.ink(c)),
    ));
    let name = agent.map(|a| a.name).or(current).unwrap_or_default();
    state.set_session_agent(name.into());
    state.set_session_read_only(read_only);
    state.set_session_model(
        app.current_model_choice()
            .map(|m| m.name)
            .unwrap_or_default()
            .into(),
    );
    let busy = app.is_busy(id);
    state.set_session_busy(busy);
    state.set_session_placeholder(if busy {
        crate::keys::written(PLACEHOLDER_BUSY).as_ref().into()
    } else {
        PLACEHOLDER.into()
    });
}

/// The line saying which app session `id`'s agent uses on the desktop.
fn desktop_row(t: &Tokens, app: &App, id: &str) -> Option<InboxRow> {
    let using = app.desktop.using(id)?;
    Some(InboxRow {
        kind: 6,
        id: id.into(),
        glyph: glyph(Icon::Monitor),
        glyph_color: color(t.text_interactive_base),
        strong: "Desktop".into(),
        text: format!("The agent is using {using}").into(),
        action: "Stop".into(),
        ..InboxRow::default()
    })
}

/// The lines above session `id`'s composer: its goal, its todos, subagents
/// at work, and prompts waiting for it.
#[must_use]
pub fn inbox(app: &App, id: &str) -> Vec<InboxRow> {
    let t = &app.tokens;
    let mut rows = Vec::new();
    if let Some(goal) = app.goal(id) {
        rows.push(goal_row(t, goal));
    }
    // The agent's list, while something on it is still to do. After a
    // run that was stopped it's no longer what the agent is doing; the
    // Todos panel keeps it.
    if let Some(todos) = app.todos(id)
        && todos.iter().any(|todo| !todo.status.is_settled())
        && !app.left_off(id)
    {
        let (done, total) = todo_counts(todos);
        let current = todos
            .iter()
            .find(|todo| todo.status == TodoStatus::InProgress)
            .or_else(|| todos.iter().find(|todo| todo.status == TodoStatus::Pending))
            .map(|todo| todo.content.clone())
            .unwrap_or_default();
        rows.push(InboxRow {
            kind: 1,
            glyph: glyph(Icon::ListChecks),
            glyph_color: color(t.icon_base),
            strong: format!("{done} of {total}").into(),
            text: current.into(),
            // A way to the list, unless it's already open beside.
            action: if app.panel_shown(Panel::Todos) {
                SharedString::new()
            } else {
                "Todos".into()
            },
            done: number(done),
            total: number(total),
            ..InboxRow::default()
        });
    }
    // Subagents still at work, or asking the user, each a click away.
    for child in app.active_children(id) {
        let stoppable = app.subagent_job(id, &child.id).is_some();
        let (note, note_color, working) = match child.state {
            ChildState::Waiting => ("Needs you", t.icon_warning_base, false),
            ChildState::Working | ChildState::Idle => ("Working", t.text_interactive_base, true),
        };
        rows.push(InboxRow {
            kind: 2,
            id: child.id.into(),
            glyph: glyph(Icon::Bot),
            glyph_color: color(child.color.unwrap_or(t.icon_base)),
            strong: child.agent.into(),
            text: child.task.into(),
            note: note.into(),
            note_color: color(note_color),
            working,
            action: "Open".into(),
            // One in the background can be stopped from here.
            cancel: stoppable,
            ..InboxRow::default()
        });
    }
    // Work it sent to the background, each with a way to stop it.
    rows.extend(app.jobs(id).filter_map(|job| job_row(t, job)));
    // The server's own notes to the agent aren't the user's to see or cancel.
    let busy = app.is_busy(id);
    // An agent using another app while it works, with a way to stop it.
    rows.extend(desktop_row(t, app, id).filter(|_| busy));
    let waiting = app
        .inbox(id)
        .iter()
        .filter(|item| item.kind != SYNTHETIC)
        .map(|item| (item, false));
    let sending = app.queued_sending(id).map(|item| (item, true));
    for (item, on_its_way) in waiting.chain(sending) {
        let steering = item.delivery == Delivery::Steer;
        let mut row = InboxRow {
            kind: 3,
            id: item.id.as_str().into(),
            glyph: glyph(if steering {
                Icon::CornerDownRight
            } else {
                Icon::Clock
            }),
            glyph_color: color(t.icon_base),
            strong: if steering { "Steering" } else { "Queued" }.into(),
            text: item.text.as_deref().unwrap_or(&item.kind).into(),
            note_color: color(t.text_weak),
            ..InboxRow::default()
        };
        if on_its_way {
            row.note = "Sending…".into();
            row.working = true;
        } else {
            row.cancel = true;
            if !busy {
                // Once it stops, the server holds what's waiting until the next prompt.
                row.note = "Sends before your next message".into();
            } else if !steering {
                row.action = "Steer now".into();
            }
        }
        rows.push(row);
    }
    for row in &mut rows {
        preview(&mut row.text);
        preview(&mut row.detail);
    }
    rows
}

/// Keep only the first nonempty line in the compact status preview.
fn preview(text: &mut SharedString) {
    if !text.contains(['\r', '\n']) {
        return;
    }
    let mut lines = text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let first = lines.next().unwrap_or_default();
    *text = if lines.next().is_some() {
        format!("{first} …").into()
    } else {
        first.into()
    };
}

/// A job the session sent to the background, with Stop; `None` for a
/// subagent, which shows in the subagents' rows with its own Stop.
fn job_row(t: &Tokens, job: &Job) -> Option<InboxRow> {
    let (icon, strong, text) = match &job.kind {
        JobKind::Subagent { .. } => return None,
        JobKind::Shell { command } => (Icon::Terminal, "Command", command.clone()),
        JobKind::Script => (
            Icon::Code,
            "Script",
            job.title.clone().unwrap_or_else(|| "Code Mode".to_owned()),
        ),
        JobKind::Image { path } => (Icon::Image, "Picture", path.clone()),
        JobKind::Video { path } => (Icon::Film, "Video", path.clone()),
    };
    Some(InboxRow {
        kind: 5,
        id: job.id.as_str().into(),
        glyph: glyph(icon),
        glyph_color: color(t.icon_base),
        strong: strong.into(),
        text: text.into(),
        note: "In the background".into(),
        note_color: color(t.text_interactive_base),
        working: true,
        action: "Stop".into(),
        ..InboxRow::default()
    })
}

/// The session's goal: what it is, where it stands and why, and what
/// can be done to it. The action and the row's ID are the `/goal` words
/// they send.
fn goal_row(t: &Tokens, goal: &Goal) -> InboxRow {
    let (icon, note, tone, action) = match goal.status {
        GoalStatus::Active => (Icon::Goal, "Active", t.text_interactive_base, "pause"),
        GoalStatus::Paused => (Icon::CirclePause, "Paused", t.icon_warning_base, "resume"),
        GoalStatus::Complete => (Icon::CircleCheck, "Reached", t.icon_success_base, "clear"),
    };
    let detail = match (&goal.reason, goal.status) {
        (Some(reason), _) => reason.clone(),
        (None, GoalStatus::Active) if goal.rounds > 0 => {
            format!("Round {} of {}", goal.rounds, goal.max_rounds)
        }
        (None, _) => String::new(),
    };
    InboxRow {
        kind: 4,
        id: action.into(),
        glyph: glyph(icon),
        glyph_color: color(tone),
        strong: "Goal".into(),
        text: goal.objective.as_str().into(),
        detail: detail.into(),
        note: note.into(),
        note_color: color(tone),
        working: goal.status == GoalStatus::Active,
        action: match goal.status {
            GoalStatus::Active => "Pause",
            GoalStatus::Paused => "Resume",
            GoalStatus::Complete => "Dismiss",
        }
        .into(),
        // A reached goal has nothing left to stop; Dismiss clears it.
        cancel: goal.status != GoalStatus::Complete,
        ..InboxRow::default()
    }
}

/// A count as the UI's `int`.
fn number(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}
