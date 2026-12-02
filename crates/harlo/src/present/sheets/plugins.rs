//! Settings → Extensions → Plugins: the list with a field to add one and
//! the plugins people have published, once they're asked for, and
//! a plugin's page: what it brings, what it asks for, what a person fills
//! in for it, and what can be done.

// Rust guideline compliant 2026-10-09

use harlo_core::server::{Plugin, PluginSetting, PluginSettingKind, PluginState, PublishedPlugin};
use lucide_icons::Icon;
use slint::{ModelRc, SharedString, VecModel};

use super::{PROJECT, code_pair, field, glyph, heading, int, note, pair};
use crate::app::{App, Field, Load};
use crate::ui::SheetRow;
use crate::window;

/// What the field that adds a plugin says while it's empty.
const SOURCE_HINT: &str = "https://github.com/someone/plugin, or a folder on the server's computer";

/// The kind of row with a name and a line under it.
const LINED: i32 = 13;

/// How many characters of a commit show: enough to tell two apart.
const COMMIT_SHOWN: usize = 10;

/// The row of lines a program printed.
const OUTPUT: i32 = 7;

/// How many of a task's last lines show.
const OUTPUT_SHOWN: usize = 12;

/// The shown plugin's page; `None` when the list shows, as part of the
/// section.
pub(super) fn page_rows(app: &App) -> Option<Vec<SheetRow>> {
    let page = &app.sheets.plugins;
    let plugin = page.plugin()?;
    let mut back = pair(&plugin.name, "A plugin on Harlo's server", 3);
    back.action = "All plugins".into();
    back.setting = window::ALL_PLUGINS;
    let mut rows = vec![back];
    outcome(app, &mut rows);
    if let Some(description) = &plugin.description {
        rows.push(note(description));
    }
    let (state, tone) = state_words(plugin);
    rows.push(pair("State", &state, tone));
    if let Some(why) = &plugin.event_error {
        rows.push(SheetRow {
            kind: LINED,
            name: "Its code failed when a turn last ended".into(),
            value: why.as_str().into(),
            ..SheetRow::default()
        });
    }
    asks_rows(plugin, &mut rows);
    needs_rows(plugin, &mut rows);
    settings_rows(plugin, &mut rows);
    task_rows(app, plugin, &mut rows);

    brings_rows(plugin, &mut rows);

    rows.push(heading("Where it's from"));
    // (An address is long: it gets a line of its own under its name.)
    rows.push(SheetRow {
        kind: LINED,
        name: "Source".into(),
        value: plugin.src.as_str().into(),
        ..SheetRow::default()
    });
    let follows = plugin.version.as_deref().unwrap_or("The default branch");
    rows.push(pair("Follows", follows, 3));
    let commit: String = plugin.commit.chars().take(COMMIT_SHOWN).collect();
    let mut kept = code_pair("Kept at", &commit, 3);
    if plugin.state == PluginState::Missing {
        kept.action = "Fetch".into();
        kept.setting = window::INSTALL_PLUGIN;
    } else {
        kept.action = "Update".into();
        kept.setting = window::UPDATE_PLUGIN;
    }
    rows.push(kept);
    if let Some(release) = &plugin.release {
        rows.push(code_pair("Version", release, 3));
    }
    rows.push(note(
        "Harlo fetches a plugin only when you add or update it, never on its own.",
    ));

    rows.push(heading("On the server"));
    let mut used = if plugin.enabled {
        pair("In use", "On", 1)
    } else {
        pair("In use", "Turned off", 3)
    };
    used.action = if plugin.enabled {
        "Turn off"
    } else {
        "Turn on"
    }
    .into();
    used.setting = window::SWITCH_PLUGIN;
    used.choice = int(usize::from(!plugin.enabled));
    rows.push(used);
    let mut remove = if page.removing {
        pair("Remove", "Remove it from the server?", 4)
    } else {
        pair("Remove", "Takes it and what it brings away", 3)
    };
    remove.action = if page.removing {
        "Remove for good"
    } else {
        "Remove"
    }
    .into();
    remove.risky = true;
    remove.setting = window::REMOVE_PLUGIN;
    rows.push(remove);
    rows.push(note(
        "These change Harlo's server, for every app and phone that uses it.",
    ));
    Some(rows)
}

