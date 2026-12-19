//! The pages over the window: the stats, and Settings with its sections
//! (Harlo's own settings, the shortcuts, the server's set-up, About) and
//! its search.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use harlo_core::server::{Day, Location, Stats, Tokens};
use slint::{ModelRc, SharedString, VecModel};

use lucide_icons::Icon;

use super::marks::{Marks, project_color};
use super::{glyph, sync};

mod agents;
mod browser;
mod desktop;
mod experimental;
mod local_models;
mod mcp;
mod memory;
mod phone;
mod plugins;
mod providers;
mod schedules;
mod telegram;
mod voice;
use harlo_core::claude::{ClaudeCode, Limit, Login, Severity};
use harlo_core::theme::{Mode, Scheme};

use crate::app::VERSION;
use crate::app::{
    App, ClaudeAction, Field, Load, ProviderPage, Range, Section, SetUp, Setting, SettingChoice,
    Sheet, Status, Step, Under, epoch_seconds, resets_in,
};
use crate::model::{compact as tokens_text, dollars as money};
use crate::theme::color;
use crate::ui::{DayBar, MemoryRow, SettingsSection, SheetRow, StatTile, State, ThemeCard};
use harlo_core::git::Identity;
use harlo_core::hosting::{Account, Service};
use harlo_core::notifications::{Kind, VARIABLES, clock, sound_name};

/// How many days of activity the bars show.
const DAYS: usize = 30;

/// The keys, by where they work: each a heading, then keys and what they do.
const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Window",
        &[
            ("Ctrl+N", "Start a new session"),
            ("Ctrl+W", "Close the tab"),
            ("Ctrl+,", "Open or close Settings"),
            (
                "Ctrl+K",
                "Find a session, a page of Settings or something to do",
            ),
            (
                "Ctrl+Q",
                if cfg!(target_os = "macos") {
                    "Quit Harlo, even while it keeps running in the menu bar"
                } else {
                    "Quit Harlo, even while it keeps running in the tray"
                },
            ),
            ("Ctrl+Tab, Ctrl+Page Down", "Next tab"),
            ("Ctrl+Shift+Tab, Ctrl+Page Up", "Previous tab"),
            ("Esc", "Close a page or menu, or restore a maximized panel"),
            (
                "F1",
                "Open the documentation, at the part about what's in view",
            ),
        ],
    ),
    (
        "Without a mouse",
        &[
            (
                "F6, Shift+F6",
                "Next or previous part of the window: sidebar, tabs, conversation, message, panel, terminals, the bar along the bottom",
            ),
            (
                "Tab, Shift+Tab",
                "Next or previous control; a list, a bar or a row of tabs is one stop",
            ),
            (
                "Up, Down, Left, Right",
                "Move within a list, a bar, tabs or a group of choices",
            ),
            ("Home, End", "The first or last of them"),
            ("Enter, Space", "Press what the keyboard is on"),
            (
                "Page Up, Page Down",
                "Scroll the conversation or a list the keyboard is on",
            ),
            ("Delete", "Close the tab the keyboard is on"),
        ],
    ),
    (
        "Message",
        &[
            ("Enter", "Send, or queue while the session works"),
            ("Shift+Enter", "New line"),
            ("Ctrl+Enter", "Steer the working session"),
            ("Tab, Shift+Tab", "Next or previous agent"),
            ("/", "Commands and skills"),
            ("@", "Files and MCP resources"),
            ("Ctrl+V", "Paste text or attach a picture"),
            (
                "Ctrl+Shift+D",
                "Start or stop dictation and insert the words",
            ),
        ],
    ),
    (
        "Approvals",
        &[("Alt+A", "Allow the action once"), ("Alt+D", "Deny it")],
    ),
    (
        "Notes",
        &[("Ctrl+Enter", "Tick the todo on the cursor's line")],
    ),
    ("Editor", &[("Ctrl+S", "Save the file")]),
    (
        "Terminal",
        &[
            // (On a Mac, Command is the window's and Control the shell's,
            // so the plain keys are free.)
            (
                if cfg!(target_os = "macos") {
                    "Ctrl+C"
                } else {
                    "Ctrl+Shift+C"
                },
                "Copy the selection",
            ),
            (
                if cfg!(target_os = "macos") {
                    "Ctrl+V"
                } else {
                    "Ctrl+Shift+V, Shift+Insert"
                },
                "Paste",
            ),
            ("Double click", "Select a word"),
            (
                "Ctrl+Tab, Ctrl+Page Up/Down",
                "Switch tabs; other keys go to the shell",
            ),
            (
                "Ctrl+F6, Ctrl+Shift+F6",
                "Leave the terminal for the next or previous part of the window",
            ),
        ],
    ),
];

/// The pages' lists.
pub struct Sheets {
    rows: Rc<VecModel<SheetRow>>,
    memories: Rc<VecModel<MemoryRow>>,
    tiles: Rc<VecModel<StatTile>>,
    days: Rc<VecModel<DayBar>>,
    dark_themes: Rc<VecModel<ThemeCard>>,
    light_themes: Rc<VecModel<ThemeCard>>,
    /// Project icons, shared with the sidebar.
    marks: Rc<Marks>,
}

impl std::fmt::Debug for Sheets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sheets").finish_non_exhaustive()
    }
}

impl Sheets {
    /// Gives the window the pages' lists.
    pub fn new(state: &State<'_>, marks: Rc<Marks>) -> Self {
        let sheets = Self {
            rows: Rc::new(VecModel::default()),
            memories: Rc::new(VecModel::default()),
            tiles: Rc::new(VecModel::default()),
            days: Rc::new(VecModel::default()),
            dark_themes: Rc::new(VecModel::default()),
            light_themes: Rc::new(VecModel::default()),
            marks,
        };
        state.set_dark_theme_cards(ModelRc::from(Rc::clone(&sheets.dark_themes)));
        state.set_light_theme_cards(ModelRc::from(Rc::clone(&sheets.light_themes)));
        state.set_memories(ModelRc::from(Rc::clone(&sheets.memories)));
        state.set_sheet_rows(ModelRc::from(Rc::clone(&sheets.rows)));
        state.set_stat_tiles(ModelRc::from(Rc::clone(&sheets.tiles)));
        state.set_stat_days(ModelRc::from(Rc::clone(&sheets.days)));
        state.set_harlo_version(env!("CARGO_PKG_VERSION").into());
        let sections: Vec<SettingsSection> = Section::ALL
            .iter()
            .map(|section| SettingsSection {
                title: section.title().into(),
                group: section.group().into(),
                glyph: glyph(section_icon(*section)),
                group_glyph: glyph(group_icon(*section)),
            })
            .collect();
        state.set_settings_sections(ModelRc::from(Rc::new(VecModel::from(sections))));
        let steps: Vec<SharedString> = Step::ALL.iter().map(|s| s.title().into()).collect();
        state.set_setup_steps(ModelRc::from(Rc::new(VecModel::from(steps))));
        let place = |section: Section| {
            Section::ALL
                .iter()
                .position(|s| *s == section)
                .and_then(|i| i32::try_from(i).ok())
                .unwrap_or_default()
        };
        state.set_about_section(place(Section::About));
        state.set_shortcuts_section(place(Section::Shortcuts));
        state.set_phone_section(place(Section::Phone));
        state.set_providers_section(place(Section::Providers));
        sheets
    }

    /// Fills the open page.
    pub fn show(&self, app: &App, state: &State<'_>) {
        memory::show(app, state, &self.memories);
        let Some(sheet) = app.sheets.open else {
            state.set_sheet(0);
            sync(&self.dark_themes, Vec::new());
            sync(&self.light_themes, Vec::new());
            return;
        };
        let shown =
            sheet == Sheet::Settings || (sheet == Sheet::Setup && app.sheets.step == Step::Theme);
        let cards = |mode| {
            if shown {
                theme_cards(app, mode)
            } else {
                Vec::new()
            }
        };
        sync(&self.dark_themes, cards(Mode::Dark));
        sync(&self.light_themes, cards(Mode::Light));
        let (note, rows) = match sheet {
            Sheet::Stats => {
                state.set_sheet(1);
                state.set_sheet_title("Stats".into());
                state.set_stat_range(match app.sheets.range {
                    Range::Week => 0,
                    Range::Month => 1,
                    Range::All => 2,
                });
                match &app.sheets.stats {
                    Load::Idle | Load::Loading => {
                        ("Counting…".to_owned(), self.stats(None, &app.models))
                    }
                    Load::Failed(error) => (
                        format!("Couldn't count: {error}"),
                        self.stats(None, &app.models),
                    ),
                    Load::Loaded(counted) => {
                        // The chart's scale: its busiest day, and how far back it goes.
                        state.set_stat_peak(peak(counted).to_string().into());
                        state.set_stat_from(format!("{} days ago", DAYS - 1).into());
                        let note = if counted.sessions == 0 {
                            "No sessions in this time."
                        } else {
                            ""
                        };
                        (note.to_owned(), self.stats(Some(counted), &app.models))
                    }
                }
            }
            Sheet::Settings => {
                state.set_sheet(2);
                let section = app.sheets.section;
                state.set_settings_section(
                    Section::ALL
                        .iter()
                        .position(|s| *s == section)
                        .and_then(|i| i32::try_from(i).ok())
                        .unwrap_or(0),
                );
                // Only a change from Harlo's side is written back, so the
                // field keeps its cursor while the user types.
                if state.get_settings_query().as_str() != app.sheets.query {
                    state.set_settings_query(app.sheets.query.as_str().into());
                }
                let title = page_title(app, state, section);
                if app.sheets.query.trim().is_empty() {
                    state.set_sheet_title(title.into());
                    state.set_sheet_page(page_key(app, section).into());
                    let rows = if section == Section::Projects {
                        project_rows(app, &self.marks)
                    } else {
                        section_rows(app, section, app.sheets.under)
                    };
                    let rows = carded(rows);
                    // A button that takes the person to a row scrolls there.
                    if section == Section::Plugins
                        && let Some((at, reveals)) = plugins::revealed(app, &rows)
                    {
                        state.set_sheet_reveal(at);
                        state.set_sheet_reveals(reveals);
                    }
                    (setup_note(app, section), rows)
                } else {
                    state.set_sheet_title("Search results".into());
                    let (note, rows) = found(app, &app.sheets.query);
                    (note, carded(rows))
                }
            }
            Sheet::Setup => {
                state.set_sheet(3);
                state.set_sheet_above("".into());
                let step = app.sheets.step;
                state.set_setup_step(int(step.index()));
                state.set_sheet_title(step.title().into());
                (step.about().to_owned(), step_rows(app, step))
            }
        };
        state.set_sheet_note(note.into());
        sync(&self.rows, rows);
    }

    /// Fills the stats' tiles and day bars, and returns the per-model rows.
    ///
    /// A model the model menus list goes by its name there, with its
    /// provider's ID beside the counts; any other by its IDs.
    fn stats(&self, stats: Option<&Stats>, known: &[crate::model::ModelChoice]) -> Vec<SheetRow> {
        let Some(stats) = stats else {
            sync(&self.tiles, Vec::new());
            sync(&self.days, Vec::new());
            return Vec::new();
        };
        let tile = |value: String, label: &str| StatTile {
            value: value.into(),
            label: label.into(),
        };
        sync(
            &self.tiles,
            vec![
                tile(stats.sessions.to_string(), "Sessions"),
                // Counted apart: the sessions' own subagents aren't sessions
                // the person started.
                tile(
                    stats.subagents.to_string(),
                    if stats.subagents == 1 {
                        "Subagent session"
                    } else {
                        "Subagent sessions"
                    },
                ),
                tile(stats.prompts.to_string(), "Prompts"),
                tile(stats.steps.to_string(), "Model steps"),
                tile(tokens_text(stats.tokens.total()), "Tokens"),
                tile(money(stats.cost), "Cost"),
                tile(
                    stats.active_days.to_string(),
                    if stats.active_days == 1 {
                        "Active day"
                    } else {
                        "Active days"
                    },
                ),
                tile(stats.streak.to_string(), "Day streak"),
            ],
        );
        sync(&self.days, days(stats));
        let mut rows = Vec::new();
        if !stats.models.is_empty() {
            rows.push(heading("Models"));
            for model in &stats.models {
                let counts = format!(
                    "{} · {} · {}",
                    steps(model.steps),
                    tokens_summary(model.tokens),
                    money(model.cost)
                );
                let name = known
                    .iter()
                    .find(|m| m.provider_id == model.provider && m.id == model.model)
                    .map(|m| m.name.as_str());
                let provider = crate::model::provider_name(&model.provider);
                rows.push(match name {
                    Some(name) => pair(name, &format!("{provider} · {counts}"), 0),
                    None => SheetRow {
                        mono_name: true,
                        ..pair(&format!("{}/{}", model.provider, model.model), &counts, 0)
                    },
                });
            }
        }
        rows
    }
}

