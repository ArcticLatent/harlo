//! Settings → Schedules' rows: the list, one schedule's page, and the form
//! for a new one.

// Rust guideline compliant 2026-10-09

use harlo_core::schedules::{
    Does, SOON, When, describe_now, known_zone, moment_in_zone, schedule_moment,
};
use harlo_core::server::{Automation, AutomationAction, AutomationStatus, ScheduledRunStatus};
use lucide_icons::Icon;

use super::{PROJECT, choice, glyph, heading, home_relative, int, live_field, note, pair, switch};
use crate::app::{
    App, Field, Load, SchedulePage, ScheduleRecipe, Setting, SettingChoice, schedule_session,
};
use crate::model::session_label;
use crate::ui::SheetRow;
use crate::window;

/// The list of schedules, one schedule, or the new one's form.
pub(super) fn schedule_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.schedules;
    match &page.page {
        SchedulePage::List => list_rows(app),
        SchedulePage::New => new_rows(app),
        SchedulePage::Shown(id) => match page.get(id) {
            Some(automation) => shown_rows(app, automation),
            None => list_rows(app),
        },
    }
}

/// What schedules are, the switch that allows them, and every schedule.
fn list_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.schedules;
    let mut rows = vec![
        note("Scheduled tasks run on the server, even when Harlo is closed."),
        heading("Automation"),
    ];
    match &page.allowed {
        Load::Loaded(on) => rows.push(switch(
            Setting::Automations,
            "Allow schedules",
            "For every project on this server.",
            *on,
        )),
        Load::Failed(why) => rows.push(pair("harlo.json", why, 2)),
        // Another computer's server reads its own config.
        Load::Idle => rows.push(note(
            "Schedules run unless automations is set to false in harlo.json on the \
             server's computer.",
        )),
        Load::Loading => {}
    }
    if let Some(why) = &page.allow_error {
        rows.push(pair("Not changed", why, 2));
    }

    rows.push(heading("Your schedules"));
    match &page.list {
        // While they're off, the way to one is the switch above.
        Load::Loaded(list) if list.is_empty() && page.allowed == Load::Loaded(false) => {
            rows.push(note(
                "No schedules yet. Turn on Allow schedules to add one.",
            ));
        }
        Load::Loaded(list) if list.is_empty() => rows.push(note("No schedules yet.")),
        Load::Loaded(list) => {
            for (index, automation) in list.iter().enumerate() {
                rows.push(SheetRow {
                    kind: PROJECT,
                    name: automation.name.as_str().into(),
                    value: summary(app, automation).into(),
                    glyph: glyph(status_icon(automation.status)),
                    setting: window::PICK_SCHEDULE,
                    choice: int(index),
                    ..SheetRow::default()
                });
            }
        }
        Load::Failed(why) => rows.push(pair("Couldn't list them", why, 2)),
        Load::Idle | Load::Loading => rows.push(note("Loading…")),
    }
    if page.allowed != Load::Loaded(false) {
        let mut new = pair("", "", 3);
        new.action = "New schedule".into();
        new.setting = window::NEW_SCHEDULE;
        rows.push(new);
        rows.push(heading("Start with a recipe"));
        for (index, recipe) in ScheduleRecipe::ALL.into_iter().enumerate() {
            let (name, cron, _) = recipe.defaults();
            rows.push(SheetRow {
                kind: PROJECT,
                name: name.into(),
                value: describe_now(&harlo_core::server::AutomationTrigger::Cron(
                    cron.to_owned(),
                ))
                .into(),
                glyph: glyph(Icon::CalendarClock),
                setting: window::PICK_SCHEDULE_RECIPE,
                choice: int(index),
                ..SheetRow::default()
            });
        }
        rows.push(note(
            "Recipes start as drafts. Nothing runs until you enable it.",
        ));
    }
    rows
}

