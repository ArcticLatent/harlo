//! What the window shows that's worked out from the app's state: the
//! pickers' choices and rows, the connection's description, subagents as the
//! timeline names them.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};

use crate::app::SessionAction;
use crate::app::SettingChoice;
use std::fmt;

use harlo_core::approvals::Shield;
use harlo_core::notifications::{Kind, SOUNDS, sound_name};
use harlo_core::theme::Rgba;
use lucide_icons::Icon;

use crate::app::{
    App, DEFAULT_MICROPHONE, Document, Load, Message, ProviderEvent, ScheduleEvent, SheetEvent,
    Status, VoiceEvent, capitalized, default_named,
};

/// Rows a menu shows before it scrolls.
pub const MENU_ROWS: usize = 8;

/// Rows the finder shows before it scrolls: it's the one menu that is
/// read rather than picked from, so it shows a little more.
pub const FINDER_ROWS: usize = 10;

/// Rows a sidebar row's right-click menu shows: all it has, so none of it
/// hides below the fold.
pub const ROW_MENU_ROWS: usize = 12;

/// The height of one menu row.
pub const MENU_ROW: f32 = 32.0;

/// The space between menu rows.
pub const ROW_GAP: f32 = 2.0;

/// The note on an agent whose rules stop it from editing files.
pub const READ_ONLY: &str = "read-only";

/// The name of the open menu's scrolling list.
pub const MENU_LIST: &str = "picker-menu-list";

/// The name of the model menu's filter field.
pub const MENU_FILTER: &str = "picker-menu-filter";

/// The setting that turns on the server's todo list.
pub const TODO_SETTING: &str = "\"experimental\": {\n  \"todo\": true\n}";

/// How many lines of a report show under its row.
pub const REPORT_LINES: usize = 3;

/// How many characters of a report show under its row, at most.
const REPORT_CHARS: usize = 320;

/// Which picker's menu is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    /// The folder a new session starts in.
    Folder,
    /// The agent.
    Agent,
    /// The reasoning level.
    Variant,
    /// The model.
    Model,
    /// How much the session may do without asking.
    Shield,
    /// The model new sessions use, set in the server's config from Settings.
    DefaultModel,
    /// The model new sessions in the project shown in Settings start with.
    ProjectModel,
    /// The model that writes commit messages, from Settings → Git.
    CommitModel,
    /// The project a new schedule runs in, from Settings → Schedules.
    ScheduleFolder,
    /// The session a new schedule's prompt goes to.
    ScheduleSession,
    /// The agent in a new schedule session.
    ScheduleAgent,
    /// The model in a new schedule session.
    ScheduleModel,
    /// A model provider to sign in to, from Settings → Providers.
    Provider,
    /// The language dictation listens for, from Settings → Voice.
    VoiceLanguage,
    /// The microphone dictation records, from Settings → Voice.
    Microphone,
    /// The interface's font, from Settings → Appearance.
    InterfaceFont,
    /// The font for code, diffs and the terminal.
    CodeFont,
    /// The sound an event plays, from Settings → Notifications.
    Sound(Kind),
    /// What can be done to the open session: fork, move, export, delete.
    SessionMenu,
    /// A project's right-click menu in the sidebar.
    ProjectMenu,
    /// A session's right-click menu in the sidebar.
    SessionRowMenu,
    /// The colours and icon a project can take, from its right-click menu.
    ProjectLook,
    /// The right-click menu of the page in the browser's panel.
    Page,
    /// The finder: sessions, Settings' pages and what Harlo does, by name.
    Finder,
    /// The context bar's menu: the auto-compact window of the model the
    /// next prompt uses.
    Context,
    /// Every open tab, from the tab bar once its tabs no longer fit.
    Tabs,
}

