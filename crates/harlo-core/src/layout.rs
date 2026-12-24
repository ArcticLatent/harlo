//! The window's saved layout, Harlo's own settings and the notes, kept in a
//! small SQLite database.
//!
//! The layout covers the project folders in the sidebar, which panels and
//! lists are open and how big the user made them, and the open tabs for
//! each server. The preferences are what the user chose in Settings that
//! belongs to the window rather than to the server. Both are saved after
//! each change, off the UI thread, and read once at start. Notes are kept one
//! per folder on each server.

// Rust guideline compliant 2026-10-09

use std::backtrace::Backtrace;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::theme::{Contrast, DiffColors};

/// The row the layout is stored under.
const LAYOUT_KEY: &str = "layout";

/// The row the preferences are stored under.
const PREFERENCES_KEY: &str = "preferences";

/// The message being written, in the settings table.
const DRAFT_KEY: &str = "draft";

/// Harlo's own settings, as the user chose them in Settings.
///
/// Settings that belong to the server aren't here; Harlo reads and
/// changes those through the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent on/off settings, each its own switch, saved as they are"
)]
pub struct Preferences {
    /// Whether the sessions open when Harlo last closed open again.
    pub reopen_tabs: bool,
    /// Whether closing the window leaves Harlo running in the tray, when
    /// the desktop shows one.
    pub keep_in_tray: bool,
    /// How Harlo's icon in the tray is drawn.
    pub tray_icon: TrayIcon,
    /// Whether the setup guide was finished or skipped, so it no longer
    /// opens on its own at start.
    pub setup_done: bool,
    /// Desktop notifications.
    pub notifications: crate::notifications::Notifications,
    /// The theme shown while the window is dark, by its id, such as
    /// `harlo-dark` or `gruvbox-dark-medium`.
    pub dark_theme: String,
    /// The theme shown while the window is light, by its id.
    pub light_theme: String,
    /// Whether these preferences were saved since Harlo's own themes
    /// became the ones it starts with. Earlier ones still name the themes
    /// it started with then; [`Store::load_preferences`] moves those on,
    /// once.
    #[serde(default)]
    pub own_themes: bool,
    /// Whether the dark or the light theme shows.
    pub appearance: Appearance,
    /// How strongly text stands out from the background.
    pub contrast: Contrast,
    /// The colours added and removed lines take in diffs.
    pub diff_colors: DiffColors,
    /// How fast panels slide and new things fade in, or not at all.
    pub motion: Speed,
    /// How wide the chat's column gets.
    pub chat_width: ChatWidth,
    /// The size of the interface's and the chat's text.
    pub text_size: TextSize,
    /// The size of code, diffs and the terminal.
    pub code_size: TextSize,
    /// Whether menus and dialogs are translucent, blurring what's under them.
    pub glass: bool,
    /// Whether the browser beside the chat is on.
    pub browser: bool,
    /// Whether agents can use it, once the person allows a site.
    pub browser_agents: bool,
    /// Whether agents can use the desktop's apps, once the person allows
    /// each one.
    pub desktop_agents: bool,
    /// The interface's font family; empty for Harlo's own.
    pub interface_font: String,
    /// The family for code, diffs and the terminal; empty for Harlo's own
    /// monospaced font.
    pub code_font: String,
    /// The model new sessions in a project start with, as
    /// `provider/model`, by the project's folder; kept here, not on the
    /// server.
    pub project_models: BTreeMap<String, String>,
    /// Models shown in (true) or hidden from (false) the model menus, by
    /// [`crate::model_menu::key`]; others follow
    /// [`crate::model_menu::shown_by_default`].
    pub models: BTreeMap<String, bool>,
    /// The model that writes commit messages, as `provider/model`; `None`
    /// leaves it to the server's default model.
    pub commit_model: Option<String>,
    /// The GitLab server git signs in to, as typed; empty for gitlab.com.
    pub gitlab_host: String,
    /// The Forgejo server, as typed; empty for codeberg.org.
    pub forgejo_host: String,
    /// The Forgejo sign-in made here, as `host account`: Forgejo has no
    /// tool that says who is signed in.
    pub forgejo_account: Option<String>,
    /// The Whisper model dictation uses, by name ("base" or "small").
    pub voice_model: String,
    /// The language dictation listens for, as Whisper's code, or "auto".
    pub voice_language: String,
    /// The microphone dictation records, as the sound system calls it;
    /// empty for the system's default one.
    pub voice_microphone: String,
    /// The engine Settings → Local models shows, by its ID, such as
    /// "ollama" or "vllm".
    pub local_engine: String,
    /// Other computers whose Harlo server Harlo follows over SSH, each as
    /// what follows `ssh` to reach it.
    pub computers: Vec<String>,
    /// Whether paired phones can reach Harlo while it runs.
    pub phone: bool,
    /// Whether Harlo is on the relay too, so phones reach it from anywhere
    /// and get notifications.
    pub phone_relay: bool,
    /// Whether notifications to paired phones are held back for now.
    pub phone_paused: bool,
    /// The provider the usage meter shows whatever is used, by the
    /// server's ID; empty to follow the provider used last.
    pub meter_pin: String,
    /// The provider a session used last, by the server's ID.
    pub meter_last: String,
    /// Whether Harlo looks for a new version of itself, when it was
    /// installed from a package or an AppImage.
    pub check_updates: bool,
    /// The newest version a notification already announced, so each is
    /// announced once.
    pub update_announced: String,
}