/// A section's icon.
fn section_icon(section: Section) -> Icon {
    match section {
        Section::General => Icon::Settings,
        Section::Appearance => Icon::Palette,
        Section::Notifications => Icon::Bell,
        Section::Shortcuts => Icon::Keyboard,
        Section::Voice => Icon::Mic,
        Section::Browser => Icon::Globe,
        Section::Desktop => Icon::Monitor,
        Section::Projects => Icon::FolderGit2,
        Section::Git => Icon::GitBranch,
        Section::Providers => Icon::Plug,
        Section::Models => Icon::Bot,
        Section::LocalModels => Icon::Cpu,
        Section::Agents => Icon::UsersRound,
        Section::Mcp => Icon::Blocks,
        Section::Skills => Icon::BookOpen,
        Section::Plugins => Icon::Puzzle,
        Section::Tools => Icon::Wrench,
        Section::Memory => Icon::Brain,
        Section::Experimental => Icon::FlaskConical,
        Section::Schedules => Icon::CalendarClock,
        Section::Server => Icon::Server,
        Section::Phone => Icon::Smartphone,
        Section::Messaging => Icon::MessageCircle,
        Section::About => Icon::Info,
    }
}

/// The icon of the group a section is listed under.
fn group_icon(section: Section) -> Icon {
    match section {
        Section::General
        | Section::Appearance
        | Section::Notifications
        | Section::Shortcuts
        | Section::Voice
        | Section::Browser
        | Section::Desktop
        | Section::About => Icon::Settings,
        Section::Projects | Section::Git | Section::Schedules => Icon::GitBranch,
        Section::Providers | Section::Models | Section::LocalModels => Icon::Cpu,
        Section::Agents | Section::Tools | Section::Memory | Section::Experimental => Icon::Bot,
        Section::Mcp | Section::Skills | Section::Plugins => Icon::Files,
        Section::Server | Section::Phone | Section::Messaging => Icon::Smartphone,
    }
}

/// What tells one page of `section` from another, so that a new page
/// starts at its top.
fn page_key(app: &App, section: Section) -> String {
    let sheets = &app.sheets;
    if section == Section::Memory {
        return format!("Memory {:?}", sheets.memory.editor);
    }
    format!(
        "{section:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        sheets.under,
        sheets.schedules.page,
        sheets.providers.page,
        sheets.providers.shown,
        sheets.projects.shown,
        sheets.mcp.view,
        sheets.plugins.shown,
    )
}

/// The title of the page `section` shows, telling the window which page
/// is above it when that's one under the section's own.
fn page_title(app: &App, state: &State<'_>, section: Section) -> String {
    let under = detail(app, section);
    state.set_sheet_above(if under.is_some() { section.title() } else { "" }.into());
    state.set_sheet_above_step(under.as_ref().map_or(0, |(_, back)| *back));
    under.map_or_else(|| section.title().to_owned(), |(title, _)| title)
}

/// The page under `section`'s own that shows, if one does: its title, and
/// the step that goes back to the section's.
fn detail(app: &App, section: Section) -> Option<(String, i32)> {
    use crate::app::{McpView, SchedulePage};
    use crate::window::{ALL_MCP, ALL_PLUGINS, ALL_PROJECTS, ALL_PROVIDERS, ALL_SCHEDULES};
    let sheets = &app.sheets;
    let page = match section {
        Section::Providers => (providers::under(app)?, ALL_PROVIDERS),
        Section::Projects => {
            let folder = sheets.projects.shown.as_deref()?;
            let project = app.projects.iter().find(|p| p.directory == folder)?;
            (project.name.clone(), ALL_PROJECTS)
        }
        Section::Mcp => match &sheets.mcp.view {
            McpView::List => return None,
            McpView::Add => ("Add an MCP server".to_owned(), ALL_MCP),
            McpView::Shown(name) => (name.clone(), ALL_MCP),
        },
        Section::Plugins => (sheets.plugins.plugin()?.called().to_owned(), ALL_PLUGINS),
        Section::Schedules => match &sheets.schedules.page {
            SchedulePage::List => return None,
            SchedulePage::New => ("New schedule".to_owned(), ALL_SCHEDULES),
            SchedulePage::Shown(id) => (sheets.schedules.get(id)?.name.clone(), ALL_SCHEDULES),
        },
        _ => {
            let under = sheets.under.filter(|u| u.section() == section)?;
            (under.title().to_owned(), crate::window::BACK_TO_SECTION)
        }
    };
    Some(page)
}

/// The rows of a section's own page, or of the page `under` it.
fn section_rows(app: &App, section: Section, under: Option<Under>) -> Vec<SheetRow> {
    let under = under.filter(|u| u.section() == section);
    match section {
        Section::General => general_rows(app),
        Section::Appearance => appearance_rows(app, under),
        Section::Notifications => notification_rows(app, under),
        Section::Shortcuts => shortcuts(under),
        Section::Voice => voice::voice_rows(app),
        Section::Browser => browser::browser_rows(app),
        Section::Desktop => desktop::desktop_rows(app),
        Section::LocalModels => local_models::local_rows(app),
        // Searched without their icons.
        Section::Projects => project_rows(app, &Marks::default()),
        Section::Git => git_settings_rows(app, under),
        Section::Providers => {
            // A provider's sign-in page shows alone.
            if app.sheets.providers.shown.is_some() {
                return providers::sign_in_rows(app);
            }
            // The guide has no line saying where a page is: its pages
            // start with their name and the way back.
            let mut rows: Vec<SheetRow> = providers::under(app)
                .filter(|_| app.sheets.open == Some(Sheet::Setup))
                .map(|title| providers::back(&title))
                .into_iter()
                .collect();
            match app.sheets.providers.page {
                ProviderPage::List => {
                    // The guide says what the step is for in its own words.
                    if app.sheets.open != Some(Sheet::Setup) {
                        rows.push(note(
                            "Accounts are stored on the server and shared by its sessions.",
                        ));
                    }
                    rows.extend(providers::provider_rows(app));
                }
                ProviderPage::Directory => rows.extend(providers::directory_rows(app)),
                ProviderPage::Claude => rows.extend(claude_rows(app)),
                ProviderPage::Usage => {
                    rows.extend(server_usage_rows(app));
                    rows.extend(plan_usage_rows(app));
                }
            }
            rows
        }
        Section::Models => menu_model_rows(app),
        Section::Mcp => {
            let setup = match &app.sheets.setup {
                Load::Loaded(setup) => Some(setup.as_ref()),
                Load::Idle | Load::Loading | Load::Failed(_) => None,
            };
            mcp::page_rows(app, setup).unwrap_or_else(|| {
                let mut rows = Vec::new();
                if let Some(setup) = setup {
                    mcp::list_rows(app, setup, &mut rows);
                }
                rows
            })
        }
        Section::Skills => {
            let mut rows = Vec::new();
            skill_rows(app, &mut rows);
            rows
        }
        Section::Plugins => plugins::page_rows(app).unwrap_or_else(|| {
            let mut rows = Vec::new();
            plugins::list_rows(app, &mut rows);
            rows
        }),
        Section::Tools => match &app.sheets.setup {
            Load::Loaded(setup) => tool_rows(app, setup),
            Load::Idle | Load::Loading | Load::Failed(_) => Vec::new(),
        },
        Section::Agents => agents::agent_rows(app, under),
        Section::Schedules => schedules::schedule_rows(app),
        Section::Server => server_rows(app),
        Section::Phone => phone::phone_rows(app),
        Section::Messaging => telegram::rows(app),
        Section::Memory => memory::memory_rows(app),
        Section::Experimental => experimental::experimental_rows(app),
        Section::About => about_rows(app),
    }
}

/// How loading the server's set-up stands, for the sections that show it.
fn setup_note(app: &App, section: Section) -> String {
    if !matches!(section, Section::Providers | Section::Mcp | Section::Tools) {
        return String::new();
    }
    match &app.sheets.setup {
        Load::Idle | Load::Loading => "Loading…".to_owned(),
        Load::Failed(error) => format!("Couldn't load it: {error}"),
        Load::Loaded(_) => String::new(),
    }
}

/// The rows of every section that match `query`, under their sections'
/// titles, and a note when none do.
fn found(app: &App, query: &str) -> (String, Vec<SheetRow>) {
    let needle = query.trim().to_lowercase();
    let matches = |row: &SheetRow| {
        (matches!(row.kind, 1 | 3 | 4 | SHORTCUT | LINK) || (row.kind == PROJECT && row.plain))
            && (row.name.to_lowercase().contains(&needle)
                || row.value.to_lowercase().contains(&needle))
    };
    let mut rows = Vec::new();
    for section in Section::ALL {
        let titled = section.title().to_lowercase().contains(&needle);
        // Search can open Messaging, but never shows its token entry or actions.
        if section == Section::Messaging {
            if titled || "telegram bot token".contains(&needle) {
                rows.push(heading(section.title()));
                rows.push(SheetRow {
                    setting: crate::window::OPEN_MESSAGING,
                    action: "Open Messaging".into(),
                    ..pair("Telegram", "Bot connection", 0)
                });
            }
            continue;
        }
        // The section's own page, then the pages under it.
        let pages = core::iter::once(None).chain(
            Under::ALL
                .into_iter()
                .filter(|u| u.section() == section)
                .map(Some),
        );
        let mut hits: Vec<SheetRow> = pages
            .flat_map(|under| section_rows(app, section, under))
            .filter(|row| titled || matches(row))
            .filter(|row| row.kind != 0 && row.kind != THEMES)
            .collect();
        // A row on two of the section's pages is found once.
        let mut seen = std::collections::HashSet::new();
        hits.retain(|row| seen.insert((row.kind, row.name.clone(), row.value.clone())));
        if !hits.is_empty() {
            rows.push(heading(section.title()));
            rows.extend(hits);
        }
    }
    // The themes found show after the rows, as cards.
    let themed = app
        .themes
        .iter()
        .any(|theme| theme.mode == app.mode() && theme_found(theme, &needle));
    if themed {
        rows.push(themes_row(app.mode()));
    }
    let note = if rows.is_empty() {
        format!("No setting matches “{}”.", query.trim())
    } else {
        String::new()
    };
    (note, rows)
}

/// The kind of row that shows the theme cards.
const THEMES: i32 = 5;

/// The kind of row with a text field and a button that saves it.
const FIELD: i32 = 6;

/// A font's row: the family in use, `own` when none is chosen, and Change,
/// which opens the menu numbered `setting`.
fn font_row(name: &str, chosen: &str, own: &str, setting: i32) -> SheetRow {
    let family = if chosen.is_empty() { own } else { chosen };
    let mut row = pair(name, family, 0);
    row.action = "Change".into();
    row.setting = setting;
    row
}