impl Picker {
    /// The picker's number in the UI.
    #[must_use]
    pub fn index(self) -> i32 {
        match self {
            Self::Folder => 0,
            Self::Agent => 1,
            Self::Variant => 2,
            Self::Model => 3,
            Self::Shield => 4,
            Self::DefaultModel => 5,
            Self::ProjectModel => 6,
            Self::CommitModel => 7,
            Self::ScheduleFolder => 8,
            Self::ScheduleSession => 9,
            Self::ScheduleAgent => SCHEDULE_AGENT,
            Self::ScheduleModel => SCHEDULE_MODEL,
            Self::Provider => 10,
            Self::VoiceLanguage => 11,
            Self::InterfaceFont => 12,
            Self::CodeFont => 13,
            Self::Sound(kind) => 14 + kind_number(kind),
            Self::Microphone => MICROPHONE,
            Self::SessionMenu => SESSION_MENU,
            Self::ProjectMenu => PROJECT_MENU,
            Self::SessionRowMenu => SESSION_ROW_MENU,
            Self::ProjectLook => PROJECT_LOOK,
            Self::Page => PAGE_MENU,
            Self::Finder => FINDER,
            Self::Context => CONTEXT_MENU,
            Self::Tabs => TABS_MENU,
        }
    }

    /// Whether its menu has a filter field: models, providers, fonts, the
    /// open tabs and the finder.
    #[must_use]
    pub fn filters(self) -> bool {
        self.lists_models()
            || matches!(
                self,
                Self::Provider | Self::InterfaceFont | Self::CodeFont | Self::Finder | Self::Tabs
            )
    }

    /// How many rows its menu shows before it scrolls.
    #[must_use]
    pub fn rows(self) -> usize {
        match self {
            Self::Finder => FINDER_ROWS,
            Self::ProjectMenu | Self::SessionRowMenu | Self::ProjectLook | Self::Page => {
                ROW_MENU_ROWS
            }
            _ => MENU_ROWS,
        }
    }

    /// Whether the menu lists models.
    #[must_use]
    pub fn lists_models(self) -> bool {
        matches!(
            self,
            Self::Model
                | Self::DefaultModel
                | Self::ProjectModel
                | Self::CommitModel
                | Self::ScheduleModel
        )
    }

    /// The picker the UI numbers `index`.
    #[must_use]
    pub fn from_index(index: i32) -> Option<Self> {
        Some(match index {
            0 => Self::Folder,
            1 => Self::Agent,
            2 => Self::Variant,
            3 => Self::Model,
            4 => Self::Shield,
            5 => Self::DefaultModel,
            6 => Self::ProjectModel,
            7 => Self::CommitModel,
            8 => Self::ScheduleFolder,
            9 => Self::ScheduleSession,
            10 => Self::Provider,
            11 => Self::VoiceLanguage,
            12 => Self::InterfaceFont,
            13 => Self::CodeFont,
            SCHEDULE_AGENT => Self::ScheduleAgent,
            SCHEDULE_MODEL => Self::ScheduleModel,
            MICROPHONE => Self::Microphone,
            SESSION_MENU => Self::SessionMenu,
            PROJECT_MENU => Self::ProjectMenu,
            SESSION_ROW_MENU => Self::SessionRowMenu,
            PROJECT_LOOK => Self::ProjectLook,
            PAGE_MENU => Self::Page,
            FINDER => Self::Finder,
            CONTEXT_MENU => Self::Context,
            TABS_MENU => Self::Tabs,
            14.. => Self::Sound(*Kind::ALL.get(usize::try_from(index - 14).ok()?)?),
            _ => return None,
        })
    }
}

/// One row of a picker's menu.
#[derive(Debug, Clone)]
pub struct Item {
    /// The choice's name.
    pub label: String,
    /// A note on the right, such as a model's provider.
    pub detail: Option<String>,
    /// A line under the name, saying what the choice means.
    pub below: Option<String>,
    /// A colour dot before the name, such as an agent's.
    pub dot: Option<Rgba>,
    /// An icon before the name, such as an agent's.
    pub glyph: Option<Icon>,
    /// Whether it's the current choice.
    pub selected: bool,
    /// What choosing it does.
    pub message: Message,
}

/// A model the picker offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    /// The provider's ID.
    pub provider_id: String,
    /// The model's ID.
    pub id: String,
    /// The name shown.
    pub name: String,
}

impl fmt::Display for ModelChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// What people call the provider with the server's ID `id`: its maker's
/// name where Harlo knows one, else the ID itself.
#[must_use]
pub fn provider_name(id: &str) -> &str {
    harlo_core::makers::name(id).unwrap_or(id)
}