/// A schedule's page: when it runs, where its prompt goes, how its runs
/// went, and pausing, resuming and deleting it.
fn shown_rows(app: &App, automation: &Automation) -> Vec<SheetRow> {
    let page = &app.sheets.schedules;
    // The way back is in the line that says where the page is.
    let mut rows = vec![pair(
        &automation.name,
        &describe_now(&automation.trigger),
        3,
    )];
    if let Some(why) = &page.error {
        rows.push(pair("Not changed", why, 2));
    }

    rows.push(heading("When"));
    rows.push(pair("Runs", &describe_now(&automation.trigger), 0));
    rows.push(match (automation.status, automation.next_due_at) {
        (AutomationStatus::Paused, _) => pair("Next", "Paused", 4),
        (AutomationStatus::Done, _) => pair("Next", "It won't run again", 3),
        (AutomationStatus::Active, Some(next)) => pair(
            "Next",
            &capitalised(&moment_in_zone(next, &automation.time_zone)),
            0,
        ),
        (AutomationStatus::Active, None) => pair("Next", "Not set", 3),
    });
    rows.push(pair(
        "Time zone",
        &format!("{} · schedule time", automation.time_zone),
        3,
    ));

    rows.extend(action_rows(app, automation));

    rows.push(heading("Runs so far"));
    if matches!(automation.action, AutomationAction::Prompt { .. }) {
        rows.extend(run_rows(app, automation));
    }
    if !matches!(&page.runs, Load::Loaded(runs) if !runs.is_empty()) {
        rows.extend(legacy_run_rows(automation));
    }

    rows.push(heading("Change"));
    match automation.status {
        AutomationStatus::Active => {
            let mut pause = pair("Pause", "Runs stop until you resume the schedule.", 3);
            pause.action = if page.busy { "Pausing…" } else { "Pause" }.into();
            pause.setting = window::PAUSE_SCHEDULE;
            rows.push(pause);
        }
        AutomationStatus::Paused => {
            let mut resume = pair(
                "Resume",
                "A missed one-off runs once; a repeating one at its next time.",
                3,
            );
            resume.action = if page.busy { "Resuming…" } else { "Resume" }.into();
            resume.setting = window::RESUME_SCHEDULE;
            rows.push(resume);
        }
        AutomationStatus::Done => {}
    }
    let asked = page.deleting.as_deref() == Some(automation.id.as_str());
    let mut delete = pair(
        "Delete",
        if asked {
            "Delete it for good?"
        } else {
            "The session and its history are kept."
        },
        if asked { 4 } else { 3 },
    );
    delete.action = if asked { "Delete for good" } else { "Delete" }.into();
    delete.setting = window::DELETE_SCHEDULE;
    delete.risky = true;
    rows.push(delete);
    if matches!(automation.action, AutomationAction::Prompt { .. }) {
        rows.extend(telegram_rows(page, &automation.id));
    }
    rows
}

/// The saved opt-in, or the disclosure and form for enabling it.
fn telegram_rows(page: &crate::app::Schedules, id: &str) -> Vec<SheetRow> {
    let telegram = &page.telegram;
    let mut rows = vec![heading("Telegram notices")];
    if telegram.saving(id) {
        rows.push(note("Saving Telegram notices…"));
        return rows;
    }
    match &telegram.status {
        Load::Idle => rows.push(telegram_refresh("Not checked", "Check availability")),
        Load::Loading => rows.push(note("Checking Telegram notices…")),
        Load::Failed(why) => {
            rows.push(telegram_error(why));
            rows.push(telegram_refresh("", "Retry"));
        }
        Load::Loaded(destination) => {
            rows.push(note(
                "Telegram gets only the public label you write and how the run went: completed, failed or interrupted. Prompts and results are not sent to Telegram.",
            ));
            rows.push(note("This setting affects only this schedule and applies to everyone using this server."));
            if let Some(destination) = destination {
                rows.push(pair("Public label", destination.label(), 0));
                rows.push(pair(
                    "Telegram chat ID",
                    &destination.chat_id().to_string(),
                    0,
                ));
                let address = if destination.base_url().is_empty() {
                    "None: notices have no link"
                } else {
                    destination.base_url()
                };
                rows.push(pair("Harlo HTTPS address", address, 0));
                let mut row = pair("Delivery", "Enabled on this server for this schedule.", 0);
                row.action = "Disable Telegram notices".into();
                row.setting = window::DISABLE_SCHEDULE_TELEGRAM;
                rows.push(row);
            } else {
                rows.push(note("First connect a bot in Settings → Messaging. The chat ID starts as the account paired for private chat; for a group, use the group’s ID and add the bot to it."));
                rows.push(live_field(
                    Field::ScheduleTelegramChat,
                    "Telegram chat ID",
                    &telegram.chat,
                    "Signed number, e.g. -1001234567890",
                ));
                rows.push(live_field(
                    Field::ScheduleTelegramLabel,
                    "Public label",
                    &telegram.label,
                    "A short label safe to share",
                ));
                rows.push(live_field(
                    Field::ScheduleTelegramUrl,
                    "Harlo HTTPS address",
                    &telegram.url,
                    "Optional",
                ));
                rows.push(note("Only if this server opens at a public https:// address. Each notice then links to its run, which opens with the server’s password. Leave it empty otherwise."));
                let mut row = pair("Delivery", "Off for this schedule on this server.", 3);
                row.action = "Enable Telegram notices".into();
                row.setting = window::ENABLE_SCHEDULE_TELEGRAM;
                rows.push(row);
            }
        }
    }
    if let Some(why) = &telegram.error {
        rows.push(telegram_error(why));
    }
    rows
}

