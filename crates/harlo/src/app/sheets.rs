//! Pages that open over the window from the left rail: usage stats across
//! sessions, and Settings, whose sections hold Harlo's own settings, its
//! appearance, the keyboard shortcuts, the server's set-up and About. The
//! setup guide opens on the first start and walks through what Harlo needs.
//!
//! Harlo's own settings are saved with the layout. The server's set-up
//! (providers, web search, MCP servers) belongs to the shared
//! server, which other clients use too; it changes only when the user asks.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use harlo_core::config::Experiment;
use harlo_core::git::{self, Identity};
use harlo_core::notifications::{self as notify, Kind};
use harlo_core::{autostart, config};

use harlo_core::layout::Appearance;
use harlo_core::server::{Location, McpServer, Provider, Stats, WebSearch};
use harlo_core::theme::Mode;

use super::projects::{ProjectEvent, Projects};
use super::{App, Message};
use crate::model::ModelChoice;
use crate::task::Task;

/// A page over the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sheet {
    /// Usage across sessions.
    Stats,
    /// Settings, at [`Sheets::section`].
    Settings,
    /// The setup guide, at [`Sheets::step`].
    Setup,
}

/// A step of the setup guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    /// The models agents use, and the providers that serve them.
    #[default]
    Providers,
    /// Git, and the name and email on commits.
    Git,
    /// How Harlo looks.
    Theme,
}

impl Step {
    /// Every step, in order.
    pub const ALL: [Self; 3] = [Self::Providers, Self::Git, Self::Theme];

    /// Its title.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Providers => "Providers",
            Self::Git => "Git",
            Self::Theme => "Theme",
        }
    }

    /// What it's for, in a sentence.
    #[must_use]
    pub fn about(self) -> &'static str {
        match self {
            Self::Providers => {
                "Agents need a model: from a provider, a subscription, or one running on \
                 this computer."
            }
            Self::Git => {
                "Harlo shows each project's changes and commits them with git, under your \
                 name."
            }
            Self::Theme => "How Harlo looks. Settings → Appearance has these and more.",
        }
    }

    /// Its place, counted from 0.
    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|s| *s == self)
            .unwrap_or_default()
    }
}

/// A section of Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    /// Harlo's general settings.
    #[default]
    General,
    /// The colour theme, light or dark.
    Appearance,
    /// Desktop notifications.
    Notifications,
    /// The keyboard shortcuts.
    Shortcuts,
    /// Dictation: the speech model and language.
    Voice,
    /// The browser beside the chat.
    Browser,
    /// Agents using the desktop's apps.
    Desktop,
    /// Each project's settings and worktrees.
    Projects,
    /// Git: the name on commits, undo's snapshots, commit messages.
    Git,
    /// The server's model providers.
    Providers,
    /// Which models the model menus offer.
    Models,
    /// Engines and models on this computer.
    LocalModels,
    /// The server's agents and the approvals it saved.
    Agents,
    /// The MCP servers agents can use.
    Mcp,
    /// The skills agents can load.
    Skills,
    /// The plugins added to the server.
    Plugins,
    /// Web search.
    Tools,
    /// Notes the agent keeps between sessions.
    Memory,
    /// The server's features that are still being tried.
    Experimental,
    /// Prompts the server sends on a schedule.
    Schedules,
    /// The server Harlo follows.
    Server,
    /// Paired phones and the relay.
    Phone,
    /// Messaging services connected to the server.
    Messaging,
    /// Harlo's version and Slint's notice.
    About,
}

impl Section {
    /// Every section, in the order Settings lists them, group by group.
    pub const ALL: [Self; 24] = [
        Self::General,
        Self::Appearance,
        Self::Notifications,
        Self::Shortcuts,
        Self::Voice,
        Self::Browser,
        Self::Desktop,
        Self::About,
        Self::Projects,
        Self::Git,
        Self::Schedules,
        Self::Providers,
        Self::Models,
        Self::LocalModels,
        Self::Agents,
        Self::Tools,
        Self::Memory,
        Self::Experimental,
        Self::Mcp,
        Self::Skills,
        Self::Plugins,
        Self::Server,
        Self::Phone,
        Self::Messaging,
    ];

    /// Its title.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Notifications => "Notifications",
            Self::Shortcuts => "Shortcuts",
            Self::Voice => "Voice",
            Self::Browser => "Browser",
            Self::Desktop => "Desktop control",
            Self::Projects => "Projects",
            Self::Git => "Git",
            Self::Providers => "Providers",
            Self::Models => "Models",
            Self::LocalModels => "Local models",
            Self::Agents => "Agents",
            Self::Mcp => "MCP",
            Self::Skills => "Skills",
            Self::Plugins => "Plugins",
            Self::Tools => "Tools for agents",
            Self::Memory => "Memory",
            Self::Experimental => "Experimental",
            Self::Schedules => "Schedules",
            Self::Server => "Server",
            Self::Phone => "Phone",
            Self::Messaging => "Messaging",
            Self::About => "About",
        }
    }

    /// The group it's listed under.
    #[must_use]
    pub fn group(self) -> &'static str {
        match self {
            Self::General
            | Self::Appearance
            | Self::Notifications
            | Self::Shortcuts
            | Self::Voice
            | Self::Browser
            | Self::Desktop
            | Self::About => "Desktop",
            Self::Projects | Self::Git | Self::Schedules => "Projects & Git",
            Self::Providers | Self::Models | Self::LocalModels => "Models & providers",
            Self::Agents | Self::Tools | Self::Memory | Self::Experimental => "Agent behavior",
            Self::Mcp | Self::Skills | Self::Plugins => "Extensions",
            Self::Server | Self::Phone | Self::Messaging => "Connections",
        }
    }
}

/// One of Harlo's own settings that a switch turns on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// [`Preferences::reopen_tabs`].
    ReopenTabs,
    /// [`Preferences::glass`].
    Glass,
    /// Whether Harlo starts at login: the desktop's autostart entry, not a
    /// preference.
    StartAtLogin,
    /// [`Preferences::keep_in_tray`].
    KeepInTray,
    /// Whether Harlo notifies at all.
    Notify,
    /// Whether it notifies while its window has focus.
    NotifyFocused,
    /// Whether an event notifies.
    NotifyOn(Kind),
    /// Whether Claude plan limits notify.
    NotifyLimits,
    /// Whether quiet hours apply.
    Quiet,
    /// Whether questions get through quiet hours.
    QuietQuestions,
    /// Whether the server keeps snapshots for undo: its config, not a
    /// preference.
    Snapshots,
    /// Whether the server allows automations, which schedules are: its
    /// config, not a preference.
    Automations,
    /// [`Preferences::phone`].
    Phone,
    /// [`Preferences::phone_relay`].
    PhoneRelay,
    /// Whether the server keeps notes between sessions: the server's
    /// setting, not a preference.
    Notes,
    /// Whether the active session’s project participates when the server keeps notes.
    ProjectNotes,
    /// Memory for the project displayed in Projects, not necessarily the active one.
    ShownProjectNotes,
    /// [`Preferences::check_updates`].
    CheckUpdates,
    /// Whether agents' commands run in the server's sandbox: its config,
    /// not a preference.
    Sandbox,
    /// Whether the server keeps keys and passwords from models: its config,
    /// not a preference.
    HideSecrets,
    /// Whether a session asks before it costs more than an amount: the
    /// server's config, not a preference.
    SpendingLimit,
    /// Whether an experimental feature of the server is on: its config, not
    /// a preference.
    Experiment(Experiment),
    /// [`Preferences::browser`].
    Browser,
    /// [`Preferences::browser_agents`].
    BrowserAgents,
    /// [`Preferences::desktop_agents`].
    DesktopAgents,
    /// Whether agents may open apps on a hidden desktop: the server's
    /// config, not a preference.
    HiddenDesktop,
}

