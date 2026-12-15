//! What Harlo's own server adds to the API: phone access hosted by the
//! server, so phones keep working while no desktop is open, notes kept
//! between sessions, plugins, and each model's auto-compact window.
//!
//! A server from before 2.0 doesn't have these routes;
//! [`Client::hosts_phone`] and [`Client::keeps_notes`] say whether the
//! server does.

// Rust guideline compliant 2026-10-09

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Client, Error};

/// The context size, in tokens, sessions on a model are summarized at,
/// chosen for that model; a model without one keeps its default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionWindow {
    /// The model's provider.
    #[serde(rename = "providerID")]
    pub provider_id: String,
    /// The model.
    #[serde(rename = "modelID")]
    pub model_id: String,
    /// Its window.
    pub window: u64,
}

/// How the desktop wants the server's phone access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneWanted {
    /// Whether phone access is on.
    pub on: bool,
    /// Whether phones reach the server through the relay too.
    pub relay: bool,
    /// Whether notifications are held back.
    pub paused: bool,
    /// The port phones connect to directly; 0 picks a free one.
    pub port: u16,
    /// This computer's name, as phones show it.
    pub name: String,
    /// Project folders phones don't list.
    pub hidden: Vec<String>,
    /// The theme phones draw in, as the phone app reads it (see
    /// `harlo_core::phone::theme`); null for Harlo's own.
    #[serde(default)]
    pub theme: Value,
}

/// A paired phone, as the server lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneDevice {
    /// The server's ID for it.
    pub id: String,
    /// The name it gave when it paired.
    pub name: String,
    /// When it was last connected, in seconds since the Unix epoch.
    pub last_seen: i64,
    /// Whether it takes notifications.
    pub push: bool,
}

/// Where the server's connection to the relay is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "detail", rename_all = "camelCase")]
pub enum PhoneRelay {
    /// Not on the relay.
    Off,
    /// Reaching it.
    Connecting,
    /// Connected, at this relay ID.
    Online(String),
    /// The last attempt failed, and why; the server tries again.
    Failed(String),
}

/// The server's phone access as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneState {
    /// Bumped on every change; pass it to [`Client::phone_state`] to wait
    /// for the next.
    pub version: u64,
    /// What was last asked for.
    pub wanted: Option<PhoneWanted>,
    /// The port phones connect to directly, while listening.
    pub port: Option<u16>,
    /// Why it couldn't start.
    pub error: Option<String>,
    /// The relay connection.
    pub relay: PhoneRelay,
    /// The paired phones.
    pub devices: Vec<PhoneDevice>,
    /// The IDs of the phones connected now.
    pub connected: Vec<String>,
}

/// Server and project switches, independent of any agent or memory file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySettings {
    /// Whether the server allows agents to use memory.
    pub enabled: bool,
    /// Whether this project participates when server memory is on.
    pub project_enabled: bool,
}

/// A single agent workspace file, with its entries in document order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryWorkspace {
    /// Whether the server lets agents use memory.
    pub enabled: bool,
    /// Whether this project participates when memory is enabled.
    pub project_enabled: bool,
    /// Owner of this file.
    pub agent: String,
    /// Available workspace owners, including the main agent.
    pub agents: Vec<String>,
    /// Relative path, resolving `today` to the server's current journal.
    pub path: String,
    /// Long-term, profile and journal files in this workspace.
    pub files: Vec<String>,
    /// Exact Markdown used for conflict checks and undo.
    pub raw: String,
    /// All scopes in this file. Agent reads are separately scoped by the server.
    pub entries: Vec<MemoryEntry>,
}

/// A memory and its position in the open Markdown file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MemoryEntry {
    /// The saved decision.
    pub note: Note,
    /// Its project, or none for a global memory.
    pub project: Option<String>,
    /// Markdown section title, if present.
    pub section: String,
    /// First line, starting at one.
    pub line: usize,
}