fn telegram_error(why: &str) -> SheetRow {
    let mut row = note(why);
    row.tone = 2;
    row
}

fn telegram_refresh(value: &str, action: &str) -> SheetRow {
    let mut row = pair("Telegram delivery", value, 3);
    row.action = action.into();
    row.setting = window::REFRESH_SCHEDULE_TELEGRAM;
    row
}

/// Older servers and non-prompt actions only report the most recent dispatch.
fn legacy_run_rows(automation: &Automation) -> Vec<SheetRow> {
    let mut rows = Vec::new();
    let last = match (automation.last_run_at, &automation.last_outcome) {
        (Some(at), Some(outcome)) => {
            format!("{}, {outcome}", moment_in_zone(at, &automation.time_zone))
        }
        (Some(at), None) => moment_in_zone(at, &automation.time_zone),
        _ => "Not yet".to_owned(),
    };
    let failed = automation
        .last_outcome
        .as_deref()
        .is_some_and(|o| o == "failed" || o == "expired");
    rows.push(pair("Last", &last, if failed { 2 } else { 0 }));
    rows.push(pair("Count", &automation.run_count.to_string(), 0));
    if let Some(output) = automation.last_output.as_deref().filter(|o| !o.is_empty()) {
        rows.push(note(output));
    }

    rows
}

/// Recent occurrences, each linked to its own saved prompt when available.
fn run_rows(app: &App, automation: &Automation) -> Vec<SheetRow> {
    let mut refresh = pair("Recent prompt runs", "Up to 30, newest first", 0);
    refresh.action = "Refresh".into();
    refresh.setting = window::REFRESH_SCHEDULE;
    let mut rows = vec![refresh];
    match &app.sheets.schedules.runs {
        Load::Idle | Load::Loading => rows.push(note("Loading run history…")),
        Load::Failed(why) => rows.push(pair("Run history unavailable", why, 2)),
        Load::Loaded(runs) => {
            for (index, run) in runs.iter().enumerate() {
                let (label, tone) = match run.status {
                    ScheduledRunStatus::Queued => ("Queued", 3),
                    ScheduledRunStatus::Running => ("Running", 3),
                    ScheduledRunStatus::Blocked => ("Blocked · waiting for input", 2),
                    ScheduledRunStatus::Succeeded => ("Completed", 0),
                    ScheduledRunStatus::Failed => ("Failed", 2),
                    ScheduledRunStatus::Interrupted => ("Interrupted", 2),
                    _ => ("Unknown", 3),
                };
                let due = schedule_moment(run.due_at, &automation.time_zone);
                let delayed = run.fired_at.saturating_sub(run.due_at) > 60_000;
                let time = if delayed {
                    format!("{due} · fired late")
                } else {
                    due
                };
                let mut row = pair(label, &time, tone);
                if run.message_id.is_some() {
                    row.action = "Open run".into();
                    row.setting = window::OPEN_SCHEDULE_RUN;
                    row.choice = int(index);
                }
                rows.push(row);
                if let Some(detail) = &run.detail {
                    rows.push(note(detail));
                }
            }
        }
    }
    rows
}

/// What a schedule does: its project, its prompt, command or code, and
/// the session it belongs to, which opens from its row.
fn action_rows(app: &App, automation: &Automation) -> Vec<SheetRow> {
    let mut rows = Vec::new();
    rows.push(heading("What it does"));
    rows.push(pair(
        "Project",
        &project_name(app, &automation.directory),
        0,
    ));
    // The session it belongs to opens from its row.
    let opens = |mut row: SheetRow| {
        if schedule_session(automation).is_some() {
            row.action = "Open".into();
            row.setting = window::OPEN_SCHEDULE_SESSION;
        }
        row
    };
    let maker = automation
        .session_id
        .as_deref()
        .map(|id| session_name(app, id));
    match &automation.action {
        AutomationAction::Prompt {
            prompt,
            session,
            subagent,
        } => {
            // With no session named, the prompt goes to the one that
            // made the schedule.
            let to = match (session, subagent) {
                // Its session waits in the archive until the first run.
                (Some(id), _) if automation.run_count == 0 && !listed(app, id) => {
                    format!("{}, from its first run", automation.name)
                }
                (Some(id), _) => session_name(app, id),
                (None, Some(agent)) => format!("A new {agent} subagent each time"),
                (None, None) => maker.clone().unwrap_or_default(),
            };
            let row = pair("Goes to", &to, 0);
            rows.push(if subagent.is_some() { row } else { opens(row) });
            if let (Some(maker), Some(_)) = (&maker, subagent) {
                rows.push(opens(pair("Session", maker, 0)));
            }
            rows.push(note(prompt));
        }
        AutomationAction::Code { code } => {
            rows.push(pair("Runs", "Code, with no model", 0));
            if let Some(maker) = &maker {
                rows.push(opens(pair("Session", maker, 0)));
            }
            rows.push(note(code));
        }
        AutomationAction::Shell { command } => {
            rows.push(pair("Runs", "A shell command, with no model", 0));
            if let Some(maker) = &maker {
                rows.push(opens(pair("Session", maker, 0)));
            }
            rows.push(note(command));
        }
    }
    rows
}