impl Setting {
    /// Every setting, in the order the UI numbers them.
    pub const ALL: [Self; 36] = [
        Self::ReopenTabs,
        Self::Glass,
        Self::StartAtLogin,
        Self::KeepInTray,
        Self::Notify,
        Self::NotifyFocused,
        Self::NotifyOn(Kind::Finished),
        Self::NotifyOn(Kind::Approval),
        Self::NotifyOn(Kind::Asks),
        Self::NotifyOn(Kind::Failed),
        Self::NotifyLimits,
        Self::Quiet,
        Self::QuietQuestions,
        Self::Snapshots,
        Self::Automations,
        Self::Phone,
        Self::PhoneRelay,
        Self::Notes,
        Self::CheckUpdates,
        Self::Sandbox,
        Self::Experiment(Experiment::Todo),
        Self::Experiment(Experiment::Outline),
        Self::Experiment(Experiment::ScriptTools),
        Self::Experiment(Experiment::CachedInstructions),
        Self::Experiment(Experiment::RecentSessions),
        Self::Experiment(Experiment::Recall),
        Self::Experiment(Experiment::RankedNotes),
        Self::Experiment(Experiment::ProgressUpdates),
        Self::ProjectNotes,
        Self::ShownProjectNotes,
        Self::Browser,
        Self::BrowserAgents,
        Self::DesktopAgents,
        Self::HideSecrets,
        Self::SpendingLimit,
        Self::HiddenDesktop,
    ];
}

/// A text field in Settings or the guide, saved by its button or Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The name or email on commits.
    Identity(Identity),
    /// When quiet hours start.
    QuietFrom,
    /// When they end.
    QuietTo,
    /// A notification's title template.
    Title(Kind),
    /// A notification's message template.
    Message(Kind),
    /// The shown project's name.
    ProjectName,
    /// The command a new worktree of the shown project runs.
    StartCommand,
    /// A new worktree's name.
    NewWorktree,
    /// The GitLab server git signs in to.
    GitLabHost,
    /// The Forgejo server.
    ForgejoHost,
    /// A Forgejo access token, to sign in with.
    ForgejoToken,
    /// A new schedule's name.
    ScheduleName,
    /// When it runs, as typed.
    ScheduleTime,
    /// The prompt it sends.
    SchedulePrompt,
    /// Optional IANA time zone for the draft.
    ScheduleZone,
    /// The Telegram destination’s signed numeric chat ID, as typed.
    ScheduleTelegramChat,
    /// The public operator-written notice label.
    ScheduleTelegramLabel,
    /// The HTTPS Harlo address for links to exact runs.
    ScheduleTelegramUrl,
    /// The key a provider signs in with.
    SignInKey,
    /// The code or address that finishes a browser sign-in.
    SignInCode,
    /// The answer to a sign-in form's field, by its place.
    SignInAnswer(u8),
    /// What Settings → Models is narrowed to.
    ModelFilter,
    /// A new MCP server's name.
    McpName,
    /// The program a new MCP server runs, with its arguments.
    McpCommand,
    /// A new MCP server's address.
    McpUrl,
    /// Another computer to follow, as what follows `ssh`.
    Computer,
    /// Where a plugin to add comes from: an address or a folder.
    PluginSource,
    /// What the shown plugin asks a person to fill in, by its place.
    PluginSetting(u8),
    /// What's typed for one of the shown plugin's tasks, by its place among
    /// [`super::typed_inputs`].
    TaskInput(u8),
    /// What the chosen engine's models are searched for.
    LocalSearch,
    /// What a session may cost, in US dollars, before it asks.
    SpendingLimit,
}

impl Field {
    /// Every field, in the order the UI numbers them.
    pub const ALL: [Self; 59] = [
        Self::Identity(Identity::Name),
        Self::Identity(Identity::Email),
        Self::QuietFrom,
        Self::QuietTo,
        Self::Title(Kind::Finished),
        Self::Message(Kind::Finished),
        Self::Title(Kind::Approval),
        Self::Message(Kind::Approval),
        Self::Title(Kind::Asks),
        Self::Message(Kind::Asks),
        Self::Title(Kind::Failed),
        Self::Message(Kind::Failed),
        Self::ProjectName,
        Self::StartCommand,
        Self::NewWorktree,
        Self::GitLabHost,
        Self::ForgejoHost,
        Self::ForgejoToken,
        Self::ScheduleName,
        Self::ScheduleTime,
        Self::SchedulePrompt,
        Self::SignInKey,
        Self::SignInCode,
        Self::SignInAnswer(0),
        Self::SignInAnswer(1),
        Self::SignInAnswer(2),
        Self::SignInAnswer(3),
        Self::SignInAnswer(4),
        Self::SignInAnswer(5),
        Self::SignInAnswer(6),
        Self::SignInAnswer(7),
        Self::ModelFilter,
        Self::McpName,
        Self::McpCommand,
        Self::McpUrl,
        Self::Computer,
        Self::PluginSource,
        Self::PluginSetting(0),
        Self::PluginSetting(1),
        Self::PluginSetting(2),
        Self::PluginSetting(3),
        Self::PluginSetting(4),
        Self::PluginSetting(5),
        Self::PluginSetting(6),
        Self::PluginSetting(7),
        Self::TaskInput(0),
        Self::TaskInput(1),
        Self::TaskInput(2),
        Self::TaskInput(3),
        Self::TaskInput(4),
        Self::TaskInput(5),
        Self::TaskInput(6),
        Self::TaskInput(7),
        Self::LocalSearch,
        Self::ScheduleZone,
        Self::ScheduleTelegramChat,
        Self::ScheduleTelegramLabel,
        Self::ScheduleTelegramUrl,
        Self::SpendingLimit,
    ];
}

/// Starting Harlo at login, through the desktop's autostart folder.
#[derive(Debug, Clone)]
pub struct Autostart {
    /// The autostart folder, such as `~/.config/autostart`.
    pub folder: PathBuf,
    /// The program the entry runs: this one.
    pub program: PathBuf,
    /// Whether the entry is there.
    pub on: bool,
}

