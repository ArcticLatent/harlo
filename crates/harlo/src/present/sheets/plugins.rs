//! Settings → Plugins: the list with a field to add one and
//! the plugins people have published, once they're asked for, and
//! a plugin's page: what it brings, what it asks for, what a person fills
//! in for it, and what can be done.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

use harlo_core::server::{
    Plugin, PluginSetting, PluginSettingKind, PluginState, PluginTask, PluginTaskRun,
    PublishedPlugin,
};
use lucide_icons::Icon;
use slint::{ModelRc, SharedString, VecModel};

use super::{PROJECT, choice, code_pair, field, glyph, heading, int, live_field, note, pair};
use crate::app::{App, Field, Load, PluginTab, SaidAt, SettingChoice, same_source, typed_inputs};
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

/// What the row of a plugin's permissions that lists its tasks says.
const TASKS_ASKED: &str = "Run its tasks when you press their buttons";

/// How many of a task's last lines show.
const OUTPUT_SHOWN: usize = 12;

/// The shown plugin's page; `None` when the list shows, as part of the
/// section.
///
/// Under its name, description and state, a tab each for its setup (its
/// settings, what it needs and its tasks), its permissions, and the rest
/// about it; the chosen tab's rows follow.
pub(super) fn page_rows(app: &App) -> Option<Vec<SheetRow>> {
    let page = &app.sheets.plugins;
    let plugin = page.plugin()?;
    let version = plugin
        .release
        .as_deref()
        .map(|release| format!("Version {release}"))
        .unwrap_or_default();
    let mut back = pair(plugin.called(), &version, 3);
    back.action = "All plugins".into();
    back.setting = window::ALL_PLUGINS;
    let mut rows = vec![back];
    if let Some(description) = &plugin.description {
        rows.push(note(description));
    }
    let (state, tone) = state_words(plugin);
    let mut stands = pair("State", &state, tone);
    // What changes how it stands is at hand on every tab: allowing it
    // (Permissions says what that allows), or turning it on again.
    match plugin.state {
        PluginState::Waiting => {
            stands.action = "Allow".into();
            stands.setting = window::APPROVE_PLUGIN;
        }
        PluginState::Off => {
            stands.action = "Turn on".into();
            stands.setting = window::SWITCH_PLUGIN;
            stands.choice = 1;
        }
        PluginState::Active | PluginState::Missing | PluginState::Failed => {}
    }
    tell(app, &SaidAt::State, stands, &mut rows);
    if let Some(why) = &plugin.event_error {
        rows.push(SheetRow {
            kind: LINED,
            name: "Its code failed when a turn last ended".into(),
            value: why.as_str().into(),
            ..SheetRow::default()
        });
    }
    rows.push(choice(app, SettingChoice::PluginTab, "", ""));
    match page.tab() {
        PluginTab::Setup => {
            settings_rows(app, plugin, &mut rows);
            match plugin.state {
                PluginState::Active => {
                    needs_rows(plugin, &mut rows);
                    task_rows(app, plugin, &mut rows);
                }
                PluginState::Waiting => {
                    rows.push(heading("Setting it up"));
                    rows.push(note(
                        "What it needs and its tasks show here once you allow it.",
                    ));
                }
                PluginState::Off => {
                    rows.push(heading("Setting it up"));
                    rows.push(note("What it needs and its tasks show here while it's on."));
                }
                PluginState::Missing | PluginState::Failed => {}
            }
        }
        PluginTab::Permissions => asks_rows(app, plugin, &mut rows),
        PluginTab::About => {
            brings_rows(plugin, &mut rows);
            source_rows(app, plugin, &mut rows);
            server_rows(app, plugin, &mut rows);
        }
    }
    Some(rows)
}

/// Where the shown plugin comes from: its source, and the version and
/// commit kept, with the button that fetches a newer one.
fn source_rows(app: &App, plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    rows.push(heading("Where it's from"));
    // (An address is long: it gets a line of its own under its name.)
    rows.push(SheetRow {
        kind: LINED,
        name: "Source".into(),
        value: plugin.src.as_str().into(),
        ..SheetRow::default()
    });
    if let Some(follows) = &plugin.version {
        rows.push(pair("Follows", follows, 3));
    }
    let commit: String = plugin.commit.chars().take(COMMIT_SHOWN).collect();
    // Its version reads as the header says it; the commit is code.
    let mut row = match &plugin.release {
        Some(release) => pair("Version", release, 3),
        None => code_pair("Version", &commit, 3),
    };
    if plugin.state == PluginState::Missing {
        row.action = "Fetch".into();
        row.setting = window::INSTALL_PLUGIN;
    } else {
        row.action = "Update".into();
        row.setting = window::UPDATE_PLUGIN;
    }
    tell(app, &SaidAt::Version, row, rows);
    if plugin.release.is_some() {
        rows.push(code_pair("Commit", &commit, 3));
    }
    rows.push(note(
        "Harlo fetches a plugin only when you add or update it, never on its own.",
    ));
}