/// The plugins, each opening its page, and the field that adds one.
pub(super) fn list_rows(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.plugins;
    rows.push(heading("Plugins"));
    rows.push(note(
        "Packages of skills, commands, agents, MCP servers and tools, for every session on this \
         server.",
    ));
    outcome(app, rows);
    match &page.list {
        Load::Idle | Load::Loading => rows.push(note("Loading…")),
        Load::Failed(why) => rows.push(pair("Couldn't list them", why, 2)),
        Load::Loaded(list) if list.is_empty() => rows.push(note("None yet.")),
        Load::Loaded(list) => {
            for (index, plugin) in list.iter().enumerate() {
                rows.push(SheetRow {
                    kind: PROJECT,
                    name: plugin.name.as_str().into(),
                    value: listed_words(plugin).into(),
                    glyph: glyph(Icon::Package),
                    setting: window::OPEN_PLUGIN,
                    choice: int(index),
                    ..SheetRow::default()
                });
            }
        }
    }
    if matches!(page.list, Load::Loaded(_)) {
        let mut add = field(Field::PluginSource, "Plugin", "", SOURCE_HINT);
        add.action = if page.busy { "Fetching…" } else { "Add" }.into();
        add.saves = false;
        rows.push(add);
        rows.push(note(
            "Adding one fetches its files. What would act for you (programs it starts, code \
             and commands it runs, what its agents may do unasked) waits for your yes.",
        ));
        published_rows(app, rows);
    }
}

/// The plugins people have published, each with a button that adds it,
/// or the button that asks for them.
fn published_rows(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.plugins;
    let ask = |name: &str, value: &str, tone: i32, action: &str| {
        let mut row = pair(name, value, tone);
        row.action = action.into();
        row.setting = window::BROWSE_PLUGINS;
        row
    };
    let list = match &page.published {
        Load::Idle => {
            rows.push(ask(
                "Published plugins",
                "Asks GitHub for the list, from the server's computer",
                3,
                "Browse",
            ));
            return;
        }
        Load::Loading => {
            rows.push(pair("Published plugins", "Asking GitHub…", 3));
            return;
        }
        Load::Failed(why) => {
            rows.push(ask("Couldn't list them", why, 2, "Try again"));
            return;
        }
        Load::Loaded(list) => list,
    };
    rows.push(heading("Published on GitHub"));
    rows.push(note(
        "Anyone can publish a plugin by tagging a repository harlo-plugin. Harlo hasn't \
         reviewed these: read one before you add it, and what it asks for before you allow it.",
    ));
    if list.is_empty() {
        rows.push(note("None published yet."));
    }
    let added: &[Plugin] = match &page.list {
        Load::Loaded(list) => list,
        _ => &[],
    };
    for (at, plugin) in list.iter().enumerate() {
        rows.push(published_row(at, plugin, added));
    }
}

/// The row of the published plugin `plugin`, at place `at` in their list:
/// its repository, what it's for, and the button that adds it unless it's
/// among those `added`.
fn published_row(at: usize, plugin: &PublishedPlugin, added: &[Plugin]) -> SheetRow {
    let same = |src: &str| {
        let plain = |s: &str| {
            s.trim_end_matches('/')
                .trim_end_matches(".git")
                .to_lowercase()
        };
        plain(src) == plain(&plugin.src)
    };
    let is_added = added.iter().any(|a| same(&a.src));
    let stars = match plugin.stars {
        0 => String::new(),
        1 => "1 star".to_owned(),
        n => format!("{n} stars"),
    };
    let mut row = SheetRow {
        kind: LINED,
        name: plugin.name.as_str().into(),
        value: plugin.description.as_deref().unwrap_or(&plugin.src).into(),
        hint: if is_added {
            "Added".into()
        } else {
            stars.into()
        },
        glyph: glyph(Icon::Package),
        ..SheetRow::default()
    };
    if !is_added {
        row.action = "Add".into();
        row.setting = window::ADD_PUBLISHED_PLUGIN;
        row.choice = int(at);
    }
    row
}

/// What the shown plugin brings, by kind.
fn brings_rows(plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    rows.push(heading("What it brings"));
    rows.push(pair("Skills", &plugin.skills.to_string(), 3));
    rows.push(pair("Commands", &plugin.commands.to_string(), 3));
    rows.push(pair("Agents", &plugin.agents.to_string(), 3));
    let servers = if plugin.mcp.is_empty() {
        "None".to_owned()
    } else {
        plugin.mcp.join(", ")
    };
    rows.push(pair("MCP servers", &servers, 3));
    let tools = if plugin.tools.is_empty() {
        "None".to_owned()
    } else {
        plugin.tools.join(", ")
    };
    rows.push(pair("Tools", &tools, 3));
    if !plugin.events.is_empty() {
        rows.push(pair("Runs by itself", "When a session's turn ends", 3));
    }
    rows.push(note(
        "Your own skills, commands, agents and MCP servers win over a plugin's of the same name.",
    ));
}