/// Light or dark and the themes for it, then the colours, text and motion.
fn appearance_rows(app: &App, under: Option<Under>) -> Vec<SheetRow> {
    let mode_choice = || {
        choice(
            app,
            SettingChoice::Appearance,
            "Mode",
            "System follows the desktop.",
        )
    };
    if under == Some(Under::ThemeLibrary) {
        // The mode chooses which themes show, so it's here too.
        let mut rows = vec![mode_choice(), themes_row(app.mode())];
        own_theme_rows(app, &mut rows);
        return rows;
    }
    let mode = app.mode();
    let mut theme = pair(
        &app.theme_for(mode).name,
        match mode {
            Mode::Dark => "Current dark theme",
            Mode::Light => "Current light theme",
        },
        3,
    );
    theme.action = "Browse themes".into();
    theme.setting = crate::window::OPEN_UNDER;
    theme.choice = under_at(Under::ThemeLibrary);
    vec![
        heading("Theme"),
        mode_choice(),
        theme,
        heading("Text"),
        font_row(
            "Interface font",
            &app.preferences.interface_font,
            crate::model::OWN_INTERFACE_FONT,
            crate::window::CHOOSE_INTERFACE_FONT,
        ),
        font_row(
            "Code font",
            &app.preferences.code_font,
            crate::model::OWN_CODE_FONT,
            crate::window::CHOOSE_CODE_FONT,
        ),
        choice(app, SettingChoice::TextSize, "Text size", ""),
        choice(app, SettingChoice::CodeSize, "Code size", ""),
        choice(app, SettingChoice::ChatWidth, "Chat width", ""),
        heading("Colour & motion"),
        choice(app, SettingChoice::Contrast, "Contrast", ""),
        choice(app, SettingChoice::DiffColors, "Diff colours", ""),
        switch(
            Setting::Glass,
            "Glass menus and dialogs",
            "",
            app.preferences.glass,
        ),
        choice(app, SettingChoice::Motion, "Animation", ""),
    ]
}

/// The place of `under` among the pages under sections, as a row's item.
fn under_at(under: Under) -> i32 {
    Under::ALL.iter().position(|u| *u == under).map_or(0, int)
}

/// A row that opens `under`, with `about` beneath its name.
fn opens_under(name: &str, about: &str, under: Under) -> SheetRow {
    SheetRow {
        kind: PROJECT,
        name: name.into(),
        value: about.into(),
        setting: crate::window::OPEN_UNDER,
        choice: under_at(under),
        plain: true,
        ..SheetRow::default()
    }
}

/// Themes of the user's own: the builder on the website, importing a file,
/// and what the last import did.
fn own_theme_rows(app: &App, rows: &mut Vec<SheetRow>) {
    use crate::app::ThemeFileNote as Note;
    use crate::window::IMPORT_THEME;
    let with = |mut row: SheetRow, action: &str, step: i32| {
        row.action = action.into();
        row.setting = step;
        row
    };
    rows.extend([
        heading("Your own themes"),
        link(
            Icon::Palette,
            "Theme builder",
            "Make a theme in your browser, then import its file here.",
            "Open",
            4,
        ),
        with(
            pair(
                "Import a theme",
                "A theme file from the builder, or a family of Zed themes.",
                0,
            ),
            "Import…",
            IMPORT_THEME,
        ),
    ]);
    let said = match &app.sheets.theme_file {
        None => return,
        Some(Note::Imported(names)) => match names.as_slice() {
            [one] => pair("Imported", &format!("{one} is in use."), 1),
            [first, ..] => pair(
                "Imported",
                &format!("{} themes; {first} is in use.", names.len()),
                1,
            ),
            [] => return,
        },
        Some(Note::NotImported(why)) => pair("Not imported", why, 2),
    };
    rows.push(said);
}

/// The row of theme cards for `mode`.
fn themes_row(mode: Mode) -> SheetRow {
    let (name, setting) = match mode {
        Mode::Dark => ("Dark themes", 0),
        Mode::Light => ("Light themes", 1),
    };
    SheetRow {
        kind: THEMES,
        name: name.into(),
        setting,
        ..SheetRow::default()
    }
}

/// A row choosing one of `choice`'s options, with `what` under its name.
fn choice(app: &App, choice: SettingChoice, name: &str, what: &str) -> SheetRow {
    let options: Vec<SharedString> = choice.options().iter().map(|&o| o.into()).collect();
    SheetRow {
        kind: 4,
        name: name.into(),
        value: what.into(),
        setting: int(app.chosen(choice)),
        options: ModelRc::new(VecModel::from(options)),
        choice: int(SettingChoice::ALL
            .iter()
            .position(|&c| c == choice)
            .unwrap_or_default()),
        ..SheetRow::default()
    }
}

/// `n` as the UI's int, saturating.
fn int(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The cards for the `mode` themes Settings shows: all of them in
/// Appearance, or those a search finds, and none unless the window is in
/// `mode`.
fn theme_cards(app: &App, mode: Mode) -> Vec<ThemeCard> {
    if mode != app.mode() {
        return Vec::new();
    }
    let needle = app.sheets.query.trim().to_lowercase();
    let guided = app.sheets.open == Some(Sheet::Setup);
    let searched = !needle.is_empty() && !guided;
    if !searched {
        let shown = if guided {
            app.sheets.step == Step::Theme
        } else {
            app.sheets.section == Section::Appearance
        };
        if !shown {
            return Vec::new();
        }
    }
    let chosen = &app.theme_for(mode).id;
    // Each card is drawn in the colours the window would take: the theme
    // resolved with the contrast and diff colours chosen, which the app
    // keeps from one drawing to the next.
    app.themes
        .iter()
        .zip(app.previews())
        .filter(|(theme, _)| theme.mode == mode)
        .filter(|(theme, _)| !searched || theme_found(theme, &needle))
        .map(|(theme, t)| {
            let wash = t.surface_selected;
            ThemeCard {
                id: theme.id.as_str().into(),
                name: theme.name.as_str().into(),
                chosen: theme.id == *chosen,
                background: color(t.background_base),
                sidebar: color(t.background_stronger),
                selected: color(wash.over(t.background_stronger, wash.a)),
                raised: color(t.surface_inset_base),
                text: color(t.text_strong),
                weak: color(t.text_weak),
                brand: color(t.surface_brand_base),
                keyword: color(t.syntax_keyword),
                function: color(t.syntax_function),
                text_string: color(t.syntax_string),
            }
        })
        .collect()
}

/// Whether a search for `needle` (lower case) finds `theme`: by its name,
/// or as any theme for a search for themes or appearance.
fn theme_found(theme: &Scheme, needle: &str) -> bool {
    let all = ["theme", "themes", "appearance", "colours", "colors"]
        .iter()
        .any(|word| word.starts_with(needle) && needle.len() >= 3);
    all || theme.name.to_lowercase().contains(needle)
}

/// Harlo's own general settings.
fn general_rows(app: &App) -> Vec<SheetRow> {
    let mut rows = model_rows(app);
    rows.extend([
        heading("Startup"),
        switch(
            Setting::ReopenTabs,
            "Reopen tabs",
            "Restore the sessions open when Harlo last closed.",
            app.preferences.reopen_tabs,
        ),
    ]);
    if let Some(autostart) = &app.autostart {
        rows.push(switch(
            Setting::StartAtLogin,
            "Start at login",
            "Open Harlo when you log in to this computer.",
            autostart.on,
        ));
    }
    if let Some(why) = &app.sheets.autostart_error {
        rows.push(pair("Not changed", why, 2));
    }
    if app.tray {
        // (A Mac's tray is its menu bar.)
        let (keep, closing, icon, colours) = if cfg!(target_os = "macos") {
            (
                "Keep running in the menu bar",
                "Closing the window leaves Harlo in the menu bar, still telling you when a \
                 session needs you. Quit from there or with Ctrl+Q.",
                "Menu bar icon",
                "In Harlo's colours, or in one colour beside the menu bar's plain icons.",
            )
        } else {
            (
                "Keep running in the tray",
                "Closing the window leaves Harlo in the tray, still telling you when a \
                 session needs you. Quit from the tray or with Ctrl+Q.",
                "Tray icon",
                "In Harlo's colours, or in one colour beside a panel's plain icons.",
            )
        };
        rows.push(switch(
            Setting::KeepInTray,
            keep,
            &crate::keys::written(closing),
            app.preferences.keep_in_tray,
        ));
        rows.push(choice(app, SettingChoice::TrayIcon, icon, colours));
    }
    update_rows(app, &mut rows);
    let mut guide = pair("Setup guide", "The server, models, Git, and the theme", 3);
    guide.action = "Open".into();
    guide.setting = crate::window::OPEN_SETUP;
    let mut docs = pair(
        "Documentation",
        "On harlo.run. F1 opens the part about what's in view.",
        3,
    );
    docs.action = "Open".into();
    docs.setting = crate::window::OPEN_DOCS;
    rows.extend([heading("Help"), guide, docs]);
    rows
}

/// Harlo's own updates: the switch, where the update stands with its next
/// step, and the server still on the version before an update.
fn update_rows(app: &App, rows: &mut Vec<SheetRow>) {
    rows.push(heading("Updates"));
    if app.updates.kind.is_none() {
        rows.push(pair(
            &format!("Harlo {VERSION}"),
            "Built from source, so it updates with its code.",
            3,
        ));
    } else {
        rows.push(switch(
            Setting::CheckUpdates,
            "Check for updates",
            "At startup and every six hours.",
            app.preferences.check_updates,
        ));
        phase_rows(app, rows);
    }
    stale_server_rows(app, rows);
}

/// Where Harlo's own update stands, with its next step.
fn phase_rows(app: &App, rows: &mut Vec<SheetRow>) {
    use crate::app::UpdatePhase as Phase;
    use crate::window::{CHECK_UPDATE, INSTALL_UPDATE, RESTART_HARLO};
    let current = format!("Harlo {VERSION}");
    let with = |mut row: SheetRow, action: &str, step: i32| {
        row.action = action.into();
        row.setting = step;
        row
    };
    match &app.updates.phase {
        Phase::Idle => rows.push(with(pair(&current, "", 0), "Check now", CHECK_UPDATE)),
        Phase::Checking => rows.push(pair(&current, "Checking…", 3)),
        Phase::Current => rows.push(with(
            pair(&current, "This is the newest version.", 1),
            "Check now",
            CHECK_UPDATE,
        )),
        Phase::Found { release, notes } => {
            rows.push(with(
                pair(
                    &format!("Harlo {} is out", release.version),
                    &format!("You have {VERSION}."),
                    5,
                ),
                "Update",
                INSTALL_UPDATE,
            ));
            if !notes.is_empty() {
                rows.push(note(notes));
            }
            rows.push(link(
                Icon::History,
                "What's new",
                "Every release's notes, on GitHub.",
                "Releases",
                1,
            ));
        }
        Phase::Downloading(fraction) => {
            let percent = (fraction * 100.0).round();
            rows.push(pair(
                &current,
                &format!("Downloading the update… {percent}%"),
                3,
            ));
        }
        Phase::Installing => rows.push(pair(
            &current,
            "Installing the update… Your password may be asked for.",
            3,
        )),
        Phase::Installed(version) => rows.push(with(
            pair(
                &format!("Harlo {version} is installed"),
                "Restart Harlo to use it.",
                1,
            ),
            "Restart",
            RESTART_HARLO,
        )),
        Phase::Failed(failed) => {
            rows.push(with(
                pair("Not updated", &failed.message, 2),
                "Try again",
                CHECK_UPDATE,
            ));
            if let Some(command) = &failed.manual {
                let mut by_hand = pair("Install it by hand", command, 3);
                by_hand.mono_value = true;
                by_hand.action = "Copy".into();
                by_hand.copy = command.as_str().into();
                // Copying is all it does.
                by_hand.setting = -1;
                rows.push(by_hand);
            }
        }
    }
}

/// The server on this computer, while it still runs the version before an
/// update, with its Restart button.
fn stale_server_rows(app: &App, rows: &mut Vec<SheetRow>) {
    use crate::app::ServerRestart;
    if let Some(running) = app.server_behind() {
        match &app.updates.server {
            ServerRestart::Restarting => {
                rows.push(pair("Harlo's server", "Restarting…", 3));
            }
            restart => {
                let mut row = pair(
                    "Harlo's server",
                    &format!(
                        "Still runs {running}. Restarting it stops the sessions it's running."
                    ),
                    4,
                );
                row.action = "Restart server".into();
                row.setting = crate::window::RESTART_SERVER;
                row.risky = true;
                rows.push(row);
                if let ServerRestart::Failed(why) = restart {
                    rows.push(pair("Not restarted", why, 2));
                }
            }
        }
    }
}

/// The model new sessions use, with a button to change it where Harlo may.
fn model_rows(app: &App) -> Vec<SheetRow> {
    let mut rows = vec![heading("New sessions")];
    let model = app.default_model_choice().map_or_else(
        || format!("Chosen by {HARLO_SERVER}"),
        |m| {
            format!(
                "{} · {}",
                m.name,
                crate::model::provider_name(&m.provider_id)
            )
        },
    );
    let mut row = pair("Default model", &model, 0);
    if app.global_config().is_some() {
        row.action = "Change".into();
        row.setting = crate::window::CHOOSE_DEFAULT_MODEL;
    }
    rows.push(row);
    if let Some(why) = &app.sheets.model_error {
        rows.push(pair("Not changed", why, 2));
    }
    rows.push(note(if app.global_config().is_none() {
        "Set in harlo.json on the server's computer."
    } else {
        "The default for new sessions, kept in harlo.json."
    }));
    rows
}

/// The Claude plan's limits, on the page of what accounts tell of theirs.
fn plan_usage_rows(app: &App) -> Vec<SheetRow> {
    let limits = usage_rows(app);
    if limits.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![heading("Claude subscription")];
    rows.extend(limits);
    rows
}

/// A Claude plan, which connects through Claude Code on this computer.
///
/// Until it's connected the page shows the one step that comes next:
/// install Claude Code, sign it in to a plan, connect the server to it.
/// Once it is, or when the connection needs attention, it shows how each
/// of the three stands.
fn claude_rows(app: &App) -> Vec<SheetRow> {
    let mut rows = Vec::new();
    if app.location.is_local() {
        local_claude_rows(app, &mut rows);
    } else {
        // Another computer's Claude Code isn't this one's to show.
        rows.push(heading("Connection"));
        rows.push(connection_row(app));
        rows.push(note(
            "This server runs on another computer, which uses its own Claude Code. Sign in \
             there with `claude auth login`.",
        ));
    }
    if let Some(error) = &app.claude.error {
        rows.push(note(&format!("That didn't work: {error}")));
    }
    rows
}

/// A Claude plan on this computer: the next step, or how each part stands.
fn local_claude_rows(app: &App, rows: &mut Vec<SheetRow>) {
    let claude = &app.claude;
    // The server holds something of a connection: working, or in need
    // of signing in again.
    let held = matches!(&claude.agent, Load::Loaded(Some(a)) if !a.connections.is_empty());
    match &claude.code {
        Load::Idle | Load::Loading => rows.push(pair("Claude Code", "Checking…", 3)),
        Load::Failed(why) | Load::Loaded(ClaudeCode::Failed(why)) => {
            rows.push(acting(pair("Claude Code", why, 2), ClaudeAction::Check));
        }
        Load::Loaded(ClaudeCode::Missing) => {
            rows.push(heading("Step 1 of 3"));
            rows.push(acting(
                pair("Claude Code", "Not installed", 3),
                ClaudeAction::Install,
            ));
        }
        Load::Loaded(ClaudeCode::Installed { version, login }) if held => {
            rows.push(heading("Claude Code"));
            rows.push(acting(pair("Claude Code", version, 0), ClaudeAction::Check));
            rows.push(account_row(login));
            rows.push(connection_row(app));
            let limits = usage_rows(app);
            if !limits.is_empty() {
                rows.push(heading("Plan limits"));
                rows.extend(limits);
            }
        }
        Load::Loaded(ClaudeCode::Installed { login, .. }) => {
            if matches!(login, Login::Subscription(_)) {
                rows.push(heading("Step 3 of 3"));
                // Whose plan it is; switching accounts comes after.
                let mut account = account_row(login);
                account.action = SharedString::new();
                rows.push(account);
                rows.push(connection_row(app));
            } else {
                rows.push(heading("Step 2 of 3"));
                rows.push(account_row(login));
            }
        }
    }
}

/// What people call the way Claude Code is signed in, from the word its
/// status gives for it.
fn sign_in_name(method: &str) -> String {
    match method {
        "console" => "an Anthropic Console account".to_owned(),
        "oauth_token" => "a token".to_owned(),
        "api_key" | "apiKey" | "api_key_helper" => "an API key".to_owned(),
        "bedrock" => "Amazon Bedrock".to_owned(),
        "vertex" => "Google Vertex AI".to_owned(),
        "foundry" => "Microsoft Foundry".to_owned(),
        other => other.replace('_', " "),
    }
}

/// Who Claude Code is signed in as.
fn account_row(login: &Login) -> SheetRow {
    match login {
        Login::SignedOut => acting(pair("Account", "Not signed in", 3), ClaudeAction::SignIn),
        Login::Other { method } => acting(
            pair(
                "Account",
                &format!(
                    "Signed in with {}, not a subscription",
                    sign_in_name(method)
                ),
                // Another way in, which works: nothing has gone wrong.
                3,
            ),
            ClaudeAction::SignIn,
        ),
        Login::Subscription(account) => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(email) = &account.email {
                parts.push(email.clone());
            }
            if let Some(plan) = &account.plan {
                parts.push(plan_name(plan));
            }
            if parts.is_empty() {
                parts.push("Signed in".to_owned());
            }
            let mut row = acting(pair("Account", &parts.join(" · "), 1), ClaudeAction::SignIn);
            row.action = "Switch account".into();
            row
        }
    }
}