/// The form for a new schedule.
/// The time-zone field, and a warning under it when no zone has the name.
fn zone_rows(zone: &str) -> Vec<SheetRow> {
    let mut rows = vec![live_field(
        Field::ScheduleZone,
        "Time zone",
        zone,
        "Server default; or e.g. America/Toronto",
    )];
    if !known_zone(zone) {
        rows.push(pair(
            "Not a time zone",
            "Use a name such as America/Toronto, or leave it empty for the server's",
            2,
        ));
    }
    rows
}

fn new_rows(app: &App) -> Vec<SheetRow> {
    let page = &app.sheets.schedules;
    let draft = &page.draft;
    let mut back = pair("New schedule", "Runs on Harlo's server", 3);
    back.action = "Cancel".into();
    back.setting = window::ALL_SCHEDULES;
    let mut rows = vec![
        back,
        live_field(
            Field::ScheduleName,
            "Name",
            &draft.name,
            "Morning build check",
        ),
        heading("When"),
        choice(app, SettingChoice::ScheduleWhen, "Runs", ""),
        {
            let mut time = live_field(
                Field::ScheduleTime,
                draft.when.label(),
                &draft.time,
                draft.when.hint(),
            );
            time.label = "Time".into();
            time
        },
        note(draft.when.help()),
    ];
    if draft.when == When::Once && draft.recipe.is_none() {
        rows.extend(soon_rows(app));
    }
    if draft.recipe.is_some() {
        rows.extend(zone_rows(&draft.time_zone));
        rows.extend(timing_rows(page));
    }
    rows.push(heading("What it does"));
    let folder = draft
        .folder
        .as_deref()
        .map_or_else(|| "Choose one".to_owned(), |f| project_name(app, f));
    if draft.folder.is_none() && app.projects.is_empty() {
        rows.push(pair("Project", "Add a project first, with + Project", 4));
    } else {
        let tone = if draft.folder.is_some() { 0 } else { 3 };
        let mut project = pair("Project", &folder, tone);
        project.action = "Change".into();
        project.setting = window::CHOOSE_SCHEDULE_FOLDER;
        rows.push(project);
    }
    if draft.recipe.is_none() {
        rows.push(choice(app, SettingChoice::ScheduleDoes, "Does", ""));
    }
    if draft.does == Does::Prompt {
        let to = draft.session.as_deref().map_or_else(
            || "A new session named after the schedule".to_owned(),
            |id| session_name(app, id),
        );
        let mut session = pair("Goes to", &to, 0);
        session.action = "Change".into();
        if draft.recipe.is_none() {
            session.setting = window::CHOOSE_SCHEDULE_SESSION;
        } else {
            session.action = "".into();
        }
        rows.push(session);
        if draft.recipe.is_some() {
            rows.extend(agent_model_rows(app));
            rows.push(note("Uses the session's normal permissions. If approval, project trust or an answer is needed, the run waits. This doesn't enable Unattended or grant new permissions."));
        }
    }
    rows.push(live_field(
        Field::SchedulePrompt,
        draft.does.label(),
        &draft.prompt,
        draft.does.hint(),
    ));
    if !draft.does.help().is_empty() {
        rows.push(note(draft.does.help()));
    }
    let mut create = pair("", "", 3);
    if let Some(why) = &page.error {
        create.value = why.as_str().into();
        create.tone = 2;
    }
    create.action = if page.busy {
        "Creating…"
    } else if draft.recipe.is_some() {
        "Enable schedule"
    } else {
        "Create schedule"
    }
    .into();
    create.setting = window::CREATE_SCHEDULE;
    rows.push(create);
    rows
}

