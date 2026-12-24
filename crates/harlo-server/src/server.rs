//! The server's state: the store, the event stream, and the sessions'
//! runs, inboxes and pending approvals.
//!
//! Every change is announced as an event. Durable
//! events are stored first and numbered, so a client that reconnects gets
//! the ones it missed, once and in order.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use harlo_engine::instructions::Instruction;
use harlo_engine::question::Asked;
use harlo_engine::{
    Answer, Ask, Assistant, Config, Created, Effect, ErrorInfo, Event, Gate, Message, Outcome,
    Part, Rule, Sink, Spending, StepTime, ToolState, Turn, ascending_id, descending_id, now,
};
use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

use crate::git;
use crate::store::{Location, Session, SessionTime, Store, StoredEvent};

/// What a session's turn runs with, once chosen from its folder's
/// configuration.
struct Chosen {
    folder: crate::folder::Folder,
    agent: harlo_engine::agents::Agent,
    model: harlo_engine::ModelRef,
    provider: harlo_engine::ProviderSpec,
    spec: harlo_engine::ModelSpec,
    rules: Vec<(String, Vec<Rule>)>,
    history: Vec<Message>,
}

/// Whether `message` in an inbox calls for a run: a prompt, or a
/// subagent's answer, but not a notice alone, such as a change of agent.
fn wakes(message: &Message) -> bool {
    match message {
        Message::User { .. } => true,
        // A person's own command waits for the next turn; a background
        // job's result starts one.
        Message::Synthetic {
            metadata: Some(meta),
            ..
        } => !(meta["source"] == "shell" && meta.get("jobID").is_none()),
        _ => false,
    }
}

/// How full, in percent of the model's context, a session gets before its
/// next step starts from a summary.
/// The instructions for text written outside a session.
const WRITE_SYSTEM: &str = "Write what the request asks for, and only that: no preamble, no \
    explanation, no quotes around it.";

/// Events a slow client may fall behind by before it must reconnect.
const BACKLOG: usize = 4096;

/// An event on its way to clients: its number (durable ones only) and JSON.
#[derive(Debug, Clone)]
pub struct Outgoing {
    /// Its sequence number, when it was stored.
    pub seq: Option<u64>,
    /// The event.
    pub json: Arc<str>,
}

/// A run in progress.
pub(crate) struct Run {
    stop: CancellationToken,
    asks: Vec<Pending>,
    /// The scheduled occurrence driving this turn, if any.
    pub(crate) scheduled: Option<String>,
    /// The agent's questions waiting for answers.
    pub(crate) forms: Vec<crate::forms::PendingForm>,
}

impl Run {
    /// Whether this turn needs a person to answer before it continues.
    pub(crate) fn waits_for_input(&self) -> bool {
        !self.asks.is_empty() || !self.forms.is_empty()
    }
}

/// A permission request waiting for an answer.
struct Pending {
    id: String,
    data: Value,
    answer: oneshot::Sender<Answer>,
}

/// What runs and what waits, guarded together.
#[derive(Default)]
pub(crate) struct Live {
    pub(crate) runs: HashMap<String, Run>,
    /// The sessions with an undo under way, during which no run starts, and
    /// whether a message came meanwhile that one is to start for.
    pub(crate) undoing: HashMap<String, bool>,
    /// Whether the server has been told to stop.
    stopping: bool,
    /// Forms answered or dismissed, with their state, by ID.
    pub(crate) settled_forms: HashMap<String, Value>,
    /// Prompts not yet delivered to a run, by session.
    pub(crate) inbox: HashMap<String, Vec<(Message, String)>>,
    /// Inbox IDs reserved for an individual scheduled turn.
    pub(crate) scheduled: HashSet<String>,
    /// Automations whose command or script runs now, by ID.
    pub(crate) automating: HashSet<String>,
    /// Background jobs, such as subagents, by ID.
    pub(crate) jobs: HashMap<String, Value>,
    /// Files clients watch.
    pub(crate) watches: crate::watch::Watches,
    /// The files sessions read and wrote.
    pub(crate) known: crate::stale::Known,
    /// Background commands going, by job ID, to stop them.
    pub(crate) shells: HashMap<String, CancellationToken>,
    /// The commands agents are waiting for, by session and call, each
    /// with what tells its turn a person asked not to wait for it.
    pub(crate) waited: HashMap<(String, String), Arc<tokio::sync::Notify>>,
    /// The terminals the server runs, by ID.
    pub(crate) ptys: HashMap<String, Arc<crate::pty::Terminal>>,
    /// Where random web searches stand.
    pub(crate) searches: crate::search::Searches,
    /// Version of the server-wide memory settings and manager edits.
    pub(crate) memory_changes: u64,
    /// A project switch only invalidates its own prompts.
    pub(crate) project_memory_changes: HashMap<String, u64>,
    /// What is known of the providers' use.
    pub(crate) usage: crate::usage::Usage,
    /// Where sessions stand at their spending limit, by the session that
    /// began the work.
    pub(crate) spending: HashMap<String, crate::spending::AtLimit>,
    /// The parts of sessions' system prompts that are held still, by
    /// session.
    steady: HashMap<String, Steady>,
}

impl Live {
    /// Marks session `id` as running, unless it is; returns what stops the
    /// run it marked.
    fn begin(&mut self, id: &str) -> Option<CancellationToken> {
        if self.runs.contains_key(id) {
            return None;
        }
        let stop = CancellationToken::new();
        let run = Run {
            stop: stop.clone(),
            asks: Vec::new(),
            scheduled: None,
            forms: Vec::new(),
        };
        self.runs.insert(id.to_owned(), run);
        Some(stop)
    }
}

/// A warm session keeps its date, instructions and conversation recall stable
/// for the provider cache. Memory is refreshed on each turn; Context reads
/// exactly what was injected rather than the latest contents on disk.
#[derive(Debug)]
struct Steady {
    /// The memory settings in effect when these notes were selected.
    memory_changes: u64,
    memory_agent: String,
    notes: String,
    /// The project's recent sessions, as the system prompt lists them;
    /// empty when it lists none.
    recent: String,
    /// What earlier sessions said that bears on the prompt the session's
    /// turn began with, as the system prompt carries it; empty when it
    /// carries none.
    recall: String,
    date: String,
    /// The instruction files as the system prompt carries them.
    instructions: Vec<Instruction>,
    /// The instruction files as the session last heard of them: from the
    /// prompt, or from an update since.
    told: Vec<Instruction>,
    /// When a turn last used it, in Unix milliseconds.
    used: i64,
}

/// What of a system prompt stays as it is while a session is warm.
struct SteadyParts {
    notes: String,
    recent: String,
    recall: String,
    date: String,
    instructions: Vec<Instruction>,
}

/// How long after a session's last turn a provider may still hold its
/// conversation in cache, in milliseconds: the longest any offers, an
/// hour. A session idle for longer refreshes the date and recall.
const WARM_MS: i64 = 60 * 60 * 1000;

/// The global config file as last read.
#[derive(Debug)]
struct Global {
    /// Where config files are looked for.
    home: PathBuf,
    /// The configuration.
    config: Config,
    /// The file's text as read, for `/api/config`.
    text: Option<Value>,
    /// When the file read was last changed, to notice edits.
    stamp: Option<std::time::SystemTime>,
}

/// When the global config file in `home` was last changed.
fn stamp(home: &std::path::Path) -> Option<std::time::SystemTime> {
    let folder = harlo_engine::config_folder(home);
    harlo_engine::CONFIG_FILES
        .iter()
        .find_map(|n| std::fs::metadata(folder.join(n)).ok())
        .and_then(|m| m.modified().ok())
}

/// The text of the config file `config` was read from.
fn text_of(config: &Config) -> Option<Value> {
    config
        .source
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| jsonc_value(&t))
}

/// The server.
pub struct Server {
    pub(crate) store: Store,
    /// Server-owned Markdown files. A failed upgrade never falls back to stale notes.
    pub(crate) memory_files: Result<Mutex<crate::workspaces::Workspaces>, String>,
    /// The global config file, read again when it changes.
    global: Mutex<Global>,
    /// The model catalog: the bundled one, or the last fetched.
    pub(crate) catalog: Mutex<Arc<harlo_engine::catalog::Catalog>>,
    /// Browser sign-ins under way.
    pub(crate) attempts: crate::oauth::Attempts,
    /// Held while sign-in tokens are refreshed: a refresh token works
    /// once, so two refreshes at a time would end the sign-in.
    pub(crate) refreshing: tokio::sync::Mutex<()>,
    /// The scheduled prompts the last stop of the server cut short, whose
    /// notices go out once it runs again.
    pub(crate) stopped: Mutex<Vec<String>>,
    /// Serializes file saves, including aliases of the same path.
    pub(crate) saving: Arc<tokio::sync::Mutex<()>>,
    /// The plugins in use, as last worked out.
    pub(crate) plugins: Mutex<crate::plugins::Cache>,
    /// MCP server connections.
    pub(crate) mcp: crate::mcp::Mcp,
    /// The models Claude Code last listed.
    pub(crate) claude_models: Mutex<Vec<harlo_engine::ModelSpec>>,
    pub(crate) config_dir: PathBuf,
    pub(crate) password: Option<String>,
    /// Phone access, hosted here.
    pub phone: Arc<crate::PhoneHost>,
    /// Where the projects' shadow repositories are kept.
    pub(crate) snapshots: PathBuf,
    /// The shadow repositories in use, by folder.
    shadows: Mutex<HashMap<String, harlo_engine::snapshot::Shadow>>,
    /// The server's own files, which no agent's tool reads or changes.
    pub(crate) sealed: Vec<PathBuf>,
    /// Whether this system can confine commands (asked once, at start).
    confines: bool,
    /// What the person answered about projects' own settings since the
    /// server started, by the key they're saved under.
    pub(crate) trust: Mutex<HashMap<String, bool>>,
    events: broadcast::Sender<Outgoing>,
    emitting: Mutex<()>,
    pub(crate) live: Mutex<Live>,
    /// Models run on this computer: engines and their servers.
    pub(crate) local: crate::local::Local,
    /// The agents sessions run as.
    pub(crate) agents: Vec<harlo_engine::agents::Agent>,
    /// Keeps the secrets sessions meet out of what models are sent.
    pub(crate) secrets: Arc<harlo_engine::secrets::Vault>,
    /// Sessions' hidden desktops.
    pub(crate) hidden_desktops: crate::hidden_desktop::Desktops,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("config", &self.config_dir)
            .finish_non_exhaustive()
    }
}