/// An agent the picker offers.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentChoice {
    /// The agent's ID.
    pub id: String,
    /// The name shown.
    pub name: String,
    /// What it's for.
    pub description: Option<String>,
    /// Its configured colour.
    pub color: Option<Rgba>,
    /// Whether it leaves files alone, as for planning.
    pub read_only: bool,
}

impl fmt::Display for AgentChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// A reasoning level; `None` is the model's default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant(pub Option<String>);

/// The effort menu: the model's variants, the current one ticked.
fn variant_items(app: &App) -> Vec<Item> {
    let current = Variant(app.current_model().and_then(|m| m.variant));
    app.variant_choices()
        .into_iter()
        .map(|variant| Item {
            selected: variant == current,
            label: capitalised(&variant.to_string()),
            detail: None,
            below: None,
            dot: None,
            glyph: None,
            message: Message::PickVariant(variant),
        })
        .collect()
}

/// The permission menu: each mode and what it means, the current one ticked.
fn shield_items(app: &App) -> Vec<Item> {
    let current = app.current_shield();
    let child = app.active_is_subagent();
    Shield::CHOICES
        .into_iter()
        // An older server doesn't run sessions unattended; a session
        // marked so still shows it, to be switched off.
        .filter(|&mode| mode != Shield::Unattended || app.server_unattended || mode == current)
        .map(|mode| {
            let (label, detail) = if child && mode == Shield::Agent {
                (
                    "Follow parent",
                    "Inherit Unattended, otherwise use the agent's rules.",
                )
            } else {
                (mode.label(), mode.detail())
            };
            Item {
                selected: mode == current,
                label: label.to_owned(),
                detail: None,
                below: Some(detail.to_owned()),
                dot: None,
                glyph: None,
                message: Message::PickShield(mode),
            }
        })
        .collect()
}

/// The auto-compact windows the model the next prompt uses can be given.
fn window_items(app: &App) -> Vec<Item> {
    // (A server from before windows were kept offers none.)
    if !matches!(app.windows.kept, crate::app::Load::Loaded(_)) {
        return Vec::new();
    }
    let kept = app.next_window();
    app.next_window_steps()
        .into_iter()
        .map(|window| Item {
            selected: window == kept,
            label: crate::app::window_label(window),
            detail: window.is_none().then(|| "The model's default".to_owned()),
            below: None,
            dot: None,
            glyph: None,
            message: Message::Compaction(crate::app::CompactionEvent::Choose(window)),
        })
        .collect()
}

/// The microphones' menu's number in the UI: the last one that shows over
/// Settings, after the sounds' menus.
const MICROPHONE: i32 = 99;
/// Settings-only pickers for a schedule draft, after the sound menus.
const SCHEDULE_AGENT: i32 = 97;
const SCHEDULE_MODEL: i32 = 98;
/// The open session's menu's number in the UI; the window's own menus
/// from here on show over the session, not Settings.
const SESSION_MENU: i32 = 100;
/// The finder's number in the UI; it shows over everything.
const FINDER: i32 = SESSION_MENU + 2;
/// The sidebar's right-click menus' numbers in the UI: a project's, a
/// session's, and a project's colours and icon.
const PROJECT_MENU: i32 = SESSION_MENU + 3;
const SESSION_ROW_MENU: i32 = SESSION_MENU + 4;
const PROJECT_LOOK: i32 = SESSION_MENU + 5;
/// The context bar's menu's number in the UI.
const CONTEXT_MENU: i32 = SESSION_MENU + 6;
/// The open tabs' menu's number in the UI.
const TABS_MENU: i32 = SESSION_MENU + 7;
/// The number in the UI of the menu of the page in the browser's panel.
const PAGE_MENU: i32 = SESSION_MENU + 8;