/// How much of the plan's limits is used, a row each.
fn usage_rows(app: &App) -> Vec<SheetRow> {
    match &app.claude.usage {
        Load::Idle | Load::Loaded(None) => Vec::new(),
        Load::Loading => vec![pair("Plan usage", "Checking…", 3)],
        Load::Failed(why) => vec![pair("Plan usage", &format!("Couldn't read it: {why}"), 2)],
        Load::Loaded(Some(limits)) => {
            let now = epoch_seconds(app.now);
            limits
                .iter()
                .map(|limit| {
                    let mut value = format!("{}% used", limit.percent.round());
                    if let Some(at) = limit.resets_at {
                        value.push_str(" · resets ");
                        value.push_str(&resets_in(at - now));
                    }
                    let tone = match limit.severity {
                        Severity::Normal => 0,
                        Severity::Warning => 4,
                        Severity::Critical => 2,
                    };
                    pair(&limit_name(limit), &value, tone)
                })
                .collect()
        }
    }
}

/// What the server's providers tell of their use, a row for each limit
/// and amount; nothing when none of them tells anything.
///
/// The rail's meter shows one provider's; here they all are.
fn server_usage_rows(app: &App) -> Vec<SheetRow> {
    use harlo_core::meter::Level;

    let readings = app.server_readings();
    if readings.is_empty() {
        return vec![
            heading("Usage"),
            note("No connected account reports a limit yet."),
        ];
    }
    let now = epoch_seconds(app.now);
    let mut rows = vec![heading("Usage")];
    for reading in &readings {
        let title = reading.title();
        for window in &reading.windows {
            let mut value = format!("{}% used", window.percent.round());
            if let Some(at) = window.resets_at.filter(|at| *at > now) {
                value.push_str(" · resets ");
                value.push_str(&resets_in(at - now));
            }
            let tone = match window.level() {
                Level::Calm => 0,
                Level::Warning => 4,
                Level::Critical => 2,
            };
            rows.push(pair(&format!("{title} · {}", window.label), &value, tone));
        }
        if let Some((label, amount)) = &reading.amount {
            rows.push(pair(&format!("{title} · {label}"), amount, 0));
        }
        if reading.reached {
            rows.push(pair(&title, "Refused its last request over a limit", 2));
        } else if let Some(why) = &reading.error {
            rows.push(pair(&title, &format!("Couldn't read it: {why}"), 2));
        } else if reading.windows.is_empty() && reading.amount.is_none() {
            let value = if reading.manage.is_some() {
                "Its limits show on its own page only"
            } else {
                "It tells apps nothing of its limits"
            };
            rows.push(pair(&title, value, 3));
        }
    }
    rows
}

/// What a limit is for, in words.
fn limit_name(limit: &Limit) -> String {
    let model = limit.model.as_deref();
    match (limit.kind.as_str(), model) {
        ("session", _) => "Current session".to_owned(),
        ("weekly_all", _) => "This week, all models".to_owned(),
        (_, Some(model)) if limit.group == "weekly" => format!("This week, {model}"),
        (_, model) => {
            let mut chars = limit.group.chars();
            let group: String = chars.next().map_or_else(
                || "Limit".to_owned(),
                |c| c.to_uppercase().chain(chars).collect(),
            );
            match model {
                Some(model) => format!("{group}, {model}"),
                None => group,
            }
        }
    }
}

/// A plan's name as Claude Code reports it (`max`), for people (`Max plan`).
fn plan_name(plan: &str) -> String {
    let mut chars = plan.chars();
    let first: String = chars
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    format!("{first}{} plan", chars.as_str())
}

/// Whether the server is connected to Claude Code's sign-in.
fn connection_row(app: &App) -> SheetRow {
    let claude = &app.claude;
    match claude.busy {
        Some(ClaudeAction::Connect) => return pair(HARLO_SERVER, "Connecting…", 3),
        Some(ClaudeAction::Disconnect) => return pair(HARLO_SERVER, "Disconnecting…", 3),
        _ => {}
    }
    match &claude.agent {
        Load::Idle | Load::Loading => pair(HARLO_SERVER, "Checking…", 3),
        Load::Failed(why) => acting(pair(HARLO_SERVER, why, 2), ClaudeAction::Check),
        // A server that just started may not have loaded it yet.
        Load::Loaded(None) => acting(
            pair(
                HARLO_SERVER,
                "Claude Agent isn't available on this server",
                2,
            ),
            ClaudeAction::Check,
        ),
        Load::Loaded(Some(agent)) => {
            let stored = agent.connections.iter().any(|c| c.credential.is_some());
            if let Some(why) = agent
                .connections
                .iter()
                .find_map(|c| c.needs_sign_in.as_ref())
            {
                let row = pair(HARLO_SERVER, &format!("Needs sign-in: {why}"), 2);
                if app.location.is_local() {
                    acting(row, ClaudeAction::SignIn)
                } else {
                    row
                }
            } else if stored {
                acting(pair(HARLO_SERVER, "Connected", 1), ClaudeAction::Disconnect)
            } else if agent.connections.is_empty() {
                acting(
                    pair(HARLO_SERVER, "Not connected", 3),
                    ClaudeAction::Connect,
                )
            } else {
                // Connected through an environment variable, which only
                // the server's own set-up can remove.
                pair(HARLO_SERVER, "Connected", 1)
            }
        }
    }
}

/// `row` with a button for `action`.
fn acting(mut row: SheetRow, action: ClaudeAction) -> SheetRow {
    let (label, number) = match action {
        ClaudeAction::Install => ("Install", 0),
        ClaudeAction::SignIn => ("Sign in", 1),
        ClaudeAction::Connect => ("Connect", 2),
        ClaudeAction::Disconnect => ("Disconnect", 3),
        ClaudeAction::Check => ("Check again", 4),
    };
    row.action = label.into();
    row.setting = number;
    row
}

/// The sheet row kind of a shortcut, with its keys as keycaps.
const SHORTCUT: i32 = 11;