/// One of Harlo's own settings chosen from a few options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingChoice {
    /// [`Preferences::appearance`].
    Appearance,
    /// [`Preferences::contrast`].
    Contrast,
    /// [`Preferences::diff_colors`].
    DiffColors,
    /// [`Preferences::motion`].
    Motion,
    /// [`Preferences::chat_width`].
    ChatWidth,
    /// [`Preferences::text_size`].
    TextSize,
    /// [`Preferences::code_size`].
    CodeSize,
    /// The shown project's colour, or none.
    ProjectColor,
    /// Whether removing the shown project keeps or archives its sessions.
    ProjectSessions,
    /// How a new schedule's time is given.
    ScheduleWhen,
    /// The answer to a sign-in form's field with a few options, by the
    /// field's place; the row brings its options.
    SignInAnswer(u8),
    /// Which of a provider's ways to sign in is used, by its place among
    /// those Harlo can start; the row brings their names.
    SignInMethod,
    /// Whether a new MCP server is a program or an address.
    McpKind,
    /// [`Preferences::voice_model`].
    VoiceModel,
    /// [`Preferences::voice_language`].
    VoiceLanguage,
    /// [`Preferences::local_engine`], among the engines the server's
    /// computer can run.
    LocalEngine,
    /// What a new schedule does: a prompt, a shell command or code.
    ScheduleDoes,
    /// The context the chosen engine's server gets.
    LocalContext,
    /// [`Preferences::tray_icon`].
    TrayIcon,
    /// Which tab of a plugin's page shows (see [`super::PluginTab`]).
    PluginTab,
    /// A one-click time for a schedule that runs once (see
    /// [`harlo_core::schedules::SOON`]).
    ScheduleSoon,
}

impl SettingChoice {
    /// Every choice, in the order the UI numbers them.
    pub const ALL: [Self; 28] = [
        Self::SignInMethod,
        Self::Appearance,
        Self::Contrast,
        Self::DiffColors,
        Self::Motion,
        Self::ChatWidth,
        Self::TextSize,
        Self::CodeSize,
        Self::ProjectColor,
        Self::ProjectSessions,
        Self::ScheduleWhen,
        Self::SignInAnswer(0),
        Self::SignInAnswer(1),
        Self::SignInAnswer(2),
        Self::SignInAnswer(3),
        Self::SignInAnswer(4),
        Self::SignInAnswer(5),
        Self::SignInAnswer(6),
        Self::SignInAnswer(7),
        Self::McpKind,
        Self::VoiceModel,
        Self::VoiceLanguage,
        Self::LocalEngine,
        Self::ScheduleDoes,
        Self::LocalContext,
        Self::TrayIcon,
        Self::PluginTab,
        Self::ScheduleSoon,
    ];

    /// The options, as Settings names them, in order.
    #[must_use]
    pub fn options(self) -> &'static [&'static str] {
        match self {
            Self::Appearance => &["System", "Light", "Dark"],
            Self::Contrast => &["Standard", "More"],
            Self::DiffColors => &["Green and red", "Blue and orange"],
            Self::Motion => &["Off", "Fast", "Normal", "Slow"],
            Self::ChatWidth => &["Narrow", "Normal", "Wide", "Full"],
            Self::TextSize => &["Small", "Normal", "Large", "Larger"],
            Self::CodeSize => &["Small", "Normal", "Large"],
            Self::TrayIcon => &["Colour", "White", "Black"],
            // None, then the server's colours.
            Self::ProjectColor => &[
                "None", "Orange", "Yellow", "Cyan", "Green", "Red", "Pink", "Blue", "Purple",
                "Gray",
            ],
            Self::ProjectSessions => &["Keep them", "Archive them"],
            Self::ScheduleWhen => &["Once", "Every", "Cron"],
            Self::ScheduleSoon => &[
                harlo_core::schedules::SOON[0].0,
                harlo_core::schedules::SOON[1].0,
                harlo_core::schedules::SOON[2].0,
                harlo_core::schedules::SOON[3].0,
            ],
            // Each form brings its own.
            Self::SignInAnswer(_) | Self::SignInMethod | Self::LocalEngine | Self::LocalContext => {
                &[]
            }
            Self::McpKind => &["A program", "An address"],
            Self::VoiceModel => &["Base", "Small"],
            Self::VoiceLanguage => &harlo_core::voice::LANGUAGE_NAMES,
            Self::PluginTab => &["Setup", "Permissions", "About"],
            Self::ScheduleDoes => &["A prompt", "A shell command", "Code"],
        }
    }
}

/// The time the stats cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Range {
    /// The last seven days.
    Week,
    /// The last thirty days.
    #[default]
    Month,
    /// Since the first session.
    All,
}

impl Range {
    /// How far back it reaches, or `None` for all time.
    fn span(self) -> Option<Duration> {
        /// Seconds in a day.
        const DAY: u64 = 24 * 60 * 60;
        match self {
            Self::Week => Some(Duration::from_secs(7 * DAY)),
            Self::Month => Some(Duration::from_secs(30 * DAY)),
            Self::All => None,
        }
    }
}

/// What a page loaded, or why it couldn't.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Load<T> {
    /// Not asked for yet.
    #[default]
    Idle,
    /// On its way.
    Loading,
    /// Here.
    Loaded(T),
    /// It failed, for this reason.
    Failed(String),
}

/// The server's set-up, each part loaded on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct SetUp {
    /// The model providers.
    pub providers: Result<Vec<Provider>, String>,
    /// The web search services.
    pub search: Result<Vec<WebSearch>, String>,
    /// The service the server's config chooses, or `random`; `None` when the
    /// first search asks, or the config couldn't be read.
    pub search_choice: Option<String>,
    /// The MCP servers.
    pub mcp: Result<Vec<McpServer>, String>,
}

/// Something that happened to the pages.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Open a page, or close it if it's open.
    Toggle(Sheet),
    /// Open Settings at a section, or close it if it's open there.
    Open(Section),
    /// Close the open page.
    Close,
    /// Show another section of Settings.
    Section(Section),
    /// Search Settings for this text; empty shows the section again.
    Query(String),
    /// Turn one of Harlo's own settings on or off.
    Switch(Setting),
    /// A field that's saved when it's left holds this so far.
    Typing(Field, String),
    /// Use the theme with this id while the window is in its mode.
    Theme(String),
    /// Something about importing a theme file.
    ThemeFile(super::ThemeFileEvent),
    /// Show a page under the section's own, or go back to the section's.
    Under(Option<Under>),
    /// Take option `.1` (counted from 0) of a choice.
    Choose(SettingChoice, usize),
    /// Make this the model new sessions use, in the server's global config.
    DefaultModel(ModelChoice),
    /// The computer's font families were read.
    SystemFonts(harlo_core::fonts::SystemFonts),
    /// Show the colour themes' licence on About, or hide it.
    ThemeLicence,
    /// Show the names a notification template fills in, or hide them.
    TemplateWords,
    /// Show the event sounds' licence on About, or hide it.
    SoundLicence,
    /// Show the model with this provider and id in the model menus, or
    /// hide it.
    ToggleModel(String, String),
    /// List every model on the Models page, or only those the model
    /// menus offer.
    AllModels,
    /// Have an event play this sound, from
    /// [`harlo_core::notifications::SOUNDS`], or none; it plays once as
    /// it's chosen.
    Sound(Kind, Option<&'static str>),
    /// Use this font family for the interface, or for code when `code`;
    /// empty for Harlo's own.
    Font {
        /// Whether it's the font for code, diffs and the terminal.
        code: bool,
        /// The family's name.
        family: String,
    },
    /// The model new sessions use was set, or why it couldn't be.
    DefaultModelSet(Result<(), String>),
    /// Something in Settings → Git.
    GitSettings(super::GitEvent),
    /// Something in Settings → Experimental.
    Experimental(super::ExperimentEvent),
    /// Something about a git hosting sign-in.
    Hosting(super::HostingEvent),
    /// Something in Settings → Schedules.
    Schedule(super::ScheduleEvent),
    /// Something about signing in to a model provider.
    Provider(super::ProviderEvent),
    /// Something about the saved approvals.
    Approval(super::ApprovalEvent),
    /// Something about the MCP servers.
    Mcp(super::McpEvent),
    /// Something happened to the other computers Harlo follows.
    Computer(super::ComputerEvent),
    /// Something happened in Settings → Messaging.
    Telegram(super::TelegramEvent),
    /// Starting at login was turned on (`true`) or off, or why it couldn't be.
    AutostartSet(Result<bool, String>),
    /// Open the setup guide at its first step.
    OpenSetup,
    /// Show this step of the guide.
    Step(Step),
    /// Go to the guide's next step, or finish it after the last.
    Next,
    /// Go back a step.
    Back,
    /// Git's setup on this computer arrived.
    Git(git::Setup),
    /// Save this text from a field.
    Text(Field, String),
    /// Send a test notification.
    TestNotice,
    /// Something done in Settings → Projects.
    Project(ProjectEvent),
    /// The name or email was saved as this, or why it couldn't be.
    IdentitySet(Identity, Result<String, String>),
    /// Show stats for another range.
    Range(Range),
    /// Stats arrived for load `serial`.
    Stats(u64, Result<Stats, String>),
    /// The set-up arrived for load `serial`.
    SetUp(u64, Box<SetUp>),
}