/// The themes Harlo started with before its own: preferences saved then
/// name them whether or not they were chosen.
const EARLIER_DARK: &str = "kanagawa-dragon";
/// See [`EARLIER_DARK`].
const EARLIER_LIGHT: &str = "github";

impl Preferences {
    /// Moves preferences saved before Harlo's own themes became the ones
    /// it starts with on to them, once.
    ///
    /// Only the themes it started with then are replaced: one that was
    /// chosen stays, and so does either of them chosen again afterwards.
    fn start_with_own_themes(&mut self) {
        if self.own_themes {
            return;
        }
        self.own_themes = true;
        if self.dark_theme == EARLIER_DARK {
            crate::theme::DEFAULT_DARK.clone_into(&mut self.dark_theme);
        }
        if self.light_theme == EARLIER_LIGHT {
            crate::theme::DEFAULT_LIGHT.clone_into(&mut self.light_theme);
        }
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            reopen_tabs: true,
            keep_in_tray: true,
            tray_icon: TrayIcon::default(),
            setup_done: false,
            notifications: crate::notifications::Notifications::default(),
            dark_theme: crate::theme::DEFAULT_DARK.to_owned(),
            light_theme: crate::theme::DEFAULT_LIGHT.to_owned(),
            own_themes: true,
            appearance: Appearance::System,
            contrast: Contrast::Standard,
            diff_colors: DiffColors::GreenRed,
            motion: Speed::Normal,
            chat_width: ChatWidth::Normal,
            text_size: TextSize::Normal,
            code_size: TextSize::Normal,
            glass: false,
            browser: false,
            browser_agents: false,
            desktop_agents: false,
            interface_font: String::new(),
            code_font: String::new(),
            project_models: BTreeMap::new(),
            models: BTreeMap::new(),
            commit_model: None,
            gitlab_host: String::new(),
            forgejo_host: String::new(),
            forgejo_account: None,
            voice_model: crate::voice::Model::Base.name().to_owned(),
            voice_language: "auto".to_owned(),
            voice_microphone: String::new(),
            local_engine: crate::local_models::Engine::Ollama.id().to_owned(),
            computers: Vec::new(),
            phone: false,
            phone_relay: false,
            phone_paused: false,
            meter_pin: String::new(),
            meter_last: String::new(),
            check_updates: true,
            update_announced: String::new(),
        }
    }
}