/// One edit to the current version of a memory file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum MemoryChange {
    /// Add or update one entry.
    Save {
        /// Existing entry, or none to add.
        id: Option<String>,
        /// The new wording.
        text: String,
        /// Who should receive this memory.
        scope: NoteScope,
        /// Markdown heading.
        section: String,
        /// Whether it is a standing rule.
        standing: bool,
    },
    /// Combine active entries of the same scope, keeping the first one's identity.
    Merge {
        /// Selected IDs, in file order.
        ids: Vec<String>,
        /// Reviewed replacement for the selected entries.
        text: String,
    },
    /// Remove selected entries from this file together.
    Delete {
        /// Entries to delete.
        ids: Vec<String>,
    },
    /// Replace the document, including its headings and metadata.
    Write {
        /// New Markdown content.
        content: String,
    },
}

/// Who a note is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteScope {
    /// Every session of the project, in any of its worktrees.
    Project,
    /// Every session of the user's.
    User,
}

/// Where a note came from.
///
/// Notes added manually have empty session and message IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteSource {
    /// The session.
    pub session: String,
    /// The message that kept it.
    pub message: String,
    /// The session's title then, if it had one.
    #[serde(default)]
    pub title: Option<String>,
}

/// A decision kept between sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Its ID.
    pub id: String,
    /// Who it's for.
    pub scope: NoteScope,
    /// What was decided.
    pub text: String,
    /// Where it came from.
    pub source: NoteSource,
    /// When it was kept, in Unix milliseconds.
    pub created: i64,
    /// The note that replaced it, if one did.
    #[serde(rename = "supersededBy", default)]
    pub superseded_by: Option<String>,
    /// Whether it is a standing convention: one every task in its scope
    /// has to follow, whatever the task is about.
    #[serde(default)]
    pub standing: bool,
}

/// What a provider tells of an account's use.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ProviderUsage {
    /// The provider's ID, as models name it.
    #[serde(rename = "providerID")]
    pub provider: String,
    /// The plan the account is on, when the server knows it.
    #[serde(default)]
    pub plan: Option<String>,
    /// Its limits, each with how much is used.
    #[serde(default)]
    pub limits: Vec<UsageLimit>,
    /// What was spent or is left, when the provider tells an amount.
    #[serde(default)]
    pub amount: Option<UsageAmount>,
    /// The page where the provider shows the use itself.
    #[serde(default)]
    pub manage: Option<String>,
    /// Whether its last request was refused over a limit.
    #[serde(default)]
    pub reached: bool,
    /// Why it couldn't be read, when it couldn't.
    #[serde(default)]
    pub error: Option<String>,
}

/// One of a provider's limits.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UsageLimit {
    /// What it limits, such as `Key limit`.
    pub label: String,
    /// How much of it is used, from 0 to 100.
    pub percent: f64,
    /// When it resets, in seconds since the Unix epoch.
    #[serde(rename = "resetsAt", default)]
    pub resets_at: Option<i64>,
    /// How often it resets, such as `weekly`.
    #[serde(default)]
    pub period: Option<String>,
}

/// An amount of money a provider tells of.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UsageAmount {
    /// What it counts, such as `Balance`.
    pub label: String,
    /// The amount.
    pub value: f64,
    /// Its currency's code, such as `USD`.
    pub currency: String,
}

/// Where a plugin stands on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginState {
    /// In use.
    Active,
    /// Turned off.
    Off,
    /// What it asks for hasn't been allowed.
    Waiting,
    /// Listed, but not fetched on the server's computer.
    Missing,
    /// Unusable; [`Plugin::error`] says why.
    Failed,
}

/// A plugin someone published, as the server lists them from GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PublishedPlugin {
    /// Its repository, as owner and name.
    pub name: String,
    /// The address it's added from.
    pub src: String,
    /// What it's for, in its publisher's words.
    #[serde(default)]
    pub description: Option<String>,
    /// How many people starred it.
    #[serde(default)]
    pub stars: u64,
    /// When it last changed, as GitHub writes it.
    #[serde(default)]
    pub updated: Option<String>,
}