/// What Settings → Models lists: the models the model menus offer, until
/// the rest are asked for or searched.
#[derive(Debug, Default)]
pub struct ModelList {
    /// What the list is narrowed to.
    pub filter: String,
    /// Whether every model is listed, not only those the menus offer.
    pub all: bool,
    /// The models switched since the page opened, by key: one switched
    /// off stays listed, to be switched back on.
    pub touched: std::collections::HashSet<String>,
}

/// A page under a section of Settings: details the section's own page
/// only names, a row there leading to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Under {
    /// Every theme to choose from, and the ways to bring one's own.
    ThemeLibrary,
    /// One event's notification: whether it shows, its sound and words.
    Event(Kind),
    /// When notifications and sounds pause.
    QuietHours,
    /// The accounts on Git hosts, for pushing.
    GitHosting,
    /// The approvals saved with "Always allow".
    Approvals,
    /// The keys that move the window without a mouse.
    KeyboardNavigation,
    /// The keys of a session, the editor and the terminal.
    SessionShortcuts,
}

impl Under {
    /// Every such page, in the order their rows number them.
    pub const ALL: [Self; 10] = {
        [
            Self::ThemeLibrary,
            Self::Event(Kind::Finished),
            Self::Event(Kind::Approval),
            Self::Event(Kind::Asks),
            Self::Event(Kind::Failed),
            Self::QuietHours,
            Self::GitHosting,
            Self::Approvals,
            Self::KeyboardNavigation,
            Self::SessionShortcuts,
        ]
    };

    /// Its title.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::ThemeLibrary => "Theme library",
            Self::Event(Kind::Finished) => "Run finished",
            Self::Event(Kind::Approval) => "Approvals",
            Self::Event(Kind::Asks) => "Questions",
            Self::Event(Kind::Failed) => "Run failed",
            Self::QuietHours => "Quiet hours",
            Self::GitHosting => "Git hosting",
            Self::Approvals => "Saved approvals",
            Self::KeyboardNavigation => "Keyboard navigation",
            Self::SessionShortcuts => "Session shortcuts",
        }
    }

    /// The section whose page leads to it.
    #[must_use]
    pub fn section(self) -> Section {
        match self {
            Self::ThemeLibrary => Section::Appearance,
            Self::Event(_) | Self::QuietHours => Section::Notifications,
            Self::GitHosting => Section::Git,
            Self::Approvals => Section::Agents,
            Self::KeyboardNavigation | Self::SessionShortcuts => Section::Shortcuts,
        }
    }
}

/// The pages' state.
#[derive(Debug, Default)]
pub struct Sheets {
    /// The page shown, if any.
    pub open: Option<Sheet>,
    /// The section of Settings shown.
    pub section: Section,
    /// The page under the section's own that shows instead, if one does.
    pub under: Option<Under>,
    /// What Settings is searched for; empty when it isn't.
    pub query: String,
    /// The stats' range.
    pub range: Range,
    /// The stats.
    pub stats: Load<Stats>,
    /// The set-up.
    pub setup: Load<Box<SetUp>>,
    pub(crate) telegram: super::telegram::Telegram,
    /// What's typed in a field that's saved when it's left, until it is.
    typing: Option<(Field, String)>,
    /// Why the model new sessions use couldn't be set, if it couldn't.
    pub model_error: Option<String>,
    /// Why starting at login couldn't be changed, if it couldn't.
    pub autostart_error: Option<String>,
    /// Why a computer couldn't be added, if it couldn't.
    pub computer_error: Option<String>,
    /// The hosts the SSH config names, offered to follow.
    pub ssh_hosts: Vec<String>,
    /// The server on the computer followed, when it isn't this
    /// computer's and Harlo can update it.
    pub server_there: Option<harlo_core::ssh::Outdated>,
    /// The setup guide's step.
    pub step: Step,
    /// Git on this computer, for the guide.
    pub git: Load<git::Setup>,
    /// Why the name or email on commits couldn't be saved, if it couldn't.
    pub git_error: Option<String>,
    /// Why a notification setting couldn't be taken, if it couldn't.
    pub notice_error: Option<String>,
    /// Settings → Projects.
    pub projects: Projects,
    /// Settings → Git.
    pub git_settings: super::GitSettings,
    /// Git hosting sign-ins.
    pub hosting: super::HostingState,
    /// Settings → Schedules.
    pub schedules: super::Schedules,
    /// The model providers, and signing in to them.
    pub providers: super::Providers,
    /// The approvals the server saved for "Allow always".
    pub approvals: super::Approvals,
    /// The MCP servers' pages.
    pub mcp: super::McpServers,
    /// What the last theme import or export did, for Appearance to say.
    pub theme_file: Option<super::ThemeFileNote>,
    /// Whether About shows the colour themes' licence.
    pub theme_licence: bool,
    /// Whether Notifications lists the names its templates fill in.
    pub template_words: bool,
    /// Whether About shows the event sounds' licence.
    pub sound_licence: bool,
    /// What Settings → Models lists.
    pub model_list: ModelList,
    /// Settings → Memory.
    pub memory: super::Memory,
    /// Settings → Experimental.
    pub experiments: super::Experiments,
    /// Settings → Plugins.
    pub plugins: super::Plugins,
    /// Counts loads, so a late answer to an older one is dropped.
    serial: u64,
}