/// Whether the dark or the light theme shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    /// Light or dark as the desktop is.
    #[default]
    System,
    /// Always the light theme.
    Light,
    /// Always the dark theme.
    Dark,
}

/// How fast motion runs: panels sliding, new things fading in, work
/// breathing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    /// No motion: everything changes at once, and nothing breathes.
    Off,
    /// Quicker than usual.
    Fast,
    /// As designed.
    #[default]
    Normal,
    /// Slower than usual.
    Slow,
}

impl Speed {
    /// How long motion takes, as a share of its designed length.
    #[must_use]
    pub fn factor(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Fast => FAST_MOTION,
            Self::Normal => 1.0,
            Self::Slow => SLOW_MOTION,
        }
    }
}

/// How long fast motion takes, as a share of its designed length.
const FAST_MOTION: f32 = 0.6;

/// How long slow motion takes, as a share of its designed length.
const SLOW_MOTION: f32 = 1.6;

/// How wide the chat's column gets in a wide window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatWidth {
    /// Short lines, 640 pixels at most.
    Narrow,
    /// As designed, 780 pixels at most.
    #[default]
    Normal,
    /// Longer lines, 960 pixels at most.
    Wide,
    /// As wide as the window lets it.
    Full,
}

impl ChatWidth {
    /// The column's widest, in logical pixels; `None` for no limit.
    #[must_use]
    pub fn pixels(self) -> Option<f32> {
        match self {
            Self::Narrow => Some(NARROW_CHAT),
            Self::Normal => Some(NORMAL_CHAT),
            Self::Wide => Some(WIDE_CHAT),
            Self::Full => None,
        }
    }
}

/// The narrow chat column's widest, in logical pixels.
const NARROW_CHAT: f32 = 640.0;

/// The chat column's designed widest, in logical pixels.
const NORMAL_CHAT: f32 = 780.0;

/// The wide chat column's widest, in logical pixels.
const WIDE_CHAT: f32 = 960.0;

/// How Harlo's icon in the tray is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrayIcon {
    /// The logo in its own colors.
    #[default]
    Color,
    /// The logo's shape in white, for a dark panel of one-color icons.
    White,
    /// The logo's shape in black, for a light panel of them.
    Black,
}

/// A size for text or for code.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    /// A step smaller.
    Small,
    /// The size Harlo starts with.
    #[default]
    Normal,
    /// A step larger.
    Large,
    /// Two steps larger.
    Larger,
}

impl TextSize {
    /// The scale applied to the designed sizes of the interface's text.
    ///
    /// The size Harlo starts with is the design's own; the others are steps
    /// below and above it.
    #[must_use]
    pub fn scale(self) -> f32 {
        match self {
            Self::Small => 0.92,
            Self::Normal => 1.0,
            Self::Large => 1.1,
            Self::Larger => 1.2,
        }
    }

    /// The scale applied to the designed size of code.
    ///
    /// Code starts at its designed size: a diff's lines are a fixed height,
    /// which code up to a step larger fits.
    #[must_use]
    pub fn code_scale(self) -> f32 {
        match self {
            Self::Small => 0.92,
            Self::Normal => 1.0,
            Self::Large => 1.1,
            Self::Larger => 1.2,
        }
    }
}

/// How the window was arranged when it was last changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// The project folders in the sidebar, in order.
    pub order: Vec<String>,
    /// Project folders removed from the sidebar.
    pub hidden: Vec<String>,
    /// Whether the sidebar is shown.
    pub sidebar: bool,
    /// Folders whose session lists show every session.
    pub expanded: Vec<String>,
    /// The tool panel open on the right, by its title, if one is.
    pub panel: Option<String>,
    /// How wide the user made the sidebar, in logical pixels.
    pub sidebar_width: Option<u32>,
    /// How wide the user made the right panel, in logical pixels.
    pub panel_width: Option<u32>,
    /// How wide the user made the browser's panel, in logical pixels.
    pub browser_width: Option<u32>,
    /// How tall the user made the terminals, in logical pixels.
    pub terminal_height: Option<u32>,
    /// The open tabs for each server, keyed by its location label.
    pub tabs: BTreeMap<String, Tabs>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            hidden: Vec::new(),
            sidebar: true,
            expanded: Vec::new(),
            panel: None,
            sidebar_width: None,
            panel_width: None,
            browser_width: None,
            terminal_height: None,
            tabs: BTreeMap::new(),
        }
    }
}