/// Every open tab whose name matches the filter, in the bar's order;
/// choosing one shows it.
fn tab_items(app: &App) -> Vec<Item> {
    let current = app.current_document();
    app.documents()
        .into_iter()
        .filter_map(|document| {
            let label = app.document_title(&document);
            matches(&label, &app.picker_filter).then(|| Item {
                selected: document == current,
                label,
                detail: None,
                below: None,
                dot: None,
                glyph: Some(match document {
                    Document::Home => Icon::Plus,
                    Document::Session(_) => Icon::MessageSquare,
                    Document::Editor => Icon::FileText,
                }),
                message: Message::ShowDocument(document),
            })
        })
        .collect()
}

/// The colour Harlo draws the server's project colour `name` in, as red,
/// green and blue; one tone that reads on light and dark backgrounds.
/// `None` for a name it doesn't know.
#[must_use]
pub fn project_rgb(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "orange" => [0xf9, 0x73, 0x16],
        "yellow" => [0xea, 0xb3, 0x08],
        "cyan" => [0x06, 0xb6, 0xd4],
        "green" => [0x22, 0xc5, 0x5e],
        "red" => [0xef, 0x44, 0x44],
        "pink" => [0xec, 0x48, 0x99],
        "blue" => [0x3b, 0x82, 0xf6],
        "purple" => [0xa8, 0x55, 0xf7],
        "gray" => [0x8b, 0x8b, 0x94],
        _ => return None,
    })
}

/// What can be done to the open session.
fn session_menu_items(app: &App) -> Vec<Item> {
    let item = |label: String, glyph, below: Option<&str>, action| Item {
        label,
        detail: None,
        below: below.map(str::to_owned),
        dot: None,
        glyph: Some(glyph),
        selected: false,
        message: Message::SessionMenu(action),
    };
    let mut items = vec![item(
        "Fork".to_owned(),
        Icon::GitFork,
        None,
        SessionAction::Fork,
    )];
    items.extend(app.move_targets().into_iter().map(|(folder, name)| {
        item(
            format!("Move to {name}"),
            Icon::FolderGit2,
            None,
            SessionAction::MoveTo(folder),
        )
    }));
    items.extend([
        item(
            "Export…".to_owned(),
            Icon::Download,
            None,
            SessionAction::Export,
        ),
        item(
            "Import a session…".to_owned(),
            Icon::Upload,
            None,
            SessionAction::Import,
        ),
    ]);
    items.extend([
        item(
            "Archive".to_owned(),
            Icon::Archive,
            None,
            SessionAction::Archive,
        ),
        item(
            "Delete…".to_owned(),
            Icon::Trash2,
            None,
            SessionAction::AskDelete,
        ),
    ]);
    items
}

/// `text` with its first letter a capital, as a menu lists a choice.
#[must_use]
pub fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

impl fmt::Display for Variant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_deref().unwrap_or("default"))
    }
}

/// A folder a new session can start in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// The folder, or `None` for the home folder.
    pub directory: Option<String>,
    /// The name shown.
    pub label: String,
}

impl fmt::Display for Folder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Feedback on the composer's input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feedback {
    /// A send is on its way: the send button says so and waits.
    pub sending: bool,
    /// A pasted image is being read.
    pub pasting: bool,
}