impl Sheets {
    /// The number of the latest load: the stats or setup that answers it
    /// carries it, and older answers are dropped.
    #[must_use]
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Drops what the pages know of the server being left: the next one
    /// may be long in answering, or never answer.
    pub(super) fn leave_server(&mut self) {
        // Its answers still on their way are to an older load, too.
        self.serial += 1;
        self.stats = Load::default();
        self.setup = Load::default();
        self.model_error = None;
        self.model_list = ModelList::default();
        self.providers = super::Providers::default();
        self.approvals = super::Approvals::default();
        self.mcp = super::McpServers::default();
        self.plugins = super::Plugins::default();
        self.schedules = super::Schedules::default();
        self.server_there = None;
    }
}

impl Event {
    /// Whether it takes the user from the fields that show.
    fn leaves_page(&self) -> bool {
        matches!(
            self,
            Self::Toggle(_)
                | Self::Open(_)
                | Self::Close
                | Self::Section(_)
                | Self::Query(_)
                | Self::Under(_)
                | Self::OpenSetup
                | Self::Step(_)
                | Self::Next
                | Self::Back
                | Self::Project(super::ProjectEvent::Pick(_) | super::ProjectEvent::Open(_))
        )
    }
}

impl App {
    /// Applies something that happened to the pages, and checks the Claude
    /// subscription when Providers comes into view.
    pub(super) fn sheet_event(&mut self, event: Event) -> Task<Message> {
        let models_shown = |app: &Self| match app.sheets.open {
            Some(Sheet::Settings) => app.sheets.section == Section::Providers,
            Some(Sheet::Setup) => app.sheets.step == Step::Providers,
            _ => false,
        };
        let before = models_shown(self);
        let guiding = self.sheets.open == Some(Sheet::Setup);
        // (A field that goes away with the keyboard in it doesn't say so.)
        let typed = if event.leaves_page() {
            self.take_typed()
        } else {
            Task::none()
        };
        let mut task = Task::batch([typed, self.apply_sheet(event)]);
        if !self.memory_settings() && !self.sheets.memory.in_panel() {
            self.sheets.memory.close_editor();
        }
        // However the guide closes, it's done with until asked for again.
        if guiding && self.sheets.open != Some(Sheet::Setup) && !self.preferences.setup_done {
            self.preferences.setup_done = true;
            task = Task::batch([task, self.save_preferences()]);
        }
        if models_shown(self) && !before {
            return Task::batch([task, self.check_claude()]);
        }
        task
    }

