//! Harlo's global config file on this computer: `harlo.jsonc` or
//! `harlo.json` in `~/.config/harlo`.
//!
//! The running server watches the file and reloads it, so a change applies
//! to every client of the server at once. Edits keep the rest of the file,
//! comments and layout included.

// Rust guideline compliant 2026-10-09

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstInputValue, CstRootNode};

/// The names of the global file, the one the server prefers first.
const NAMES: [&str; 2] = ["harlo.jsonc", "harlo.json"];

/// The key naming the model new sessions use, as `provider/model`.
const MODEL: &str = "model";

/// The key that turns off the snapshots undo uses, when `false`.
const SNAPSHOTS: &str = "snapshots";

/// The key of the sandbox agents' commands run in: `false` turns it off,
/// and so does [`ENABLED`] in an object that also names folders.
const SANDBOX: &str = "sandbox";

/// Whether the sandbox is on, inside an object under [`SANDBOX`].
const ENABLED: &str = "enabled";

/// Whether keys and passwords are kept from models.
const HIDE_SECRETS: &str = "hide_secrets";

/// What a session may cost, in US dollars, before the server asks.
const SPENDING_LIMIT: &str = "spending_limit";

/// Whether agents may open apps on a desktop nobody sees.
const HIDDEN_DESKTOP: &str = "hidden_desktop";

/// The object holding the server's experimental switches.
const EXPERIMENTAL: &str = "experimental";

/// The server's switch for automations, inside `experimental`.
const AUTOMATIONS: &str = "automations";

/// The object holding MCP settings, and its object of servers by name.
const MCP: &str = "mcp";
/// The servers inside [`MCP`].
const SERVERS: &str = "servers";
/// What a new global file starts with.
const NEW_FILE: &str = "{\n}\n";

/// The name of the file a change is written to before it replaces the real one.
const PENDING: &str = ".harlo.json.pending";

/// Why the global config couldn't be read or changed.
#[derive(Debug)]
pub struct Error {
    /// The file concerned.
    path: PathBuf,
    /// What went wrong.
    kind: Kind,
}

/// What went wrong with the file.
#[derive(Debug)]
enum Kind {
    /// It couldn't be read or written.
    Io(io::Error),
    /// It isn't valid JSONC.
    Parse(String),
    /// Its top level isn't an object.
    NotObject,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match &self.kind {
            Kind::Io(e) => write!(f, "{path}: {e}"),
            Kind::Parse(e) => write!(f, "{path} isn't valid JSON: {e}"),
            Kind::NotObject => write!(f, "{path} doesn't hold a settings object"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            Kind::Io(e) => Some(e),
            Kind::Parse(_) | Kind::NotObject => None,
        }
    }
}

/// The server's global config folder on this computer, such as
/// `~/.config/harlo`.
///
/// Returns `None` when neither the config folder nor the home folder can be
/// found.
#[must_use]
pub fn folder() -> Option<PathBuf> {
    crate::paths::config()
}

/// The global file in `folder`: `harlo.jsonc` when there is one, since the
/// server prefers it, otherwise `harlo.json`, which may not exist yet.
#[must_use]
pub fn file(folder: &Path) -> PathBuf {
    NAMES
        .iter()
        .map(|name| folder.join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| folder.join(NAMES[1]))
}

/// The model new sessions use by default, as `provider/model`, if the
/// global file in `folder` names one.
///
/// # Errors
///
/// Fails when the file exists but can't be read or isn't valid JSONC.
pub fn model(folder: &Path) -> Result<Option<String>, Error> {
    let path = file(folder);
    let Some(root) = parse(&path)? else {
        return Ok(None);
    };
    let value = root
        .object_value()
        .and_then(|object| object.get(MODEL))
        .and_then(|prop| prop.value())
        .and_then(|value| value.as_string_lit())
        .and_then(|text| text.decoded_value().ok());
    Ok(value)
}