/// The sessions open on one server, and the ones with an answer nobody
/// has looked at yet.
///
/// Layouts saved while the main area could be split into panes also hold
/// that arrangement; it's ignored when read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tabs {
    /// Open session IDs, in tab order.
    pub open: Vec<String>,
    /// The session shown, if any.
    pub active: Option<String>,
    /// IDs of the sessions with an unread answer, sorted.
    pub unread: Vec<String>,
    /// Finished child sessions hidden from the panel, by ID and last update in milliseconds.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cleared_subagents: BTreeMap<String, i64>,
    /// When the newest run Harlo heard of from this server ended, in
    /// milliseconds since the Unix epoch; 0 before it heard of one. Runs
    /// that ended later did so while Harlo wasn't following the server.
    pub followed: i64,
}

impl Tabs {
    /// Whether there is nothing here worth keeping.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
            && self.unread.is_empty()
            && self.cleared_subagents.is_empty()
            && self.followed == 0
    }
}

/// Where the layout and notes are saved: a SQLite file.
///
/// Clones share the order their saves were asked for in, so the last one
/// asked for is the one that stays.
#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
    order: Arc<Order>,
}

/// The order saves were asked for in. Those off the UI thread run on
/// threads of their own, and a later one can get there first.
#[derive(Debug, Default)]
struct Order {
    asked: AtomicU64,
    /// The newest save of each row, by its key; held while one is saved.
    saved: Mutex<HashMap<&'static str, u64>>,
}