/// One of Harlo's official plugins, as the server lists them whether
/// they're added or not.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OfficialPlugin {
    /// The name it's listed under once added.
    pub name: String,
    /// What it's called where people read it.
    pub title: String,
    /// The address it's added from.
    pub src: String,
    /// What it's for.
    #[serde(default)]
    pub description: Option<String>,
}

/// Something a person fills in for a plugin, such as a token, or picks
/// before one of its tasks runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginSetting {
    /// The name the plugin's code reads it by.
    pub key: String,
    /// What a person is asked for.
    pub label: String,
    /// More about it, under the field.
    #[serde(default)]
    pub description: Option<String>,
    /// Whether it's a secret, which the server never gives back.
    #[serde(default)]
    pub secret: bool,
    /// Whether it's filled in.
    #[serde(default)]
    pub set: bool,
    /// What it's filled in with, unless it's a secret.
    #[serde(default)]
    pub value: Option<String>,
    /// The kind of answer it takes.
    #[serde(default, rename = "type")]
    pub kind: PluginSettingKind,
    /// The choices of a [`PluginSettingKind::Select`].
    #[serde(default)]
    pub options: Vec<PluginOption>,
    /// What it is until a person fills it in, unless it's a secret.
    #[serde(default)]
    pub default: Option<String>,
}

impl PluginSetting {
    /// What it is now: what was filled in, else its default.
    #[must_use]
    pub fn current(&self) -> Option<&str> {
        self.value.as_deref().or(self.default.as_deref())
    }
}

/// The kind of answer a [`PluginSetting`] takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginSettingKind {
    /// Any text.
    #[default]
    Text,
    /// One of its options.
    Select,
    /// On (`true`) or off (`false`).
    Toggle,
    /// A number.
    Number,
    /// A folder or file on the server's computer.
    Path,
    /// A kind this client doesn't know: filled in as text.
    #[serde(other)]
    Other,
}

/// One choice of a select [`PluginSetting`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginOption {
    /// What is kept.
    pub value: String,
    /// What a person sees.
    pub label: String,
}

/// A program a plugin needs on the server's computer, and whether it's
/// there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginRequirement {
    /// What people call it.
    pub name: String,
    /// Whether it's there, new enough.
    #[serde(default)]
    pub ok: bool,
    /// Why not, when it isn't.
    #[serde(default)]
    pub why: Option<String>,
    /// Where it was found.
    #[serde(default)]
    pub path: Option<String>,
    /// The version it said.
    #[serde(default)]
    pub version: Option<String>,
    /// Whether its version is being asked.
    #[serde(default)]
    pub checking: bool,
    /// How to get it, in a line.
    #[serde(default)]
    pub hint: Option<String>,
    /// The plugin's task that installs it.
    #[serde(default)]
    pub task: Option<String>,
    /// A page about it.
    #[serde(default)]
    pub url: Option<String>,
}

/// A command a person runs from a plugin's page, such as an install.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginTask {
    /// The name it's run by.
    pub name: String,
    /// What its button says.
    pub label: String,
    /// What it does, in a line.
    #[serde(default)]
    pub description: Option<String>,
    /// What a person picks before it runs.
    #[serde(default)]
    pub inputs: Vec<PluginSetting>,
    /// What it waits for: the first requirement it needs that's missing.
    #[serde(default)]
    pub waits: Option<String>,
}

/// A run of a plugin's task: how it stands and what it printed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginTaskRun {
    /// The run's ID.
    pub id: String,
    /// The task's name.
    pub task: String,
    /// `running`, `done`, `failed` or `stopped`.
    pub status: String,
    /// Why it failed.
    #[serde(default)]
    pub error: Option<String>,
    /// Its last lines of output.
    #[serde(default)]
    pub output: Vec<String>,
}

impl Plugin {
    /// What people call it: its title, else its name.
    #[must_use]
    pub fn called(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }
}

impl PluginTaskRun {
    /// Whether it's still running.
    #[must_use]
    pub fn running(&self) -> bool {
        self.status == "running"
    }
}