/// Returns whether `text` matches a filter: every word of `filter` appears
/// in it, ignoring case.
#[must_use]
pub fn matches(text: &str, filter: &str) -> bool {
    let text = text.to_lowercase();
    filter
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

/// The folders a new session can start in.
fn folder_items(app: &App) -> Vec<Item> {
    app.folder_choices()
        .into_iter()
        .map(|folder| Item {
            selected: folder.directory == app.new_folder,
            label: folder.label,
            detail: None,
            below: None,
            dot: None,
            glyph: None,
            message: Message::PickFolder(folder.directory),
        })
        .collect()
}

/// The rows of `picker`'s menu, as it shows them.
///
/// The model menu lists only the models matching the filter.
#[must_use]
pub fn items(app: &App, picker: Picker) -> Vec<Item> {
    match picker {
        Picker::Folder => folder_items(app),
        Picker::ScheduleFolder | Picker::ScheduleSession => schedule_items(app, picker),
        Picker::ScheduleAgent | Picker::ScheduleModel => schedule_catalog_items(app, picker),
        Picker::Provider => provider_items(app),
        Picker::SessionMenu => session_menu_items(app),
        Picker::Finder => crate::app::finder_rows(app)
            .into_iter()
            .map(|row| row.item)
            .collect(),
        Picker::ProjectMenu => crate::app::project_menu_items(app),
        Picker::SessionRowMenu => crate::app::session_row_items(app),
        Picker::ProjectLook => crate::app::project_look_items(app),
        Picker::Page => crate::app::browser_page::page_menu_items(app),
        Picker::VoiceLanguage => language_items(app),
        Picker::Microphone => microphone_items(app),
        Picker::Sound(kind) => sound_items(app, kind),
        Picker::InterfaceFont | Picker::CodeFont => font_items(app, picker),
        Picker::Agent => {
            let current = app.current_agent();
            app.agent_choices()
                .into_iter()
                .map(|agent| Item {
                    selected: Some(&agent.id) == current.as_ref(),
                    label: agent.name,
                    detail: agent.read_only.then(|| READ_ONLY.to_owned()),
                    below: None,
                    dot: agent.color,
                    glyph: Some(if agent.read_only {
                        Icon::Eye
                    } else {
                        Icon::Bot
                    }),
                    message: Message::PickAgent(agent.id),
                })
                .collect()
        }
        Picker::Variant => variant_items(app),
        Picker::Shield => shield_items(app),
        Picker::Context => window_items(app),
        Picker::Tabs => tab_items(app),
        Picker::Model | Picker::DefaultModel | Picker::ProjectModel | Picker::CommitModel => {
            let current = match picker {
                Picker::DefaultModel => app.default_model_choice(),
                Picker::ProjectModel => app.shown_project_model(),
                Picker::CommitModel => app.commit_model_choice(),
                _ => app.current_model_choice(),
            };
            let chosen = |model: &ModelChoice| {
                current
                    .as_ref()
                    .is_some_and(|c| c.provider_id == model.provider_id && c.id == model.id)
            };
            app.models
                .iter()
                // Those Settings → Models hides stay out, unless in use.
                .filter(|model| chosen(model) || app.model_shown(&model.provider_id, &model.id))
                .filter(|model| {
                    matches(
                        &format!(
                            "{} {} {}",
                            model.name,
                            model.provider_id,
                            provider_name(&model.provider_id)
                        ),
                        &app.picker_filter,
                    )
                })
                .map(|model| Item {
                    selected: chosen(model),
                    label: model.name.clone(),
                    detail: Some(provider_name(&model.provider_id).to_owned()),
                    below: None,
                    dot: None,
                    glyph: None,
                    message: match picker {
                        Picker::DefaultModel => {
                            Message::Sheet(SheetEvent::DefaultModel(model.clone()))
                        }
                        Picker::ProjectModel => Message::Sheet(SheetEvent::Project(
                            crate::app::ProjectEvent::Model(Some(model.clone())),
                        )),
                        Picker::CommitModel => Message::Sheet(SheetEvent::GitSettings(
                            crate::app::GitEvent::CommitModel(Some(model.clone())),
                        )),
                        _ => Message::PickModel(model.clone()),
                    },
                })
                .collect()
        }
    }
}

/// Every provider the server can sign in to that matches the filter, with
/// those already signed in marked.
fn provider_items(app: &App) -> Vec<Item> {
    let Load::Loaded(list) = &app.sheets.providers.list else {
        return Vec::new();
    };
    list.iter()
        .filter(|i| matches(&format!("{} {}", i.name, i.id), &app.picker_filter))
        .map(|integration| {
            let signed = integration
                .connections
                .iter()
                .any(|c| c.credential.is_some());
            Item {
                selected: false,
                label: integration.name.clone(),
                detail: signed.then(|| "signed in".to_owned()),
                below: None,
                dot: None,
                glyph: None,
                message: Message::Sheet(SheetEvent::Provider(ProviderEvent::Open(
                    integration.id.clone(),
                ))),
            }
        })
        .collect()
}

/// Harlo's own font, then the computer's families that match the filter:
/// monospaced ones only for code.
fn font_items(app: &App, picker: Picker) -> Vec<Item> {
    let code = picker == Picker::CodeFont;
    let (chosen, own) = if code {
        (&app.preferences.code_font, OWN_CODE_FONT)
    } else {
        (&app.preferences.interface_font, OWN_INTERFACE_FONT)
    };
    let item = |label: String, family: String| Item {
        selected: *chosen == family,
        label,
        detail: None,
        below: None,
        dot: None,
        glyph: None,
        message: Message::Sheet(SheetEvent::Font { code, family }),
    };
    let mut items = Vec::new();
    if matches(own, &app.picker_filter) {
        items.push(item(format!("{own} (Harlo's own)"), String::new()));
    }
    let families = app
        .system_fonts
        .as_ref()
        .map(|fonts| if code { &fonts.mono } else { &fonts.all });
    items.extend(
        families
            .into_iter()
            .flatten()
            .filter(|family| matches(family, &app.picker_filter))
            .map(|family| item(family.clone(), family.clone())),
    );
    items
}

/// The font Harlo's interface uses unless another is chosen.
pub const OWN_INTERFACE_FONT: &str = "Inter";

/// The font Harlo's code uses unless another is chosen.
pub const OWN_CODE_FONT: &str = "JetBrains Mono";

/// The number of `kind` in [`Kind::ALL`].
fn kind_number(kind: Kind) -> i32 {
    match kind {
        Kind::Finished => 0,
        Kind::Approval => 1,
        Kind::Asks => 2,
        Kind::Failed => 3,
    }
}

/// The sounds an event can play, after "None"; choosing one plays it.
fn sound_items(app: &App, kind: Kind) -> Vec<Item> {
    let chosen = app.preferences.notifications.sounds.of(kind);
    std::iter::once(None)
        .chain(SOUNDS.iter().copied().map(Some))
        .map(|sound| Item {
            selected: sound == chosen,
            label: sound_name(sound.unwrap_or_default()),
            detail: None,
            below: None,
            dot: None,
            glyph: None,
            message: Message::Sheet(SheetEvent::Sound(kind, sound)),
        })
        .collect()
}

/// The languages dictation can listen for.
fn language_items(app: &App) -> Vec<Item> {
    let chosen = app.chosen(SettingChoice::VoiceLanguage);
    harlo_core::voice::LANGUAGE_NAMES
        .iter()
        .enumerate()
        .map(|(index, name)| Item {
            selected: index == chosen,
            label: (*name).to_owned(),
            detail: None,
            below: None,
            dot: None,
            glyph: None,
            message: Message::Sheet(SheetEvent::Choose(SettingChoice::VoiceLanguage, index)),
        })
        .collect()
}

/// The microphones dictation can record: the system's default first.
fn microphone_items(app: &App) -> Vec<Item> {
    let chosen = &app.preferences.voice_microphone;
    let item = |label: String, id: &str| Item {
        selected: chosen == id,
        label,
        detail: None,
        below: None,
        dot: None,
        glyph: None,
        message: Message::Voice(VoiceEvent::Microphone(id.to_owned())),
    };
    let known = app.voice.microphones.as_ref();
    let default = known
        .and_then(|m| m.default.as_deref())
        .map_or_else(|| DEFAULT_MICROPHONE.to_owned(), default_named);
    let mut items = vec![item(default, "")];
    items.extend(
        known
            .into_iter()
            .flat_map(|m| &m.all)
            .map(|one| item(one.name.clone(), &one.id)),
    );
    items
}

/// Reuses the normal project catalog and picker rows without editing a session.
fn schedule_catalog_items(app: &App, picker: Picker) -> Vec<Item> {
    let draft = &app.sheets.schedules.draft;
    let item = |label, detail, selected, event| Item {
        selected,
        label,
        detail,
        below: None,
        dot: None,
        glyph: None,
        message: schedule_message(event),
    };
    let catalog = app.schedule_catalog();
    if picker == Picker::ScheduleAgent {
        return std::iter::once(item(
            "Project default".to_owned(),
            None,
            draft.agent.is_none(),
            ScheduleEvent::Agent(None),
        ))
        .chain(
            catalog
                .into_iter()
                .flat_map(harlo_core::server::Catalog::primary_agents)
                .map(|agent| {
                    item(
                        agent.name.clone(),
                        agent.description.clone(),
                        draft.agent.as_ref() == Some(&agent.id),
                        ScheduleEvent::Agent(Some(agent.id.clone())),
                    )
                }),
        )
        .collect();
    }
    std::iter::once(item(
        "Project default".to_owned(),
        None,
        draft.model.is_none(),
        ScheduleEvent::Model(None),
    ))
    .chain(
        catalog
            .into_iter()
            .flat_map(|c| &c.models)
            .filter_map(|model| {
                let provider = provider_name(&model.provider_id);
                let choice = ModelChoice {
                    provider_id: model.provider_id.clone(),
                    id: model.id.clone(),
                    name: model.name.clone(),
                };
                let chosen = draft.model.as_ref() == Some(&choice);
                (chosen || app.model_shown(&model.provider_id, &model.id)).then_some(())?;
                matches(
                    &format!("{} {provider} {}", model.name, model.provider_id),
                    &app.picker_filter,
                )
                .then(|| {
                    item(
                        model.name.clone(),
                        Some(provider.to_owned()),
                        chosen,
                        ScheduleEvent::Model(Some(choice)),
                    )
                })
            }),
    )
    .collect()
}

/// The menu of a new schedule's project or session.
fn schedule_items(app: &App, picker: Picker) -> Vec<Item> {
    if picker == Picker::ScheduleFolder {
        let chosen = app.sheets.schedules.draft.folder.as_deref();
        app.folder_choices()
            .into_iter()
            .filter_map(|folder| {
                let directory = folder.directory?;
                Some(Item {
                    selected: chosen == Some(directory.as_str()),
                    label: folder.label,
                    detail: None,
                    below: None,
                    dot: None,
                    glyph: None,
                    message: schedule_message(ScheduleEvent::Folder(directory)),
                })
            })
            .collect()
    } else {
        let draft = &app.sheets.schedules.draft;
        let new = Item {
            selected: draft.session.is_none(),
            label: "A new session".to_owned(),
            detail: Some("named after the schedule".to_owned()),
            below: None,
            dot: None,
            glyph: None,
            message: schedule_message(ScheduleEvent::Session(None)),
        };
        let sessions = app
            .projects
            .iter()
            .find(|p| Some(p.directory.as_str()) == draft.folder.as_deref())
            .map(|p| p.sessions.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|session| Item {
                selected: draft.session.as_deref() == Some(session.id.as_str()),
                label: session_label(&session.title),
                detail: None,
                below: None,
                dot: None,
                glyph: None,
                message: schedule_message(ScheduleEvent::Session(Some(session.id.clone()))),
            });
        std::iter::once(new).chain(sessions).collect()
    }
}

/// `event` as the app's message.
fn schedule_message(event: ScheduleEvent) -> Message {
    Message::Sheet(SheetEvent::Schedule(event))
}

/// A session's title as menus show it, with a stand-in until it has one.
#[must_use]
pub fn session_label(title: &str) -> String {
    if title.trim().is_empty() {
        "Untitled session".to_owned()
    } else {
        title.to_owned()
    }
}

/// Describes the connection for the location picker.
#[must_use]
pub fn status_text(status: &Status) -> String {
    match status {
        Status::Connecting { attempt: 1 } => "Connecting…".to_owned(),
        Status::Connecting { attempt } => format!("Reconnecting (attempt {attempt})…"),
        Status::Connected { server, version } => format!("Connected · {server} {version}"),
        // It is asked again quietly: a count of seconds would only flicker.
        Status::Lost {
            reason,
            absent: true,
            ..
        } => format!("Can't connect: {reason}."),
        Status::Lost {
            reason, retry_in, ..
        } => format!(
            "Can't connect: {reason}. Trying again in {} s.",
            retry_in.as_secs().max(1)
        ),
    }
}

/// How the connection stands in a word or two, for the window's footer.
#[must_use]
pub fn status_short(status: &Status) -> &'static str {
    match status {
        Status::Connecting { attempt: 1 } => "Connecting…",
        Status::Connecting { .. } => "Reconnecting…",
        Status::Connected { .. } => "Server connected",
        Status::Lost { .. } => "Server unreachable",
    }
}