impl Store {
    /// A store at `path`; nothing is created until the first save.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            order: Arc::default(),
        }
    }

    /// The store in the user's state folder (`$XDG_STATE_HOME/harlo/harlo.db`).
    ///
    /// Returns `None` when the system has no such folder.
    #[must_use]
    pub fn user() -> Option<Self> {
        Some(Self::new(crate::paths::state()?.join("harlo.db")))
    }

    /// The database file's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the saved layout, or the default when none was saved.
    ///
    /// # Errors
    ///
    /// Returns an error when the file exists but can't be read. A part of
    /// the layout this version doesn't know has its default.
    pub fn load(&self) -> Result<Layout, Error> {
        self.read(LAYOUT_KEY)
    }

    /// Reads the saved preferences, or the defaults when none were saved.
    ///
    /// # Errors
    ///
    /// Returns an error when the file exists but can't be read. A setting
    /// this version doesn't know the value of has its default.
    pub fn load_preferences(&self) -> Result<Preferences, Error> {
        let mut preferences: Preferences = self.read(PREFERENCES_KEY)?;
        preferences.start_with_own_themes();
        Ok(preferences)
    }

    /// Saves the layout, creating the file and its folder if needed.
    ///
    /// This blocks on disk I/O; from async code use [`Store::save_later`].
    ///
    /// # Errors
    ///
    /// Returns an error when the folder or file can't be created or written.
    pub fn save(&self, layout: &Layout) -> Result<(), Error> {
        self.write(LAYOUT_KEY, self.turn(), layout)
    }

    /// Saves the preferences, creating the file and its folder if needed.
    ///
    /// This blocks on disk I/O; from async code use
    /// [`Store::save_preferences_later`].
    ///
    /// # Errors
    ///
    /// Returns an error when the folder or file can't be created or written.
    pub fn save_preferences(&self, preferences: &Preferences) -> Result<(), Error> {
        self.write(PREFERENCES_KEY, self.turn(), preferences)
    }

    /// Saves the preferences on a blocking thread.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Store::save_preferences`], or an error when
    /// the save thread is cancelled.
    pub fn save_preferences_later(
        self,
        preferences: Preferences,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'static {
        self.write_later(PREFERENCES_KEY, preferences)
    }

    /// Reads the message that was being written when Harlo last closed.
    ///
    /// # Errors
    ///
    /// Returns an error when the file exists but can't be read.
    pub fn load_draft(&self) -> Result<String, Error> {
        self.read(DRAFT_KEY)
    }

    /// Saves the message being written, for the next start.
    ///
    /// This blocks on disk I/O; from async code use
    /// [`Store::save_draft_later`].
    ///
    /// # Errors
    ///
    /// Returns an error when the folder or file can't be created or written.
    pub fn save_draft(&self, text: &str) -> Result<(), Error> {
        self.write(DRAFT_KEY, self.turn(), &text)
    }

    /// Saves the message being written on a blocking thread.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Store::save_draft`], or an error when the
    /// save thread is cancelled.
    pub fn save_draft_later(
        self,
        text: String,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'static {
        self.write_later(DRAFT_KEY, text)
    }

    /// Reads the value saved under `key`, or its default when none was saved.
    fn read<T: serde::de::DeserializeOwned + Default>(&self, key: &str) -> Result<T, Error> {
        if !self.path.exists() {
            return Ok(T::default());
        }
        let saved: Option<String> = self
            .connect()?
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::database)?;
        match saved {
            Some(json) => serde_json::from_str(&json)
                .or_else(|e| known_parts(&json).ok_or(e))
                .map_err(Error::format),
            None => Ok(T::default()),
        }
    }

    /// The next save's place in the order they're asked for in.
    fn turn(&self) -> u64 {
        self.order.asked.fetch_add(1, Ordering::Relaxed)
    }

    /// Saves `value` under `key` on a blocking thread; its turn is now,
    /// whenever that thread runs.
    fn write_later<T: Serialize + Send + 'static>(
        self,
        key: &'static str,
        value: T,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'static {
        let turn = self.turn();
        async move {
            tokio::task::spawn_blocking(move || self.write(key, turn, &value))
                .await
                .map_err(|join| Error::new(Kind::Cancelled(join.to_string())))?
        }
    }

    /// Saves `value` under `key`, creating the file and its folder if
    /// needed, unless what was asked for after `turn` is saved already.
    fn write(&self, key: &'static str, turn: u64, value: &impl Serialize) -> Result<(), Error> {
        let mut saved = (self.order.saved.lock()).unwrap_or_else(PoisonError::into_inner);
        if saved.get(key).is_some_and(|newest| *newest > turn) {
            return Ok(());
        }
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(Error::io)?;
        }
        let json = serde_json::to_string(value).map_err(Error::format)?;
        self.connect()?
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, json],
            )
            .map_err(Error::database)?;
        saved.insert(key, turn);
        Ok(())
    }

    /// Saves the layout on a blocking thread, so the caller isn't held up by disk I/O.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Store::save`], or an error when the save
    /// thread is cancelled.
    pub fn save_later(
        self,
        layout: Layout,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'static {
        self.write_later(LAYOUT_KEY, layout)
    }

    /// Reads the note for `folder` on the server labelled `location`; empty
    /// when there's none.
    ///
    /// # Errors
    ///
    /// Returns an error when the file exists but can't be read.
    pub fn load_note(&self, location: &str, folder: &str) -> Result<String, Error> {
        if !self.path.exists() {
            return Ok(String::new());
        }
        let text: Option<String> = self
            .connect()?
            .query_row(
                "SELECT text FROM notes WHERE location = ?1 AND folder = ?2",
                params![location, folder],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::database)?;
        Ok(text.unwrap_or_default())
    }

    /// Saves the note for `folder` on the server labelled `location`; an
    /// empty note is removed.
    ///
    /// This blocks on disk I/O; from async code use [`Store::save_note_later`].
    ///
    /// # Errors
    ///
    /// Returns an error when the folder or file can't be created or written.
    pub fn save_note(&self, location: &str, folder: &str, text: &str) -> Result<(), Error> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(Error::io)?;
        }
        let connection = self.connect()?;
        if text.is_empty() {
            connection.execute(
                "DELETE FROM notes WHERE location = ?1 AND folder = ?2",
                params![location, folder],
            )
        } else {
            connection.execute(
                "INSERT INTO notes (location, folder, text) VALUES (?1, ?2, ?3)
                 ON CONFLICT (location, folder) DO UPDATE SET text = excluded.text",
                params![location, folder, text],
            )
        }
        .map_err(Error::database)?;
        Ok(())
    }

    /// Reads a note on a blocking thread.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Store::load_note`], or an error when the
    /// thread is cancelled.
    pub async fn load_note_later(self, location: String, folder: String) -> Result<String, Error> {
        tokio::task::spawn_blocking(move || self.load_note(&location, &folder))
            .await
            .map_err(|join| Error::new(Kind::Cancelled(join.to_string())))?
    }

    /// Saves a note on a blocking thread.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Store::save_note`], or an error when the
    /// thread is cancelled.
    pub async fn save_note_later(
        self,
        location: String,
        folder: String,
        text: String,
    ) -> Result<(), Error> {
        tokio::task::spawn_blocking(move || self.save_note(&location, &folder, &text))
            .await
            .map_err(|join| Error::new(Kind::Cancelled(join.to_string())))?
    }

    fn connect(&self) -> Result<Connection, Error> {
        let connection = Connection::open(&self.path).map_err(Error::database)?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS settings (
                     key TEXT PRIMARY KEY NOT NULL,
                     value TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS notes (
                     location TEXT NOT NULL,
                     folder TEXT NOT NULL,
                     text TEXT NOT NULL,
                     PRIMARY KEY (location, folder)
                 );",
            )
            .map_err(Error::database)?;
        Ok(connection)
    }
}