/// A plugin added to the server: a package that brings skills, commands,
/// agents, MCP servers and tools of its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    /// Its name.
    pub name: String,
    /// Where it comes from: an address or a folder.
    pub src: String,
    /// The tag or branch it follows; none follows the default branch.
    #[serde(default)]
    pub version: Option<String>,
    /// The commit it's kept at.
    pub commit: String,
    /// Whether it's turned on.
    pub enabled: bool,
    /// Where it stands.
    pub state: PluginState,
    /// Why it can't be used, when it can't.
    #[serde(default)]
    pub error: Option<String>,
    /// The name people see, such as `ComfyUI`; none goes by `name`.
    #[serde(default)]
    pub title: Option<String>,
    /// What it's for, in a line.
    #[serde(default)]
    pub description: Option<String>,
    /// The version it gives itself.
    #[serde(default)]
    pub release: Option<String>,
    /// What it asks for that waits for a yes, a line each.
    #[serde(default)]
    pub asks: Vec<String>,
    /// How many skills it brings.
    #[serde(default)]
    pub skills: usize,
    /// The skills it brings, by name; empty from a server that only counts
    /// them.
    #[serde(default)]
    pub skill_names: Vec<String>,
    /// How many commands it brings.
    #[serde(default)]
    pub commands: usize,
    /// How many agents it brings.
    #[serde(default)]
    pub agents: usize,
    /// The MCP servers it brings, by name.
    #[serde(default)]
    pub mcp: Vec<String>,
    /// The tools its own code gives agents, by name.
    #[serde(default)]
    pub tools: Vec<String>,
    /// What its code runs for with no one calling, such as `turn.ended`.
    #[serde(default)]
    pub events: Vec<String>,
    /// What a person fills in for it.
    #[serde(default)]
    pub settings: Vec<PluginSetting>,
    /// Why its code last failed when it ran with no one calling.
    #[serde(default)]
    pub event_error: Option<String>,
    /// Programs it needs on the server's computer.
    #[serde(default)]
    pub requires: Vec<PluginRequirement>,
    /// Commands a person runs from its page.
    #[serde(default)]
    pub tasks: Vec<PluginTask>,
    /// The last run of each of its tasks.
    #[serde(default)]
    pub runs: Vec<PluginTaskRun>,
    /// The panels its code draws beside sessions.
    #[serde(default)]
    pub panels: Vec<PluginPanel>,
}

/// A panel a plugin adds beside sessions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginPanel {
    /// Its name, as the plugin's code knows it.
    pub name: String,
    /// What it's called.
    pub title: String,
    /// The icon it's shown with, by name.
    #[serde(default)]
    pub icon: Option<String>,
    /// How often it's drawn again while open, in seconds.
    #[serde(default)]
    pub refresh: Option<u64>,
}