/// One-click times for a schedule that runs once, and when the server
/// would run it.
fn soon_rows(app: &App) -> [SheetRow; 2] {
    let mut soon = choice(app, SettingChoice::ScheduleSoon, "", "");
    // Nothing picked when the field holds a time of its own.
    if usize::try_from(soon.setting).is_ok_and(|at| at >= SOON.len()) {
        soon.setting = -1;
    }
    let [preview, _] = timing_rows(&app.sheets.schedules);
    [soon, preview]
}

/// Shows the preview and how the server treats missed runs.
fn timing_rows(page: &crate::app::Schedules) -> [SheetRow; 2] {
    let (next, tone) = match &page.timing {
        Load::Idle => ("Check the server's next run".to_owned(), 3),
        Load::Loading => ("Checking…".to_owned(), 3),
        Load::Failed(why) => (why.clone(), 2),
        Load::Loaded(timing) => (
            format!(
                "{} · {}",
                schedule_moment(timing.next_due_at, &timing.time_zone),
                timing.time_zone
            ),
            0,
        ),
    };
    let mut preview = pair("Next run if enabled now", &next, tone);
    preview.action = "Check timing".into();
    preview.setting = window::PREVIEW_SCHEDULE;
    [
        preview,
        note(
            "If the server is down, one overdue run fires when it returns; additional missed repeats are skipped. Resuming a paused repeat skips to its next time.",
        ),
    ]
}

/// The session choices and any model fixed by the selected agent.
fn agent_model_rows(app: &App) -> [SheetRow; 2] {
    let draft = &app.sheets.schedules.draft;
    let agent = app.schedule_agent();
    let model = agent.and_then(|a| a.model.as_ref());
    let mut agent_row = pair("Agent", agent.map_or("Project default", |a| &a.name), 0);
    agent_row.action = "Choose agent".into();
    agent_row.setting = window::CHOOSE_SCHEDULE_AGENT;
    let model_name = model
        .map(|(provider, id)| {
            let name = app
                .schedule_catalog()
                .and_then(|c| c.model(provider, id))
                .map_or(id, |model| &model.name);
            format!("{name} · set by agent")
        })
        .or_else(|| draft.model.as_ref().map(|m| m.name.clone()))
        .or_else(|| {
            app.schedule_catalog()?
                .default_model
                .as_ref()
                .map(|m| format!("{} · project default", m.name))
        })
        .unwrap_or_else(|| "Project default".to_owned());
    let mut model_row = pair("Model", &model_name, 0);
    if model.is_none() {
        model_row.action = "Choose model".into();
        model_row.setting = window::CHOOSE_SCHEDULE_MODEL;
    }
    [agent_row, model_row]
}

/// `text` starting with a capital, as a value in a row reads.
fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// A schedule in the list: whether it runs, when, and in which project.
fn summary(app: &App, automation: &Automation) -> String {
    let when = describe_now(&automation.trigger);
    let place = project_name(app, &automation.directory);
    match (automation.status, automation.next_due_at) {
        (AutomationStatus::Paused, _) => format!("Paused · {when} · {place}"),
        (AutomationStatus::Done, _) => format!("Done · {when} · {place}"),
        (AutomationStatus::Active, Some(next)) => {
            format!(
                "{when} · next run {} · {place}",
                moment_in_zone(next, &automation.time_zone)
            )
        }
        (AutomationStatus::Active, None) => format!("{when} · {place}"),
    }
}

/// The sidebar's name for the project in `folder`, or the folder itself.
pub(super) fn project_name(app: &App, folder: &str) -> String {
    app.projects
        .iter()
        .find(|p| p.directory == folder)
        .map_or_else(|| home_relative(app, folder), |p| p.name.clone())
}

/// The icon a schedule's row shows for its status.
fn status_icon(status: AutomationStatus) -> Icon {
    match status {
        AutomationStatus::Active => Icon::CalendarClock,
        AutomationStatus::Paused => Icon::CirclePause,
        AutomationStatus::Done => Icon::CircleCheck,
    }
}

/// A session's title, or its ID when it isn't in the sidebar.
/// Whether session `id` is in the sidebar's lists.
fn listed(app: &App, id: &str) -> bool {
    app.projects
        .iter()
        .flat_map(|p| &p.sessions)
        .any(|s| s.id == id)
}

fn session_name(app: &App, id: &str) -> String {
    app.projects
        .iter()
        .flat_map(|p| &p.sessions)
        .find(|s| s.id == id)
        .map_or_else(|| id.to_owned(), |s| session_label(&s.title))
}