/// What the shown plugin asks for, a line each, and the button that allows
/// it.
fn asks_rows(plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    if plugin.asks.is_empty() {
        return;
    }
    let waiting = plugin.state == PluginState::Waiting;
    if waiting {
        rows.push(heading("It asks to"));
        rows.push(note(
            "Each of these would act for you. Nothing of the plugin is used until you allow them.",
        ));
    } else {
        rows.push(heading("You allowed it to"));
        rows.push(note(
            "An update that changes any of these waits for you again.",
        ));
    }
    rows.extend(plugin.asks.iter().map(|ask| pair(ask, "", 3)));
    if waiting {
        let mut allow = pair("Allow these", "", 4);
        allow.action = "Allow".into();
        allow.setting = window::APPROVE_PLUGIN;
        rows.push(allow);
    }
}

/// What a person fills in for the shown plugin: a field each, a choice
/// for one with options, a switch for one that's on or off, and for a
/// secret that's filled in, only that it is.
fn settings_rows(plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    if plugin.settings.is_empty() {
        return;
    }
    rows.push(heading("What you fill in"));
    for (at, setting) in plugin.settings.iter().enumerate() {
        let about = setting.description.as_deref().unwrap_or_default();
        match setting.kind {
            PluginSettingKind::Select => {
                rows.push(choice_row(setting, window::PLUGIN_CHOICES + int(at)));
                continue;
            }
            PluginSettingKind::Toggle => {
                rows.push(SheetRow {
                    kind: 3,
                    name: setting.label.as_str().into(),
                    value: about.into(),
                    on: setting.current() == Some("true"),
                    setting: window::PLUGIN_SWITCHES + int(at),
                    ..SheetRow::default()
                });
                continue;
            }
            _ => {}
        }
        if setting.secret && setting.set {
            let mut filled = pair(&setting.label, "Filled in", 1);
            filled.action = "Clear".into();
            filled.setting = window::CLEAR_PLUGIN_SETTING;
            filled.choice = int(at);
            rows.push(filled);
            continue;
        }
        let place = u8::try_from(at).unwrap_or(u8::MAX);
        let value = setting.value.as_deref().unwrap_or_default();
        let hint = setting.default.as_deref().unwrap_or(about);
        let mut row = field(Field::PluginSetting(place), &setting.label, value, hint);
        if setting.secret {
            row.action = "Save".into();
            row.saves = false;
            row.on = true;
        }
        rows.push(row);
        // A field has no line of its own for what it's for.
        if !about.is_empty() && setting.default.is_some() {
            rows.push(note(about));
        }
    }
    rows.push(note(
        "Kept on Harlo's server for this plugin's code and the MCP servers it starts. A secret \
         isn't shown again.",
    ));
}

/// A row choosing among `setting`'s options, numbered `choice` for the
/// window.
fn choice_row(setting: &PluginSetting, choice: i32) -> SheetRow {
    let options: Vec<SharedString> = setting
        .options
        .iter()
        .map(|o| o.label.as_str().into())
        .collect();
    let chosen = setting
        .current()
        .and_then(|value| setting.options.iter().position(|o| o.value == value))
        .map_or(-1, int);
    SheetRow {
        kind: 4,
        name: setting.label.as_str().into(),
        value: setting.description.as_deref().unwrap_or_default().into(),
        setting: chosen,
        options: ModelRc::new(VecModel::from(options)),
        choice,
        ..SheetRow::default()
    }
}

/// The programs the shown plugin needs on the server's computer: whether
/// each is there, and the task that installs one that isn't.
fn needs_rows(plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    if plugin.requires.is_empty() {
        return;
    }
    rows.push(heading("What it needs on the server's computer"));
    for need in &plugin.requires {
        let said = if need.ok {
            let mut said = "Installed".to_owned();
            if let Some(version) = &need.version {
                said = format!("{said} · {version}");
            }
            if let Some(path) = &need.path {
                said = format!("{said} · {path}");
            }
            said
        } else if need.checking {
            "Checking its version…".to_owned()
        } else {
            let why = need.why.as_deref().unwrap_or("It isn't there.");
            match &need.hint {
                Some(hint) => format!("{why} {hint}"),
                None => why.to_owned(),
            }
        };
        let mut row = SheetRow {
            kind: LINED,
            name: need.name.as_str().into(),
            value: said.into(),
            hint: if need.ok { "" } else { "Missing" }.into(),
            glyph: glyph(if need.ok {
                Icon::CircleCheck
            } else {
                Icon::CircleAlert
            }),
            ..SheetRow::default()
        };
        let installs = need
            .task
            .as_ref()
            .and_then(|task| plugin.tasks.iter().position(|t| t.name == *task));
        match installs {
            Some(at) if !need.ok && plugin.state == PluginState::Active => {
                row.action = plugin.tasks[at].label.as_str().into();
                row.setting = window::RUN_PLUGIN_TASK;
                row.choice = int(at);
            }
            _ => {
                row.action = "Check again".into();
                row.setting = window::CHECK_PLUGIN;
            }
        }
        rows.push(row);
    }
}