/// Sets the model new sessions use, as `provider/model`, in the global file
/// in `folder`; `None` removes the setting so the server picks again.
///
/// The rest of the file stays as it was. A missing file or folder is
/// created.
///
/// # Errors
///
/// Fails when the file can't be read or written, isn't valid JSONC, or
/// doesn't hold an object.
pub fn set_model(folder: &Path, model: Option<&str>) -> Result<(), Error> {
    set(folder, MODEL, model.map(CstInputValue::from))
}

/// Whether the server keeps snapshots of a project's files before each turn,
/// so undoing a turn can put them back: on unless the global file in
/// `folder` turns them off.
///
/// # Errors
///
/// Fails when the file exists but can't be read or isn't valid JSONC.
pub fn snapshots(folder: &Path) -> Result<bool, Error> {
    let path = file(folder);
    let Some(root) = parse(&path)? else {
        return Ok(true);
    };
    let off = root
        .object_value()
        .and_then(|object| object.get(SNAPSHOTS))
        .and_then(|prop| prop.value())
        .and_then(|value| value.as_boolean_lit())
        .is_some_and(|value| !value.value());
    Ok(!off)
}

/// Turns the server's snapshots on or off in the global file in `folder`.
/// On, the default, removes the setting.
///
/// # Errors
///
/// Fails as [`set_model`] does.
pub fn set_snapshots(folder: &Path, on: bool) -> Result<(), Error> {
    set(
        folder,
        SNAPSHOTS,
        (!on).then_some(CstInputValue::from(false)),
    )
}

/// Sets the snapshots as [`set_snapshots`] does, on a blocking thread.
///
/// # Errors
///
/// Returns the errors of [`set_snapshots`], or an error when the thread is
/// cancelled.
pub async fn set_snapshots_later(folder: PathBuf, on: bool) -> Result<(), Error> {
    later(folder, move |folder| set_snapshots(folder, on)).await
}

/// The `sandbox` setting of the global file at `path`, when it has one.
fn sandbox_setting(path: &Path) -> Result<Option<jsonc_parser::cst::CstNode>, Error> {
    Ok(parse(path)?
        .and_then(|root| root.object_value())
        .and_then(|object| object.get(SANDBOX))
        .and_then(|prop| prop.value()))
}

/// Whether agents' commands run in the sandbox, where they change only
/// their project and can't read places that hold secrets: on unless the
/// global file in `folder` turns it off.
///
/// # Errors
///
/// Fails when the file exists but can't be read or isn't valid JSONC.
pub fn sandbox(folder: &Path) -> Result<bool, Error> {
    let Some(setting) = sandbox_setting(&file(folder))? else {
        return Ok(true);
    };
    let enabled = match setting.as_object() {
        Some(object) => object.get(ENABLED).and_then(|prop| prop.value()),
        None => Some(setting),
    };
    let off = enabled
        .and_then(|value| value.as_boolean_lit())
        .is_some_and(|value| !value.value());
    Ok(!off)
}

/// Turns the sandbox for agents' commands on or off in the global file in
/// `folder`. On, the default, removes the setting; folders the file names
/// for the sandbox stay.
///
/// # Errors
///
/// Fails as [`set_model`] does.
pub fn set_sandbox(folder: &Path, on: bool) -> Result<(), Error> {
    let off = (!on).then_some(CstInputValue::from(false));
    let names_folders = sandbox_setting(&file(folder))?.is_some_and(|s| s.as_object().is_some());
    if names_folders {
        set_at(folder, &[SANDBOX, ENABLED], off)
    } else {
        set(folder, SANDBOX, off)
    }
}

/// Sets the sandbox as [`set_sandbox`] does, on a blocking thread.
///
/// # Errors
///
/// Returns the errors of [`set_sandbox`], or an error when the thread is
/// cancelled.
pub async fn set_sandbox_later(folder: PathBuf, on: bool) -> Result<(), Error> {
    later(folder, move |folder| set_sandbox(folder, on)).await
}

/// What the global file sets for every session of the server.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionConfig {
    /// Whether keys and passwords are kept from models: on unless turned
    /// off.
    pub hide_secrets: bool,
    /// What a session may cost, in US dollars, before the person is asked
    /// whether it goes on; none unless set.
    pub spending_limit: Option<f64>,
    /// Whether agents may open apps on a desktop of their own, which nobody
    /// sees: off unless turned on.
    pub hidden_desktop: bool,
}