/// Whether the shown plugin is in use, and the button that removes it.
fn server_rows(app: &App, plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.plugins;
    rows.push(heading("On the server"));
    // Turning it on or off is for one that's been allowed.
    let used = if plugin.state == PluginState::Waiting {
        let mut waits = pair("In use", "Not until you allow it", 4);
        waits.action = "Allow".into();
        waits.setting = window::APPROVE_PLUGIN;
        waits
    } else {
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
        // (Its outcome shows here, not in the State row: see the window.)
        used.choice = int(usize::from(!plugin.enabled)) + 2;
        used
    };
    tell(app, &SaidAt::InUse, used, rows);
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
    if page.removing {
        // (With words, it stays in the card.)
        let mut keep = pair("", "Or leave it on the server as it is", 3);
        keep.action = "Keep it".into();
        keep.setting = window::KEEP_PLUGIN;
        rows.push(keep);
    }
    rows.push(note(
        "These change Harlo's server, for every app and phone that uses it.",
    ));
}

/// Harlo's official plugins, each with its switch and, once added, the
/// row that opens its page; then the others, each opening its page, and
/// the field that adds one.
pub(super) fn list_rows(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.plugins;
    official_rows(app, rows);
    rows.push(heading("Your plugins"));
    rows.push(note(
        "Packages of skills, commands, agents, MCP servers and tools, for every session on this \
         server.",
    ));
    // (What an official plugin's switch did shows under the switches.)
    if !page.by_switch {
        outcome(app, rows);
    }
    match &page.list {
        Load::Idle | Load::Loading => rows.push(note("Loading…")),
        Load::Failed(why) => rows.push(failed("Couldn't list the server's plugins", why)),
        Load::Loaded(list) => {
            // (The official ones are listed under their switches.)
            let mut own = list
                .iter()
                .enumerate()
                .filter(|(_, plugin)| !page.is_official(plugin))
                .peekable();
            if own.peek().is_none() {
                rows.push(note("None yet."));
            }
            rows.extend(own.map(|(index, plugin)| plugin_row(index, plugin)));
        }
    }
    if matches!(page.list, Load::Loaded(_)) {
        let mut add = field(Field::PluginSource, "Plugin", "", SOURCE_HINT);
        // (Only its own step fetches: a switch's isn't said here.)
        add.action = if page.busy && !page.by_switch {
            "Fetching…"
        } else {
            "Add"
        }
        .into();
        add.saves = false;
        rows.push(add);
        rows.push(note(
            "Adding one fetches its files. What would act for you (programs it starts, code \
             and commands it runs, what its agents may do unasked) waits for your yes.",
        ));
        published_rows(app, rows);
    }
}

/// The row of the server's plugin `plugin`, at place `index` in its list,
/// that opens its page.
fn plugin_row(index: usize, plugin: &Plugin) -> SheetRow {
    SheetRow {
        kind: PROJECT,
        name: plugin.called().into(),
        value: listed_words(plugin).into(),
        glyph: glyph(Icon::Package),
        setting: window::OPEN_PLUGIN,
        choice: int(index),
        ..SheetRow::default()
    }
}