/// The shortcuts, by section.
fn shortcuts(under: Option<Under>) -> Vec<SheetRow> {
    // The window's own keys show first; the rest are a page each.
    let shown = |group: &str| match under {
        None => group == "Window",
        Some(Under::KeyboardNavigation) => group == "Without a mouse",
        Some(_) => group != "Window" && group != "Without a mouse",
    };
    let mut rows = Vec::new();
    for (section, keys) in SHORTCUTS.iter().filter(|(group, _)| shown(group)) {
        rows.push(heading(section));
        for (key, what) in *keys {
            rows.push(shortcut(key, what));
        }
    }
    if under.is_none() {
        rows.extend([
            heading("Keyboard navigation"),
            opens_under(
                "Without a mouse",
                "Focus regions, controls and lists",
                Under::KeyboardNavigation,
            ),
            opens_under(
                "Session, editor and terminal",
                "Messaging, approvals, notes and the shell",
                Under::SessionShortcuts,
            ),
        ]);
    }
    rows
}

/// A shortcut's row: what it does, then its keys as keycaps.
///
/// `keys` is written as people say it: "Ctrl+Tab, Ctrl+Page Down" is two
/// ways, each of keys held together. One with no key, such as "Double
/// click", shows as words.
fn shortcut(keys: &str, what: &str) -> SheetRow {
    let keys = &*crate::keys::written(keys);
    let mut row = SheetRow {
        kind: SHORTCUT,
        name: keys.into(),
        value: what.into(),
        ..SheetRow::default()
    };
    if keys.contains("click") {
        row.hint = keys.into();
        return row;
    }
    let mut caps: Vec<SharedString> = Vec::new();
    for (at, way) in keys.split(", ").enumerate() {
        if at > 0 {
            caps.push("|".into());
        }
        if cfg!(target_os = "macos") {
            // A Mac writes the keys held together as one: "⇧⌘D".
            caps.push(way.into());
        } else {
            caps.extend(key_names(way).map(SharedString::from));
        }
    }
    row.options = ModelRc::new(VecModel::from(caps));
    row
}

/// The keys held together in `way`, such as "Ctrl", "Shift" and "Tab" for
/// "Ctrl+Shift+Tab"; a lone "+" is a key of its own.
fn key_names(way: &str) -> impl Iterator<Item = &str> {
    let (head, plus) = match way.strip_suffix("++") {
        Some(head) => (head, true),
        None => (way, false),
    };
    head.split('+')
        .filter(|key| !key.is_empty())
        .chain(plus.then_some("+"))
}

/// The server Harlo follows, and how the connection stands.
fn server_rows(app: &App) -> Vec<SheetRow> {
    let address = match &app.location {
        Location::Ssh { target, .. } => format!("ssh {target}"),
        other => other.label(),
    };
    let mut rows = vec![
        heading("Current connection"),
        pair("Server", &address, 0),
        status_row(app),
    ];
    // What installing does stands in for what the server is, while there
    // is none.
    if !install_rows(app, &mut rows) {
        rows.push(note(match app.location {
            Location::Server { .. } => {
                "Harlo follows this server. It keeps running when Harlo closes."
            }
            Location::Local | Location::Ssh { .. } => {
                "Harlo's own server. It keeps running when Harlo closes."
            }
        }));
    }
    computer_rows(app, &mut rows);
    rows
}

/// Updating Harlo's server on the computer followed, which isn't this
/// computer's; whether there is one to update.
fn server_update_rows(app: &App, target: &str, rows: &mut Vec<SheetRow>) -> bool {
    let Some(outdated) = &app.sheets.server_there else {
        return false;
    };
    let there = harlo_core::ssh::destination(target);
    let value = if outdated.there == outdated.here {
        format!("Another build of {}", outdated.there)
    } else {
        format!("{} there, {} here", outdated.there, outdated.here)
    };
    let mut row = pair(HARLO_SERVER, &value, 3);
    row.action = "Update Harlo's server there".into();
    row.setting = crate::window::UPDATE_SERVER_THERE;
    row.risky = true;
    rows.push(row);
    let failed = app
        .server_install
        .as_ref()
        .filter(|install| install.target == target && install.update)
        .and_then(|install| install.failed.as_deref());
    if let Some(why) = failed {
        rows.push(SheetRow {
            tone: 2,
            ..note(why)
        });
    }
    rows.push(note(&format!(
        "Updating copies this computer's harlo-server to {there} and restarts the server there. \
         Sessions working there stop where they are, and everything that follows that computer \
         reconnects."
    )));
    true
}

/// Installing Harlo's server on the computer followed, which has none, or
/// updating the one it has; whether there was anything to say of it.
fn install_rows(app: &App, rows: &mut Vec<SheetRow>) -> bool {
    let Location::Ssh { target } = &app.location else {
        return false;
    };
    let there = harlo_core::ssh::destination(target);
    let install = app
        .server_install
        .as_ref()
        .filter(|install| install.target == *target);
    if let Some(install) = install.filter(|install| install.going()) {
        // All of it there, an update goes on to restart the server.
        if install.update && install.sent >= 100 {
            rows.push(pair(HARLO_SERVER, &format!("Restarting on {there}…"), 3));
            return true;
        }
        let mut row = pair(
            HARLO_SERVER,
            &format!("Copying to {there}… {}%", install.sent),
            3,
        );
        row.action = "Stop".into();
        row.setting = crate::window::STOP_SERVER_INSTALL;
        rows.push(row);
        rows.push(note(if install.update {
            "The server there keeps running until the new one has arrived whole. Stopping \
             leaves it as it is."
        } else {
            "This computer's server is copied over SSH. Stopping leaves nothing there."
        }));
        return true;
    }
    if !matches!(app.status, Status::Lost { absent: true, .. }) {
        return server_update_rows(app, target, rows);
    }
    let mut row = pair(HARLO_SERVER, "Not installed", 3);
    row.action = "Install Harlo's server there".into();
    row.setting = crate::window::INSTALL_SERVER_THERE;
    rows.push(row);
    let failed = install.filter(|install| !install.update);
    if let Some(why) = failed.and_then(|install| install.failed.as_deref()) {
        // A reason can be long: it wraps, where a value would be cut.
        rows.push(SheetRow {
            tone: 2,
            ..note(why)
        });
    }
    rows.push(note(&format!(
        "Installing copies this computer's harlo-server to ~/.local/bin on {there} and starts \
         it there, where it keeps running when Harlo closes."
    )));
    true
}

/// The other computers Harlo follows over SSH, and adding one.
fn computer_rows(app: &App, rows: &mut Vec<SheetRow>) {
    rows.push(heading("Other computers"));
    rows.push(note(
        "Over SSH, with your keys and agent. Switch to one at the top of the sidebar.",
    ));
    for (index, target) in app.preferences.computers.iter().enumerate() {
        let location = Location::Ssh {
            target: target.clone(),
        };
        let mut row = if matches!(&app.location, Location::Ssh { target: t, .. } if t == target) {
            pair(&location.label(), "Following", 1)
        } else {
            pair(&location.label(), &format!("ssh {target}"), 3)
        };
        row.action = "Remove".into();
        row.setting = crate::window::REMOVE_COMPUTER;
        row.choice = int(index);
        rows.push(row);
    }
    // The SSH config's hosts not added yet, one click from following.
    let offered: Vec<(usize, &String)> = app
        .sheets
        .ssh_hosts
        .iter()
        .enumerate()
        .filter(|(_, host)| !app.preferences.computers.contains(host))
        .collect();
    if !offered.is_empty() {
        rows.push(note("From ~/.ssh/config:"));
    }
    for (index, host) in offered {
        rows.push(SheetRow {
            kind: LINK,
            name: host.as_str().into(),
            glyph: glyph(Icon::Server),
            action: "Follow".into(),
            setting: crate::window::FOLLOW_SSH_HOST,
            choice: int(index),
            ..SheetRow::default()
        });
    }
    let mut add = field(
        Field::Computer,
        "Computer",
        "",
        "me@host, or a name from ~/.ssh/config",
    );
    add.action = "Add and follow".into();
    rows.push(add);
    if let Some(why) = &app.sheets.computer_error {
        rows.push(pair("Not added", why, 2));
    }
}

/// How the connection to the server stands.
fn status_row(app: &App) -> SheetRow {
    let (status, tone) = match &app.status {
        Status::Connected { server, version } => (format!("Connected · {server} {version}"), 1),
        Status::Connecting { .. } => ("Connecting…".to_owned(), 3),
        // What to do about it is the next row.
        Status::Lost { absent: true, .. } => (
            format!("Harlo's server isn't installed on {}", app.location.label()),
            2,
        ),
        Status::Lost { reason, .. } => (reason.clone(), 2),
    };
    pair("Status", &status, tone)
}

/// A step of the setup guide.
fn step_rows(app: &App, step: Step) -> Vec<SheetRow> {
    // The server runs the agents: a step can do little without it, so
    // each says when it isn't there.
    let mut rows = Vec::new();
    if !matches!(app.status, Status::Connected { .. }) {
        rows.push(status_row(app));
    }
    rows.extend(match step {
        Step::Providers => {
            let mut rows = section_rows(app, Section::Providers, None);
            // The guide connects; limits are Settings' to show.
            if let Some(at) = rows.iter().position(|r| r.kind == 0 && r.name == "Usage") {
                rows.truncate(at);
            }
            let loading = setup_note(app, Section::Providers);
            if !loading.is_empty() {
                rows.push(note(&loading));
            }
            rows
        }
        Step::Git => {
            let mut rows = git_rows(app);
            rows.extend(hosting_rows(app));
            rows
        }
        Step::Theme => vec![
            choice(
                app,
                SettingChoice::Appearance,
                "Mode",
                "System follows the desktop.",
            ),
            themes_row(app.mode()),
        ],
    });
    rows
}

/// Settings → Git: git and the name on commits, undo's snapshots, and
/// the model that writes commit messages.
fn git_settings_rows(app: &App, under: Option<Under>) -> Vec<SheetRow> {
    if under == Some(Under::GitHosting) {
        // The page's title says what the heading would.
        let mut rows = hosting_rows(app);
        rows.retain(|row| !(row.kind == 0 && row.name == "Git hosting"));
        return rows;
    }
    let mut rows = git_rows(app);
    // Which Git it is goes last, with where it pushes.
    let version = (rows.len() > 2 && rows[0].name == "Git").then(|| {
        let mut version = rows.remove(0);
        version.name = "Git version".into();
        version
    });
    rows.push(heading("Working with changes"));
    let shared = app.global_config().is_some();
    match &app.sheets.git_settings.snapshots {
        _ if !shared => rows.push(note("Set in harlo.json on the server's computer.")),
        Load::Loaded(on) => rows.push(switch(
            Setting::Snapshots,
            "Keep snapshots",
            "Undoing a turn can also restore files. Shared on this server.",
            *on,
        )),
        Load::Failed(why) => rows.push(pair("Snapshots", why, 2)),
        Load::Idle | Load::Loading => rows.push(pair("Snapshots", "Checking…", 3)),
    }
    if let Some(why) = &app.sheets.git_settings.error {
        rows.push(pair("Not changed", why, 2));
    }

    let chosen = app.commit_model_choice();
    let mut model = pair(
        "Commit message model",
        &chosen.as_ref().map_or_else(
            || "The server's default".to_owned(),
            |m| {
                format!(
                    "{} · {}",
                    m.name,
                    crate::model::provider_name(&m.provider_id)
                )
            },
        ),
        0,
    );
    model.action = "Change".into();
    model.setting = crate::window::CHOOSE_COMMIT_MODEL;
    rows.push(model);
    if chosen.is_some() {
        let mut reset = pair("", &format!("Let {HARLO_SERVER} choose again"), 3);
        reset.action = "Use the default".into();
        reset.setting = crate::window::DEFAULT_COMMIT_MODEL;
        rows.push(reset);
    }
    rows.push(note(
        "Writes them from the diffs, with the ✦ button in Changes. A small, fast model is enough.",
    ));
    if app.hosting.is_some() || version.is_some() {
        rows.push(heading("Git hosting"));
    }
    if app.hosting.is_some() {
        rows.push(opens_under(
            "Accounts",
            "GitHub, GitLab and Forgejo",
            Under::GitHosting,
        ));
    }
    rows.extend(version);
    rows
}