impl Client {
    /// The plugins added to the server.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or has no plugins (a server
    /// from before they existed).
    pub async fn plugins(&self) -> Result<Vec<Plugin>, Error> {
        let v = Self::json(self.request(Method::GET, "/harlo/plugins")).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// Adds the plugin at `src` (an `https://` address, or a folder on the
    /// server's computer) at `version` (a tag, branch or commit), for
    /// every client of the server. What it asks for still waits for
    /// [`Self::approve_plugin`].
    ///
    /// # Errors
    ///
    /// Fails when it can't be fetched, isn't a plugin, or one of its name
    /// is there already.
    pub async fn add_plugin(&self, src: &str, version: Option<&str>) -> Result<Plugin, Error> {
        let request = self
            .request(Method::POST, "/harlo/plugins")
            .json(&serde_json::json!({ "src": src, "version": version }));
        Self::plugin(request).await
    }

    /// The plugins people have published, most starred first. The server
    /// asks GitHub for them.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached, or GitHub can't.
    pub async fn published_plugins(&self) -> Result<Vec<PublishedPlugin>, Error> {
        let v = Self::json(self.request(Method::GET, "/harlo/plugin-gallery")).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// Harlo's official plugins, whether added or not; none from a server
    /// from before it listed them.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached.
    pub async fn official_plugins(&self) -> Result<Vec<OfficialPlugin>, Error> {
        match Self::json(self.request(Method::GET, "/harlo/official-plugins")).await {
            Ok(v) => Ok(serde_json::from_value(v["data"].clone())?),
            Err(error) if error.is_not_found() => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// Allows what plugin `name` asks for now.
    ///
    /// # Errors
    ///
    /// Fails when there's no such plugin.
    pub async fn approve_plugin(&self, name: &str) -> Result<Plugin, Error> {
        Self::plugin(self.request(Method::POST, &format!("/harlo/plugins/{name}/approve"))).await
    }

    /// Moves plugin `name` to the newest commit of what it follows.
    ///
    /// # Errors
    ///
    /// Fails when there's no such plugin or the newer one can't be
    /// fetched.
    pub async fn update_plugin(&self, name: &str) -> Result<Plugin, Error> {
        Self::plugin(self.request(Method::POST, &format!("/harlo/plugins/{name}/update"))).await
    }

    /// Fetches plugin `name` where it's listed but missing.
    ///
    /// # Errors
    ///
    /// Fails when there's no such plugin or it can't be fetched.
    pub async fn install_plugin(&self, name: &str) -> Result<Plugin, Error> {
        Self::plugin(self.request(Method::POST, &format!("/harlo/plugins/{name}/install"))).await
    }

    /// Turns plugin `name` on or off.
    ///
    /// # Errors
    ///
    /// Fails when there's no such plugin.
    pub async fn set_plugin_enabled(&self, name: &str, enabled: bool) -> Result<Plugin, Error> {
        let request = self
            .request(Method::PATCH, &format!("/harlo/plugins/{name}"))
            .json(&serde_json::json!({ "enabled": enabled }));
        Self::plugin(request).await
    }

    /// Fills in setting `key` of plugin `name` with `value`, or clears it.
    /// A toggle takes `true` or `false`, a number its digits.
    ///
    /// # Errors
    ///
    /// Fails when there's no such plugin or it names no such setting.
    pub async fn fill_plugin(
        &self,
        name: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<Plugin, Error> {
        let request = self
            .request(Method::PUT, &format!("/harlo/plugins/{name}/settings"))
            .json(&serde_json::json!({ key: value }));
        Self::plugin(request).await
    }

    /// Runs task `task` of plugin `name` with `inputs`, by key. Its output
    /// comes in the plugin's `runs` as it's listed again; the server says
    /// `plugin.task` and `plugin.task.output` as it goes.
    ///
    /// # Errors
    ///
    /// Fails when there's no such plugin or task, the plugin waits for a
    /// yes, the task is running already, or an input doesn't fit.
    pub async fn run_plugin_task(
        &self,
        name: &str,
        task: &str,
        inputs: &[(String, String)],
    ) -> Result<PluginTaskRun, Error> {
        let inputs: serde_json::Map<String, serde_json::Value> = inputs
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
            .collect();
        let request = self
            .request(Method::POST, &format!("/harlo/plugins/{name}/tasks/{task}"))
            .json(&serde_json::json!({ "inputs": inputs }));
        let v = Self::json(request).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// Panel `panel` of plugin `name` as its code draws it now, for the
    /// folder `directory` and the session `session` beside it.
    ///
    /// # Errors
    ///
    /// Fails when the plugin isn't in use, or its code fails.
    pub async fn plugin_panel(
        &self,
        name: &str,
        panel: &str,
        directory: &str,
        session: Option<&str>,
    ) -> Result<crate::View, Error> {
        let request = self
            .request(
                Method::POST,
                &format!("/harlo/plugins/{name}/panels/{panel}"),
            )
            .json(&serde_json::json!({ "directory": directory, "sessionID": session }));
        let v = Self::json(request).await?;
        Ok(crate::View::from_json(&v["data"]))
    }

    /// Runs action `action` of plugin `name` with `args`, pressed in one of
    /// its views for `directory` and `session`; the view to draw in that
    /// one's place, if it gives one.
    ///
    /// # Errors
    ///
    /// Fails when the plugin isn't in use, or its code fails.
    pub async fn plugin_action(
        &self,
        name: &str,
        action: &str,
        args: &serde_json::Value,
        directory: &str,
        session: Option<&str>,
    ) -> Result<Option<crate::View>, Error> {
        let request = self
            .request(
                Method::POST,
                &format!("/harlo/plugins/{name}/actions/{action}"),
            )
            .json(
                &serde_json::json!({ "args": args, "directory": directory, "sessionID": session }),
            );
        let v = Self::json(request).await?;
        Ok((!v["data"].is_null()).then(|| crate::View::from_json(&v["data"])))
    }

    /// The picture at `src` a view of plugin `name` drawn for `directory`
    /// shows, at most `side` pixels a side when given: its bytes.
    ///
    /// # Errors
    ///
    /// Fails when the plugin may not show what's there, or it can't be read.
    pub async fn plugin_picture(
        &self,
        name: &str,
        src: &str,
        directory: &str,
        side: Option<u32>,
    ) -> Result<Vec<u8>, Error> {
        let mut query = vec![("src", src.to_owned()), ("directory", directory.to_owned())];
        if let Some(side) = side {
            query.push(("size", side.to_string()));
        }
        let request = self
            .request(Method::GET, &format!("/harlo/plugins/{name}/picture"))
            .query(&query);
        Ok(Self::send(request).await?.bytes().await?.to_vec())
    }

    /// Where the video at `src` a view of plugin `name` drawn for
    /// `directory` shows is streamed from, in the byte ranges a player asks
    /// for.
    ///
    /// # Errors
    ///
    /// Fails when the server's address can't take a path.
    pub fn plugin_media(
        &self,
        name: &str,
        src: &str,
        directory: &str,
    ) -> Result<crate::Streamed, Error> {
        let mut url = self.address(&["harlo", "plugins", name, "media"])?;
        url.query_pairs_mut()
            .append_pair("src", src)
            .append_pair("directory", directory);
        Ok(self.streamed(url))
    }

    /// Where the file `path` in `directory` is streamed from, in the byte
    /// ranges a player asks for.
    ///
    /// # Errors
    ///
    /// Fails when the server's address can't take a path.
    pub fn file_stream(&self, directory: &str, path: &str) -> Result<crate::Streamed, Error> {
        let parts: Vec<&str> = ["api", "fs", "read"]
            .into_iter()
            .chain(path.split('/').filter(|part| !part.is_empty()))
            .collect();
        let mut url = self.address(&parts)?;
        url.query_pairs_mut()
            .append_pair("location[directory]", directory);
        Ok(self.streamed(url))
    }

    /// Stops the run of task `task` of plugin `name`.
    ///
    /// # Errors
    ///
    /// Fails when it isn't running.
    pub async fn stop_plugin_task(&self, name: &str, task: &str) -> Result<(), Error> {
        Self::send(self.request(
            Method::DELETE,
            &format!("/harlo/plugins/{name}/tasks/{task}"),
        ))
        .await
        .map(drop)
    }

    /// Removes plugin `name` from the server.
    ///
    /// # Errors
    ///
    /// Fails when there's no such plugin.
    pub async fn remove_plugin(&self, name: &str) -> Result<(), Error> {
        Self::send(self.request(Method::DELETE, &format!("/harlo/plugins/{name}")))
            .await
            .map(drop)
    }

    /// The plugin a plugin request answers with.
    async fn plugin(request: reqwest::RequestBuilder) -> Result<Plugin, Error> {
        let v = Self::json(request).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// Whether the server keeps notes between sessions (Harlo's own
    /// server).
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or rejects the password.
    pub async fn keeps_notes(&self) -> Result<bool, Error> {
        let info = Self::json(self.request(Method::GET, "/api/info")).await?;
        Ok(info["capabilities"]["memory"].as_bool() == Some(true))
    }

    /// Whether notes are on.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or doesn't keep notes.
    pub async fn notes_on(&self) -> Result<bool, Error> {
        let v = Self::json(self.request(Method::GET, "/harlo/memory")).await?;
        Ok(v["enabled"].as_bool() == Some(true))
    }

    /// Reads both memory switches without fetching an agent's notes.
    ///
    /// # Errors
    ///
    /// Fails if the server is unreachable or doesn't report both settings.
    pub async fn memory_settings(&self, project: &str) -> Result<MemorySettings, Error> {
        let request = self
            .request(Method::GET, "/harlo/memory")
            .query(&[("projectID", project)]);
        Ok(serde_json::from_value(Self::json(request).await?)?)
    }

    /// Loads one agent's memory file for management.
    ///
    /// # Errors
    ///
    /// Fails when the server cannot read this workspace or predates memory files.
    pub async fn memory_workspace(
        &self,
        agent: &str,
        path: &str,
        project: Option<&str>,
    ) -> Result<MemoryWorkspace, Error> {
        let mut request = self
            .request(Method::GET, "/harlo/memory/workspace")
            .query(&[("agent", agent), ("path", path)]);
        if let Some(project) = project {
            request = request.query(&[("projectID", project)]);
        }
        Ok(serde_json::from_value(Self::json(request).await?)?)
    }

    /// Applies a memory edit only if the file still matches `expected`.
    ///
    /// # Errors
    ///
    /// Fails if the server is unavailable, the document changed or the edit is invalid.
    pub async fn change_memory(
        &self,
        agent: &str,
        path: &str,
        project: Option<&str>,
        expected: &str,
        change: &MemoryChange,
    ) -> Result<MemoryWorkspace, Error> {
        let request = self.request(Method::PUT, "/harlo/memory/workspace").json(
            &serde_json::json!({
                "agent":agent,"path":path,"projectID":project,"expected":expected,"change":change,
            }),
        );
        Ok(serde_json::from_value(Self::json(request).await?)?)
    }

    /// Sets whether a project participates in server memory.
    ///
    /// # Errors
    ///
    /// Fails if the server is unavailable or rejects the project.
    pub async fn set_project_memory(&self, project: &str, enabled: bool) -> Result<(), Error> {
        let request = self
            .request(Method::PUT, "/harlo/memory/project")
            .json(&serde_json::json!({"projectID": project, "enabled": enabled}));
        Self::json(request).await.map(drop)
    }

    /// Adds a project note, or a personal note with no project.
    ///
    /// # Errors
    ///
    /// Fails if the server is unavailable or refuses the note.
    pub async fn add_note(&self, project: Option<&str>, text: &str) -> Result<(), Error> {
        let scope = if project.is_some() {
            NoteScope::Project
        } else {
            NoteScope::User
        };
        let request = self
            .request(Method::POST, "/harlo/notes")
            .json(&serde_json::json!({"projectID": project, "scope": scope, "text": text}));
        Self::json(request).await.map(drop)
    }

    /// The models given an auto-compact window, each with its window.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached, or is from before the
    /// windows were kept.
    pub async fn compaction_windows(&self) -> Result<Vec<CompactionWindow>, Error> {
        let v = Self::json(self.request(Method::GET, "/harlo/compaction")).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// Gives model `model_id` of provider `provider_id` the auto-compact
    /// window `window`, in tokens, or its default back for `None`, for
    /// every session on the server.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached, or turns the window down
    /// (under 100,000 tokens).
    pub async fn set_compaction_window(
        &self,
        provider_id: &str,
        model_id: &str,
        window: Option<u64>,
    ) -> Result<(), Error> {
        let request = self
            .request(Method::PUT, "/harlo/compaction")
            .json(&serde_json::json!({
                "providerID": provider_id, "modelID": model_id, "window": window,
            }));
        Self::json(request).await.map(drop)
    }

    /// Turns notes on or off, for every session on the server.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or doesn't keep notes.
    pub async fn set_notes_on(&self, on: bool) -> Result<(), Error> {
        let request = self
            .request(Method::PUT, "/harlo/memory")
            .json(&serde_json::json!({ "enabled": on }));
        Self::json(request).await.map(drop)
    }

    /// What the signed-in providers tell of their use: limits, amounts
    /// and whether one refused its last request over a limit.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or reads no use (a server
    /// from before it did).
    pub async fn provider_usage(&self) -> Result<Vec<ProviderUsage>, Error> {
        let v = Self::json(self.request(Method::GET, "/harlo/usage")).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// The user's notes and project `project`'s, oldest first, replaced
    /// ones included.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or doesn't keep notes.
    pub async fn notes(&self, project: Option<&str>) -> Result<Vec<Note>, Error> {
        let mut request = self.request(Method::GET, "/harlo/notes");
        if let Some(project) = project {
            request = request.query(&[("projectID", project)]);
        }
        let v = Self::json(request).await?;
        Ok(serde_json::from_value(v["data"].clone())?)
    }

    /// Corrects note `id` to say `text`.
    ///
    /// # Errors
    ///
    /// Fails when there's no such note or the text is empty.
    pub async fn correct_note(&self, id: &str, text: &str) -> Result<(), Error> {
        let request = self
            .request(Method::PATCH, &format!("/harlo/notes/{id}"))
            .json(&serde_json::json!({ "text": text }));
        Self::json(request).await.map(drop)
    }

    /// Marks note `id` as a standing convention, or as an ordinary note.
    ///
    /// # Errors
    ///
    /// Fails when there's no such note.
    pub async fn set_note_standing(&self, id: &str, standing: bool) -> Result<(), Error> {
        let request = self
            .request(Method::PATCH, &format!("/harlo/notes/{id}"))
            .json(&serde_json::json!({ "standing": standing }));
        Self::json(request).await.map(drop)
    }

    /// Forgets note `id`.
    ///
    /// # Errors
    ///
    /// Fails when there's no such note.
    pub async fn forget_note(&self, id: &str) -> Result<(), Error> {
        Self::send(self.request(Method::DELETE, &format!("/harlo/notes/{id}")))
            .await
            .map(drop)
    }

    /// Whether the server hosts phone access itself (Harlo's own server).
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or rejects the password.
    pub async fn hosts_phone(&self) -> Result<bool, Error> {
        let info = Self::json(self.request(Method::GET, "/api/info")).await?;
        Ok(info["capabilities"]["phone"].as_bool() == Some(true))
    }

    /// The server's phone access; with `after`, once its version is past
    /// that (or after a while, unchanged).
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or doesn't host phone access.
    pub async fn phone_state(&self, after: Option<u64>) -> Result<PhoneState, Error> {
        let mut request = self.request(Method::GET, "/harlo/phone");
        if let Some(after) = after {
            request = request.query(&[("after", after)]);
        }
        Ok(serde_json::from_value(Self::json(request).await?)?)
    }

    /// Asks the server for phone access as `wanted` says.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached or doesn't host phone access.
    pub async fn want_phone(&self, wanted: &PhoneWanted) -> Result<PhoneState, Error> {
        let request = self.request(Method::PUT, "/harlo/phone").json(wanted);
        Ok(serde_json::from_value(Self::json(request).await?)?)
    }

    /// A new pairing link, for the QR code.
    ///
    /// # Errors
    ///
    /// Fails when phone access isn't running.
    pub async fn pair_phone(&self) -> Result<String, Error> {
        let v: Value = Self::json(self.request(Method::POST, "/harlo/phone/pair")).await?;
        v["link"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::other("the server gave no pairing link"))
    }

    /// Forgets the paired phone with ID `id`.
    ///
    /// # Errors
    ///
    /// Fails when phone access isn't running or the list can't be saved.
    pub async fn remove_phone(&self, id: &str) -> Result<(), Error> {
        let path = format!("/harlo/phone/device/{id}");
        Self::send(self.request(Method::DELETE, &path))
            .await
            .map(drop)
    }

    /// Sends a test notification: how many phones got it.
    ///
    /// # Errors
    ///
    /// Fails when none could be sent, with why.
    pub async fn test_phone(&self) -> Result<usize, Error> {
        let v: Value = Self::json(self.request(Method::POST, "/harlo/phone/test")).await?;
        Ok(v["sent"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0))
    }
}