/// The value in `json` with only the parts that can be read; the others
/// have their defaults. A newer Harlo may have saved values this one
/// doesn't know, and one of them shouldn't cost the user all the rest.
fn known_parts<T: serde::de::DeserializeOwned>(json: &str) -> Option<T> {
    let mut parts: serde_json::Map<String, serde_json::Value> = serde_json::from_str(json).ok()?;
    parts.retain(|name, value| {
        let alone = serde_json::Map::from_iter([(name.clone(), value.clone())]);
        serde_json::from_value::<T>(alone.into()).is_ok()
    });
    serde_json::from_value(parts.into()).ok()
}

/// Why the layout or a note couldn't be loaded or saved.
#[derive(Debug)]
pub struct Error {
    kind: Kind,
    backtrace: Backtrace,
}

#[derive(Debug)]
enum Kind {
    Io(std::io::Error),
    Database(rusqlite::Error),
    Format(serde_json::Error),
    Cancelled(String),
}

impl Error {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            backtrace: Backtrace::capture(),
        }
    }

    fn io(error: std::io::Error) -> Self {
        Self::new(Kind::Io(error))
    }

    fn database(error: rusqlite::Error) -> Self {
        Self::new(Kind::Database(error))
    }

    fn format(error: serde_json::Error) -> Self {
        Self::new(Kind::Format(error))
    }

    /// Returns where the error was created, when backtraces are enabled.
    pub fn backtrace(&self) -> &Backtrace {
        &self.backtrace
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            Kind::Io(e) => write!(f, "can't write Harlo's data folder: {e}"),
            Kind::Database(e) => write!(f, "Harlo's database failed: {e}"),
            Kind::Format(e) => write!(f, "the saved layout can't be read: {e}"),
            Kind::Cancelled(reason) => write!(f, "the database work was cancelled: {reason}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            Kind::Io(e) => Some(e),
            Kind::Database(e) => Some(e),
            Kind::Format(e) => Some(e),
            Kind::Cancelled(_) => None,
        }
    }
}