impl SessionConfig {
    /// Reads them from the global file in `folder`.
    ///
    /// # Errors
    ///
    /// Fails when the file exists but can't be read or isn't valid JSONC.
    pub fn read(folder: &Path) -> Result<Self, Error> {
        let root = parse(&file(folder))?.and_then(|root| root.object_value());
        let value = |key: &str| root.as_ref()?.get(key)?.value();
        let is = |key: &str, wanted: bool| {
            value(key)
                .and_then(|v| v.as_boolean_lit())
                .is_some_and(|v| v.value() == wanted)
        };
        let spending_limit = value(SPENDING_LIMIT)
            .and_then(|v| v.as_number_lit()?.to_string().parse().ok())
            .filter(|dollars| *dollars > 0.0);
        Ok(Self {
            hide_secrets: !is(HIDE_SECRETS, false),
            spending_limit,
            hidden_desktop: is(HIDDEN_DESKTOP, true),
        })
    }

    /// Writes them to the global file in `folder`, each as its default does
    /// by leaving it out.
    ///
    /// # Errors
    ///
    /// Fails as [`set_model`] does.
    pub fn write(self, folder: &Path) -> Result<(), Error> {
        let shown = (!self.hide_secrets).then_some(CstInputValue::from(false));
        set(folder, HIDE_SECRETS, shown)?;
        let limit = self.spending_limit;
        set(
            folder,
            SPENDING_LIMIT,
            limit.map(|dollars| CstInputValue::Number(dollars.to_string())),
        )?;
        let apps = self.hidden_desktop.then_some(CstInputValue::from(true));
        set(folder, HIDDEN_DESKTOP, apps)
    }

    /// Reads them as [`Self::read`] does, on a blocking thread.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::read`], or an error when the thread is
    /// cancelled.
    pub async fn read_later(folder: PathBuf) -> Result<Self, Error> {
        later(folder, Self::read).await
    }

    /// Writes them as [`Self::write`] does, on a blocking thread.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::write`], or an error when the thread is
    /// cancelled.
    pub async fn write_later(self, folder: PathBuf) -> Result<(), Error> {
        later(folder, move |folder| self.write(folder)).await
    }
}

/// Whether the server runs automations (Harlo's schedules): the top-level
/// `automations` in the global file in `folder`, on unless set to `false`.
///
/// # Errors
///
/// Fails when the file exists but can't be read or isn't valid JSONC.
pub fn automations(folder: &Path) -> Result<bool, Error> {
    let path = file(folder);
    let Some(root) = parse(&path)? else {
        return Ok(true);
    };
    let off = root
        .object_value()
        .and_then(|object| object.get(AUTOMATIONS))
        .and_then(|prop| prop.value())
        .and_then(|value| value.as_boolean_lit())
        .is_some_and(|value| !value.value());
    Ok(!off)
}

/// Turns the server's automations on or off in the global file in `folder`.
///
/// On, the default, removes the setting; off writes `"automations": false`.
/// Either way the `experimental.automations` of older releases goes, since
/// The server now warns about it.
///
/// # Errors
///
/// Fails as [`set_model`] does, or when `experimental` isn't an object.
pub fn set_automations(folder: &Path, on: bool) -> Result<(), Error> {
    set_at(folder, &[EXPERIMENTAL, AUTOMATIONS], None)?;
    set_at(
        folder,
        &[AUTOMATIONS],
        (!on).then_some(CstInputValue::from(false)),
    )
}

/// Sets the automations as [`set_automations`] does, on a blocking thread.
///
/// # Errors
///
/// Returns the errors of [`set_automations`], or an error when the thread
/// is cancelled.
pub async fn set_automations_later(folder: PathBuf, on: bool) -> Result<(), Error> {
    later(folder, move |folder| set_automations(folder, on)).await
}