    #[expect(clippy::too_many_lines, reason = "one short arm per event")]
    fn apply_sheet(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Toggle(sheet) if self.sheets.open == Some(sheet) => self.sheets.open = None,
            Event::Toggle(sheet) => {
                self.sheets.open = Some(sheet);
                return match sheet {
                    Sheet::Stats => self.load_stats(),
                    Sheet::Settings => self.reopen_settings(),
                    Sheet::Setup => self.open_setup(),
                };
            }
            Event::Open(section)
                if self.sheets.open == Some(Sheet::Settings)
                    && self.sheets.section == section
                    && self.sheets.query.is_empty() =>
            {
                self.sheets.open = None;
            }
            Event::Open(section) => {
                // Loads what the section shows, as picking it does.
                let load = self.show_section(section);
                if self.sheets.open != Some(Sheet::Settings) {
                    self.sheets.open = Some(Sheet::Settings);
                    return Task::batch([self.open_settings(), load]);
                }
                return load;
            }
            Event::Close => {
                self.sheets.open = None;
                // A Remove pressed once doesn't wait for the next time.
                self.sheets.plugins.removing = false;
                // A menu opened from the sheet goes with it.
                self.picker = None;
            }
            Event::Section(section) => return self.show_section(section),
            Event::Query(query) => return self.query_settings(query),
            Event::Switch(setting) => return self.flip(setting),
            Event::GitSettings(event) => return self.git_event(event),
            Event::Experimental(event) => return self.experiment_event(event),
            Event::Hosting(event) => return self.hosting_event(event),
            Event::Schedule(event) => return self.schedule_event(event),
            Event::Provider(event) => return self.provider_event(event),
            Event::Approval(event) => return self.approval_event(event),
            Event::Mcp(event) => return self.mcp_event(event),
            Event::Computer(event) => return self.computer_event(event),
            Event::Telegram(event) => return self.telegram_event(event),
            Event::AutostartSet(result) => match (result, self.autostart.as_mut()) {
                (Ok(on), Some(autostart)) => {
                    autostart.on = on;
                    self.sheets.autostart_error = None;
                }
                (Err(why), _) => self.sheets.autostart_error = Some(why),
                (Ok(_), None) => {}
            },
            Event::Theme(id) => return self.pick_theme(id),
            Event::DefaultModel(model) => return self.set_default_model(&model),
            event @ (Event::SystemFonts(_)
            | Event::Font { .. }
            | Event::ThemeFile(_)
            | Event::Under(_)
            | Event::ThemeLicence
            | Event::TemplateWords
            | Event::SoundLicence
            | Event::Sound(..)
            | Event::AllModels
            | Event::ToggleModel(..)) => {
                return self.look_event(event);
            }
            Event::DefaultModelSet(result) => self.default_model_set(result),
            Event::Choose(choice, option) => return self.choose_option(choice, option),
            event @ (Event::OpenSetup
            | Event::Step(_)
            | Event::Next
            | Event::Back
            | Event::Git(_)
            | Event::IdentitySet(..)) => return self.apply_guide(event),
            Event::Text(field, value) => {
                self.sheets.typing.take_if(|(typing, _)| *typing == field);
                return self.take_text(field, &value);
            }
            Event::Typing(field, text) => {
                let left = self.sheets.typing.take_if(|(typing, _)| *typing != field);
                self.sheets.typing = Some((field, text));
                if let Some((field, text)) = left {
                    return self.take_text(field, &text);
                }
            }
            Event::TestNotice => return self.test_notice(),
            Event::Project(event) => return self.project_event(event),
            Event::Range(range) => {
                self.sheets.range = range;
                return self.load_stats();
            }
            Event::Stats(serial, result) if serial == self.sheets.serial => {
                self.sheets.stats = result.map_or_else(Load::Failed, Load::Loaded);
            }
            Event::SetUp(serial, setup) if serial == self.sheets.serial => {
                let connecting = setup.mcp.as_ref().is_ok_and(|servers| {
                    servers
                        .iter()
                        .any(|s| s.status == harlo_core::server::McpStatus::Pending)
                });
                self.sheets.setup = Load::Loaded(setup);
                if connecting {
                    // Shows each server once it has connected or failed.
                    return super::mcp::settle();
                }
            }
            Event::Stats(..) | Event::SetUp(..) => {}
        }
        Task::none()
    }

    /// Updates the search, refreshing Messaging when its page comes back.
    fn query_settings(&mut self, query: String) -> Task<Message> {
        let searching = !self.sheets.query.is_empty();
        self.sheets.query = query;
        if searching && self.sheets.showing_messaging() {
            return self.load_telegram();
        }
        Task::none()
    }

    /// Shows Settings' `section`, loading what the server keeps for it.
    fn show_section(&mut self, section: Section) -> Task<Message> {
        self.sheets.section = section;
        self.sheets.under = None;
        self.sheets.query.clear();
        // The server keeps them: they may have changed since.
        match section {
            Section::Schedules => {
                Task::batch([self.load_schedules(), self.load_schedule_telegram()])
            }
            Section::Messaging => self.load_telegram(),
            Section::Models => {
                self.sheets.model_list = ModelList::default();
                self.load_setup()
            }
            Section::Agents => self.load_approvals(),
            Section::Experimental => self.load_experiments(),
            Section::Server => self.load_ssh_hosts(),
            Section::LocalModels => self.look(),
            Section::Phone => self.phone_event(super::PhoneEvent::Changed),
            Section::Mcp => {
                self.sheets.mcp.view = super::McpView::List;
                Task::batch([self.load_mcp(), self.load_setup()])
            }
            Section::Plugins => {
                self.sheets.plugins.shown = None;
                self.sheets.plugins.removing = false;
                self.sheets.plugins.done = None;
                self.sheets.plugins.error = None;
                self.load_plugins()
            }
            Section::Tools => Task::batch([self.load_mcp(), self.load_setup()]),
            Section::Memory => self.load_memory(),
            Section::Desktop => Task::batch([
                super::desktop_agents::check_access(),
                self.load_session_config(),
            ]),
            // The sound system's: for the name of its default microphone.
            Section::Voice => self.list_microphones(),
            Section::Appearance => {
                self.sheets.theme_file = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Keeps the computer's font families once read, takes a chosen font,
    /// or shows or hides the colour themes' licence or the template names.
    fn look_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::ThemeFile(event) => self.theme_file_event(event),
            Event::Under(under) => {
                if let Some(under) = under {
                    self.sheets.section = under.section();
                }
                self.sheets.under = under;
                Task::none()
            }
            Event::ThemeLicence => {
                self.sheets.theme_licence = !self.sheets.theme_licence;
                Task::none()
            }
            Event::TemplateWords => {
                self.sheets.template_words = !self.sheets.template_words;
                Task::none()
            }
            Event::ToggleModel(provider, id) => {
                let shown = self.model_shown(&provider, &id);
                let key = harlo_core::model_menu::key(&provider, &id);
                self.sheets.model_list.touched.insert(key.clone());
                self.preferences.models.insert(key, !shown);
                self.save_preferences()
            }
            Event::AllModels => {
                self.sheets.model_list.all = !self.sheets.model_list.all;
                Task::none()
            }
            Event::SoundLicence => {
                self.sheets.sound_licence = !self.sheets.sound_licence;
                Task::none()
            }
            Event::Sound(kind, sound) => {
                // Chosen from a menu, which closes.
                self.picker = None;
                self.preferences.notifications.sounds.set(kind, sound);
                let preview = sound.map_or_else(Task::none, |sound| self.play(sound));
                Task::batch([preview, self.save_preferences()])
            }
            Event::SystemFonts(fonts) => {
                self.system_fonts = Some(fonts);
                let Some(picker) = self.picker else {
                    return Task::none();
                };
                self.picker_index = crate::model::items(self, picker)
                    .iter()
                    .position(|item| item.selected)
                    .unwrap_or(0);
                self.reveal_highlight()
            }
            Event::Font { code, family } => {
                if code {
                    self.preferences.code_font = family;
                } else {
                    self.preferences.interface_font = family;
                }
                self.save_preferences()
            }
            _ => Task::none(),
        }
    }

    /// Flips a switch: Harlo's own preference, starting at login, or
    /// The server's snapshots.
    fn flip(&mut self, setting: Setting) -> Task<Message> {
        match setting {
            Setting::StartAtLogin => return self.toggle_autostart(),
            Setting::Snapshots => return self.git_event(super::GitEvent::ToggleSnapshots),
            Setting::Automations => {
                return self.schedule_event(super::ScheduleEvent::ToggleAllowed);
            }
            Setting::Notes => return self.memory_event(super::MemoryEvent::Toggle),
            Setting::ShownProjectNotes => return self.toggle_project_memory(),
            Setting::ProjectNotes => return self.memory_event(super::MemoryEvent::ToggleProject),
            Setting::Sandbox => {
                return self.approval_event(super::ApprovalEvent::ToggleSandbox);
            }
            Setting::HideSecrets => {
                return self.approval_event(super::ApprovalEvent::ToggleSecrets);
            }
            Setting::SpendingLimit => {
                return self.approval_event(super::ApprovalEvent::ToggleLimit);
            }
            Setting::HiddenDesktop => {
                return self.approval_event(super::ApprovalEvent::ToggleHiddenDesktop);
            }
            Setting::Experiment(experiment) => {
                return self.experiment_event(super::ExperimentEvent::Toggle(experiment));
            }
            Setting::KeepInTray => {
                self.preferences.keep_in_tray = !self.preferences.keep_in_tray;
            }
            Setting::ReopenTabs => {
                self.preferences.reopen_tabs = !self.preferences.reopen_tabs;
            }
            Setting::Glass => self.preferences.glass = !self.preferences.glass,
            Setting::Browser => {
                return Task::batch([self.toggle_browser(), self.save_preferences()]);
            }
            Setting::BrowserAgents => {
                self.preferences.browser_agents = !self.preferences.browser_agents;
                return Task::batch([self.offer_browser(), self.save_preferences()]);
            }
            Setting::DesktopAgents => {
                self.preferences.desktop_agents = !self.preferences.desktop_agents;
                return Task::batch([self.offer_desktop(), self.save_preferences()]);
            }
            // Phone access and the relay start or stop after this update.
            Setting::Phone => {
                self.retry_phone();
                return self.switch_phone(|s| s.on = !s.on);
            }
            Setting::PhoneRelay => return self.switch_phone(|s| s.relay = !s.relay),
            Setting::CheckUpdates => {
                self.preferences.check_updates = !self.preferences.check_updates;
            }
            setting => self.switch_notice(setting),
        }
        self.save_preferences()
    }

    /// Saves what's typed in a field that wasn't left yet, as its page or
    /// the window goes.
    pub(super) fn take_typed(&mut self) -> Task<Message> {
        match self.sheets.typing.take() {
            Some((field, text)) => self.take_text(field, &text),
            None => Task::none(),
        }
    }

    /// Takes the text saved from a field.
    fn take_text(&mut self, field: Field, value: &str) -> Task<Message> {
        match field {
            Field::Identity(identity) => self.set_identity(identity, value),
            Field::ProjectName => self.set_project_text(true, value),
            Field::StartCommand => self.set_project_text(false, value),
            Field::NewWorktree => self.make_worktree(value),
            Field::GitLabHost | Field::ForgejoHost | Field::ForgejoToken => {
                self.hosting_text(field, value)
            }
            Field::ScheduleName
            | Field::ScheduleTime
            | Field::SchedulePrompt
            | Field::ScheduleZone => self.schedule_text(field, value),
            Field::ScheduleTelegramChat
            | Field::ScheduleTelegramLabel
            | Field::ScheduleTelegramUrl => self.schedule_telegram_text(field, value),
            Field::SignInKey | Field::SignInCode | Field::SignInAnswer(_) => {
                self.provider_text(field, value)
            }
            Field::McpName | Field::McpCommand | Field::McpUrl => self.mcp_text(field, value),
            Field::Computer => self.add_computer(value),
            Field::PluginSource => self.plugin_event(super::PluginEvent::Add(value.to_owned())),
            Field::PluginSetting(at) => {
                self.plugin_event(super::PluginEvent::Fill(usize::from(at), value.to_owned()))
            }
            Field::TaskInput(at) => {
                self.plugin_event(super::PluginEvent::Type(usize::from(at), value.to_owned()))
            }
            Field::ModelFilter => {
                value.clone_into(&mut self.sheets.model_list.filter);
                Task::none()
            }
            Field::LocalSearch => self.local_event(super::LocalEvent::Search(value.to_owned())),
            Field::SpendingLimit => {
                self.approval_event(super::ApprovalEvent::LimitTyped(value.to_owned()))
            }
            Field::QuietFrom | Field::QuietTo | Field::Title(_) | Field::Message(_) => {
                self.set_notice_text(field, value)
            }
        }
    }

    /// The global config folder (`~/.config/harlo`), when Harlo may
    /// change it: only for the server on this computer, which reads it.
    #[must_use]
    pub fn global_config(&self) -> Option<&Path> {
        matches!(self.location, Location::Local)
            .then_some(self.config_folder.as_deref())
            .flatten()
    }

    /// Sets `model` as the one new sessions use, in the server's global
    /// config, off the UI thread. Once it's written, the models load
    /// again.
    fn set_default_model(&mut self, model: &ModelChoice) -> Task<Message> {
        let Some(folder) = self.global_config().map(Path::to_path_buf) else {
            return Task::none();
        };
        self.sheets.model_error = None;
        let id = format!("{}/{}", model.provider_id, model.id);
        Task::perform(config::set_model_later(folder, Some(id)), |result| {
            Message::Sheet(Event::DefaultModelSet(
                result.map_err(|e| format!("Couldn't change harlo.json: {e}")),
            ))
        })
    }

    /// The default model is written, or why not. The server rereads the
    /// file on its next request, so the models load again to show it.
    fn default_model_set(&mut self, result: Result<(), String>) {
        if result.is_ok() {
            self.forget_catalogs();
        }
        self.sheets.model_error = result.err();
    }

    /// Turns a notification setting on or off.
    fn switch_notice(&mut self, setting: Setting) {
        let notices = &mut self.preferences.notifications;
        let flag = match setting {
            Setting::Notify => &mut notices.enabled,
            Setting::NotifyFocused => &mut notices.while_focused,
            Setting::NotifyOn(kind) => &mut notices.template_mut(kind).on,
            Setting::NotifyLimits => &mut notices.limits,
            Setting::Quiet => &mut notices.quiet.on,
            Setting::QuietQuestions => &mut notices.quiet.questions,
            Setting::ReopenTabs
            | Setting::Glass
            | Setting::StartAtLogin
            | Setting::KeepInTray
            | Setting::Snapshots
            | Setting::Automations
            | Setting::Phone
            | Setting::PhoneRelay
            | Setting::Notes
            | Setting::ProjectNotes
            | Setting::ShownProjectNotes
            | Setting::Sandbox
            | Setting::HideSecrets
            | Setting::SpendingLimit
            | Setting::Experiment(_)
            | Setting::Browser
            | Setting::BrowserAgents
            | Setting::DesktopAgents
            | Setting::HiddenDesktop
            | Setting::CheckUpdates => {
                return;
            }
        };
        *flag = !*flag;
    }

    /// Takes a quiet hour's time or a template from its field.
    fn set_notice_text(&mut self, field: Field, value: &str) -> Task<Message> {
        let notices = &mut self.preferences.notifications;
        self.sheets.notice_error = None;
        match field {
            Field::QuietFrom | Field::QuietTo => {
                let Some(minute) = notify::parse_clock(value) else {
                    self.sheets.notice_error = Some(format!(
                        "“{}” isn't a time; use one like 22:00.",
                        value.trim()
                    ));
                    return Task::none();
                };
                if field == Field::QuietFrom {
                    notices.quiet.from = minute;
                } else {
                    notices.quiet.to = minute;
                }
            }
            Field::Title(kind) => value
                .trim()
                .clone_into(&mut notices.template_mut(kind).title),
            Field::Message(kind) => value
                .trim()
                .clone_into(&mut notices.template_mut(kind).message),
            Field::Identity(_)
            | Field::ProjectName
            | Field::StartCommand
            | Field::NewWorktree
            | Field::GitLabHost
            | Field::ForgejoHost
            | Field::ForgejoToken
            | Field::ScheduleName
            | Field::ScheduleTime
            | Field::SchedulePrompt
            | Field::ScheduleZone
            | Field::ScheduleTelegramChat
            | Field::ScheduleTelegramLabel
            | Field::ScheduleTelegramUrl
            | Field::SignInKey
            | Field::SignInCode
            | Field::SignInAnswer(_)
            | Field::McpName
            | Field::McpCommand
            | Field::McpUrl
            | Field::ModelFilter
            | Field::Computer
            | Field::PluginSource
            | Field::PluginSetting(_)
            | Field::TaskInput(_)
            | Field::LocalSearch
            | Field::SpendingLimit => {
                return Task::none();
            }
        }
        self.save_preferences()
    }

    /// Uses the theme `id` while the window is in its mode.
    pub(super) fn pick_theme(&mut self, id: String) -> Task<Message> {
        let Some(mode) = self.themes.iter().find(|t| t.id == id).map(|t| t.mode) else {
            return Task::none();
        };
        match mode {
            Mode::Dark => self.preferences.dark_theme = id,
            Mode::Light => self.preferences.light_theme = id,
        }
        // A fixed appearance turns to the theme picked, so it shows; System
        // keeps following the desktop.
        if self.preferences.appearance != Appearance::System {
            self.preferences.appearance = match mode {
                Mode::Dark => Appearance::Dark,
                Mode::Light => Appearance::Light,
            };
        }
        self.retheme();
        self.save_preferences()
    }

    /// Applies something that happened in the setup guide.
    fn apply_guide(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::OpenSetup => return self.open_setup(),
            Event::Step(step) => self.sheets.step = step,
            Event::Next => match Step::ALL.get(self.sheets.step.index() + 1) {
                Some(next) => self.sheets.step = *next,
                None => self.sheets.open = None,
            },
            Event::Back => {
                if let Some(back) = self.sheets.step.index().checked_sub(1) {
                    self.sheets.step = Step::ALL[back];
                }
            }
            Event::Git(setup) => self.sheets.git = Load::Loaded(setup),
            Event::IdentitySet(identity, result) => match result {
                Ok(value) => {
                    self.sheets.git_error = None;
                    if let Load::Loaded(setup) = &mut self.sheets.git {
                        match identity {
                            Identity::Name => setup.name = value,
                            Identity::Email => setup.email = value,
                        }
                    }
                }
                Err(why) => self.sheets.git_error = Some(why),
            },
            _ => {}
        }
        Task::none()
    }

    /// Takes option `option` of `choice`: Harlo's look, or a choice on a
    /// project, schedule or sign-in page.
    fn choose_option(&mut self, choice: SettingChoice, option: usize) -> Task<Message> {
        if choice == SettingChoice::VoiceLanguage {
            // Chosen from a menu, which closes.
            self.picker = None;
        }
        match choice {
            SettingChoice::ProjectColor => {
                let color = option.checked_sub(1);
                self.project_event(ProjectEvent::Color(color))
            }
            SettingChoice::ProjectSessions => {
                self.project_event(ProjectEvent::Archive(option == 1))
            }
            SettingChoice::SignInAnswer(at) => {
                self.provider_event(super::ProviderEvent::Choose(usize::from(at), option))
            }
            SettingChoice::SignInMethod => {
                let Some(at) = self
                    .sheets
                    .providers
                    .methods()
                    .get(option)
                    .map(|(at, _)| *at)
                else {
                    return Task::none();
                };
                self.provider_event(super::ProviderEvent::Method(at))
            }
            SettingChoice::McpKind => {
                self.sheets.mcp.local = option == 0;
                Task::none()
            }
            SettingChoice::PluginTab => {
                let page = &mut self.sheets.plugins;
                page.picked_tab = super::PluginTab::ALL.get(option).copied();
                // What the last step did belongs to the tab it was taken on.
                page.done = None;
                page.error = None;
                page.said_at = None;
                Task::none()
            }
            SettingChoice::ScheduleWhen => {
                if let Some(&when) = harlo_core::schedules::When::ALL.get(option) {
                    self.sheets.schedules.draft.when = when;
                    self.sheets.schedules.timing = Load::Idle;
                }
                Task::none()
            }
            SettingChoice::ScheduleSoon => {
                if let Some((_, time)) = harlo_core::schedules::SOON.get(option) {
                    let page = &mut self.sheets.schedules;
                    (*time).clone_into(&mut page.draft.time);
                    page.error = None;
                    return self.schedule_event(super::ScheduleEvent::Preview);
                }
                Task::none()
            }
            SettingChoice::ScheduleDoes => {
                if let Some(&does) = harlo_core::schedules::Does::ALL.get(option) {
                    self.sheets.schedules.draft.does = does;
                }
                Task::none()
            }
            SettingChoice::LocalContext => self.local_event(super::LocalEvent::Context(option)),
            SettingChoice::LocalEngine => {
                if !self.choose(choice, option) {
                    return Task::none();
                }
                Task::batch([self.save_preferences(), self.local_engine_chosen()])
            }
            _ => {
                if self.choose(choice, option) {
                    self.retheme();
                    return self.save_preferences();
                }
                Task::none()
            }
        }
    }

    /// Opens the setup guide at its first step, and reads what it shows.
    fn open_setup(&mut self) -> Task<Message> {
        self.sheets.open = Some(Sheet::Setup);
        self.sheets.step = Step::Providers;
        Task::batch([self.load_git(), self.load_setup()])
    }

    /// Reopens the previous section, reloading project-specific notes if visible.
    fn reopen_settings(&mut self) -> Task<Message> {
        self.sheets.query.clear();
        let open = self.open_settings();
        match self.sheets.section {
            Section::Memory => Task::batch([open, self.load_memory()]),
            Section::Schedules => Task::batch([open, self.load_schedule_telegram()]),
            Section::Messaging => Task::batch([open, self.load_telegram()]),
            Section::Desktop => Task::batch([
                open,
                super::desktop_agents::check_access(),
                self.load_session_config(),
            ]),
            _ => open,
        }
    }

    /// Reads what Settings shows from the server and this computer.
    fn open_settings(&mut self) -> Task<Message> {
        Task::batch([self.load_git(), self.load_setup(), self.load_schedules()])
    }

    /// Saves `value` as the name or email on commits, in git's global
    /// config, off the UI thread.
    fn set_identity(&mut self, identity: Identity, value: &str) -> Task<Message> {
        let value = value.trim().to_owned();
        if let Load::Loaded(setup) = &self.sheets.git {
            let current = match identity {
                Identity::Name => &setup.name,
                Identity::Email => &setup.email,
            };
            if *current == value {
                return Task::none();
            }
        }
        self.sheets.git_error = None;
        let global = self.git_config.clone();
        Task::perform(
            async move {
                let result = global.set(identity, &value).await;
                result
                    .map(|()| value)
                    .map_err(|e| format!("Couldn't save it: {e}"))
            },
            move |result| Message::Sheet(Event::IdentitySet(identity, result)),
        )
    }

    /// Turns starting at login on or off, off the UI thread.
    fn toggle_autostart(&mut self) -> Task<Message> {
        let Some(Autostart {
            folder,
            program,
            on,
        }) = self.autostart.clone()
        else {
            return Task::none();
        };
        Task::perform(autostart::set_later(folder, program, !on), move |result| {
            Message::Sheet(Event::AutostartSet(
                result
                    .map(|()| !on)
                    .map_err(|e| format!("Couldn't change the autostart entry: {e}")),
            ))
        })
    }

    /// Saves Harlo's own settings, off the UI thread; a failed save keeps
    /// them for this run, and the next change tries again.
    pub(super) fn save_preferences(&self) -> Task<Message> {
        match self.store.clone() {
            Some(store) => {
                Task::future(store.save_preferences_later(self.preferences.clone())).discard()
            }
            None => Task::none(),
        }
    }

    /// Asks for the stats over the chosen range.
    fn load_stats(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            self.sheets.stats = Load::Failed("Not connected to Harlo's server yet.".to_owned());
            return Task::none();
        };
        self.sheets.serial += 1;
        let serial = self.sheets.serial;
        if !matches!(self.sheets.stats, Load::Loaded(_)) {
            self.sheets.stats = Load::Loading;
        }
        let from = self.sheets.range.span().and_then(|span| {
            let since = self
                .now
                .checked_sub(span)?
                .duration_since(UNIX_EPOCH)
                .ok()?;
            u64::try_from(since.as_millis()).ok()
        });
        Task::future(async move {
            let result = client.stats(from).await.map_err(|e| e.to_string());
            Message::Sheet(Event::Stats(serial, result))
        })
    }

    /// Asks for the server's set-up in the current folder.
    pub(super) fn load_setup(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            self.sheets.setup = Load::Failed("Not connected to Harlo's server yet.".to_owned());
            return Task::none();
        };
        self.sheets.serial += 1;
        let serial = self.sheets.serial;
        if !matches!(self.sheets.setup, Load::Loaded(_)) {
            self.sheets.setup = Load::Loading;
        }
        let folder = self.folder();
        let setup = Task::future(async move {
            let text = |e: harlo_core::server::Error| e.to_string();
            let (providers, search, choice, mcp) = futures_util::join!(
                client.providers(&folder),
                client.web_search(&folder),
                client.web_search_choice(&folder),
                client.mcp_servers(&folder),
            );
            let setup = SetUp {
                providers: providers.map_err(text),
                search: search.map_err(text),
                search_choice: choice.ok().flatten(),
                mcp: mcp.map_err(text),
            };
            Message::Sheet(Event::SetUp(serial, Box::new(setup)))
        });
        Task::batch([setup, self.load_providers()])
    }
}