/// Signing git in to GitHub, GitLab and Forgejo, where Harlo has the tools
/// to.
fn hosting_rows(app: &App) -> Vec<SheetRow> {
    if app.hosting.is_none() {
        return Vec::new();
    }
    let mut rows = vec![
        heading("Git hosting"),
        note("For pushing over HTTPS. Harlo never keeps the token."),
    ];
    rows.extend(service_rows(app, Service::GitHub));
    rows.extend(service_rows(app, Service::GitLab));
    rows.push(field(
        Field::GitLabHost,
        "Server",
        &app.preferences.gitlab_host,
        "gitlab.com",
    ));

    let state = &app.sheets.hosting;
    rows.push(match app.forgejo_account() {
        Some(account) => {
            let mut row = pair("Forgejo", &format!("Signed in as {account}"), 1);
            row.action = "Sign out".into();
            row.setting = crate::window::SIGN_OUT;
            row.choice = service_index(Service::Forgejo);
            row
        }
        None if state.checking_token => pair("Forgejo", "Checking the token…", 3),
        None => pair("Forgejo", "Not signed in", 3),
    });
    rows.extend(outcome_row(app, Service::Forgejo));
    rows.push(field(
        Field::ForgejoHost,
        "Server",
        &app.preferences.forgejo_host,
        "codeberg.org",
    ));
    if app.forgejo_account().is_none() {
        let mut token = field(
            Field::ForgejoToken,
            "Token",
            "",
            "An access token from the server's settings",
        );
        token.action = "Sign in".into();
        token.on = true;
        rows.push(token);
    }
    rows
}

/// GitHub's or GitLab's row: who is signed in, or the sign-in going on.
fn service_rows(app: &App, service: Service) -> Vec<SheetRow> {
    let state = &app.sheets.hosting;
    let label = service.label();
    let index = service_index(service);
    if let Some(going) = state.signing_in.as_ref().filter(|g| g.service == service) {
        let mut rows = Vec::new();
        let mut waiting = match &going.code {
            Some((code, url)) => {
                let page = url.trim_start_matches("https://");
                let mut row = pair(label, &format!("Enter {code} at {page}"), 0);
                row.action = "Copy and open".into();
                row.setting = crate::window::OPEN_SIGN_IN_PAGE;
                row.copy = code.as_str().into();
                rows.push(row);
                pair("", "Waiting for you to finish on the site…", 3)
            }
            None => pair(label, "Starting…", 3),
        };
        waiting.action = "Cancel".into();
        waiting.setting = crate::window::CANCEL_SIGN_IN;
        rows.push(waiting);
        return rows;
    }
    let mut row = match state.accounts.get(&service) {
        Some(Load::Loaded(Account::SignedIn(name))) => {
            let mut row = pair(label, &format!("Signed in as {name}"), 1);
            row.action = "Sign out".into();
            row.setting = crate::window::SIGN_OUT;
            row
        }
        Some(Load::Loaded(Account::SignedOut)) => {
            let mut row = pair(label, "Not signed in", 3);
            if state.signing_in.is_none() {
                row.action = "Sign in".into();
                row.setting = crate::window::SIGN_IN;
            }
            row
        }
        Some(Load::Loaded(Account::Missing)) => pair(
            label,
            match service {
                Service::GitHub => "Needs gh, the GitHub CLI",
                Service::GitLab | Service::Forgejo => "Needs glab, GitLab's CLI",
            },
            2,
        ),
        Some(Load::Loaded(Account::NoAnswer)) => {
            let tool = service.cli().unwrap_or_default();
            pair(label, &format!("{tool} didn't say who is signed in"), 4)
        }
        Some(Load::Failed(why)) => pair(label, why, 2),
        Some(Load::Idle | Load::Loading) | None => pair(label, "Checking…", 3),
    };
    row.choice = index;
    let mut rows = vec![row];
    rows.extend(outcome_row(app, service));
    rows
}

/// What the last sign-in or sign-out with `service` did, if it was that one.
fn outcome_row(app: &App, service: Service) -> Option<SheetRow> {
    match &app.sheets.hosting.outcome {
        Some((done, Ok(said))) if *done == service => Some(pair("", said, 1)),
        Some((done, Err(why))) if *done == service => Some(pair("", why, 2)),
        _ => None,
    }
}

/// A hosting service's number, as Settings buttons carry it.
fn service_index(service: Service) -> i32 {
    int(Service::ALL
        .iter()
        .position(|s| *s == service)
        .unwrap_or_default())
}

/// Git's version, and fields for the name and email on commits.
fn git_rows(app: &App) -> Vec<SheetRow> {
    let setup = match &app.sheets.git {
        Load::Loaded(setup) => setup,
        Load::Idle | Load::Loading => return vec![pair("Git", "Checking…", 3)],
        Load::Failed(why) => return vec![pair("Git", why, 2)],
    };
    let Some(version) = &setup.version else {
        return vec![
            pair("Git", "Not found", 2),
            note(
                "Install git with your system's package manager, then open this guide again \
                 from Settings → General.",
            ),
        ];
    };
    let mut rows = vec![
        code_pair("Git", version, 1),
        heading("Commit identity"),
        note("Saved in your global Git config."),
        field(
            Field::Identity(Identity::Name),
            "Name",
            &setup.name,
            "Your name",
        ),
        field(
            Field::Identity(Identity::Email),
            "Email",
            &setup.email,
            "you@example.com",
        ),
    ];
    if let Some(why) = &app.sheets.git_error {
        rows.push(pair("Not saved", why, 2));
    }
    rows
}

/// A text field named `name` holding `value`, with `hint` while empty,
/// saved when Enter is pressed or the field is left.
fn field(field: Field, name: &str, value: &str, hint: &str) -> SheetRow {
    SheetRow {
        kind: FIELD,
        name: name.into(),
        value: value.into(),
        hint: hint.into(),
        saves: true,
        setting: int(Field::ALL
            .iter()
            .position(|f| *f == field)
            .unwrap_or_default()),
        ..SheetRow::default()
    }
}

/// A text field that takes what's typed as it's typed.
fn live_field(which: Field, name: &str, value: &str, hint: &str) -> SheetRow {
    let mut row = field(which, name, value, hint);
    row.saves = false;
    row
}

/// The kind of row with colour swatches, one per option of its choice.
const SWATCHES: i32 = 8;

/// The kind of row that shows a project's mark, name and folder, and opens
/// its settings.
const PROJECT: i32 = 9;

/// Settings → Projects: the list of projects, or the one shown.
fn project_rows(app: &App, marks: &Marks) -> Vec<SheetRow> {
    let page = &app.sheets.projects;
    let shown = page
        .shown
        .as_deref()
        .and_then(|folder| app.projects.iter().find(|p| p.directory == folder));
    let Some(project) = shown else {
        return project_list(app, marks);
    };
    let server = app.server_project(&project.directory);
    // The way back is in the line that says where the page is.
    let directory = home_relative(app, &project.directory);
    let mut rows = vec![pair(&project.name, &directory, 3)];
    if let Some(why) = &page.error {
        rows.push(pair("Not changed", why, 2));
    }

    // The name, colour and icon live on the server, so every app shows them.
    rows.push(heading("Shared on this server"));
    if server.is_none() {
        rows.push(note(
            "Harlo's server learns about the project with its first session; these wait \
             until then.",
        ));
    } else {
        let name = server.and_then(|p| p.name.clone()).unwrap_or_default();
        rows.push(field(
            Field::ProjectName,
            "Name",
            &name,
            harlo_core::sessions::folder_name(&project.directory),
        ));
        rows.push(swatches(app));
        let mut icon = pair(
            "Icon",
            if project.icon.is_some() {
                "An image you chose"
            } else {
                "The folder, in the project's colour"
            },
            3,
        );
        icon.action = "Choose…".into();
        icon.setting = crate::window::CHOOSE_ICON;
        rows.push(icon);
        if project.icon.is_some() {
            let mut clear = pair("", "Show the folder again", 3);
            clear.action = "Remove image".into();
            clear.setting = crate::window::CLEAR_ICON;
            rows.push(clear);
        }
        rows.extend(memory::project_rows(app));
    }

    rows.push(heading("New sessions"));
    let chosen = app.shown_project_model();
    let mut model = pair(
        "Model",
        &chosen.as_ref().map_or_else(
            || "The server's default".to_owned(),
            |m| {
                format!(
                    "{} · {}",
                    m.name,
                    crate::model::provider_name(&m.provider_id)
                )
            },
        ),
        0,
    );
    model.action = "Change".into();
    model.setting = crate::window::CHOOSE_PROJECT_MODEL;
    rows.push(model);
    if chosen.is_some() {
        let mut reset = pair("", &format!("Let {HARLO_SERVER} choose again"), 3);
        reset.action = "Use the default".into();
        reset.setting = crate::window::DEFAULT_PROJECT_MODEL;
        rows.push(reset);
    }
    rows.push(note(
        "Kept by Harlo. A model picked in the composer still wins.",
    ));

    if server.is_some_and(|p| p.git) {
        rows.extend(worktree_rows(app, project));
    }

    rows.extend([
        heading("Remove from Harlo"),
        choice(
            app,
            SettingChoice::ProjectSessions,
            "Its sessions",
            "Archived sessions leave the lists but stay on the server.",
        ),
    ]);
    let mut remove = pair(
        "Remove from the sidebar",
        "The folder and its files stay. + Project brings it back.",
        3,
    );
    remove.action = "Remove".into();
    remove.setting = crate::window::HIDE_PROJECT;
    rows.push(remove);
    rows
}

/// The shown project's worktrees, the button to make one, and the command
/// a new one runs.
fn worktree_rows(app: &App, project: &harlo_core::sessions::Project) -> Vec<SheetRow> {
    let page = &app.sheets.projects;
    let mut rows = vec![
        heading("Worktrees"),
        note("Checkouts on their own branches, so agents can work side by side."),
    ];
    for (index, worktree) in project.worktrees.iter().enumerate() {
        let mut row = pair(&worktree.name, &home_relative(app, &worktree.directory), 3);
        row.action = "Remove".into();
        row.setting = crate::window::REMOVE_WORKTREE;
        row.risky = true;
        row.choice = int(index);
        rows.push(row);
        if page.needs_force.as_deref() == Some(worktree.directory.as_str()) {
            let mut force = pair("", "It has changes; removing it throws them away.", 4);
            force.action = "Remove anyway".into();
            force.setting = crate::window::FORCE_REMOVE_WORKTREE;
            force.choice = int(index);
            rows.push(force);
        }
    }
    let mut make = field(
        Field::NewWorktree,
        "New",
        "",
        "Its name, or empty for one the server picks",
    );
    make.action = "Make".into();
    rows.push(make);
    if page.making {
        rows.push(pair("", "Making the worktree…", 3));
    }
    let start = app
        .server_project(&project.directory)
        .and_then(|p| p.start.clone())
        .unwrap_or_default();
    rows.extend([
        field(
            Field::StartCommand,
            "Setup",
            &start,
            "A command each new worktree runs, such as npm install",
        ),
        note("Runs in each new worktree."),
    ]);
    rows
}