/// A feature of the server that its config turns on or off under
/// `experimental`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Experiment {
    /// Agents keep a todo list the person can watch (`todo`).
    Todo,
    /// Reading a source file can list what it declares instead of its
    /// text (`outline`).
    Outline,
    /// Scripts an agent writes may call the session's own tools
    /// (`scriptTools`).
    ScriptTools,
    /// The system prompt opens the conversation, where a provider's cache
    /// keeps it (`cachedInstructions`).
    CachedInstructions,
    /// A new session's system prompt lists the project's recent sessions
    /// by title (`recentSessions`).
    RecentSessions,
    /// A new session's system prompt carries what earlier sessions said
    /// in the words of its first request (`recall`).
    Recall,
    /// Agents may mark standing conventions when saving notes (`rankedNotes`).
    RankedNotes,
    /// Models that write notes between tool calls show those in place of
    /// summaries of their reasoning (`progressUpdates`).
    ProgressUpdates,
}

impl Experiment {
    /// Every experimental feature, in the order Settings lists them.
    pub const ALL: [Self; 8] = [
        Self::Todo,
        Self::Outline,
        Self::ScriptTools,
        Self::CachedInstructions,
        Self::RecentSessions,
        Self::Recall,
        Self::RankedNotes,
        Self::ProgressUpdates,
    ];

    /// Its key under `experimental` in the config file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Outline => "outline",
            Self::ScriptTools => "scriptTools",
            Self::CachedInstructions => "cachedInstructions",
            Self::RecentSessions => "recentSessions",
            Self::Recall => "recall",
            Self::RankedNotes => "rankedNotes",
            Self::ProgressUpdates => "progressUpdates",
        }
    }

    /// Whether the server has it on when the config doesn't say.
    #[must_use]
    pub const fn default_on(self) -> bool {
        matches!(
            self,
            Self::Outline | Self::CachedInstructions | Self::RankedNotes
        )
    }
}

/// The experimental features that are on, by the global file in `folder`
/// and the server's defaults for those it doesn't name.
///
/// # Errors
///
/// Fails when the file exists but can't be read or isn't valid JSONC.
pub fn experiments(folder: &Path) -> Result<Vec<Experiment>, Error> {
    let named = parse(&file(folder))?
        .and_then(|root| root.object_value())
        .and_then(|object| object.object_value(EXPERIMENTAL));
    let on = |experiment: &Experiment| {
        named
            .as_ref()
            .and_then(|object| object.get(experiment.key()))
            .and_then(|prop| prop.value())
            .and_then(|value| value.as_boolean_lit())
            .map_or(experiment.default_on(), |value| value.value())
    };
    Ok(Experiment::ALL.into_iter().filter(on).collect())
}

/// Turns `experiment` on or off in the global file in `folder`.
///
/// The server's own default removes the setting, and `experimental` with
/// it once nothing else is set there.
///
/// # Errors
///
/// Fails as [`set_model`] does, or when `experimental` isn't an object.
pub fn set_experiment(folder: &Path, experiment: Experiment, on: bool) -> Result<(), Error> {
    set_at(
        folder,
        &[EXPERIMENTAL, experiment.key()],
        (on != experiment.default_on()).then_some(CstInputValue::from(on)),
    )
}

/// Sets `experiment` as [`set_experiment`] does, on a blocking thread.
///
/// # Errors
///
/// Returns the errors of [`set_experiment`], or an error when the thread
/// is cancelled.
pub async fn set_experiment_later(
    folder: PathBuf,
    experiment: Experiment,
    on: bool,
) -> Result<(), Error> {
    later(folder, move |folder| set_experiment(folder, experiment, on)).await
}

/// How the server runs an MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpRun {
    /// A program on the server's computer, spoken to over its input and
    /// output.
    Local {
        /// The program and its arguments.
        command: Vec<String>,
        /// Environment variables it gets, by name.
        environment: Vec<(String, String)>,
    },
    /// A server reached over HTTP.
    Remote {
        /// Its address.
        url: String,
        /// Headers sent with each request, such as a key.
        headers: Vec<(String, String)>,
    },
}