/// How a subagent's child session stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildState {
    /// It's working.
    Working,
    /// It waits for the user: an approval or an answer.
    Waiting,
    /// It finished its work, for now.
    Idle,
}

/// An agent as the timeline shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct CrewAgent {
    /// Its name for people, such as `Explore`.
    pub name: String,
    /// Its configured colour.
    pub color: Option<Rgba>,
}

/// What the timeline knows of a session's agents: its subagents, and the
/// calls waiting for the user.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Crew {
    /// How each child session stands, by its ID.
    pub children: HashMap<String, ChildState>,
    /// Agents by ID, for their names and colours.
    pub agents: HashMap<String, CrewAgent>,
    /// For a subagent's session, the name of the agent that handed it its
    /// work, which its first prompt is from.
    pub asked_by: Option<String>,
    /// The tool calls waiting for the user's approval, by row key.
    pub asking: HashSet<String>,
    /// Models' names for people, by provider and model ID.
    pub models: HashMap<(String, String), String>,
}

impl Crew {
    /// The agent's name, or its ID with a capital when the catalog doesn't know it.
    #[must_use]
    pub fn name(&self, agent: &str) -> String {
        self.agents
            .get(agent)
            .map_or_else(|| capitalized(agent), |a| a.name.clone())
    }