/// Why a request failed.
#[derive(Debug)]
pub enum Refusal {
    /// There's no such session or request.
    NotFound(String),
    /// The request was wrong.
    Bad(String),
    /// The request was already answered differently.
    Settled(String),
    /// The store failed.
    Store(String),
    /// What's to be made is there already.
    Exists(String),
    /// A worktree couldn't be made or removed; `force` when removing it
    /// with force would.
    Worktree {
        /// What went wrong.
        message: String,
        /// Whether forcing would remove it.
        force: bool,
    },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(why)
            | Self::Bad(why)
            | Self::Settled(why)
            | Self::Store(why)
            | Self::Exists(why)
            | Self::Worktree { message: why, .. } => f.write_str(why),
        }
    }
}

impl From<rusqlite::Error> for Refusal {
    fn from(e: rusqlite::Error) -> Self {
        Self::Store(e.to_string())
    }
}

/// What the words standing for secrets depend on, made on the first start
/// and kept: a session's words stay the same over a restart.
fn secret_salt(store: &Store) -> Vec<u8> {
    /// The setting it's kept as.
    const KEY: &str = "secrets.salt";
    let kept = store.setting(KEY).ok().flatten();
    if let Some(salt) = kept.and_then(|text| hex::decode(text).ok()) {
        return salt;
    }
    let mut salt = vec![0; 16];
    if let Err(error) = getrandom::fill(&mut salt) {
        tracing::error!(name: "secrets.salt.unmade", %error, "no randomness for the words of secrets");
    }
    if let Err(error) = store.put_setting(KEY, &hex::encode(&salt)) {
        tracing::warn!(name: "secrets.salt.unkept", %error, "secrets get other words after a restart");
    }
    salt
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Server {
    /// A server over `store`, with the configuration from `config_home`.
    #[must_use]
    pub fn new(
        store: Store,
        config: Config,
        config_home: &std::path::Path,
        password: Option<String>,
        phone: Arc<crate::PhoneHost>,
        snapshots: PathBuf,
        mut sealed: Vec<PathBuf>,
    ) -> Self {
        let global = Global {
            home: config_home.to_path_buf(),
            text: text_of(&config),
            stamp: stamp(config_home),
            config,
        };
        let (events, _) = broadcast::channel(BACKLOG);
        let agents = harlo_engine::agents::builtins(&snapshots.with_file_name("plans"));
        let root = snapshots.with_file_name("workspaces");
        let memory_files = crate::memory_files::open(&store, &root).map(Mutex::new);
        if let Err(why) = &memory_files {
            tracing::error!(name: "memory.open.failed", error = %why, "memory workspace unavailable");
        }
        sealed.push(harlo_engine::tools::real_path(&root));
        end_unfinished(&store);
        let stopped = store.end_scheduled_prompts().unwrap_or_else(|error| {
            tracing::error!(%error, "couldn't end interrupted scheduled prompts");
            Vec::new()
        });
        crate::goals::pause_unfinished(&store);
        // What waited for a run goes with the next prompt, as after a
        // stopped run: the server starts no work of its own.
        let mut live = Live::default();
        match store.waiting() {
            Ok(waiting) => {
                for (session, message, delivery) in waiting {
                    let queue = live.inbox.entry(session).or_default();
                    queue.push((message, delivery));
                }
            }
            Err(error) => {
                tracing::error!(name: "waiting.read.failed", %error, "couldn't read waiting messages");
            }
        }
        Self {
            secrets: Arc::new(harlo_engine::secrets::Vault::new(secret_salt(&store))),
            hidden_desktops: Mutex::default(),
            store,
            memory_files,
            global: Mutex::new(global),
            catalog: Mutex::new(Arc::new(harlo_engine::catalog::Catalog::bundled())),
            attempts: Mutex::default(),
            refreshing: tokio::sync::Mutex::default(),
            stopped: Mutex::new(stopped),
            saving: Arc::default(),
            plugins: Mutex::default(),
            mcp: crate::mcp::Mcp::default(),
            claude_models: Mutex::default(),
            config_dir: harlo_engine::config_folder(config_home),
            password,
            phone,
            snapshots,
            shadows: Mutex::default(),
            trust: Mutex::default(),
            sealed,
            confines: harlo_engine::sandbox::supported(),
            events,
            emitting: Mutex::new(()),
            live: Mutex::new(live),
            local: crate::local::Local::default(),
            agents,
        }
    }

    /// The global configuration and its file's text, read again when the
    /// file has changed since; an unreadable edit keeps what was read.
    pub(crate) fn global(&self) -> (Config, Option<Value>) {
        let mut global = lock(&self.global);
        let now_stamp = stamp(&global.home);
        if now_stamp != global.stamp {
            global.stamp = now_stamp;
            match Config::load(&global.home) {
                Ok(config) => {
                    global.text = text_of(&config);
                    global.config = config;
                }
                Err(e) => {
                    tracing::warn!(name: "config.global.unreadable", error = %e, "keeping the config as last read");
                }
            }
        }
        (global.config.clone(), global.text.clone())
    }

    /// The shadow repository recording the files of the project in
    /// `directory`.
    pub(crate) fn shadow(&self, directory: &str) -> harlo_engine::snapshot::Shadow {
        lock(&self.shadows)
            .entry(directory.to_owned())
            .or_insert_with(|| {
                harlo_engine::snapshot::Shadow::new(
                    &self.snapshots.join(Self::shadow_key(directory)),
                    std::path::Path::new(directory),
                )
            })
            .clone()
    }

    /// The name of the folder the files of the project in `directory` are
    /// recorded in.
    pub(crate) fn shadow_key(directory: &str) -> String {
        use sha2::Digest as _;
        hex::encode(&sha2::Sha256::digest(directory.as_bytes())[..16])
    }

    /// The folders of projects whose files were recorded since the server
    /// started.
    pub(crate) fn recorded(&self) -> Vec<String> {
        lock(&self.shadows).keys().cloned().collect()
    }

    /// The server's password, if it has one.
    #[must_use]
    pub fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }

    /// Says the server is about to stop.
    ///
    /// From here on a run that fails is left as it is, unfinished: its
    /// connections go as the server does, and that isn't the run's
    /// failure. The next start ends it as stopped by the server, with
    /// what it had streamed, as it does for a server that was killed.
    pub fn begin_stop(&self) {
        lock(&self.live).stopping = true;
    }

    /// Whether [`Self::begin_stop`] was called.
    pub(crate) fn stopping(&self) -> bool {
        lock(&self.live).stopping
    }

    /// Announces an event. With `durable`, it's stored under that ID first
    /// and numbered.
    pub(crate) fn emit(
        &self,
        kind: &str,
        data: Value,
        directory: Option<&str>,
        durable: Option<&str>,
    ) {
        let mut body = json!({ "id": ascending_id("evt"), "created": now(), "type": kind });
        body["data"] = data;
        if let Some(d) = directory {
            body["location"] = json!({ "directory": d });
        }
        let _order = lock(&self.emitting);
        let seq = durable.and_then(|aggregate| match self.store.append_event(aggregate, &body) {
            Ok(seq) => Some(seq),
            Err(e) => {
                tracing::error!(name: "event.store.failed", kind, error = %e, "couldn't store an event");
                None
            }
        });
        if let (Some(seq), Some(aggregate)) = (seq, durable) {
            body["durable"] = durable_field(aggregate, seq);
        }
        // (No one listening is fine.)
        let _ = self.events.send(Outgoing {
            seq,
            json: body.to_string().into(),
        });
    }

    /// New events from now on.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Outgoing> {
        self.events.subscribe()
    }

    /// The stored events after `after`, as clients receive them.
    pub(crate) fn replay(&self, after: u64) -> Vec<Outgoing> {
        self.store
            .events_after(after)
            .unwrap_or_default()
            .into_iter()
            .map(
                |StoredEvent {
                     seq,
                     aggregate,
                     mut body,
                 }| {
                    body["durable"] = durable_field(&aggregate, seq);
                    Outgoing {
                        seq: Some(seq),
                        json: body.to_string().into(),
                    }
                },
            )
            .collect()
    }

    /// Makes a session working in `directory`.
    ///
    /// # Errors
    ///
    /// Fails when the folder doesn't exist or the store fails.
    pub(crate) async fn create_session(&self, directory: &str) -> Result<Session, Refusal> {
        if !std::path::Path::new(directory).is_dir() {
            return Err(Refusal::Bad(format!("{directory} isn't a folder.")));
        }
        let project_id = git::project_id(directory).await;
        let created = now();
        let session = Session {
            id: descending_id("ses"),
            project_id: project_id.clone(),
            location: Location {
                directory: directory.to_owned(),
            },
            title: None,
            time: SessionTime {
                created,
                updated: created,
                busy: None,
                idle: None,
                archived: None,
            },
            cost: 0.0,
            tokens: harlo_engine::Tokens::default(),
            outcome: None,
            revert: None,
            permissions: Vec::new(),
            model: None,
            agent: None,
            parent_id: None,
            fork: None,
        };
        self.store.put_session(&session)?;
        self.emit(
            "session.created",
            json!({
                "sessionID": session.id, "slug": session.id, "version": env!("CARGO_PKG_VERSION"),
                "projectID": project_id, "location": session.location, "subpath": "",
            }),
            Some(directory),
            Some(&session.id),
        );
        Ok(session)
    }

    /// Makes a child of session `parent` for a subagent running as `agent`,
    /// titled `title`.
    ///
    /// # Errors
    ///
    /// Fails when the store fails.
    pub(crate) fn create_child(
        &self,
        parent: &Session,
        agent: &str,
        title: &str,
        model: Option<harlo_engine::ModelRef>,
    ) -> Result<Session, Refusal> {
        let created = now();
        let session = Session {
            id: descending_id("ses"),
            project_id: parent.project_id.clone(),
            location: parent.location.clone(),
            title: Some(title.to_owned()),
            time: SessionTime {
                created,
                updated: created,
                busy: None,
                idle: None,
                archived: None,
            },
            cost: 0.0,
            tokens: harlo_engine::Tokens::default(),
            outcome: None,
            revert: None,
            permissions: Vec::new(),
            model,
            agent: Some(agent.to_owned()),
            parent_id: Some(parent.id.clone()),
            fork: None,
        };
        self.store.put_session(&session)?;
        self.emit(
            "session.created",
            json!({
                "sessionID": session.id, "slug": session.id, "version": env!("CARGO_PKG_VERSION"),
                "projectID": session.project_id, "parentID": parent.id,
                "location": session.location, "subpath": "", "title": title, "agent": agent,
            }),
            Some(&session.location.directory),
            Some(&session.id),
        );
        Ok(session)
    }

    /// The session `id`.
    ///
    /// # Errors
    ///
    /// Fails when there's no such session or the store fails.
    pub(crate) fn session(&self, id: &str) -> Result<Session, Refusal> {
        self.store
            .session(id)?
            .ok_or_else(|| Refusal::NotFound(format!("There's no session {id}.")))
    }

    /// Changes session `id` as `change` says and saves it, as one step, so
    /// nothing else changing it meanwhile is undone.
    ///
    /// # Errors
    ///
    /// Fails when there's no such session or the store fails.
    pub(crate) fn change(
        &self,
        id: &str,
        change: impl FnOnce(&mut Session),
    ) -> Result<Session, Refusal> {
        self.store
            .change_session(id, change)?
            .ok_or_else(|| Refusal::NotFound(format!("There's no session {id}.")))
    }

    /// The permission rules `session`'s next turn runs with: its own, else
    /// what it takes from the session that started it.
    ///
    /// A subagent is held back as its parent is: it takes the parent's
    /// rules that ask or refuse. What lets the parent act unasked was said
    /// of the parent alone and isn't passed on, except Unattended mode, in
    /// the same project and folder. Read at each turn's start, so a later
    /// turn doesn't keep what the parent no longer has.
    pub(crate) fn turn_permissions(&self, session: &Session) -> Vec<Rule> {
        if !session.permissions.is_empty() {
            return session.permissions.clone();
        }
        let mut here = true;
        let mut parent = session.parent_id.clone();
        for _ in 0..crate::subagents::DEEPEST {
            let Some(ancestor) = parent.as_deref().and_then(|id| self.session(id).ok()) else {
                break;
            };
            here &= ancestor.project_id == session.project_id
                && ancestor.location.directory == session.location.directory;
            if harlo_engine::unattended(&ancestor.permissions) {
                return if here {
                    ancestor.permissions
                } else {
                    Vec::new()
                };
            }
            if !ancestor.permissions.is_empty() {
                let mut rules = ancestor.permissions;
                rules.retain(|rule| rule.effect != Effect::Allow);
                return rules;
            }
            parent = ancestor.parent_id;
        }
        Vec::new()
    }

    /// Changes a session's permission rules or title.
    ///
    /// # Errors
    ///
    /// Fails when there's no such session or the store fails.
    pub(crate) fn update_session(
        &self,
        id: &str,
        permissions: Option<Vec<Rule>>,
        title: Option<String>,
    ) -> Result<(), Refusal> {
        self.session(id)?;
        if let Some(rules) = permissions {
            let session = self.change(id, |s| {
                s.permissions = rules;
                s.time.updated = now();
            })?;
            self.emit(
                "session.permissions",
                json!({ "sessionID": id, "permissions": session.permissions }),
                None,
                Some(id),
            );
        }
        if let Some(title) = title {
            self.change(id, |s| {
                s.title = Some(title.clone());
                s.time.updated = now();
            })?;
            self.emit(
                "session.renamed",
                json!({ "sessionID": id, "title": title }),
                None,
                Some(id),
            );
        }
        Ok(())
    }

    /// Takes a prompt for session `id`: delivered now when it's idle, or
    /// when its run is ready for it. Sending the same message ID again
    /// changes nothing.
    ///
    /// # Errors
    ///
    /// Fails when there's no such session or the store fails.
    pub(crate) fn prompt(
        self: &Arc<Self>,
        id: &str,
        message_id: Option<String>,
        text: &str,
        delivery: &str,
        skills: Vec<harlo_engine::skills::Attached>,
        files: Vec<harlo_engine::attachment::File>,
    ) -> Result<Value, Refusal> {
        let session = self.session(id)?;
        let message_id = message_id.unwrap_or_else(|| ascending_id("msg"));
        let created = now();
        let mut payload = json!({ "text": text });
        if !skills.is_empty() {
            payload["skills"] = json!(skills);
        }
        if !files.is_empty() {
            payload["files"] = json!(files);
        }
        let answer = json!({ "data": {
            "id": message_id, "sessionID": id, "time": { "created": created }, "type": "user",
            "payload": payload, "delivery": delivery,
        }});
        let queued = lock(&self.live)
            .inbox
            .get(id)
            .is_some_and(|q| q.iter().any(|(m, _)| m.id() == message_id));
        if queued || self.store.has_message(&message_id)? {
            return Ok(answer);
        }
        if session.title.is_none() {
            let first = title_of(text);
            self.update_session(id, None, Some(first.clone()))?;
            tokio::spawn(Arc::clone(self).name_session(session.clone(), text.to_owned(), first));
        }
        // A new prompt keeps a staged undo: the undone messages go. (One
        // under way sees to that itself, once it's over.)
        if session.revert.is_some() && !lock(&self.live).undoing.contains_key(id) {
            self.commit_revert(id)?;
        }
        let message = Message::User {
            id: message_id.clone(),
            time: Created { created },
            text: text.to_owned(),
            skills,
            files,
        };
        let said = json!({ "inboxID": message_id, "sessionID": id, "item": { "type": "user", "payload": payload, "delivery": delivery } });
        self.enqueue(id, message, delivery, said, &session.location.directory);
        Ok(answer)
    }

    /// Keeps `message`, which is about to wait in session `id`'s inbox, so
    /// that it still does after a restart.
    fn keep_waiting(&self, id: &str, message: &Message, delivery: &str) {
        // (A summary asked for is as easily asked for again.)
        if matches!(message, Message::Compaction(_)) {
            return;
        }
        if let Err(error) = self.store.wait(id, message, delivery) {
            tracing::error!(name: "waiting.store.failed", %error, "couldn't keep a waiting message");
        }
    }

    /// Puts `message` in session `id`'s inbox, for the next run it has.
    pub(crate) fn leave(&self, id: &str, message: Message, delivery: &str) {
        self.keep_waiting(id, &message, delivery);
        lock(&self.live)
            .inbox
            .entry(id.to_owned())
            .or_default()
            .push((message, delivery.to_owned()));
    }

    /// Gives messages about to join session `id`, in this order, IDs that
    /// sort them after all it has.
    ///
    /// A transcript's order is that of its IDs, and a message's says when it
    /// was written, by the clock of whoever wrote it. One that waited for a
    /// turn to end belongs after that turn, not back among its steps; and
    /// one from a clock that's ahead would sort after its own answer.
    pub(crate) fn place<'a>(&self, id: &str, messages: impl Iterator<Item = &'a mut Message>) {
        let mut last = self
            .store
            .last_message_id(id)
            .unwrap_or_else(|error| {
                tracing::error!(name: "message.read.failed", %error, "couldn't read the last message");
                None
            })
            .unwrap_or_default();
        for message in messages {
            if message.id() <= last.as_str() || *message.id() > *ascending_id("msg") {
                message.set_id(harlo_engine::ascending_after("msg", &last));
            }
            message.id().clone_into(&mut last);
        }
    }

    /// Stores `message` in session `id`, where it waited as `was`, and says
    /// that it was delivered, under which ID.
    ///
    /// # Errors
    ///
    /// When it couldn't be stored.
    pub(crate) fn deliver(
        &self,
        id: &str,
        was: &str,
        message: &Message,
        directory: &str,
    ) -> Result<(), rusqlite::Error> {
        let stored = self.store.deliver(id, was, message);
        if let Err(e) = &stored {
            tracing::error!(name: "message.store.failed", error = %e, "couldn't store a message");
        }
        self.emit(
            "session.inbox.delivered",
            json!({ "sessionID": id, "inboxID": was, "messageID": message.id() }),
            Some(directory),
            Some(id),
        );
        stored
    }

    /// Puts `message` in session `id`'s inbox, and starts a run when none
    /// is going. `said` is what clients are told of it.
    pub(crate) fn enqueue(
        self: &Arc<Self>,
        id: &str,
        message: Message,
        delivery: &str,
        said: Value,
        directory: &str,
    ) {
        self.keep_waiting(id, &message, delivery);
        let start = {
            let mut live = lock(&self.live);
            live.inbox
                .entry(id.to_owned())
                .or_default()
                .push((message, delivery.to_owned()));
            // Under the lock: a client that hears of the message finds the
            // session running, and hears of its delivery after this.
            self.emit("session.inbox.enqueued", said, Some(directory), Some(id));
            if let Some(waits) = live.undoing.get_mut(id) {
                *waits = true;
                None
            } else {
                live.begin(id)
            }
        };
        if let Some(stop) = start {
            self.start_driving(id.to_owned(), stop);
        }
    }

    /// Marks session `id`'s undo as over, and starts the run that a message
    /// sent meanwhile waits for.
    ///
    /// Such a message keeps the undo it found, as one sent later does.
    pub(crate) fn undo_over(self: &Arc<Self>, id: &str) {
        let mut kept = false;
        let start = loop {
            let mut live = lock(&self.live);
            let waits = live.undoing.get(id).copied().unwrap_or(false);
            if waits && !kept {
                drop(live);
                kept = true;
                let staged = self.session(id).is_ok_and(|s| s.revert.is_some());
                if staged && let Err(error) = self.keep_undo(id) {
                    tracing::error!(name: "undo.keep.failed", %error, "couldn't keep an undo");
                }
                continue;
            }
            live.undoing.remove(id);
            break waits.then(|| live.begin(id)).flatten();
        };
        if let Some(stop) = start {
            self.start_driving(id.to_owned(), stop);
        }
    }

    /// Asks for session `id` to be summarized at its next safe point;
    /// returns the inbox item.
    ///
    /// # Errors
    ///
    /// When there's no such session.
    pub(crate) fn compact(self: &Arc<Self>, id: &str) -> Result<Value, Refusal> {
        let session = self.session(id)?;
        let pending = harlo_engine::compaction::Compaction::pending(ascending_id("msg"), "manual");
        let item = json!({
            "id": pending.id, "sessionID": id, "time": pending.time, "type": "compaction",
            "payload": {}, "delivery": "steer",
        });
        let said = json!({ "inboxID": pending.id, "sessionID": id, "item": { "type": "compaction", "payload": {}, "delivery": "steer" } });
        let message = Message::Compaction(Box::new(pending));
        self.enqueue(id, message, "steer", said, &session.location.directory);
        Ok(json!({ "data": item }))
    }

    /// Changes how a waiting item in session `id`'s inbox reaches its run.
    ///
    /// # Errors
    ///
    /// When it isn't waiting there: delivered already, or never sent.
    pub(crate) fn set_delivery(&self, id: &str, item: &str, delivery: &str) -> Result<(), Refusal> {
        let session = self.session(id)?;
        let mut live = lock(&self.live);
        if delivery != "queue" && live.scheduled.contains(item) {
            return Err(Refusal::Bad(
                "A scheduled prompt must start its own turn.".to_owned(),
            ));
        }
        let waiting = live
            .inbox
            .get_mut(id)
            .and_then(|q| q.iter_mut().find(|(m, _)| m.id() == item))
            .ok_or_else(|| Refusal::NotFound(format!("{item} isn't waiting in {id}.")))?;
        delivery.clone_into(&mut waiting.1);
        drop(live);
        self.store.set_wait(item, delivery)?;
        self.emit(
            "session.inbox.delivery.changed",
            json!({ "sessionID": id, "inboxID": item, "delivery": delivery }),
            Some(&session.location.directory),
            Some(id),
        );
        Ok(())
    }

    /// Takes a waiting item out of session `id`'s inbox; one already gone
    /// is fine.
    ///
    /// # Errors
    ///
    /// When there's no such session.
    pub(crate) fn cancel_inbox(self: &Arc<Self>, id: &str, item: &str) -> Result<(), Refusal> {
        let session = self.session(id)?;
        let (removed, scheduled) = {
            let mut live = lock(&self.live);
            let removed = live.inbox.get_mut(id).is_some_and(|q| {
                let before = q.len();
                q.retain(|(m, _)| m.id() != item);
                q.len() < before
            });
            (removed, removed && live.scheduled.remove(item))
        };
        if scheduled {
            self.scheduled_status(item, "interrupted", Some("Removed from the queue."), None);
            crate::telegram::deliver(self, item);
        }
        if removed {
            self.store.end_wait(item)?;
            self.emit(
                "session.inbox.cancelled",
                json!({ "sessionID": id, "inboxID": item }),
                Some(&session.location.directory),
                Some(id),
            );
        }
        Ok(())
    }

    /// Prompts waiting for session `id`'s run.
    pub(crate) fn inbox(&self, id: &str) -> Vec<Value> {
        lock(&self.live)
            .inbox
            .get(id)
            .map(|q| {
                q.iter()
                    .map(|(m, delivery)| match m {
                        Message::User { id, text, time, .. } => json!({
                            "id": id, "type": "user", "payload": { "text": text }, "delivery": delivery, "time": time,
                        }),
                        Message::Synthetic { id, text, time, description, metadata } => json!({
                            "id": id, "type": "synthetic", "delivery": delivery, "time": time,
                            "payload": { "text": text, "description": description, "metadata": metadata },
                        }),
                        Message::Compaction(c) => json!({
                            "id": c.id, "type": "compaction", "payload": {}, "delivery": delivery, "time": c.time,
                        }),
                        _ => Value::Null,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Marks session `id` as running, for a test of what holds during a
    /// run.
    #[cfg(test)]
    pub(crate) fn begin_run(&self, id: &str) {
        let begun = lock(&self.live).begin(id);
        assert!(begun.is_some(), "{id} runs already");
    }

    /// Whether session `id` is running.
    pub(crate) fn busy(&self) -> Vec<String> {
        lock(&self.live).runs.keys().cloned().collect()
    }

    /// Stops session `id`'s run, if it has one.
    pub(crate) fn interrupt(&self, id: &str) {
        if let Some(run) = lock(&self.live).runs.get(id) {
            run.stop.cancel();
        }
    }

    /// Session `id`'s pending permission requests.
    pub(crate) fn asks(&self, id: &str) -> Vec<Value> {
        lock(&self.live)
            .runs
            .get(id)
            .map(|r| r.asks.iter().map(|a| a.data.clone()).collect())
            .unwrap_or_default()
    }

    /// Answers permission request `request` of session `id`.
    ///
    /// Each request is decided once. The same reply again (a client
    /// retrying, or a phone and a desktop both sending it) succeeds and
    /// changes nothing; a different one is refused as settled.
    ///
    /// # Errors
    ///
    /// Fails when there's no such request, it was answered differently, or
    /// the decision isn't one of `once`, `script`, `always` and `reject`.
    pub(crate) fn reply(
        &self,
        id: &str,
        request: &str,
        decision: &str,
        message: Option<String>,
    ) -> Result<(), Refusal> {
        let answer = match decision {
            "once" => Answer::Once,
            "script" => Answer::Script,
            "always" => Answer::Always,
            "reject" => Answer::Reject(message.filter(|m| !m.trim().is_empty())),
            other => {
                return Err(Refusal::Bad(format!(
                    "{other} isn't a decision: once, script, always or reject."
                )));
            }
        };
        // Taking the request and recording its decision happen under one
        // lock, so two replies racing each other decide it once.
        let pending = {
            let mut live = lock(&self.live);
            let asks = live.runs.get_mut(id).map(|r| &mut r.asks);
            let pending = asks.and_then(|a| {
                a.iter()
                    .position(|p| p.id == request)
                    .map(|at| a.remove(at))
            });
            if pending.is_some() {
                let said = match &answer {
                    Answer::Reject(m) => m.as_deref(),
                    _ => None,
                };
                self.store
                    .record_decision(request, id, decision, said, now())?;
            }
            pending
        };
        let Some(pending) = pending else {
            return match self.store.decision(id, request)? {
                Some(made) if made == decision => Ok(()),
                Some(made) => Err(Refusal::Settled(format!(
                    "The permission request {request} was already answered: {made}."
                ))),
                None => Err(Refusal::NotFound(format!(
                    "There's no permission request {request}."
                ))),
            };
        };
        let directory = self
            .store
            .session(id)
            .ok()
            .flatten()
            .map(|s| s.location.directory);
        self.emit(
            "permission.replied",
            json!({ "sessionID": id, "requestID": request, "reply": decision }),
            directory.as_deref(),
            Some(id),
        );
        let saved = if answer == Answer::Always {
            self.save_approvals(id, &pending.data)
        } else {
            Ok(())
        };
        // This call goes ahead even if the next ones will be asked about
        // again. (The run may have been stopped meanwhile.)
        let _ = pending.answer.send(answer);
        saved
    }

    /// Asks a model for a title from the session's first message, and uses
    /// it unless the session was renamed meanwhile.
    ///
    /// The model is [`small_model`]: a title needs no long thought.
    async fn name_session(self: Arc<Self>, session: Session, first: String, provisional: String) {
        self.fresh_sign_ins().await;
        let folder = self.folder(&session.location.directory);
        let Some(model) = small_model(&folder, &session) else {
            return;
        };
        let (system, prompt) = (
            harlo_engine::generate::TITLE_SYSTEM,
            harlo_engine::generate::title_prompt(&first),
        );
        // A session on Claude Code is named by Claude Code: its models
        // answer nowhere else.
        let asked = if model.provider == harlo_engine::claude::PROVIDER {
            let prompt = self.without_secrets(&prompt);
            harlo_engine::claude::answer(&crate::claude::program(), system, &prompt).await
        } else {
            let Some((provider, _)) = folder.config.resolve(&model) else {
                return;
            };
            harlo_engine::generate::generate(
                provider,
                &model,
                system,
                &prompt,
                &CancellationToken::new(),
            )
            .await
            .map_err(|e| e.to_string())
        };
        let title = match asked {
            Ok(raw) => harlo_engine::generate::clean_title(&raw),
            Err(error) => {
                tracing::warn!(name: "session.title.failed", error, "couldn't name a session");
                None
            }
        };
        let renamed = self
            .session(&session.id)
            .is_ok_and(|s| s.title.as_deref() != Some(provisional.as_str()));
        if let Some(title) = title.filter(|_| !renamed) {
            let _ = self.update_session(&session.id, None, Some(title));
        }
    }

    /// Takes the next batch, ensuring each scheduled prompt owns a separate turn.
    fn take_turn(&self, id: &str) -> (Vec<(Message, String)>, Option<String>) {
        let mut live = lock(&self.live);
        let mut batch = live.inbox.remove(id).unwrap_or_default();
        let mut scheduled = None;
        if let Some(at) = batch
            .iter()
            .position(|(m, _)| live.scheduled.contains(m.id()))
        {
            // Agent/model notices can travel with a scheduled prompt. Earlier
            // user prompts and compactions must be delivered separately.
            let end = if batch[..at]
                .iter()
                .any(|(m, _)| wakes(m) || matches!(m, Message::Compaction(_)))
            {
                at
            } else {
                let item = batch[at].0.id();
                live.scheduled.remove(item);
                scheduled = Some(item.to_owned());
                at + 1
            };
            if end < batch.len() {
                live.inbox.insert(id.to_owned(), batch.split_off(end));
            }
        }
        if let Some(run) = live.runs.get_mut(id) {
            run.scheduled.clone_from(&scheduled);
        }
        (batch, scheduled)
    }

    /// Starts running session `id`, on its own.
    ///
    /// Should a fault in the server end the run, it's recorded as failed:
    /// a run left listed would keep the session busy, with every prompt sent
    /// to it waiting for good.
    fn start_driving(self: &Arc<Self>, id: String, stop: CancellationToken) {
        let server = Arc::clone(self);
        tokio::spawn(async move {
            let driving = tokio::spawn(Arc::clone(&server).drive(id.clone(), stop));
            if let Err(fault) = driving.await {
                tracing::error!(name: "run.panicked", error = %fault, session = id, "a run broke");
                let run = lock(&server.live).runs.remove(&id);
                server.finish(
                    &id,
                    "failed",
                    Some("Harlo's server ran into a fault of its own."),
                    run.and_then(|run| run.scheduled).as_deref(),
                );
                server.report_to_parent(&id, "failed");
            }
        });
    }

    /// Runs session `id` until its inbox is empty or it's stopped.
    async fn drive(self: Arc<Self>, id: String, stop: CancellationToken) {
        let started = |s: &mut Session| {
            let at = now();
            s.time.busy = Some(at);
            s.time.updated = at;
        };
        loop {
            let session = match self.change(&id, started) {
                Ok(session) => session,
                // Deleted meanwhile, or the store can't be written.
                Err(why) => {
                    tracing::warn!(name: "run.not_started", error = %why, session = id, "no run");
                    lock(&self.live).runs.remove(&id);
                    return;
                }
            };
            self.tell_instructions(&session).await;
            let (mut delivered, scheduled) = self.take_turn(&id);
            let inbox_ids: Vec<String> = delivered.iter().map(|(m, _)| m.id().to_owned()).collect();
            // An occurrence's ID names the run, never the message it left.
            if let Some(scheduled) = &scheduled
                && let Some((message, _)) = delivered.iter_mut().find(|(m, _)| m.id() == scheduled)
            {
                message.set_id(ascending_id("msg"));
            }
            order_notices(&mut delivered);
            self.place(&id, delivered.iter_mut().map(|(m, _)| m));
            self.emit(
                "session.execution.started",
                json!({ "sessionID": id, "scheduled": scheduled.is_some() }),
                None,
                Some(&id),
            );
            let directory = session.location.directory.clone();
            let mut prompt_store_error = None;
            for ((message, _), inbox_id) in delivered.iter().zip(&inbox_ids) {
                let is_scheduled = scheduled.as_ref() == Some(inbox_id);
                match self.deliver(&id, inbox_id, message, &directory) {
                    Ok(()) if is_scheduled => {
                        self.scheduled_status(inbox_id, "running", None, Some(message.id()));
                    }
                    Err(e) if is_scheduled => {
                        prompt_store_error =
                            Some(format!("Couldn't store the scheduled prompt: {e}"));
                    }
                    Ok(()) | Err(_) => {}
                }
            }
            let asked: Vec<_> = delivered
                .iter()
                .filter_map(|(m, _)| match m {
                    Message::Compaction(c) if c.status == "pending" => Some((**c).clone()),
                    _ => None,
                })
                .collect();
            let prompted = delivered.iter().any(|(m, _)| wakes(m));
            if delivered
                .iter()
                .any(|(m, _)| matches!(m, Message::User { .. }))
            {
                self.ask_again_at_limit(&id);
            }
            let mut ended = ("succeeded", None);
            for pending in asked {
                ended = self.run_compaction(&session, pending, &stop).await;
            }
            // A summary asked for on its own ends the run there.
            let (word, error) = if let Some(error) = prompt_store_error {
                ("failed", Some(error))
            } else if prompted && ended.0 == "succeeded" {
                // (What this run brought the model, for one that's told
                // what's new by name.)
                let brought: Vec<String> = delivered
                    .iter()
                    .filter(|(m, _)| matches!(m, Message::User { .. } | Message::Synthetic { .. }))
                    .map(|(m, _)| m.id().to_owned())
                    .collect();
                self.run_once(&session, &brought, &stop).await
            } else {
                ended
            };
            // What the server's own stop broke isn't recorded as failed
            // or stopped: the next start ends it.
            if word != "succeeded" && self.stopping() {
                return;
            }
            if prompted {
                self.review_goal(&session, word, &stop).await;
            }
            self.plugins_turn_ended(&session, word, error.as_deref());
            self.finish(&id, word, error.as_deref(), scheduled.as_deref());

            let mut live = lock(&self.live);
            // (Notices alone, such as a change of agent, wait for a prompt.)
            let more = live.inbox.get(&id).is_some_and(|q| {
                q.iter()
                    .any(|(m, _)| wakes(m) || matches!(m, Message::Compaction(_)))
            });
            if !more || stop.is_cancelled() {
                live.runs.remove(&id);
                drop(live);
                // A subagent's answer goes to the session that asked.
                self.report_to_parent(&id, word);
                break;
            }
        }
    }

    /// Writes the summary a person asked for; returns how it ended, as
    /// [`Self::run_once`] does.
    async fn run_compaction(
        self: &Arc<Self>,
        session: &Session,
        pending: harlo_engine::compaction::Compaction,
        stop: &CancellationToken,
    ) -> (&'static str, Option<String>) {
        let hooks = Hooks::new(self, &session.id, &session.location.directory);
        let chosen = match self.choose(session, stop).await {
            Ok(chosen) => chosen,
            Err(failed) => return failed,
        };
        // A conversation with Claude Code is summarized by Claude Code.
        if chosen.provider.id == harlo_engine::claude::PROVIDER {
            return self
                .compact_claude(session, pending, chosen.model, &chosen.history, stop)
                .await;
        }
        // The turn as a step would send it: the summary request then reads
        // the conversation from the provider's cache.
        let turn = self.turn_for(session, chosen).await;
        let done = harlo_engine::compaction::compact(pending, &turn, &hooks, stop).await;
        match (done.status.as_str(), done.error) {
            ("completed", _) => ("succeeded", None),
            _ if stop.is_cancelled() => ("interrupted", None),
            (_, error) => ("failed", error.map(|e| e.message)),
        }
    }

    /// What session `session`'s next turn runs with: its folder's
    /// configuration (after asking about the project's own settings, if
    /// they wait), its agent, model, rules and history.
    ///
    /// # Errors
    ///
    /// How the run ends, as [`Self::run_once`] returns it, when no model is
    /// set up or the session can't be read.
    async fn choose(
        self: &Arc<Self>,
        session: &Session,
        stop: &CancellationToken,
    ) -> Result<Chosen, (&'static str, Option<String>)> {
        self.fresh_sign_ins().await;
        let mut folder = self.folder(&session.location.directory);
        // What the project's own config asks for waits for the person.
        if let Some(held) = folder.withheld.clone()
            && self
                .ask_trust(&session.id, &session.location.directory, &held, stop)
                .await
        {
            folder = self.folder(&session.location.directory);
        }
        let agent = folder.agent(session.agent.as_deref());
        let Some(model) = agent
            .model
            .clone()
            .or_else(|| session.model.clone())
            .or_else(|| folder.config.default_model())
        else {
            return Err((
                "failed",
                Some("No model is set up. Add a provider in Settings → Providers.".to_owned()),
            ));
        };
        let Some((provider, spec)) = folder.config.resolve(&model) else {
            return Err((
                "failed",
                Some(format!(
                    "The model {}/{} isn't in the configuration.",
                    model.provider, model.model
                )),
            ));
        };
        let (provider, spec) = (provider.clone(), spec.clone());
        let history = self
            .store
            .messages(&session.id)
            .map_err(|e| ("failed", Some(format!("Couldn't read the session: {e}"))))?;
        let own = |name: &str, rules: &[Rule]| (name.to_owned(), rules.to_vec());
        let rules = [
            own(harlo_engine::AGENT, &agent.rules),
            own(harlo_engine::PROJECT_AGENT, &agent.project_rules),
        ]
        .into_iter()
        .chain(self.plugin_rules())
        .chain([
            own(harlo_engine::CONFIG, &folder.config.permissions),
            own(harlo_engine::PROJECT, &folder.rules),
            ("saved".to_owned(), self.saved_rules(&session.project_id)),
            ("session".to_owned(), self.turn_permissions(session)),
        ])
        .collect();
        Ok(Chosen {
            folder,
            agent,
            model,
            provider,
            spec,
            rules,
            history,
        })
    }

    /// Whether agents' commands run in the sandbox: on a system that can
    /// confine them, unless the user's own configuration turns it off. A
    /// project's configuration has no say.
    pub(crate) fn confining(&self) -> bool {
        self.confines && self.global().0.sandbox.enabled
    }

    /// The sandbox agents' commands run in, with the folders of `skills`
    /// open to them; none when commands aren't confined.
    ///
    /// The server's own folders are hidden: its configuration, which
    /// holds provider keys and the permission rules, and where it keeps
    /// its sessions, its password and the phones it trusts.
    pub(crate) fn sandbox(
        &self,
        skills: &[harlo_engine::skills::Skill],
    ) -> Option<harlo_engine::sandbox::Sandbox> {
        if !self.confining() {
            return None;
        }
        let home = dirs::home_dir().unwrap_or_default();
        let named = |paths: &[String]| -> Vec<PathBuf> {
            paths
                .iter()
                .map(|path| match path.strip_prefix("~/") {
                    Some(rest) => home.join(rest),
                    None => PathBuf::from(path),
                })
                .collect()
        };
        let setting = self.global().0.sandbox;
        let mut hidden = vec![self.config_dir.clone(), crate::service::state_folder()];
        hidden.extend(self.snapshots.parent().map(Path::to_path_buf));
        hidden.extend(self.sealed.iter().cloned());
        hidden.extend(named(&setting.hidden));
        let mut shown = vec![self.snapshots.with_file_name("plans")];
        shown.extend(
            skills
                .iter()
                .filter_map(|s| s.path.parent().map(Path::to_path_buf)),
        );
        Some(harlo_engine::sandbox::Sandbox {
            helper: this_program(),
            writable: named(&setting.writable),
            hidden,
            shown,
        })
    }

    /// The engine's turn for session `session`, from what was `chosen`.
    async fn turn_for(self: &Arc<Self>, session: &Session, chosen: Chosen) -> Turn {
        let Chosen {
            folder,
            agent,
            model,
            provider,
            spec,
            rules,
            history,
        } = chosen;
        let directory = session.location.directory.clone();
        let links = self.mcp_ready(&directory).await;
        let mut system = self.system_prompt(session, &folder).await;
        if let Some(own) = &agent.system {
            system = format!("{own}\n\n{system}");
        }
        let skills = self.skills_for(&session.location.directory).await;
        // The window chosen for the model comes before the folder's.
        let cap = self
            .compaction_window(&model.provider, &model.model)
            .or(folder.config.compact_at);
        Turn {
            cwd: PathBuf::from(&directory),
            agent: agent.id.clone(),
            model,
            access: folder
                .chatgpt
                .as_ref()
                .filter(|_| provider.id == "openai")
                .map(|id| {
                    Arc::new(crate::oauth::SignIn {
                        server: Arc::clone(self),
                        id: id.clone(),
                    }) as Arc<dyn harlo_engine::Access>
                }),
            provider,
            system,
            rules,
            history,
            shadow: folder.config.snapshots.then(|| self.shadow(&directory)),
            memory: Some(self.memory_for(session, folder.config.ranked_notes)),
            jobs: Some(Arc::new(crate::shell::SessionJobs {
                server: Arc::clone(self),
                session: session.id.clone(),
            })),
            files: Some(Arc::new(crate::stale::SessionFiles {
                server: Arc::clone(self),
                session: session.id.clone(),
            })),
            subagents: Some(Arc::new(crate::subagents::SessionSubagents {
                server: Arc::clone(self),
                session: session.id.clone(),
            })),
            subagent_agents: folder.subagents(),
            script_tools: folder.config.script_tools,
            outline: folder.config.outline,
            progress_updates: folder.config.progress_updates,
            search: self.searcher(&session.id, &session.location.directory),
            code: Some(Arc::new(crate::code::ServerCatalog::new(
                Arc::clone(self),
                Some(session.id.clone()),
                links,
            ))),
            // With room left for the reply and a step's results, and never
            // past the size the configuration names, the next step starts
            // from a summary.
            compact_at: Some(harlo_engine::compaction::threshold(
                spec.context,
                spec.output,
                cap,
            )),
            sandbox: self.sandbox(&skills),
            hidden_desktop: (cfg!(target_os = "linux") && folder.config.hidden_desktop).then(
                || {
                    Arc::new(crate::hidden_desktop::SessionDesktop {
                        server: Arc::clone(self),
                        session: session.id.clone(),
                        cwd: PathBuf::from(&directory),
                    }) as Arc<dyn harlo_engine::hidden_desktop::HiddenDesktop>
                },
            ),
            skills,
            todo: folder.config.todo,
            sealed: self.sealed.clone(),
            steering: Some(Arc::new(crate::agents::SessionSteering {
                server: Arc::clone(self),
                session: session.id.clone(),
                directory: directory.clone(),
            })),
        }
    }

    /// One turn of the engine over the session's history; returns how it
    /// ended, as a stored word, and why it failed.
    async fn run_once(
        self: &Arc<Self>,
        session: &Session,
        delivered: &[String],
        stop: &CancellationToken,
    ) -> (&'static str, Option<String>) {
        let chosen = match self.choose(session, stop).await {
            Ok(chosen) => chosen,
            Err(failed) => return failed,
        };
        if chosen.provider.id == harlo_engine::claude::PROVIDER {
            // Claude Code works with its own tools; the turn Harlo's
            // engine would run is what the rest are offered from.
            let added = self.added_prompt(session, &chosen).await;
            let own = self.turn_for(session, chosen).await;
            return self.run_claude(session, own, added, delivered, stop).await;
        }
        let mut chosen = chosen;
        let provider = chosen.provider.id.clone();
        self.clear_cold(session, &mut chosen);
        let turn = self.turn_for(session, chosen).await;
        let hooks = Hooks::new(self, &session.id, &session.location.directory);
        match harlo_engine::run(turn, &hooks, &hooks, stop).await {
            Outcome::Succeeded => {
                self.note_limit(&provider, None);
                ("succeeded", None)
            }
            Outcome::Interrupted => ("interrupted", None),
            Outcome::Failed(e) => {
                self.note_limit(&provider, Some(&e));
                ("failed", Some(e.to_string()))
            }
        }
    }

    /// Clears the old tool results of a session taken up again after its
    /// provider's cache let go of it, unless the configuration says not
    /// to, and stores the messages it changed.
    fn clear_cold(&self, session: &Session, chosen: &mut Chosen) {
        let after = match chosen.folder.config.prune {
            harlo_engine::Prune::Never => return,
            harlo_engine::Prune::After(rest) => rest,
            harlo_engine::Prune::Cold => {
                harlo_engine::compaction::cold_after(&chosen.provider.wire)
            }
        };
        let now = harlo_engine::now();
        let changed = harlo_engine::compaction::clear_cold(&mut chosen.history, now, after);
        for at in changed {
            if let Err(why) = self.store.put_message(&session.id, &chosen.history[at]) {
                tracing::warn!(name: "clear.unsaved", %why, "couldn't store a cleared tool result");
            }
        }
    }

    /// Answers `prompt` from session `id`'s conversation, leaving the
    /// session as it was: no tools, nothing stored.
    ///
    /// # Errors
    ///
    /// When there's no such session or model, or the model fails.
    pub(crate) async fn aside(self: &Arc<Self>, id: &str, prompt: &str) -> Result<Value, Refusal> {
        let session = self.session(id)?;
        let (answer, cost) = self
            .ask_model(&session, prompt, &CancellationToken::new())
            .await
            .map_err(Refusal::Bad)?;
        Ok(json!({ "text": answer.text, "tokens": answer.tokens, "cost": cost }))
    }

    /// What session `session`'s model answers to `prompt` after the
    /// conversation so far, with no tools and nothing stored; and what it
    /// cost.
    ///
    /// # Errors
    ///
    /// When no model is set up, the store fails, or the model fails.
    pub(crate) async fn ask_model(
        self: &Arc<Self>,
        session: &Session,
        prompt: &str,
        stop: &CancellationToken,
    ) -> Result<(harlo_engine::generate::Answer, f64), String> {
        self.fresh_sign_ins().await;
        let folder = self.folder(&session.location.directory);
        let agent = folder.agent(session.agent.as_deref());
        let model = agent
            .model
            .clone()
            .or_else(|| session.model.clone())
            .or_else(|| folder.config.default_model())
            .ok_or_else(|| "No model is set up.".to_owned())?;
        let (provider, spec) = folder.config.resolve(&model).ok_or_else(|| {
            format!(
                "The model {}/{} isn't in the configuration.",
                model.provider, model.model
            )
        })?;
        let mut system = self.system_prompt(session, &folder).await;
        if let Some(own) = &agent.system {
            system = format!("{own}\n\n{system}");
        }
        let stored = self
            .store
            .messages(&session.id)
            .map_err(|e| format!("Couldn't read the session: {e}"))?;
        let mut history = harlo_engine::compaction::since_summary(&stored).to_vec();
        history.push(harlo_engine::generate::user(prompt));
        let answer = harlo_engine::generate::answer(provider, &model, &system, &history, stop)
            .await
            .map_err(|e| e.to_string())?;
        let cost = spec.cost(&answer.tokens);
        Ok((answer, cost))
    }

    /// Answers `prompt` with `model`, or the default one, outside any
    /// session, such as a commit message.
    ///
    /// # Errors
    ///
    /// When there's no such model, or the model fails.
    pub(crate) async fn write_text(
        self: &Arc<Self>,
        prompt: &str,
        model: Option<harlo_engine::ModelRef>,
    ) -> Result<String, Refusal> {
        self.fresh_sign_ins().await;
        let global = self.with_sign_ins();
        let model = model
            .or_else(|| global.default_model())
            .ok_or_else(|| Refusal::Bad("No model is set up.".to_owned()))?;
        let (provider, _) = global.resolve(&model).ok_or_else(|| {
            Refusal::NotFound(format!(
                "The model {}/{} isn't in the configuration.",
                model.provider, model.model
            ))
        })?;
        harlo_engine::generate::generate(
            provider,
            &model,
            WRITE_SYSTEM,
            prompt,
            &CancellationToken::new(),
        )
        .await
        .map_err(|e| Refusal::Bad(e.to_string()))
    }

    /// What Claude Code's own system prompt gets added for session
    /// `session`: the agent's own prompt, the notes kept for the project
    /// and what the configuration asks for of earlier sessions.
    ///
    /// The rest of Harlo's prompt is for its own engine: Claude Code has
    /// its own, and reads the folder's instruction files itself.
    async fn added_prompt(&self, session: &Session, chosen: &Chosen) -> String {
        let directory = &session.location.directory;
        let found = self.instructions(directory, &chosen.folder).await;
        let SteadyParts {
            notes,
            recent,
            recall,
            ..
        } = self.steady_parts(session, &chosen.folder.config, found);
        let own = chosen.agent.system.as_deref().unwrap_or_default();
        [own, self.memory_policy(session), &notes, &recent, &recall]
            .iter()
            .map(|section| section.trim())
            .filter(|section| !section.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// The notes section, what `config` asks for of earlier sessions (a
    /// list of the recent ones, what they said that bears on the task),
    /// the date and the instruction files for the system prompt of
    /// `session`, where the files now read `found`.
    ///
    /// Memory follows the files on disk. Recent sessions, recall and date
    /// remain stable while the provider may still hold the conversation.
    fn steady_parts(
        &self,
        session: &Session,
        config: &harlo_engine::Config,
        found: Vec<Instruction>,
    ) -> SteadyParts {
        let time = now();
        // Permanent Markdown can change outside the server. Re-read it even
        // on warm turns, without rebuilding unrelated recall or instructions.
        let memory_changes = lock(&self.live).memory_epoch(&session.project_id);
        let notes = self.notes_prompt(session);
        {
            let mut live = lock(&self.live);
            let changes = live.memory_epoch(&session.project_id);
            if let Some(kept) = live.steady.get_mut(&session.id)
                && changes == memory_changes
                && kept.memory_changes == changes
                && kept.memory_agent == crate::memory_files::owner(session)
                && time - kept.used < WARM_MS
            {
                kept.used = time;
                kept.notes.clone_from(&notes);
                return SteadyParts {
                    notes,
                    recent: kept.recent.clone(),
                    recall: kept.recall.clone(),
                    date: kept.date.clone(),
                    instructions: kept.instructions.clone(),
                };
            }
        }
        let asked = if config.recall {
            self.asked_of(&session.id)
        } else {
            String::new()
        };
        let mut parts = SteadyParts {
            notes,
            recent: if config.recent_sessions {
                self.recent_prompt(session)
            } else {
                String::new()
            },
            recall: if config.recall {
                self.recall_prompt(session, &asked)
            } else {
                String::new()
            },
            date: crate::stats::day(now()),
            instructions: found,
        };
        let mut live = lock(&self.live);
        // A switch may have cleared the cache while we read the notes.
        // Neither send them nor put them back, even after an off/on cycle.
        if live.memory_epoch(&session.project_id) != memory_changes {
            parts.notes.clear();
            return parts;
        }
        live.steady.insert(
            session.id.clone(),
            Steady {
                memory_changes,
                memory_agent: crate::memory_files::owner(session).to_owned(),
                notes: parts.notes.clone(),
                recent: parts.recent.clone(),
                recall: parts.recall.clone(),
                date: parts.date.clone(),
                instructions: parts.instructions.clone(),
                told: parts.instructions.clone(),
                used: time,
            },
        );
        parts
    }

    /// Queues, for session `session`, word of instruction files that
    /// changed since it last heard of them.
    ///
    /// A session a provider may still hold in cache keeps the system
    /// prompt it began with, so an edited file reaches it as a message
    /// beside the prompt that starts its next turn. A session with no
    /// prompt waiting, or whose prompt is read afresh anyway, gets none.
    async fn tell_instructions(&self, session: &Session) {
        let id = session.id.as_str();
        {
            let live = lock(&self.live);
            let warm = live
                .steady
                .get(id)
                .is_some_and(|kept| now() - kept.used < WARM_MS);
            let prompted = live
                .inbox
                .get(id)
                .is_some_and(|q| q.iter().any(|(m, _)| wakes(m)));
            if !warm || !prompted {
                return;
            }
        }
        let directory = session.location.directory.clone();
        let found = self
            .instructions(&directory, &self.folder(&directory))
            .await;
        let text = {
            let mut live = lock(&self.live);
            let Some(kept) = live.steady.get_mut(id) else {
                return;
            };
            let Some(text) = harlo_engine::instructions::update(&kept.told, &found) else {
                return;
            };
            kept.told = found;
            text
        };
        let message = Message::Synthetic {
            id: ascending_id("msg"),
            time: Created { created: now() },
            text: text.clone(),
            description: None,
            metadata: None,
        };
        self.emit(
            "session.inbox.enqueued",
            json!({
                "inboxID": message.id(), "sessionID": id,
                "item": { "type": "synthetic", "payload": { "text": text }, "delivery": "steer" },
            }),
            Some(&directory),
            Some(id),
        );
        // Ahead of the prompt it comes with, as the prompt's text reads
        // against it.
        lock(&self.live)
            .inbox
            .entry(id.to_owned())
            .or_default()
            .insert(0, (message, "steer".to_owned()));
    }

    /// The instruction files that apply in `directory`, as they read now.
    async fn instructions(
        &self,
        directory: &str,
        folder: &crate::folder::Folder,
    ) -> Vec<Instruction> {
        let root = git::toplevel(directory).await;
        let home = dirs::home_dir().unwrap_or_default();
        let search = harlo_engine::instructions::Search {
            workspace: std::path::Path::new(directory),
            project_root: root.as_deref().map(std::path::Path::new),
            home: &home,
            config_dir: &self.config_dir,
            configured: &folder.config.instructions,
            ..Default::default()
        }
        .with_env();
        harlo_engine::instructions::load(&search)
    }

    /// The project's own instruction files that apply in `directory`, as a
    /// system prompt carries them.
    pub(crate) async fn project_instructions(&self, directory: &str) -> String {
        let folder = self.folder(directory);
        let top = crate::folder::project_root(Path::new(directory));
        let top = top.as_deref().unwrap_or(Path::new(directory));
        let mut found = self.instructions(directory, &folder).await;
        found.retain(|file| file.source.starts_with(top));
        harlo_engine::instructions::render(&found)
    }

    /// Lets session `id`'s next turn read the notes and the date afresh:
    /// its conversation starts over (a summary), or it is gone.
    pub(crate) fn refresh_prompt(&self, id: &str) {
        lock(&self.live).steady.remove(id);
    }

    /// Lets every session's next turn read the notes afresh: a person
    /// changed them, and means it for the sessions going too.
    pub(crate) fn refresh_prompts(&self) {
        let mut live = lock(&self.live);
        live.memory_changes += 1;
        live.steady.clear();
    }

    /// Returns only the notes already included in this session's prompt.
    ///
    /// A missing cache or a prompt without notes gives an empty string.
    /// Reading Context doesn't refresh the cache or extend its lifetime.
    pub(crate) fn context_memory(&self, session: &Session) -> Option<String> {
        let live = lock(&self.live);
        if !self.memory_enabled(&session.project_id) {
            return None;
        }
        let notes = live
            .steady
            .get(&session.id)
            .filter(|kept| {
                kept.memory_changes == live.memory_epoch(&session.project_id)
                    && kept.memory_agent == crate::memory_files::owner(session)
            })
            .map_or("", |kept| kept.notes.trim_end());
        Some(notes.to_owned())
    }

    /// The system prompt for `session`: the agent's prompt, the project's
    /// instructions, the notes, what the configuration asks for of the
    /// project's earlier sessions, then the environment and the date.
    async fn system_prompt(&self, session: &Session, folder: &crate::folder::Folder) -> String {
        let directory = &session.location.directory;
        let root = git::toplevel(directory).await;
        let found = self.instructions(directory, folder).await;
        let SteadyParts {
            notes,
            recent,
            recall,
            date,
            instructions: found,
        } = self.steady_parts(session, &folder.config, found);
        let mut prompt = BASE_PROMPT.to_owned();
        if self.confining() {
            prompt.push_str("\n\n");
            prompt.push_str(&harlo_engine::sandbox::told(Path::new(directory)));
        }
        if !found.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&harlo_engine::instructions::render(&found));
        }
        for section in [self.memory_policy(session), &notes, &recent, &recall] {
            if !section.is_empty() {
                prompt.push_str("\n\n");
                prompt.push_str(section.trim_end());
            }
        }
        let _ = write!(
            prompt,
            "\n\nWorking folder: {directory}\nIs a git repository: {}\nPlatform: {}\nToday's date: {}",
            if root.is_some() { "yes" } else { "no" },
            std::env::consts::OS,
            date,
        );
        prompt
    }

    /// Records how a run ended.
    fn finish(
        self: &Arc<Self>,
        id: &str,
        word: &str,
        error: Option<&str>,
        scheduled: Option<&str>,
    ) {
        let time = now();
        // (Nothing is written for a session deleted while it ran.)
        if let Ok(None) = self.store.session(id) {
            return;
        }
        let idle = Message::Idle {
            id: ascending_id("msg"),
            time: Created { created: time },
            outcome: word.to_owned(),
            error: error.map(|message| ErrorInfo {
                kind: "run".to_owned(),
                message: message.to_owned(),
            }),
        };
        if let Err(e) = self.store.put_message(id, &idle) {
            tracing::error!(name: "message.store.failed", error = %e, "couldn't store a run's end");
        }
        let _ = self.change(id, |s| {
            s.outcome = Some(word.to_owned());
            s.time.idle = Some(time);
            s.time.updated = time;
        });
        if let Some(scheduled) = scheduled {
            self.scheduled_status(scheduled, word, error, None);
            crate::telegram::deliver(self, scheduled);
        }
        let mut data = json!({ "sessionID": id });
        if let Some(message) = error {
            data["error"] = json!({ "type": "run", "message": message });
        }
        self.emit(&format!("session.execution.{word}"), data, None, Some(id));
    }

    /// Stores a step and adds its usage to the session's.
    fn store_step(&self, id: &str, step: &Assistant, count: bool) {
        if let Err(e) = self
            .store
            .put_message(id, &Message::Assistant(Box::new(step.clone())))
        {
            tracing::error!(name: "message.store.failed", error = %e, "couldn't store a step");
        }
        if count {
            self.add_usage(id, &step.tokens, step.cost);
        }
    }

    /// Adds tokens and cost to session `id`'s, and says so.
    fn add_usage(&self, id: &str, tokens: &harlo_engine::Tokens, cost: f64) {
        let added = self.change(id, |session| {
            let (t, s) = (&mut session.tokens, tokens);
            t.input += s.input;
            t.output += s.output;
            t.reasoning += s.reasoning;
            t.cache.read += s.cache.read;
            t.cache.write += s.cache.write;
            session.cost += cost;
            session.time.updated = now();
        });
        if let Ok(session) = added {
            self.emit(
                "session.usage.updated",
                json!({ "sessionID": id, "cost": session.cost, "tokens": session.tokens }),
                None,
                None,
            );
        }
    }
}

/// The model for a small job beside `session`'s work, such as naming it:
/// the small one of `folder`'s configuration when it names one, else the
/// session's own, without its variant.
pub(crate) fn small_model(
    folder: &crate::folder::Folder,
    session: &Session,
) -> Option<harlo_engine::ModelRef> {
    let small = folder
        .config
        .small_model
        .clone()
        .filter(|m| folder.config.resolve(m).is_some());
    small.or_else(|| {
        let mut model = session
            .model
            .clone()
            .or_else(|| folder.config.default_model())?;
        model.variant = None;
        Some(model)
    })
}

/// What a step that stopped midway is told on the server's next start.
const STOPPED_MIDWAY: &str = "The server stopped before this step ended.";

/// This program, as it runs now, for the sandbox to start again as its
/// helper.
///
/// On Linux the running program itself, by the kernel's name for it: a
/// newer one may have taken its place on disk since. Elsewhere the file
/// it was started from.
fn this_program() -> PathBuf {
    if cfg!(target_os = "linux") {
        PathBuf::from("/proc/self/exe")
    } else {
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("harlo-server"))
    }
}

/// Ends, as stopped, each run and step that never ended: the server
/// stopped during it. What the step had streamed stays.
fn end_unfinished(store: &Store) {
    let Ok(sessions) = store.sessions() else {
        return;
    };
    for mut session in sessions {
        let (busy, idle) = (session.time.busy, session.time.idle);
        if busy.is_some_and(|b| idle.is_none_or(|i| i < b)) {
            session.time.idle = Some(now());
            session.outcome = Some("interrupted".to_owned());
            if let Err(e) = store.put_session(&session) {
                tracing::error!(name: "session.store.failed", error = %e, "couldn't end a run");
            }
        }
        if let Ok(Some(Message::Assistant(mut step))) = store.last_message(&session.id)
            && step.end_unfinished(now(), STOPPED_MIDWAY)
            && let Err(e) = store.put_message(&session.id, &Message::Assistant(step))
        {
            tracing::error!(name: "message.store.failed", error = %e, "couldn't end a step");
        }
    }
}

/// How often a streaming step is saved, so a server that stops keeps
/// most of what was streamed.
const SAVE_STREAMING: std::time::Duration = std::time::Duration::from_secs(1);

/// The step being streamed, as far as it has come.
#[derive(Default)]
struct Streaming {
    /// The step, without its calls (they're saved once it's streamed).
    step: Option<Assistant>,
    /// Its text and reasoning, by place in its content.
    parts: std::collections::BTreeMap<usize, Part>,
    /// When it was last saved.
    saved: Option<std::time::Instant>,
}

/// The engine's sink and gate for one session's run.
pub(crate) struct Hooks {
    server: Arc<Server>,
    session: String,
    directory: String,
    streaming: Mutex<Streaming>,
}

impl Hooks {
    /// Hooks for a turn of session `session` in `directory`.
    pub(crate) fn new(server: &Arc<Server>, session: &str, directory: &str) -> Self {
        Self {
            server: Arc::clone(server),
            session: session.to_owned(),
            directory: directory.to_owned(),
            streaming: Mutex::default(),
        }
    }

    /// The text and reasoning streamed so far of the step under way.
    fn streamed(&self) -> Vec<Part> {
        let streaming = lock(&self.streaming);
        let said = |part: &&Part| match part {
            Part::Text { text } | Part::Reasoning { text, .. } => !text.is_empty(),
            Part::Tool { .. } => true,
        };
        streaming.parts.values().filter(said).cloned().collect()
    }

    /// Follows the step being streamed, and saves it now and then.
    fn follow(&self, event: &Event) {
        let mut s = lock(&self.streaming);
        match event {
            Event::StepStarted {
                message,
                agent,
                model,
                time,
            } => {
                *s = Streaming {
                    step: Some(Assistant {
                        id: message.clone(),
                        time: StepTime {
                            created: *time,
                            ..StepTime::default()
                        },
                        agent: agent.clone(),
                        model: model.clone(),
                        content: Vec::new(),
                        finish: None,
                        raw_finish: None,
                        cost: 0.0,
                        tokens: harlo_engine::Tokens::default(),
                        error: None,
                        snapshot: None,
                    }),
                    parts: std::collections::BTreeMap::new(),
                    saved: Some(std::time::Instant::now()),
                };
                return;
            }
            Event::FirstToken { .. } => {
                // What came of a reply that broke off before this one is
                // kept until here, in case none follows it.
                s.parts.clear();
                if let Some(step) = s.step.as_mut() {
                    step.time.first_token = Some(now());
                }
                return;
            }
            Event::TextStarted { at, .. } => {
                s.parts.insert(
                    *at,
                    Part::Text {
                        text: String::new(),
                    },
                );
            }
            Event::ReasoningStarted { at, .. } => {
                s.parts.insert(
                    *at,
                    Part::Reasoning {
                        text: String::new(),
                        signature: None,
                    },
                );
            }
            Event::TextDelta { at, delta, .. } | Event::ReasoningDelta { at, delta, .. } => {
                if let Some(Part::Text { text } | Part::Reasoning { text, .. }) =
                    s.parts.get_mut(at)
                {
                    text.push_str(delta);
                }
            }
            Event::TextEnded { at, text, .. } | Event::ReasoningEnded { at, text, .. } => {
                if let Some(Part::Text { text: t } | Part::Reasoning { text: t, .. }) =
                    s.parts.get_mut(at)
                {
                    t.clone_from(text);
                }
            }
            Event::StepStreamed { .. } | Event::StepEnded { .. } => {
                *s = Streaming::default();
                return;
            }
            _ => return,
        }
        if s.saved.is_some_and(|t| t.elapsed() < SAVE_STREAMING) {
            return;
        }
        s.saved = Some(std::time::Instant::now());
        let parts: Vec<Part> = s.parts.values().cloned().collect();
        if let Some(step) = s.step.as_mut() {
            step.content = parts;
            self.server.store_step(&self.session, step, false);
        }
    }
}

impl Hooks {
    /// Stores a finished compaction, counts what it used and says how it
    /// went.
    fn compacted(&self, compaction: &harlo_engine::compaction::Compaction) {
        if let Err(e) = self.server.store.put_message(
            &self.session,
            &Message::Compaction(Box::new(compaction.clone())),
        ) {
            tracing::error!(name: "message.store.failed", error = %e, "couldn't store a compaction");
        }
        self.server
            .add_usage(&self.session, &compaction.tokens, compaction.cost);
        // (The conversation starts over from the summary.)
        if compaction.status == "completed" {
            self.server.refresh_prompt(&self.session);
        }
        match (&compaction.summary, &compaction.error) {
            (Some(summary), _) if compaction.status == "completed" => self.send(
                "session.compaction.ended",
                json!({ "reason": compaction.reason, "model": compaction.model, "text": summary }),
                true,
            ),
            (_, error) => self.send(
                "session.compaction.failed",
                json!({ "reason": compaction.reason, "error": error }),
                true,
            ),
        }
    }

    /// The place of the text or reasoning block at `at` among the step's
    /// blocks of its kind, as clients and the stored history count them.
    fn ordinal(&self, at: usize) -> usize {
        let s = lock(&self.streaming);
        let reasoning = matches!(s.parts.get(&at), Some(Part::Reasoning { .. }));
        s.parts
            .range(..at)
            .filter(|(_, p)| matches!(p, Part::Reasoning { .. }) == reasoning)
            .count()
    }

    fn send(&self, kind: &str, mut data: Value, durable: bool) {
        data["sessionID"] = json!(self.session);
        self.server.emit(
            kind,
            data,
            Some(&self.directory),
            durable.then_some(self.session.as_str()),
        );
    }
}

impl Sink for Hooks {
    fn emit(&self, event: Event) {
        let streamed = match &event {
            Event::StepEnded { step } if step.error.is_some() => self.streamed(),
            _ => Vec::new(),
        };
        self.follow(&event);
        match event {
            Event::StepStarted { message, agent, model, time } => self.send(
                "session.step.started",
                json!({ "agent": agent, "model": model, "assistantMessageID": message, "started": time }),
                true,
            ),
            Event::RetryScheduled { message, attempt, max_attempts, at, error, status } => self.send(
                "session.retry.scheduled",
                json!({
                    "assistantMessageID": message, "attempt": attempt, "maxAttempts": max_attempts, "at": at,
                    "error": { "type": "provider", "message": error, "status": status },
                }),
                true,
            ),
            Event::FirstToken { message } => self.send("session.step.first-token", json!({ "assistantMessageID": message }), true),
            Event::TextStarted { message, at } => self.send("session.text.started", json!({ "assistantMessageID": message, "ordinal": self.ordinal(at) }), true),
            Event::TextDelta { message, at, delta } => {
                self.send("session.text.delta", json!({ "assistantMessageID": message, "ordinal": self.ordinal(at), "delta": delta }), false);
            }
            Event::TextEnded { message, at, text } => {
                self.send("session.text.ended", json!({ "assistantMessageID": message, "ordinal": self.ordinal(at), "text": text }), true);
            }
            Event::ReasoningStarted { message, at } => {
                self.send("session.reasoning.started", json!({ "assistantMessageID": message, "ordinal": self.ordinal(at) }), true);
            }
            Event::ReasoningDelta { message, at, delta } => {
                self.send("session.reasoning.delta", json!({ "assistantMessageID": message, "ordinal": self.ordinal(at), "delta": delta }), false);
            }
            Event::ReasoningEnded { message, at, text } => {
                self.send("session.reasoning.ended", json!({ "assistantMessageID": message, "ordinal": self.ordinal(at), "text": text }), true);
            }
            Event::ToolInputStarted { message, call, name } => {
                self.send("session.tool.input.started", json!({ "assistantMessageID": message, "id": call, "name": name }), true);
            }
            Event::ToolInputEnded { message, call, text } => {
                self.send("session.tool.input.ended", json!({ "assistantMessageID": message, "id": call, "text": text }), true);
            }
            Event::ToolCalled { message, call, input, .. } => self.send(
                "session.tool.called",
                json!({ "assistantMessageID": message, "id": call, "input": input, "executed": false }),
                true,
            ),
            Event::StepStreamed { step } => {
                self.server.store_step(&self.session, &step, false);
                self.send("session.step.streamed", json!({ "assistantMessageID": step.id }), true);
            }
            Event::ToolEnded { message, call, state } => match state {
                ToolState::Completed { content, metadata, .. } => self.send(
                    "session.tool.success",
                    json!({ "assistantMessageID": message, "id": call, "content": content, "metadata": metadata, "executed": false }),
                    true,
                ),
                ToolState::Error { error, metadata, .. } => self.send(
                    "session.tool.failed",
                    json!({ "assistantMessageID": message, "id": call, "error": error, "metadata": metadata, "executed": false }),
                    true,
                ),
                ToolState::Running { .. } => {}
            },
            Event::CompactionStarted { id, reason } => {
                self.send("session.compaction.started", json!({ "reason": reason, "inputID": id }), true);
            }
            Event::CompactionEnded { compaction } => self.compacted(&compaction),
            Event::Noted { message } => {
                if let Err(e) = self.server.store.put_message(&self.session, &message) {
                    tracing::error!(name: "message.store.failed", error = %e, "couldn't store a note");
                }
            }
            Event::StepEnded { mut step } => {
                // A reply that broke off or was stopped comes without
                // its text: what had streamed stays, as its reader saw it.
                if step.content.is_empty() {
                    step.content = streamed;
                }
                if step.error.is_some() && self.server.stopping() {
                    step.error = None;
                    step.finish = None;
                    step.time.completed = None;
                    self.server.store_step(&self.session, &step, false);
                    return;
                }
                self.server.store_step(&self.session, &step, true);
                if let Some(error) = &step.error {
                    self.send("session.step.failed", json!({ "assistantMessageID": step.id, "error": error }), true);
                }
                let files = step.snapshot.as_ref().map(|s| s.files.clone()).unwrap_or_default();
                self.send(
                    "session.step.ended",
                    json!({
                        "assistantMessageID": step.id, "finish": step.finish.as_deref().unwrap_or("unknown"),
                        "rawFinish": step.raw_finish, "tokens": step.tokens, "cost": step.cost, "files": files,
                    }),
                    true,
                );
            }
        }
    }
}

impl Gate for Hooks {
    async fn ask(&self, mut ask: Ask) -> Answer {
        // A call of a plugin's MCP tool is put into words by the plugin,
        // when it draws that tool's calls.
        if let (Some(Value::String(namespace)), Some(Value::String(tool)), Some(input)) = (
            ask.metadata.get("namespace"),
            ask.metadata.get("tool"),
            ask.metadata.get("input"),
        ) {
            let place = Some((self.session.as_str(), self.directory.as_str()));
            let said = self.server.mcp_ask(namespace, tool, input, place).await;
            if let Some(said) = said {
                ask.metadata.insert("described".to_owned(), said);
            }
        }
        self.register_ask(ask).await
    }

    fn question(&self, asked: Asked) -> impl Future<Output = Option<Vec<Vec<String>>>> + Send {
        let rx = self
            .server
            .ask_questions(&self.session, &self.directory, &asked);
        // (A run that ended, or a server going down, dismisses them.)
        async move { rx?.await.ok().flatten() }
    }

    fn may_spend(&self) -> impl Future<Output = Spending> + Send {
        self.server.may_spend(&self.session, &self.directory)
    }
}

impl Hooks {
    /// Tells clients of `ask` and waits for the person's answer.
    fn register_ask(&self, ask: Ask) -> impl Future<Output = Answer> + Send + use<> {
        let (tx, rx) = oneshot::channel();
        let metadata = ask.metadata;
        let mut data = json!({
            "id": ask.id, "sessionID": self.session, "action": ask.action, "resources": ask.resources,
            "save": ask.save,
            "message": ask.why, "metadata": metadata,
        });
        // (An ask about the project's own settings comes from no tool call.)
        if !ask.call.is_empty() {
            data["source"] = json!({ "type": "tool", "messageID": ask.message, "id": ask.call });
        }
        let registered = {
            let mut live = lock(&self.server.live);
            live.runs.get_mut(&self.session).map(|run| {
                run.asks.push(Pending {
                    id: ask.id.clone(),
                    data: data.clone(),
                    answer: tx,
                });
            })
        };
        if registered.is_some() {
            self.server.emit(
                "permission.asked",
                data,
                Some(&self.directory),
                Some(&self.session),
            );
        }
        async move { rx.await.unwrap_or(Answer::Reject(None)) }
    }
}

/// Gives the server's notices IDs that keep them before what was
/// delivered after them: a client's ID made in the same millisecond can
/// sort before one the server made earlier.
fn order_notices(delivered: &mut [(Message, String)]) {
    for at in (0..delivered.len().saturating_sub(1)).rev() {
        let next = delivered[at + 1].0.id().to_owned();
        if let Message::Synthetic { id, .. } = &mut delivered[at].0
            && *id >= next
            && let Some(before) = harlo_engine::just_before(&next)
        {
            *id = before;
        }
    }
}

fn durable_field(aggregate: &str, seq: u64) -> Value {
    json!({ "aggregateID": aggregate, "seq": seq, "version": 1 })
}

/// A short title from a session's first prompt: its first line, cut.
fn title_of(text: &str) -> String {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("New session")
        .trim();
    let mut title: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        title.push('…');
    }
    title
}

/// The parts of the system prompt that don't depend on the project.
const BASE_PROMPT: &str = "You are a coding agent.\n\
    Use the tools to read and change files and to run commands. Paths are relative to the \
    project's folder.\n\
    Each step sends the whole conversation again: make calls that don't depend on each \
    other's results, such as edits to several files, together in one step.\n\
    Change only what the task needs. When you're done, say briefly what you did.";

/// A config file's text as JSON (comments allowed).
fn jsonc_value(text: &str) -> Option<Value> {
    jsonc_parser::parse_to_serde_value(text, &jsonc_parser::ParseOptions::default()).ok()
}

#[cfg(test)]
mod rotation;