/// The shown plugin's tasks: what each picks, its button, and how its
/// last run went with its last lines.
fn task_rows(app: &App, plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    if plugin.tasks.is_empty() {
        return;
    }
    let page = &app.sheets.plugins;
    let usable = plugin.state == PluginState::Active;
    rows.push(heading("Tasks"));
    rows.push(note(
        "Each runs its programs on the server's computer, in the plugin's own folder.",
    ));
    for (at, task) in plugin.tasks.iter().enumerate() {
        for (place, input) in task.inputs.iter().enumerate() {
            if input.kind != PluginSettingKind::Select {
                continue;
            }
            let mut picked = input.clone();
            picked.value = page
                .inputs
                .get(&(task.name.clone(), input.key.clone()))
                .cloned();
            let number = window::PLUGIN_INPUTS + int(at) * window::INPUTS_PER_TASK + int(place);
            rows.push(choice_row(&picked, number));
        }
        let run = plugin.runs.iter().find(|r| r.task == task.name);
        let (said, tone) = match run.map(|r| (r.status.as_str(), r.error.as_deref())) {
            Some(("running", _)) => ("Running…".to_owned(), 5),
            Some(("done", _)) => ("Done".to_owned(), 1),
            Some(("stopped", _)) => ("Stopped".to_owned(), 3),
            Some((_, Some(why))) => (format!("Failed: {why}"), 2),
            Some(_) => ("Failed".to_owned(), 2),
            None => (task.description.clone().unwrap_or_default(), 3),
        };
        let mut row = pair(&task.label, &said, tone);
        if run.is_some_and(harlo_core::server::PluginTaskRun::running) {
            row.action = "Stop".into();
            row.setting = window::STOP_PLUGIN_TASK;
            row.risky = true;
        } else if usable {
            row.action = if run.is_some() { "Run again" } else { "Run" }.into();
            row.setting = window::RUN_PLUGIN_TASK;
        }
        row.choice = int(at);
        rows.push(row);
        if let Some(run) = run.filter(|r| !r.output.is_empty()) {
            let from = run.output.len().saturating_sub(OUTPUT_SHOWN);
            rows.push(SheetRow {
                kind: OUTPUT,
                name: format!("What {} printed", task.label).into(),
                value: run.output[from..].join("\n").into(),
                tone: if run.status == "failed" { 2 } else { 0 },
                ..SheetRow::default()
            });
        }
    }
}

/// How `plugin` stands, as its row in the list says it.
fn listed_words(plugin: &Plugin) -> String {
    let state = state_words(plugin).0;
    if plugin.state == PluginState::Active && plugin.event_error.is_some() {
        format!("{state}; its code failed when a turn last ended")
    } else {
        state
    }
}

/// How `plugin` stands, and its tone.
fn state_words(plugin: &Plugin) -> (String, i32) {
    match plugin.state {
        PluginState::Active => ("In use".to_owned(), 1),
        PluginState::Off => ("Turned off".to_owned(), 3),
        PluginState::Waiting => ("Waits for you to allow what it asks".to_owned(), 4),
        PluginState::Missing => ("Not fetched on this server yet".to_owned(), 4),
        PluginState::Failed => match plugin.error.as_deref() {
            Some(why) if !why.is_empty() => (format!("Can't be used: {why}"), 2),
            _ => ("Can't be used".to_owned(), 2),
        },
    }
}

/// What the last step did, or why it failed.
fn outcome(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.plugins;
    if page.busy {
        rows.push(pair("", "Working…", 3));
    }
    if let Some(done) = &page.done {
        rows.push(pair("", done, 1));
    }
    if let Some(why) = &page.error {
        rows.push(pair("Not done", why, 2));
    }
}