/// Harlo's official plugins: a switch each, off until it's turned on,
/// and once one's added, the row that opens its page. None show from a
/// server from before it listed them.
fn official_rows(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.plugins;
    let Load::Loaded(official) = &page.official else {
        return;
    };
    if official.is_empty() {
        return;
    }
    rows.push(heading("Harlo Official Plugins"));
    rows.push(note(
        "Made and kept by Harlo. Each is off until you turn it on: that fetches it to the \
         server, and what it would do for you waits for your yes.",
    ));
    for (at, plugin) in official.iter().enumerate() {
        let added = page.added(plugin);
        let flip = page
            .flip
            .as_ref()
            .filter(|flip| same_source(&flip.src, &plugin.src));
        let fetching = added.is_none() && flip.is_some_and(|flip| flip.adding);
        let about = if fetching {
            "Fetching it to the server…"
        } else {
            plugin.description.as_deref().unwrap_or_default()
        };
        rows.push(SheetRow {
            kind: 3,
            name: plugin.title.as_str().into(),
            value: about.into(),
            on: flip.map_or_else(|| added.is_some_and(|(_, p)| p.enabled), |flip| flip.on),
            setting: window::OFFICIAL_PLUGIN_SWITCHES + int(at),
            ..SheetRow::default()
        });
        if let Some((index, plugin)) = added {
            rows.push(plugin_row(index, plugin));
        }
    }
    // A switch shows what it did itself, and its plugin's row how it
    // stands: only a failure is said, under them.
    if page.by_switch
        && let Some(why) = &page.error
    {
        rows.push(toned(note(why), 2));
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
            browse_failed_rows(why, page.opened.browse_detail, rows);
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

/// Why the published plugins couldn't be listed, `why` as the server
/// said it: in words, with Try again, and the server's own words folded
/// away under them unless `detail`.
fn browse_failed_rows(why: &str, detail: bool, rows: &mut Vec<SheetRow>) {
    let said = why.strip_prefix("GitHub couldn't be asked: ");
    let (what, next) = match said {
        // It answered, but not with the list.
        Some(said) if said.starts_with("it answered") || said.starts_with("its answer") => {
            ("GitHub didn't send the list", "Try again in a while.")
        }
        Some(_) => (
            "Couldn't reach GitHub",
            "Check that the server's computer is online, then try again.",
        ),
        // The server's own words already say it plainly.
        None => ("Couldn't list the published plugins", why),
    };
    let mut row = failed(what, next);
    row.action = "Try again".into();
    row.setting = window::BROWSE_PLUGINS;
    rows.push(row);
    let Some(said) = said else {
        return;
    };
    rows.push(SheetRow {
        kind: LINED,
        name: "What went wrong".into(),
        action: if detail { "Hide" } else { "Show" }.into(),
        setting: window::SHOW_BROWSE_DETAIL,
        ..SheetRow::default()
    });
    if detail {
        rows.push(SheetRow {
            kind: OUTPUT,
            name: "What went wrong".into(),
            value: said.into(),
            tone: 2,
            ..SheetRow::default()
        });
    }
}

/// The row of the published plugin `plugin`, at place `at` in their list:
/// its repository, what it's for, and the button that adds it unless it's
/// among those `added`.
fn published_row(at: usize, plugin: &PublishedPlugin, added: &[Plugin]) -> SheetRow {
    let is_added = added.iter().any(|a| same_source(&a.src, &plugin.src));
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
    rows.push(heading("What it adds"));
    let before = rows.len();
    // Skills go by name, once the server names them.
    if !plugin.skill_names.is_empty() {
        rows.push(pair("Skills", &plugin.skill_names.join(", "), 3));
    }
    let skills = if plugin.skill_names.is_empty() {
        plugin.skills
    } else {
        0
    };
    let counted = [
        ("Skills", skills),
        ("Commands", plugin.commands),
        ("Agents", plugin.agents),
    ];
    let listed = [("MCP servers", &plugin.mcp), ("Tools", &plugin.tools)];
    rows.extend(
        counted
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(name, count)| pair(name, &count.to_string(), 3)),
    );
    rows.extend(
        listed
            .iter()
            .filter(|(_, names)| !names.is_empty())
            .map(|(name, names)| pair(name, &names.join(", "), 3)),
    );
    if !plugin.events.is_empty() {
        rows.push(pair("Runs by itself", "When a session's turn ends", 3));
    }
    if rows.len() == before {
        rows.push(pair("Nothing", "It only shows what it draws", 3));
        return;
    }
    rows.push(note(
        "Your own skills, commands, agents and MCP servers win over a plugin's of the same name.",
    ));
}

/// What the shown plugin asks for, grouped for reading, and the button
/// that allows it.
fn asks_rows(app: &App, plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    if plugin.asks.is_empty() {
        return;
    }
    let waiting = plugin.state == PluginState::Waiting;
    let page = &app.sheets.plugins;
    let commands = page.opened.commands;
    let mut shown = asks_shown(&plugin.asks, &plugin.tasks, commands, &page.inputs);
    if waiting {
        // How much there is to read, before the list; Allow is in the
        // State row above and after the list.
        let kinds = shown
            .iter()
            .position(|row| row.name == TASKS_ASKED)
            .map_or(shown.len(), |at| at + 1);
        let many = if kinds == 1 {
            "1 permission".to_owned()
        } else {
            format!("{kinds} permissions")
        };
        rows.push(heading("Before you allow it"));
        rows.push(note(&format!(
            "It asks for {many}, listed below. Nothing of it is used until you allow them; \
             then its setup is under Setup."
        )));
    } else {
        rows.push(heading("What you allowed"));
        rows.push(note(
            "An update that changes any of these waits for you again.",
        ));
    }
    // Its tasks' row shows or folds away what they run.
    if let Some(tasks) = shown.iter_mut().find(|row| row.name == TASKS_ASKED) {
        tasks.action = if commands {
            "Hide commands"
        } else {
            "Show commands"
        }
        .into();
        tasks.setting = window::SHOW_TASK_COMMANDS;
    }
    rows.extend(shown);
    if waiting {
        let mut allow = pair("Allow all of these", "", 4);
        allow.action = "Allow".into();
        allow.setting = window::APPROVE_PLUGIN;
        rows.push(allow);
    }
}

/// `asks` as rows to read: each with an icon for its kind, a short line
/// and its details under it.
///
/// The places it reaches, the programs it asks their versions and its
/// tasks are a row each, however many there are. A task says what it does,
/// from its description among `tasks`, and with `commands`, what it runs:
/// with what's `picked` for its inputs (by task and key), or their
/// defaults, in place, and an input with neither by its name.
fn asks_shown(
    asks: &[String],
    tasks_known: &[PluginTask],
    commands: bool,
    picked: &HashMap<(String, String), String>,
) -> Vec<SheetRow> {
    let mut rows = Vec::new();
    let mut hosts = Vec::new();
    let mut checks = Vec::new();
    let mut tasks = Vec::new();
    for ask in asks {
        if let Some(host) = ask
            .strip_prefix("Reach ")
            .and_then(|rest| rest.strip_suffix(" over the network"))
        {
            hosts.push(host);
        } else if let Some(check) = ask
            .strip_prefix("Run ")
            .and_then(|rest| rest.strip_suffix(" to see its version"))
        {
            checks.push(readable(check));
        } else if let Some((task, steps)) = ask
            .strip_prefix("Run its task ")
            .and_then(|rest| rest.split_once(" when you press it: "))
        {
            let label = task.trim_start_matches('“').trim_end_matches('”');
            let known = tasks_known.iter().find(|t| t.label == label);
            let about = known.and_then(|t| t.description.as_deref());
            let line = about.unwrap_or_default().to_owned();
            // Without words for what it does, its commands say it.
            let mut code = String::new();
            if commands || about.is_none() {
                code = readable(&steps.replace(" ; ", "\n"));
                if let Some(task) = known {
                    for input in &task.inputs {
                        let mut input = input.clone();
                        input.value = picked
                            .get(&(task.name.clone(), input.key.clone()))
                            .filter(|value| !value.trim().is_empty())
                            .cloned();
                        let shown = input
                            .current()
                            .map_or_else(|| format!("‹{}›", input.label), ToOwned::to_owned);
                        code = code.replace(&format!("${{input.{}}}", input.key), &shown);
                    }
                }
            }
            tasks.push((label, line, code));
        } else {
            let (what, details) = ask.split_once(": ").unwrap_or((ask, ""));
            if what.starts_with("Draw views") {
                rows.push(ask_row(ask_icon(what), what, &views_shown(details)));
            } else if what.starts_with("Start the MCP server") {
                // What it starts is a command.
                rows.push(code_row(ask_icon(what), what, &readable(details)));
            } else {
                rows.push(ask_row(ask_icon(what), what, &readable(details)));
            }
        }
    }
    if !hosts.is_empty() {
        rows.push(ask_row(
            Icon::Globe,
            "Reach these over the network",
            &hosts.join(", "),
        ));
    }
    if !checks.is_empty() {
        rows.push(code_row(
            Icon::SquareTerminal,
            "Run these to see their versions",
            &checks.join("\n"),
        ));
    }
    if !tasks.is_empty() {
        // A row each under them, by its button's words.
        rows.push(ask_row(Icon::Wrench, TASKS_ASKED, ""));
        rows.extend(tasks.into_iter().map(|(label, line, code)| SheetRow {
            value: line.into(),
            ..code_row(Icon::Play, label, &code)
        }));
    }
    rows
}

/// `code` with a zero-width non-joiner between each two marks next to each
/// other, so the code font draws them as typed: `>=` stays two marks,
/// not `≥`.
fn unjoined(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut last: Option<char> = None;
    for c in code.chars() {
        if c.is_ascii_punctuation() && last.is_some_and(|l| l.is_ascii_punctuation()) {
            out.push('\u{200c}');
        }
        out.push(c);
        last = Some(c);
    }
    out
}

/// Where a plugin draws views, `views` as the server lists them ("the
/// panel “A”, calls of server.tool, …"): its panels, then a line per MCP
/// server with the tools whose calls it draws under.
fn views_shown(views: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut servers: Vec<(&str, Vec<&str>)> = Vec::new();
    for view in views.split(", ") {
        let Some((server, tool)) = view
            .strip_prefix("calls of ")
            .and_then(|call| call.split_once('.'))
        else {
            // A line of its own starts with a capital.
            let mut chars = view.chars();
            let first: String = chars
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .collect();
            lines.push(first + chars.as_str());
            continue;
        };
        match servers.iter_mut().find(|(name, _)| *name == server) {
            Some((_, tools)) => tools.push(tool),
            None => servers.push((server, vec![tool])),
        }
    }
    lines.extend(
        servers
            .into_iter()
            .map(|(server, tools)| format!("Under calls of {server}: {}", tools.join(", "))),
    );
    lines.join("\n")
}

/// A row of what a plugin asks: `what`, with `details` under it.
fn ask_row(icon: Icon, what: &str, details: &str) -> SheetRow {
    SheetRow {
        kind: LINED,
        name: what.into(),
        value: details.into(),
        glyph: glyph(icon),
        ..SheetRow::default()
    }
}

/// A row with `icon`, `what` and the `code` it runs under it, in the code
/// font.
fn code_row(icon: Icon, what: &str, code: &str) -> SheetRow {
    SheetRow {
        kind: LINED,
        name: what.into(),
        code: unjoined(code).into(),
        // (Screen readers read it as written.)
        label: code.into(),
        glyph: glyph(icon),
        ..SheetRow::default()
    }
}

/// The icon for an ask that starts `what`.
fn ask_icon(what: &str) -> Icon {
    if what.contains("MCP server") {
        Icon::Plug
    } else if what.starts_with("Draw views") {
        Icon::PanelsTopLeft
    } else {
        Icon::Code
    }
}

/// `text` with the plugin's own folders left out of its paths, and the
/// home folder as `~`: the plugin's programs run in its folder.
fn readable(text: &str) -> String {
    text.replace("${data}/", "")
        .replace("${plugin}/", "")
        .replace("${home}", "~")
}

/// What a person fills in for the shown plugin: a field each, a choice
/// for one with options, a switch for one that's on or off, and for a
/// secret that's filled in, only that it is.
fn settings_rows(app: &App, plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    if plugin.settings.is_empty() {
        return;
    }
    rows.push(heading("Settings"));
    for (at, setting) in plugin.settings.iter().enumerate() {
        let about = setting.description.as_deref().unwrap_or_default();
        let told = told(app, &SaidAt::Setting(at));
        match setting.kind {
            PluginSettingKind::Select | PluginSettingKind::Toggle => {
                rows.push(if setting.kind == PluginSettingKind::Select {
                    choice_row(setting, window::PLUGIN_CHOICES + int(at))
                } else {
                    SheetRow {
                        kind: 3,
                        name: setting.label.as_str().into(),
                        value: about.into(),
                        on: setting.current() == Some("true"),
                        setting: window::PLUGIN_SWITCHES + int(at),
                        ..SheetRow::default()
                    }
                });
                // What's chosen shows it went well; only a failure is said.
                if let Some((why, 2)) = told {
                    rows.push(toned(note(why), 2));
                }
                continue;
            }
            _ => {}
        }
        if setting.secret && setting.set {
            let mut filled = pair(&setting.label, "Filled in", 1);
            filled.action = "Clear".into();
            filled.setting = window::CLEAR_PLUGIN_SETTING;
            filled.choice = int(at);
            tell(app, &SaidAt::Setting(at), filled, rows);
            continue;
        }
        let place = u8::try_from(at).unwrap_or(u8::MAX);
        let value = setting.value.as_deref().unwrap_or_default();
        let hint = setting.default.as_deref().unwrap_or("Not filled in");
        let mut row = field(Field::PluginSetting(place), &setting.label, value, hint);
        if setting.secret {
            row.action = "Save".into();
            row.saves = false;
            row.on = true;
        }
        rows.push(row);
        // A field has no line of its own for what it's for; how its last
        // change went shows in place of the one under it.
        match told {
            Some((words, tone @ (1 | 2))) => rows.push(toned(note(words), tone)),
            _ if !about.is_empty() => rows.push(note(about)),
            _ => {}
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
    rows.push(heading("What it needs"));
    rows.push(note("Programs on the server's computer."));
    // A task that installs several shows its button once.
    let mut offered: Vec<usize> = Vec::new();
    for need in &plugin.requires {
        let mut row = SheetRow {
            kind: LINED,
            name: need.name.as_str().into(),
            ..SheetRow::default()
        };
        if need.ok {
            row.glyph = glyph(Icon::CircleCheck);
            row.value = need
                .version
                .as_ref()
                .map_or_else(|| "Installed".to_owned(), |v| format!("Installed · {v}"))
                .into();
        } else if need.checking {
            row.glyph = glyph(Icon::Clock);
            row.value = "Checking its version…".into();
        } else {
            row.glyph = glyph(Icon::CircleAlert);
            row.hint = "Missing".into();
            let why = need.why.as_deref().unwrap_or("It isn't there.");
            let installs = need
                .task
                .as_ref()
                .and_then(|task| plugin.tasks.iter().position(|t| t.name == *task));
            // With the task's button, the plugin's hint about where to
            // set it up says what the button does.
            // A task that waits for something itself can't be offered yet.
            let waits = installs.and_then(|at| plugin.tasks[at].waits.as_deref());
            row.value = match (installs, &need.hint) {
                (Some(at), _) if waits.is_some() => format!(
                    "{why} {} needs {} first.",
                    plugin.tasks[at].label,
                    waits.unwrap_or_default()
                ),
                (Some(at), _) if offered.contains(&at) => {
                    format!("{why} {} installs it too.", plugin.tasks[at].label)
                }
                (Some(_), _) | (None, None) => why.to_owned(),
                (None, Some(hint)) => format!("{why} {hint}"),
            }
            .into();
            match installs {
                Some(_) if waits.is_some() => {}
                Some(at) if offered.contains(&at) => {}
                Some(at) => {
                    offered.push(at);
                    let task = &plugin.tasks[at];
                    // A task that asks for something before it runs is
                    // shown, with what it asks, rather than run unseen.
                    if task.inputs.is_empty() {
                        row.action = task.label.as_str().into();
                        row.setting = window::RUN_PLUGIN_TASK;
                    } else {
                        row.action = format!("{}…", task.label).into();
                        row.setting = window::REVEAL_PLUGIN_TASK;
                    }
                    row.choice = int(at);
                }
                None => {
                    row.action = "Check again".into();
                    row.setting = window::CHECK_PLUGIN;
                }
            }
        }
        rows.push(row);
    }
}

/// The shown plugin's tasks, each with what it does, how its last run went
/// as a tag, its button, what it takes under it, and what it printed: as
/// it prints, and once it's over when asked for.
fn task_rows(app: &App, plugin: &Plugin, rows: &mut Vec<SheetRow>) {
    if plugin.tasks.is_empty() {
        return;
    }
    let page = &app.sheets.plugins;
    rows.push(heading("Tasks"));
    rows.push(note(
        "Each runs its programs on the server's computer, in the plugin's own folder.",
    ));
    let typed: Vec<(usize, usize)> = typed_inputs(plugin).collect();
    for (at, task) in plugin.tasks.iter().enumerate() {
        let run = plugin.runs.iter().find(|r| r.task == task.name);
        let mut row = task_row(at, task, run);
        // Run waits for what it can't run without.
        row.idle = row.setting == window::RUN_PLUGIN_TASK
            && task.inputs.iter().any(|input| {
                input.default.is_none()
                    && page
                        .inputs
                        .get(&(task.name.clone(), input.key.clone()))
                        .is_none_or(|value| value.trim().is_empty())
            });
        rows.push(row);
        if page.said_at == Some(SaidAt::Task(task.name.clone())) {
            said(app, rows);
        }
        for (place, input) in task.inputs.iter().enumerate() {
            let value = page
                .inputs
                .get(&(task.name.clone(), input.key.clone()))
                .cloned();
            if input.kind == PluginSettingKind::Select {
                let mut picked = input.clone();
                picked.value = value;
                let number = window::PLUGIN_INPUTS + int(at) * window::INPUTS_PER_TASK + int(place);
                rows.push(choice_row(&picked, number));
                continue;
            }
            let Some(spot) = typed.iter().position(|&p| p == (at, place)) else {
                continue;
            };
            let spot = u8::try_from(spot).unwrap_or(u8::MAX);
            let hint = input.default.as_deref().unwrap_or("Not filled in");
            rows.push(live_field(
                Field::TaskInput(spot),
                &input.label,
                value.as_deref().unwrap_or_default(),
                hint,
            ));
            if let Some(about) = &input.description {
                rows.push(note(about));
            }
        }
        let Some(run) = run.filter(|r| !r.output.is_empty()) else {
            continue;
        };
        let open = run.running() || page.unfolded.contains(&task.name);
        if !run.running() {
            // Folded, its last line says how it ended.
            let last = run
                .output
                .iter()
                .rev()
                .map(|line| line.trim())
                .find(|line| !line.is_empty())
                .unwrap_or_default();
            rows.push(SheetRow {
                kind: LINED,
                name: "What it printed".into(),
                // (A failure's error is the task's own line.)
                value: if open || run.status == "failed" {
                    ""
                } else {
                    last
                }
                .into(),
                action: if open { "Hide" } else { "Show" }.into(),
                setting: window::FOLD_PLUGIN_TASK,
                choice: int(at),
                ..SheetRow::default()
            });
        }
        if open {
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

/// The row of the task at place `at`: its name, what it does (or, after a
/// failure, the error it ended with), its last run's tag, and its button;
/// one that waits for something it needs says so and has none.
fn task_row(at: usize, task: &PluginTask, run: Option<&PluginTaskRun>) -> SheetRow {
    let about = task.description.clone().unwrap_or_default();
    let (tag, tone, said) = match run.map(|r| r.status.as_str()) {
        Some("running") => ("Running…", 0, about),
        Some("done") => ("Done", 1, about),
        Some("stopped") => ("Stopped", 0, about),
        Some(_) => ("Failed", 2, run.map_or(about, failure)),
        None => ("", 0, about),
    };
    let mut row = SheetRow {
        kind: LINED,
        name: task.label.as_str().into(),
        value: said.into(),
        hint: tag.into(),
        tone,
        choice: int(at),
        ..SheetRow::default()
    };
    if run.is_some_and(PluginTaskRun::running) {
        row.action = "Stop".into();
        row.setting = window::STOP_PLUGIN_TASK;
    } else if let Some(need) = &task.waits {
        // What it needs comes first; its button is above, under "What it
        // needs".
        row.value = format!("Needs {need} first. {}", row.value)
            .trim_end()
            .into();
    } else {
        row.action = if run.is_some() { "Run again" } else { "Run" }.into();
        row.setting = window::RUN_PLUGIN_TASK;
    }
    row
}

/// Why `run` failed: the error its program printed last, if it printed
/// one, with how it ended.
///
/// A line of JSON with an `error` says it in its message; any other line
/// that names an error says it with the two lines after it.
fn failure(run: &PluginTaskRun) -> String {
    let ended = run.error.as_deref().unwrap_or("It failed.");
    // (The server prints each step's command after `$ `.)
    let printed = |line: &&String| !line.starts_with("$ ");
    let in_json = run
        .output
        .iter()
        .rev()
        .filter(printed)
        .find_map(|line| json_error(line));
    let in_text = || {
        let from = run
            .output
            .iter()
            .rposition(|line| printed(&line) && line.to_lowercase().contains("error"))?;
        let lines: Vec<&str> = run.output[from..]
            .iter()
            .take(3)
            .map(|l| l.trim())
            .collect();
        Some(lines.join(" "))
    };
    let Some(error) = in_json.or_else(in_text) else {
        return ended.to_owned();
    };
    // How it ended, without the program: the error names what went wrong.
    let how = ended
        .split_once(" ended ")
        .map_or_else(|| ended.to_owned(), |(_, how)| format!("It ended {how}"));
    let stop = if error.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{error}{stop} {how}")
}

/// The message of the error `line` holds as JSON, such as
/// `{"ok": false, "error": {"message": "Path not found"}}`.
fn json_error(line: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let error = value.get("error")?;
    error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .or_else(|| error.as_str())
        .map(ToOwned::to_owned)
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

/// The place among `rows` of the shown plugin's task the page last took
/// the person to, and how many times it has, for the window to scroll
/// there each time.
pub(super) fn revealed(app: &App, rows: &[SheetRow]) -> Option<(i32, i32)> {
    let page = &app.sheets.plugins;
    let task = page.plugin()?.tasks.get(page.reveal?)?;
    // (The task's own row is the last of that name: what it needs is above.)
    let at = rows
        .iter()
        .rposition(|row| row.kind == LINED && row.name.as_str() == task.label)?;
    Some((int(at), page.reveals))
}

/// What the last step did, or why it failed, on the list of plugins.
fn outcome(app: &App, rows: &mut Vec<SheetRow>) {
    if app.sheets.plugins.said_at.is_none() {
        said(app, rows);
    }
}

/// What the last step said, if it was taken from the row at `at` (the
/// State row when none was named): its words and tone, 1 when it went
/// well, 2 when it failed, 3 on its way.
fn told<'a>(app: &'a App, at: &SaidAt) -> Option<(&'a str, i32)> {
    let page = &app.sheets.plugins;
    if page.said_at.as_ref().unwrap_or(&SaidAt::State) != at {
        return None;
    }
    if page.busy {
        return Some(("Working…", 3));
    }
    if let Some(done) = &page.done {
        return Some((done, 1));
    }
    page.error.as_deref().map(|why| (why, 2))
}

/// `row`, saying what the last step taken from it did in place of its
/// value, so nothing under it moves; why it failed is longer than its line
/// and shows under it.
fn tell(app: &App, at: &SaidAt, mut row: SheetRow, rows: &mut Vec<SheetRow>) {
    match told(app, at) {
        Some((why, 2)) => {
            rows.push(row);
            rows.push(toned(note(why), 2));
        }
        Some((words, tone)) => {
            row.value = words.into();
            row.tone = tone;
            rows.push(row);
        }
        None => rows.push(row),
    }
}

/// What the last step did, or why it failed, as notes.
fn said(app: &App, rows: &mut Vec<SheetRow>) {
    let page = &app.sheets.plugins;
    if page.busy {
        rows.push(note("Working…"));
    }
    if let Some(done) = &page.done {
        rows.push(toned(note(done), 1));
    }
    if let Some(why) = &page.error {
        rows.push(toned(note(why), 2));
    }
}

/// `row` in `tone`.
fn toned(mut row: SheetRow, tone: i32) -> SheetRow {
    row.tone = tone;
    row
}

/// A row saying what couldn't be done, with why on a line of its own.
fn failed(what: &str, why: &str) -> SheetRow {
    SheetRow {
        kind: LINED,
        name: what.into(),
        value: why.into(),
        glyph: glyph(Icon::CircleAlert),
        ..SheetRow::default()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{PluginTask, PluginTaskRun, asks_shown, failure, unjoined, views_shown};

    /// A failed run that printed `output`.
    fn failed_with(output: &[&str]) -> PluginTaskRun {
        serde_json::from_value(serde_json::json!({
            "id": "r1", "task": "use", "status": "failed",
            "error": "comfy ended with code 1.", "output": output,
        }))
        .expect("a run")
    }

    #[test]
    fn a_failure_says_the_error_its_program_printed() {
        let json = failed_with(&[
            "$ comfy set-default /srv/error",
            r#"{"ok": false, "error": {"code": "not_in_workspace", "message": "Path not found: /srv"}}"#,
        ]);
        assert_eq!(
            failure(&json),
            "Path not found: /srv. It ended with code 1."
        );
        let text = failed_with(&[
            "$ pip install x",
            "Collecting x",
            "ERROR: No matching distribution found for x",
            "done",
        ]);
        assert_eq!(
            failure(&text),
            "ERROR: No matching distribution found for x done. It ended with code 1."
        );
        let quiet = failed_with(&["$ comfy launch", "Starting"]);
        assert_eq!(failure(&quiet), "comfy ended with code 1.");
    }

    #[test]
    fn views_are_listed_by_server() {
        let views = "the panel “ComfyUI”, calls of comfyui.run_workflow, calls of comfyui.job, \
                     calls of comfycloud.get_output";
        assert_eq!(
            views_shown(views),
            "The panel “ComfyUI”\nUnder calls of comfyui: run_workflow, job\n\
             Under calls of comfycloud: get_output"
        );
    }

    #[test]
    fn marks_next_to_each_other_are_kept_apart() {
        let zwnj = '\u{200c}';
        assert_eq!(
            unjoined("pip install comfy-cli>=1.16 && ls ~/a -> b"),
            format!("pip install comfy-cli>{zwnj}=1.16 &{zwnj}& ls ~{zwnj}/a -{zwnj}> b")
        );
        assert_eq!(unjoined("‹Folder›"), "‹Folder›", "only ASCII marks");
    }

    #[test]
    fn asks_of_a_kind_are_one_row() {
        let asks = [
            "Start the MCP server “studio”: ${data}/venv/bin/studio-mcp",
            "Reach 127.0.0.1:8188 over the network",
            "Reach localhost:8188 over the network",
            "Run python3 --version to see its version",
            "Run ${data}/venv/bin/comfy --version to see its version",
            "Run its task “Set up” when you press it: python3 -m venv venv ; ls ${home} ${input.gpu}",
            "Run its task “Start” when you press it: venv/bin/comfy launch",
        ]
        .map(str::to_owned);
        let tasks: Vec<PluginTask> = serde_json::from_value(serde_json::json!([
            { "name": "setup", "label": "Set up", "description": "Installs it.",
              "inputs": [{ "key": "gpu", "label": "Graphics card", "type": "select" }] }
        ]))
        .expect("tasks");
        let none = HashMap::new();
        let shown: Vec<(String, String, String)> = asks_shown(&asks, &tasks, false, &none)
            .into_iter()
            .map(|row| (row.name.into(), row.value.into(), row.label.into()))
            .collect();
        let expected = [
            // (What runs is code, in the code font.)
            ("Start the MCP server “studio”", "", "venv/bin/studio-mcp"),
            (
                "Reach these over the network",
                "127.0.0.1:8188, localhost:8188",
                "",
            ),
            (
                "Run these to see their versions",
                "",
                "python3 --version\nvenv/bin/comfy --version",
            ),
            ("Run its tasks when you press their buttons", "", ""),
            ("Set up", "Installs it.", ""),
            // Without words for what it does, its command says it.
            ("Start", "", "venv/bin/comfy launch"),
        ]
        .map(|(name, value, code)| (name.to_owned(), value.to_owned(), code.to_owned()));
        assert_eq!(shown, expected);
        let commands = |picked: &HashMap<(String, String), String>| -> Vec<String> {
            asks_shown(&asks, &tasks, true, picked)
                .iter()
                .rev()
                .take(2)
                .map(|row| row.label.to_string())
                .collect()
        };
        // A step a line, an input not picked by name.
        assert_eq!(
            commands(&none),
            [
                "venv/bin/comfy launch",
                "python3 -m venv venv\nls ~ ‹Graphics card›"
            ]
        );
        // One picked as it will run.
        let picked = HashMap::from([(("setup".to_owned(), "gpu".to_owned()), "amd".to_owned())]);
        assert_eq!(commands(&picked)[1], "python3 -m venv venv\nls ~ amd");
    }
}