    /// The agent's colour, when it has one.
    #[must_use]
    pub fn color(&self, agent: &str) -> Option<Rgba> {
        self.agents.get(agent).and_then(|a| a.color)
    }

    /// The model's name for people, or its ID when the catalog doesn't
    /// know it.
    #[must_use]
    pub fn model_name(&self, model: &harlo_core::workspace::ModelRef) -> String {
        self.models
            .get(&(model.provider_id.clone(), model.id.clone()))
            .cloned()
            .unwrap_or_else(|| model.id.clone())
    }
}

/// The first lines of a report, cut short with "…".
#[must_use]
pub fn gist(report: &str) -> String {
    let lines: Vec<&str> = report
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut shown = lines
        .iter()
        .take(REPORT_LINES)
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    let mut cut = lines.len() > REPORT_LINES;
    if shown.chars().count() > REPORT_CHARS {
        shown = shown.chars().take(REPORT_CHARS).collect();
        cut = true;
    }
    if cut {
        shown.push('…');
    }
    shown
}

/// Formats how long something took: `850ms`, `3.7s`, `15s`, `2m 5s`.
#[must_use]
pub fn duration(d: std::time::Duration) -> String {
    let ms = d.as_millis();
    match ms {
        0..1_000 => format!("{ms} ms"),
        1_000..10_000 => format!("{:.1} s", d.as_secs_f64()),
        10_000..60_000 => format!("{} s", d.as_secs()),
        _ => format!("{} min {} s", d.as_secs() / 60, d.as_secs() % 60),
    }
}

/// A token count, short: `950`, `12.4k`, `1.2M`.
///
/// From 100k up no decimal shows, and counts that would round to `1000k`
/// show as millions.
#[must_use]
pub fn compact(n: u64) -> String {
    /// A thousand tokens.
    const K: u64 = 1_000;
    /// A million tokens.
    const M: u64 = 1_000_000;
    // Tenths, so one decimal shows without floating point.
    let tenths = |unit: u64| {
        let tenths = (n * 10 + unit / 2) / unit;
        if tenths.is_multiple_of(10) || tenths >= 1_000 {
            format!("{}", tenths / 10)
        } else {
            format!("{}.{}", tenths / 10, tenths % 10)
        }
    };
    if n < K {
        n.to_string()
    } else if n < M - K / 2 {
        format!("{}k", tenths(K))
    } else {
        format!("{}M", tenths(M))
    }
}

/// A cost in US dollars: `$0.42`, or `<$0.01` for a little.
#[must_use]
pub fn dollars(cost: f64) -> String {
    /// A cent, the smallest amount shown.
    const CENT: f64 = 0.01;
    if cost > 0.0 && cost < CENT {
        "<$0.01".to_owned()
    } else {
        format!("${cost:.2}")
    }
}