/// Every project, to choose one.
fn project_list(app: &App, marks: &Marks) -> Vec<SheetRow> {
    let hidden = app.hidden_projects().len();
    let removed = note(&format!(
        "{hidden} removed from the sidebar; + Project with its folder brings one back."
    ));
    if app.projects.iter().all(|p| p.other) {
        let mut rows = vec![note(
            "No projects yet. Add a folder with + Project in the sidebar.",
        )];
        if hidden > 0 {
            rows.push(removed);
        }
        return rows;
    }
    let mut rows = vec![
        note("Choose a project to manage its settings and worktrees."),
        heading("Your projects"),
    ];
    // The group of sessions without a project isn't one; indexes stay
    // those of the sidebar's list.
    for (index, project) in app.projects.iter().enumerate().filter(|(_, p)| !p.other) {
        rows.push(SheetRow {
            kind: PROJECT,
            name: project.name.as_str().into(),
            value: home_relative(app, &project.directory).into(),
            color: project
                .color
                .as_deref()
                .and_then(project_color)
                .unwrap_or_default(),
            on: project.color.is_some(),
            picture: marks.image(project.icon.as_deref()),
            setting: crate::window::PICK_PROJECT,
            choice: int(index),
            ..SheetRow::default()
        });
    }
    if hidden > 0 {
        rows.push(removed);
    }
    rows
}

/// The shown project's colour as swatches: none, then the server's colours.
fn swatches(app: &App) -> SheetRow {
    let mut row = choice(app, SettingChoice::ProjectColor, "Colour", "");
    row.kind = SWATCHES;
    let colors: Vec<slint::Color> = std::iter::once(slint::Color::default())
        .chain(
            harlo_core::server::PROJECT_COLORS
                .iter()
                .filter_map(|name| project_color(name)),
        )
        .collect();
    row.colors = ModelRc::new(VecModel::from(colors));
    row
}

/// `folder` with the home folder of the server's computer as `~`.
fn home_relative(app: &App, folder: &str) -> String {
    match folder.strip_prefix(app.home()) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => folder.to_owned(),
    }
}

/// Settings → Notifications: delivery, events, quiet hours and templates.
fn notification_rows(app: &App, under: Option<Under>) -> Vec<SheetRow> {
    let notices = &app.preferences.notifications;
    match under {
        Some(Under::Event(kind)) => return event_rows(app, kind),
        Some(Under::QuietHours) => return quiet_rows(app),
        _ => {}
    }
    let mut rows = vec![
        heading("Desktop"),
        switch(
            Setting::Notify,
            "Desktop notifications",
            "When a run ends or an agent needs you.",
            notices.enabled,
        ),
    ];
    // Off, only the desktop's notifications stop: sounds still play.
    if notices.enabled {
        let mut test = pair("Test notification", "", 3);
        test.action = "Try it".into();
        test.setting = crate::window::TEST_NOTICE;
        rows.extend([
            switch(
                Setting::NotifyFocused,
                "While Harlo is focused",
                "Skip the session you are currently viewing.",
                notices.while_focused,
            ),
            test,
        ]);
    }
    rows.push(heading("Events"));
    for kind in Kind::ALL {
        let sound = sound_name(notices.sounds.of(kind).unwrap_or_default());
        let shows = if !notices.enabled {
            "Sound only"
        } else if notices.template(kind).on {
            "On"
        } else {
            "Off"
        };
        rows.push(opens_under(
            event_name(kind).0,
            &format!("{shows} · {sound}"),
            Under::Event(kind),
        ));
    }
    if notices.enabled {
        rows.push(switch(
            Setting::NotifyLimits,
            "Plan limits",
            "A Claude plan limit is reached, or a nearly used limit resets.",
            notices.limits,
        ));
    }
    let quiet = if notices.quiet.on {
        format!(
            "{} to {}",
            clock(notices.quiet.from),
            clock(notices.quiet.to)
        )
    } else {
        "Off".to_owned()
    };
    rows.extend([
        heading("Delivery"),
        opens_under("Quiet hours", &quiet, Under::QuietHours),
    ]);
    rows
}

/// One event's page: whether it notifies, its sound, and its words.
fn event_rows(app: &App, kind: Kind) -> Vec<SheetRow> {
    let notices = &app.preferences.notifications;
    let (event, what) = event_name(kind);
    let mut rows = vec![heading("Delivery")];
    if notices.enabled {
        let mut shows = switch(
            Setting::NotifyOn(kind),
            "Desktop notification",
            what,
            notices.template(kind).on,
        );
        shows.label = event.into();
        rows.push(shows);
    }
    let mut sound = pair(
        "Sound",
        &sound_name(notices.sounds.of(kind).unwrap_or_default()),
        0,
    );
    sound.action = "Change".into();
    sound.setting = crate::window::CHOOSE_SOUND;
    sound.choice = Kind::ALL.iter().position(|k| *k == kind).map_or(0, int);
    rows.push(sound);
    if !notices.enabled {
        return rows;
    }
    let template = notices.template(kind);
    let (title, message) = kind.defaults();
    let mut title_row = field(Field::Title(kind), "Title", &template.title, title);
    title_row.label = format!("{event} title").into();
    let mut message_row = field(Field::Message(kind), "Message", &template.message, message);
    message_row.label = format!("{event} message").into();
    rows.extend([
        heading("Message template"),
        title_row,
        message_row,
        note("Leave a field empty to use its default."),
    ]);
    // The names stay folded: most people never write a template.
    let shown = app.sheets.template_words;
    let mut words = pair("Names in braces", "Filled in when it's sent", 3);
    words.action = if shown { "Hide" } else { "Show" }.into();
    words.setting = crate::window::TEMPLATE_WORDS;
    rows.push(words);
    if shown {
        let variables: Vec<String> = VARIABLES.iter().map(|v| format!("{{{v}}}")).collect();
        rows.push(note(&variables.join(" ")));
    }
    rows
}

/// The quiet hours' page: the switch, and with it on, the times.
fn quiet_rows(app: &App) -> Vec<SheetRow> {
    let notices = &app.preferences.notifications;
    let mut rows = vec![
        heading("Schedule"),
        switch(
            Setting::Quiet,
            "Quiet hours",
            "Pause desktop notifications and sounds.",
            notices.quiet.on,
        ),
    ];
    if notices.quiet.on {
        rows.extend([
            field(
                Field::QuietFrom,
                "From",
                &clock(notices.quiet.from),
                "22:00",
            ),
            field(Field::QuietTo, "To", &clock(notices.quiet.to), "08:00"),
        ]);
        if let Some(why) = &app.sheets.notice_error {
            rows.push(pair("Not changed", why, 2));
        }
        rows.push(switch(
            Setting::QuietQuestions,
            "Let questions through",
            "Questions and approval requests can still notify.",
            notices.quiet.questions,
        ));
    }
    rows
}

/// Settings → Models: a search, then each provider's models with a switch
/// that shows or hides it in the model menus.
fn menu_model_rows(app: &App) -> Vec<SheetRow> {
    let mut rows = vec![
        note("Choose which models appear in your model menus. Current ones show until you choose."),
        live_field(
            Field::ModelFilter,
            "Search models",
            &app.sheets.model_list.filter,
            "Search models",
        ),
    ];
    if app.models.is_empty() {
        rows.push(note("The server's models show here once it lists them."));
        return rows;
    }
    let names: std::collections::HashMap<&str, &str> = match &app.sheets.setup {
        Load::Loaded(setup) => setup
            .providers
            .iter()
            .flatten()
            .map(|p| (p.id.as_str(), p.name.as_str()))
            .collect(),
        _ => std::collections::HashMap::new(),
    };
    // The current models the menus offer, and any switched here since the
    // page opened. Older ones and those switched off show on asking, or
    // when searched for.
    let searching = !app.sheets.model_list.filter.trim().is_empty();
    let retired = app.retired_models();
    let key = |model: &crate::model::ModelChoice| {
        harlo_core::model_menu::key(&model.provider_id, &model.id)
    };
    let touched =
        |model: &crate::model::ModelChoice| app.sheets.model_list.touched.contains(&key(model));
    let off = |model: &crate::model::ModelChoice| !app.model_shown(&model.provider_id, &model.id);
    let listed = |model: &crate::model::ModelChoice| {
        touched(model) || !(off(model) || retired.contains(&key(model)))
    };
    let folded = || app.models.iter().filter(|m| !listed(m));
    let older = folded().filter(|m| retired.contains(&key(m))).count();
    let unoffered = folded().count() - older;
    if older + unoffered > 0 && !searching {
        let all = app.sheets.model_list.all;
        let count = |n: usize| format!("{n} {}", if n == 1 { "model" } else { "models" });
        let mut fold = if all {
            pair(&format!("Listing all {}", count(app.models.len())), "", 3)
        } else {
            let mut rest = Vec::new();
            if older > 0 {
                rest.push(format!("{older} older"));
            }
            if unoffered > 0 {
                rest.push(format!("{unoffered} not in the menus"));
            }
            pair(
                &format!("Listing {}", count(app.models.len() - older - unoffered)),
                &format!("Not listed: {}", rest.join(", ")),
                3,
            )
        };
        fold.action = if all { "Show fewer" } else { "Show all" }.into();
        fold.setting = crate::window::ALL_MODELS;
        rows.push(fold);
    }
    let every = app.sheets.model_list.all || searching;
    let mut provider = None;
    for (index, model) in app.models.iter().enumerate() {
        let name = names
            .get(model.provider_id.as_str())
            .copied()
            .unwrap_or(&model.provider_id);
        if !crate::model::matches(
            &format!("{} {} {name}", model.name, model.id),
            &app.sheets.model_list.filter,
        ) {
            continue;
        }
        if !every && !listed(model) {
            continue;
        }
        if provider != Some(model.provider_id.as_str()) {
            provider = Some(model.provider_id.as_str());
            rows.push(heading(name));
        }
        rows.push(SheetRow {
            kind: 3,
            name: model.name.as_str().into(),
            on: app.model_shown(&model.provider_id, &model.id),
            setting: crate::window::MODEL_SWITCHES + int(index),
            ..SheetRow::default()
        });
    }
    if provider.is_none() {
        rows.push(note("No model matches."));
    }
    rows
}

/// An event's name in Settings, and when it happens.
fn event_name(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Finished => ("Run finished", "An agent finished what you asked."),
        Kind::Approval => ("Approvals", "An agent wants an action approved."),
        Kind::Asks => ("Questions", "An agent asks you something."),
        Kind::Failed => ("Run failed", "A run stopped with an error."),
    }
}

/// Harlo's version and the server's.
fn about_rows(app: &App) -> Vec<SheetRow> {
    let version = match &app.status {
        Status::Connected { server, version } => {
            format!("Version {VERSION} · {server} {version}")
        }
        _ => format!("Version {VERSION}"),
    };
    let repository = env!("CARGO_PKG_REPOSITORY").trim_start_matches("https://");
    let mut rows = vec![
        SheetRow {
            kind: ABOUT,
            name: "Harlo".into(),
            value: version.into(),
            hint: "Your coding agents, in a truly native app.".into(),
            ..SheetRow::default()
        },
        link(Icon::Code, "Source code", repository, "Open", 0),
        link(
            Icon::History,
            "What's new",
            "What changed in each release.",
            "Releases",
            1,
        ),
        link(
            Icon::Bug,
            "Report a problem",
            "Open an issue on GitHub.",
            "New issue",
            2,
        ),
        link(
            Icon::Scale,
            "Licence",
            "Harlo is free and open source, under the MIT licence.",
            "",
            0,
        ),
    ];
    let mut themes = link(
        Icon::Palette,
        "Colour themes",
        "Written for Harlo on palettes you know, each crediting its project.",
        if app.sheets.theme_licence {
            "Hide licence"
        } else {
            "Licence"
        },
        0,
    );
    themes.setting = crate::window::THEME_LICENCE;
    rows.push(themes);
    if app.sheets.theme_licence {
        rows.extend(licence_notes(harlo_core::theme::semantic::CREDITS));
    }
    let mut sounds = link(
        Icon::Volume2,
        "Sounds",
        "Event sounds.",
        if app.sheets.sound_licence {
            "Hide licence"
        } else {
            "Licence"
        },
        0,
    );
    sounds.setting = crate::window::SOUND_LICENCE;
    rows.push(sounds);
    if app.sheets.sound_licence {
        rows.extend(licence_notes(crate::sounds::LICENSE));
    }
    rows
}