/// An MCP server in the global file: `mcp.servers.<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpEntry {
    /// Its name, which the server puts before its tools' names.
    pub name: String,
    /// How it runs.
    pub run: McpRun,
    /// Whether it's turned off, so the server doesn't start it.
    pub disabled: bool,
    /// Whether agents reach its tools through Code Mode scripts, the server's
    /// default, rather than as tools listed one by one.
    pub codemode: bool,
}

impl McpEntry {
    /// Reads `value`, an entry of `mcp.servers`, named `name`.
    fn from_json(name: &str, value: &serde_json::Value) -> Option<Self> {
        let pairs = |key: &str| -> Vec<(String, String)> {
            value[key]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        };
        let run = match value["type"].as_str()? {
            "local" => McpRun::Local {
                command: value["command"]
                    .as_array()?
                    .iter()
                    .filter_map(|part| part.as_str().map(str::to_owned))
                    .collect(),
                environment: pairs("environment"),
            },
            "remote" => McpRun::Remote {
                url: value["url"].as_str()?.to_owned(),
                headers: pairs("headers"),
            },
            _ => return None,
        };
        Some(Self {
            name: name.to_owned(),
            run,
            disabled: value["disabled"].as_bool().unwrap_or(false),
            codemode: value["codemode"].as_bool().unwrap_or(true),
        })
    }

    /// The entry as the file holds it.
    fn input(&self) -> CstInputValue {
        let text = |s: &str| CstInputValue::String(s.to_owned());
        let pairs = |list: &[(String, String)]| {
            CstInputValue::Object(list.iter().map(|(k, v)| (k.clone(), text(v))).collect())
        };
        let mut fields = Vec::new();
        match &self.run {
            McpRun::Local {
                command,
                environment,
            } => {
                fields.push(("type".to_owned(), text("local")));
                fields.push((
                    "command".to_owned(),
                    CstInputValue::Array(command.iter().map(|part| text(part)).collect()),
                ));
                if !environment.is_empty() {
                    fields.push(("environment".to_owned(), pairs(environment)));
                }
            }
            McpRun::Remote { url, headers } => {
                fields.push(("type".to_owned(), text("remote")));
                fields.push(("url".to_owned(), text(url)));
                if !headers.is_empty() {
                    fields.push(("headers".to_owned(), pairs(headers)));
                }
            }
        }
        if self.disabled {
            fields.push(("disabled".to_owned(), CstInputValue::Bool(true)));
        }
        if !self.codemode {
            fields.push(("codemode".to_owned(), CstInputValue::Bool(false)));
        }
        CstInputValue::Object(fields)
    }
}

/// The MCP servers the global file in `folder` sets up, in its order.
/// Entries the server wouldn't read are left out.
///
/// # Errors
///
/// Fails when the file exists but can't be read or isn't valid JSONC.
pub fn mcp_servers(folder: &Path) -> Result<Vec<McpEntry>, Error> {
    let path = file(folder);
    let Some(root) = parse(&path)? else {
        return Ok(Vec::new());
    };
    let Some(servers) = root
        .object_value()
        .and_then(|object| object.object_value(MCP))
        .and_then(|object| object.object_value(SERVERS))
    else {
        return Ok(Vec::new());
    };
    Ok(servers
        .properties()
        .into_iter()
        .filter_map(|prop| {
            let name = prop.name()?.decoded_value().ok()?;
            let value = prop.value()?.to_serde_value()?;
            McpEntry::from_json(&name, &value)
        })
        .collect())
}

/// Adds `entry` to the global file in `folder`, or replaces the server of
/// that name. The server starts it when it reloads the file.
///
/// # Errors
///
/// Fails as [`set_model`] does, or when `mcp` or its `servers` isn't an
/// object.
pub fn set_mcp_server(folder: &Path, entry: &McpEntry) -> Result<(), Error> {
    set_at(folder, &[MCP, SERVERS, &entry.name], Some(entry.input()))
}

/// Removes MCP server `name` from the global file in `folder`, and `mcp`
/// with it when nothing else is left there.
///
/// # Errors
///
/// Fails as [`set_model`] does.
pub fn remove_mcp_server(folder: &Path, name: &str) -> Result<(), Error> {
    set_at(folder, &[MCP, SERVERS, name], None)
}