/// A licence's paragraphs as notes, each on one line.
fn licence_notes(licence: &str) -> impl Iterator<Item = SheetRow> + '_ {
    licence
        .split("\n\n")
        .map(|paragraph| paragraph.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|paragraph| !paragraph.is_empty())
        .map(|paragraph| note(&paragraph))
}

/// A row of About: an icon, a name, a line under it, and a button that
/// opens [`crate::window::ABOUT_LINKS`]'s page numbered `page`, when
/// `action` names one.
fn link(icon: Icon, name: &str, what: &str, action: &str, page: i32) -> SheetRow {
    SheetRow {
        kind: LINK,
        name: name.into(),
        value: what.into(),
        glyph: glyph(icon),
        action: action.into(),
        setting: crate::window::OPEN_ABOUT_LINK,
        choice: page,
        ..SheetRow::default()
    }
}

/// The kind of row that heads About: Harlo's mark, name and version.
const ABOUT: i32 = 12;

/// The kind of row with an icon, a name, a line under it and a button.
pub(super) const LINK: i32 = 13;

/// The server's web search and MCP servers, for Tools.
fn tool_rows(app: &App, setup: &SetUp) -> Vec<SheetRow> {
    let mut rows = Vec::new();
    search_rows(app, setup, &mut rows);
    rows
}

/// The skills agents can load in the current folder, and how to add more.
fn skill_rows(app: &App, rows: &mut Vec<SheetRow>) {
    rows.push(note(
        "Harlo loads a skill's instructions from its SKILL.md when a task calls for them.",
    ));
    rows.push(heading("Installed skills"));
    match app.catalog() {
        None => rows.push(note("Loading…")),
        Some(catalog) if catalog.skills.is_empty() => rows.push(note("No skills installed.")),
        Some(catalog) => rows.extend(catalog.skills.iter().map(|skill| {
            SheetRow {
                kind: LINK,
                name: skill.name.as_str().into(),
                value: skill
                    .description
                    .as_deref()
                    .map(crate::model::gist)
                    .unwrap_or_default()
                    .into(),
                ..SheetRow::default()
            }
        })),
    }
    let mut add = pair("", "", 3);
    add.action = "How to add skills".into();
    add.setting = crate::window::OPEN_ABOUT_LINK;
    add.choice = crate::window::SKILLS_DOCS;
    rows.push(add);
}

/// The web search services: which one is used, and whether each has its
/// key, with a button to add or change it.
fn search_rows(app: &App, setup: &SetUp, rows: &mut Vec<SheetRow>) {
    let choice = setup.search_choice.as_deref();
    // The server lists each service as an integration, with the keys it has.
    let services = match &app.sheets.providers.list {
        Load::Loaded(list) => Some(list.as_slice()),
        _ => None,
    };
    section(rows, "Web search", &setup.search, |s| {
        let found = services.and_then(|list| list.iter().position(|i| i.id == s.id));
        let (key, tone) = match s.id.as_str() {
            "claude-agent" => ("Claude Code's own search, with no key", 0),
            _ => match (services, found) {
                (Some(list), Some(at)) if !list[at].connections.is_empty() => ("Key set", 0),
                (Some(_), _) => ("No key", 3),
                (None, _) => ("", 3),
            },
        };
        let value = match (choice == Some(s.id.as_str()), key) {
            (true, "") => "In use".to_owned(),
            (true, key) => format!("In use · {key}"),
            (false, key) => key.to_owned(),
        };
        match found.filter(|_| s.id != "claude-agent") {
            Some(at) => SheetRow {
                kind: LINK,
                name: s.name.as_str().into(),
                value: value.into(),
                action: if key == "Key set" {
                    "Change key"
                } else {
                    "Add key"
                }
                .into(),
                setting: crate::window::OPEN_PROVIDER,
                choice: i32::try_from(at).unwrap_or(-1),
                ..SheetRow::default()
            },
            // Laid out as the services with a key are: its name, then how.
            None if s.id == "claude-agent" => SheetRow {
                kind: LINK,
                name: s.name.as_str().into(),
                value: value.into(),
                ..SheetRow::default()
            },
            None => pair(&s.name, &value, tone),
        }
    });
    if matches!(setup.search, Ok(ref list) if !list.is_empty()) {
        rows.push(note(
            "Each one searches without a key, within its free limits; a key lifts them.",
        ));
    }
}

/// A heading and a row per item, or why the items couldn't be listed.
fn section<T>(
    rows: &mut Vec<SheetRow>,
    title: &str,
    items: &Result<Vec<T>, String>,
    row: impl Fn(&T) -> SheetRow,
) {
    rows.push(heading(title));
    match items {
        Ok(items) if items.is_empty() => rows.push(note("None.")),
        Ok(items) => rows.extend(items.iter().map(row)),
        Err(error) => rows.push(note(&format!("Couldn't list them: {error}"))),
    }
}

/// The chart's last day, and the days it shows up to it, the last 30 at
/// most, each with its day number.
fn shown_days(stats: &Stats) -> (i64, Vec<(i64, &Day)>) {
    /// Milliseconds in a day.
    const DAY_MS: u64 = 24 * 60 * 60 * 1000;
    let dated: Vec<(i64, &Day)> = stats
        .activity
        .iter()
        .filter_map(|day| Some((day_number(&day.date)?, day)))
        .collect();
    // The server dates days in its own time zone; the end is the later of
    // the last active day and the range's end in UTC.
    let end_utc = i64::try_from(stats.to / DAY_MS).unwrap_or(0);
    let end = dated
        .iter()
        .map(|(n, _)| *n)
        .max()
        .unwrap_or(end_utc)
        .max(end_utc);
    let shown = dated
        .into_iter()
        .filter(|(n, _)| end - n < i64::try_from(DAYS).unwrap_or(i64::MAX))
        .collect();
    (end, shown)
}

/// The most steps on a day the chart shows, its top.
fn peak(stats: &Stats) -> u64 {
    let (_, shown) = shown_days(stats);
    shown.iter().map(|(_, d)| d.steps).max().unwrap_or(0)
}

/// The steps of the [`DAYS`] days up to the range's end, each placed by
/// its date, as shares of the busiest.
fn days(stats: &Stats) -> Vec<DayBar> {
    let (end, shown) = shown_days(stats);
    let most = shown.iter().map(|(_, d)| d.steps).max().unwrap_or(0).max(1);
    shown
        .iter()
        .map(|(n, day)| DayBar {
            label: format!("{}: {}", day.date, steps(day.steps)).into(),
            slot: i32::try_from(i64::try_from(DAYS).unwrap_or(0) - 1 - (end - n)).unwrap_or(0),
            #[expect(
                clippy::cast_precision_loss,
                reason = "step counts are far below where f32 loses whole numbers that matter here"
            )]
            share: day.steps as f32 / most as f32,
        })
        .collect()
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` date, in the proleptic Gregorian
/// calendar.
fn day_number(date: &str) -> Option<i64> {
    /// Days from 0000-03-01 to 1970-01-01.
    const EPOCH: i64 = 719_468;
    let mut parts = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Counts years from March, so the leap day ends a year.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    Some(era * 146_097 + of_era_days - EPOCH)
}

/// A count of model steps, as words.
fn steps(n: u64) -> String {
    if n == 1 {
        "1 step".to_owned()
    } else {
        format!("{n} steps")
    }
}

/// Tokens read and written, briefly.
fn tokens_summary(tokens: Tokens) -> String {
    format!(
        "{} in, {} out",
        tokens_text(tokens.input + tokens.cache_read + tokens.cache_write),
        tokens_text(tokens.output)
    )
}

/// Gathers each heading's rows into a card: a heading and the note just
/// under it stay outside, as do lone buttons, theme cards and pictures.
fn carded(mut rows: Vec<SheetRow>) -> Vec<SheetRow> {
    /// Places in a card, as `SheetRow::place` numbers them.
    const ALONE: i32 = 1;
    const TOP: i32 = 2;
    const MIDDLE: i32 = 3;
    const BOTTOM: i32 = 4;
    let mut under_heading = true;
    let inside: Vec<bool> = rows
        .iter()
        .map(|row| match row.kind {
            // A heading, theme cards or a picture: a note may follow.
            0 | THEMES | 10 | ABOUT => {
                under_heading = true;
                false
            }
            // The note under a heading, or a lone button such as "Add a
            // provider", which sits under the card.
            2 if under_heading => {
                under_heading = false;
                false
            }
            1 if row.name.is_empty() && row.value.is_empty() && !row.action.is_empty() => {
                under_heading = false;
                false
            }
            _ => {
                under_heading = false;
                true
            }
        })
        .collect();
    for (at, row) in rows.iter_mut().enumerate() {
        if !inside[at] {
            row.place = 0;
            continue;
        }
        let before = at > 0 && inside[at - 1];
        let after = inside.get(at + 1).copied().unwrap_or(false);
        row.place = match (before, after) {
            (false, false) => ALONE,
            (false, true) => TOP,
            (true, true) => MIDDLE,
            (true, false) => BOTTOM,
        };
    }
    rows
}

fn heading(text: &str) -> SheetRow {
    SheetRow {
        kind: 0,
        name: text.into(),
        ..SheetRow::default()
    }
}

fn pair(name: &str, value: &str, tone: i32) -> SheetRow {
    SheetRow {
        kind: 1,
        name: name.into(),
        value: value.into(),
        tone,
        ..SheetRow::default()
    }
}

/// A name and a value that's code, such as a version, in the code font.
fn code_pair(name: &str, value: &str, tone: i32) -> SheetRow {
    SheetRow {
        mono_value: true,
        ..pair(name, value, tone)
    }
}

/// A switch for one of Harlo's own settings, with what it does.
fn switch(setting: Setting, name: &str, what: &str, on: bool) -> SheetRow {
    SheetRow {
        kind: 3,
        name: name.into(),
        value: what.into(),
        on,
        setting: int(Setting::ALL
            .iter()
            .position(|s| *s == setting)
            .unwrap_or_default()),
        ..SheetRow::default()
    }
}

fn note(text: &str) -> SheetRow {
    SheetRow {
        kind: 2,
        name: text.into(),
        ..SheetRow::default()
    }
}

/// What Settings calls Harlo's own server.
const HARLO_SERVER: &str = "Harlo's server";

#[cfg(test)]
mod tests {
    use slint::Model as _;

    use super::shortcut;

    /// The keycaps a shortcut's row shows, "|" between ways.
    fn caps(keys: &str) -> Vec<String> {
        shortcut(keys, "")
            .options
            .iter()
            .map(|cap| cap.to_string())
            .collect()
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn shortcut_keys_become_keycaps_with_or_between_ways() {
        assert_eq!(caps("Ctrl+Shift+Tab"), ["Ctrl", "Shift", "Tab"]);
        assert_eq!(caps("Ctrl+,"), ["Ctrl", ","]);
        assert_eq!(
            caps("Ctrl+Tab, Ctrl+Page Down"),
            ["Ctrl", "Tab", "|", "Ctrl", "Page Down"]
        );
        assert_eq!(caps("Ctrl++"), ["Ctrl", "+"]);
        words_are_not_keycaps();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_macs_shortcut_is_one_keycap_with_or_between_ways() {
        assert_eq!(caps("Ctrl+Shift+Tab"), ["⌃⇧Tab"]);
        assert_eq!(caps("Ctrl+,"), ["⌘,"]);
        assert_eq!(
            caps("Ctrl+Tab, Ctrl+Page Down"),
            ["⌃Tab", "|", "⌘Page Down"]
        );
        assert_eq!(caps("Ctrl++"), ["⌘+"]);
        words_are_not_keycaps();
    }

    fn words_are_not_keycaps() {
        // Not keys at all: words, with no keycaps.
        let row = shortcut("Double click", "Open it");
        assert_eq!(row.hint.as_str(), "Double click");
        assert_eq!(row.options.row_count(), 0);
    }
}