/// Turns MCP server `name` in the global file in `folder` off, or on again,
/// which removes `disabled`. A server the file doesn't have is left alone.
///
/// # Errors
///
/// Fails as [`set_model`] does.
pub fn set_mcp_disabled(folder: &Path, name: &str, disabled: bool) -> Result<(), Error> {
    if !mcp_servers(folder)?.iter().any(|entry| entry.name == name) {
        return Ok(());
    }
    set_at(
        folder,
        &[MCP, SERVERS, name, "disabled"],
        disabled.then_some(CstInputValue::Bool(true)),
    )
}

/// Sets how agents reach MCP server `name`'s tools.
///
/// Through Code Mode scripts, the server's default, removes `codemode`; as
/// tools listed one by one writes `codemode: false`. A server the file
/// doesn't have is left alone.
///
/// # Errors
///
/// Fails as [`set_model`] does.
pub fn set_mcp_codemode(folder: &Path, name: &str, codemode: bool) -> Result<(), Error> {
    if !mcp_servers(folder)?.iter().any(|entry| entry.name == name) {
        return Ok(());
    }
    set_at(
        folder,
        &[MCP, SERVERS, name, "codemode"],
        (!codemode).then_some(CstInputValue::Bool(false)),
    )
}

/// Sets the server's Code Mode as [`set_mcp_codemode`] does, on a blocking
/// thread.
///
/// # Errors
///
/// Returns the errors of [`set_mcp_codemode`], or an error when the thread
/// is cancelled.
pub async fn set_mcp_codemode_later(
    folder: PathBuf,
    name: String,
    codemode: bool,
) -> Result<(), Error> {
    later(folder, move |folder| {
        set_mcp_codemode(folder, &name, codemode)
    })
    .await
}

/// Reads the MCP servers as [`mcp_servers`] does, on a blocking thread.
///
/// # Errors
///
/// Returns the errors of [`mcp_servers`], or an error when the thread is
/// cancelled.
pub async fn mcp_servers_later(folder: PathBuf) -> Result<Vec<McpEntry>, Error> {
    let path = file(&folder);
    tokio::task::spawn_blocking(move || mcp_servers(&folder))
        .await
        .map_err(|join| Error {
            path,
            kind: Kind::Io(io::Error::other(join.to_string())),
        })?
}

/// Adds or replaces a server as [`set_mcp_server`] does, on a blocking
/// thread.
///
/// # Errors
///
/// Returns the errors of [`set_mcp_server`], or an error when the thread is
/// cancelled.
pub async fn set_mcp_server_later(folder: PathBuf, entry: McpEntry) -> Result<(), Error> {
    later(folder, move |folder| set_mcp_server(folder, &entry)).await
}

/// Removes a server as [`remove_mcp_server`] does, on a blocking thread.
///
/// # Errors
///
/// Returns the errors of [`remove_mcp_server`], or an error when the thread
/// is cancelled.
pub async fn remove_mcp_server_later(folder: PathBuf, name: String) -> Result<(), Error> {
    later(folder, move |folder| remove_mcp_server(folder, &name)).await
}

/// Turns a server off or on as [`set_mcp_disabled`] does, on a blocking
/// thread.
///
/// # Errors
///
/// Returns the errors of [`set_mcp_disabled`], or an error when the thread
/// is cancelled.
pub async fn set_mcp_disabled_later(
    folder: PathBuf,
    name: String,
    disabled: bool,
) -> Result<(), Error> {
    later(folder, move |folder| {
        set_mcp_disabled(folder, &name, disabled)
    })
    .await
}

/// Sets `key` to `value` at the top of the global file in `folder`, or
/// removes it for `None`, keeping the rest of the file. A missing file or
/// folder is created.
fn set(folder: &Path, key: &str, value: Option<CstInputValue>) -> Result<(), Error> {
    set_at(folder, &[key], value)
}

/// Sets the key at `keys`, a path of nested objects, to `value` in the
/// global file in `folder`, or removes it for `None` along with an object
/// on the way that it leaves empty. The rest of the file stays as it was;
/// a missing file, folder or object on the way is created.
fn set_at(folder: &Path, keys: &[&str], value: Option<CstInputValue>) -> Result<(), Error> {
    let Some((key, outer)) = keys.split_last() else {
        return Ok(());
    };
    let path = file(folder);
    let root = match parse(&path)? {
        Some(root) => root,
        None => CstRootNode::parse(NEW_FILE, &ParseOptions::default()).map_err(|e| Error {
            path: path.clone(),
            kind: Kind::Parse(e.to_string()),
        })?,
    };
    let object = match root.value() {
        None => root.object_value_or_set(),
        Some(_) => root.object_value().ok_or_else(|| Error {
            path: path.clone(),
            kind: Kind::NotObject,
        })?,
    };
    let not_object = || Error {
        path: path.clone(),
        kind: Kind::NotObject,
    };
    // The objects on the way, outermost first.
    let mut objects = vec![object];
    for name in outer {
        let Some(parent) = objects.last() else {
            break;
        };
        let next = if value.is_some() {
            parent.object_value_or_create(name).ok_or_else(not_object)?
        } else {
            match parent.object_value(name) {
                Some(next) => next,
                None => return Ok(()),
            }
        };
        objects.push(next);
    }
    let Some(object) = objects.last() else {
        return Ok(());
    };
    match (object.get(key), value) {
        (Some(prop), Some(value)) => prop.set_value(value),
        (Some(prop), None) => prop.remove(),
        (None, Some(value)) => {
            object.append(key, value);
        }
        (None, None) => return Ok(()),
    }
    // Objects the removal left empty go too, innermost first: each is the
    // value of a property of the one before it.
    for (index, name) in outer.iter().enumerate().rev() {
        let (Some(parent), Some(object)) = (objects.get(index), objects.get(index + 1)) else {
            break;
        };
        if !object.properties().is_empty() {
            break;
        }
        if let Some(prop) = parent.get(name) {
            prop.remove();
        }
    }
    write(folder, &path, &root.to_string())
}

/// Runs `change` on the global file in `folder` on a blocking thread.
async fn later<T: Send + 'static>(
    folder: PathBuf,
    change: impl FnOnce(&Path) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let path = file(&folder);
    tokio::task::spawn_blocking(move || change(&folder))
        .await
        .map_err(|join| Error {
            path,
            kind: Kind::Io(io::Error::other(join.to_string())),
        })?
}

/// Sets the model as [`set_model`] does, on a blocking thread.
///
/// # Errors
///
/// Returns the errors of [`set_model`], or an error when the thread is
/// cancelled.
pub async fn set_model_later(folder: PathBuf, model: Option<String>) -> Result<(), Error> {
    later(folder, move |folder| set_model(folder, model.as_deref())).await
}

/// Parses the file at `path`, or `None` when there's no file.
fn parse(path: &Path) -> Result<Option<CstRootNode>, Error> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(Error {
                path: path.to_owned(),
                kind: Kind::Io(e),
            });
        }
    };
    CstRootNode::parse(&text, &ParseOptions::default())
        .map(Some)
        .map_err(|e| Error {
            path: path.to_owned(),
            kind: Kind::Parse(e.to_string()),
        })
}

/// Replaces the file at `path` with `text` in one step, so the server never
/// reads half of it, keeping the old file's permissions.
///
/// A link stays one, such as into a folder of the user's settings files:
/// what it leads to is replaced.
fn write(folder: &Path, path: &Path, text: &str) -> Result<(), Error> {
    let failed = |e: io::Error| Error {
        path: path.to_owned(),
        kind: Kind::Io(e),
    };
    fs::create_dir_all(folder).map_err(failed)?;
    // (It isn't there yet the first time.)
    let real = fs::canonicalize(path).unwrap_or_else(|_missing| path.to_owned());
    let pending = real.parent().unwrap_or(folder).join(PENDING);
    fs::write(&pending, text).map_err(failed)?;
    if let Ok(meta) = fs::metadata(&real) {
        fs::set_permissions(&pending, meta.permissions()).map_err(failed)?;
    }
    fs::rename(&pending, &real).map_err(failed)
}
