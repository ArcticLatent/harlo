//! Connecting to Harlo's server and following it.
//!
//! [`follow`] keeps one server connected for as long as its stream is polled.
//! Every (re)connection opens the event stream first, drains it on a task of
//! its own (the server drops slow readers), loads a [`Snapshot`], and only then
//! forwards the events that arrived meanwhile. When the connection breaks it
//! waits a little and starts over. Dropping the stream detaches: the server
//! itself is never stopped or reconfigured, and restarted only when the user
//! asks, after an update ([`restart_local`]).

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use futures_util::Stream;
use futures_util::future::try_join_all;
use harlo_client::{Event, read_registration};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::ssh;
use crate::workspace::{Fetch, Fetched, Snapshot};

#[doc(inline)]
pub use harlo_client::{
    Agent, Answer, Attachment, AttemptStatus, Automation, AutomationAction, AutomationStatus,
    AutomationTrigger, CallFact, CallView, Choice, Client, Command, CompactionWindow, Condition,
    Connection, Day, Delivery, Effect, Endpoint, Error, Field, FieldKind, FileChange, FileDiff,
    FileMatch, FileRead, Form, Goal, GoalStatus, Integration, Job, JobKind, JobStatus,
    LocalComputer, LocalEngine, LocalInstalled, LocalJob, LocalJobKind, LocalModel,
    LocalModelState, LocalModels, LocalRelease, LocalServer, LocalServerState, McpResource,
    McpServer, McpStatus, MemoryChange, MemoryEntry, MemorySettings, MemoryWorkspace, Mention,
    Model, ModelUsage, NewAction, NewAutomation, Note, NoteScope, NoteSource, OAuthAttempt,
    OfficialPlugin, PROJECT_COLORS, PermissionReply, Person, PhoneDevice, PhoneRelay,
    PhoneState as ServerPhone, PhoneWanted, Picture, Plugin, PluginOption, PluginPanel,
    PluginRequirement, PluginSetting, PluginSettingKind, PluginState, PluginTask, PluginTaskRun,
    ProjectChange, Prompt, Provider, ProviderUsage, Pty, PtyInput, PtyOutput, PublishedPlugin,
    Rule, SavedApproval, ScheduleTiming, ScheduledRun, ScheduledRunStatus, ScriptCall,
    SessionContext, ShellRun, ShellStatus, SignInMethod, Skill, Stats, Streamed, TelegramChat,
    TelegramChatInvite, TelegramDestination, TelegramStatus, Tokens, Tone, ToolAnswer, ToolHost,
    ToolOutcome, ToolRun, ToolSpec, UsageAmount, UsageLimit, View, ViewAction, ViewField,
    ViewFieldKind, ViewItem, ViewPart, ViewPicture, ViewVideo, WebSearch, message_id,
};

/// The longest wait between reconnection attempts.
const MAX_BACKOFF: Duration = Duration::from_secs(10);

/// How long after starting a service that isn't there it may be started
/// again: long enough that one which can't run isn't started over and over.
const START_AGAIN: Duration = Duration::from_secs(60);

/// When the service was last started from here, if it was.
#[derive(Debug, Default)]
struct Started(Option<Instant>);

impl Started {
    /// Whether the service may be started now; if so, it counts as started.
    fn again(&mut self, now: Instant) -> bool {
        let may = self
            .0
            .is_none_or(|last| now.duration_since(last) >= START_AGAIN);
        if may {
            self.0 = Some(now);
        }
        may
    }
}

/// Which server to follow.
///
/// Its `Debug` output leaves the password out.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Location {
    /// Harlo's server on this computer, found through its registration
    /// file and started when none runs.
    Local,
    /// A server at an explicit address, as given with `--server`.
    Server {
        /// Base URL, such as `http://127.0.0.1:4096`.
        url: String,
        /// The server password, if it has one.
        password: Option<String>,
    },
    /// Harlo's server on another computer, reached over SSH.
    Ssh {
        /// The computer, as `ssh` takes it: what follows `ssh`, such as
        /// `buildbox` or `me@10.0.0.5`.
        target: String,
    },
}

impl std::fmt::Debug for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local => f.write_str("Local"),
            Self::Server { url, password } => f
                .debug_struct("Server")
                .field("url", url)
                .field("password", &password.as_ref().map(|_| "…"))
                .finish(),
            Self::Ssh { target } => f.debug_struct("Ssh").field("target", target).finish(),
        }
    }
}

impl Location {
    /// Returns whether the server runs on this computer, so its folders are here too.
    #[must_use]
    pub fn is_local(&self) -> bool {
        match self {
            Self::Local => true,
            Self::Server { url, .. } => {
                let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
                let host = match rest.strip_prefix('[') {
                    Some(v6) => v6.split(']').next().unwrap_or_default(),
                    None => rest.split([':', '/']).next().unwrap_or_default(),
                };
                matches!(host, "localhost" | "::1") || host.starts_with("127.")
            }
            Self::Ssh { .. } => false,
        }
    }

    /// The name the location picker shows.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Local => "Local".to_owned(),
            Self::Server { url, .. } => url
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .trim_end_matches('/')
                .to_owned(),
            Self::Ssh { target } => crate::ssh::destination(target),
        }
    }
}

/// A connected server: its client, version and what it holds right now.
#[derive(Debug)]
pub struct Connected {
    /// A client for further calls.
    pub client: Client,
    /// What the server calls itself, such as `Harlo`.
    pub server: String,
    /// Its version.
    pub version: String,
    /// The home folder on its computer, when it tells it: another
    /// computer's is not this one's.
    pub home: Option<String>,
    /// Whether it runs sessions in Unattended mode; an older server doesn't.
    pub unattended: bool,
    /// Projects, worktrees and sessions at the moment of connecting.
    pub snapshot: Snapshot,
}

/// What [`follow`] reports.
#[derive(Debug, Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "nearly every update is an event, and a box each would only add an allocation"
)]
pub enum Update {
    /// Trying to reach the server; `attempt` counts from 1 after each loss.
    Connecting {
        /// Which attempt this is.
        attempt: u32,
    },
    /// Connected and loaded. Events that follow apply on top of this snapshot.
    Connected(Arc<Connected>),
    /// A live event.
    Event(Event),
    /// The connection failed or broke; the next attempt starts after `retry_in`.
    Lost {
        /// Why, in words for the user.
        reason: String,
        /// How long until the next attempt.
        retry_in: Duration,
        /// Whether it is that Harlo's server isn't installed on the other
        /// computer, which [`ssh::install_server`] can change.
        absent: bool,
    },
}

/// Follows `location` until the returned stream is dropped.
///
/// The connection runs on a task spawned on the first poll, so the stream
/// must be polled inside a Tokio runtime.
#[must_use]
pub fn follow(location: Location) -> Updates {
    Updates {
        start: Some(location),
        rx: None,
        task: None,
    }
}

/// The stream [`follow`] returns. Dropping it stops the connection task.
#[derive(Debug)]
pub struct Updates {
    start: Option<Location>,
    rx: Option<mpsc::UnboundedReceiver<Update>>,
    task: Option<JoinHandle<()>>,
}

impl Stream for Updates {
    type Item = Update;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Update>> {
        if let Some(location) = self.start.take() {
            let (tx, rx) = mpsc::unbounded_channel();
            self.task = Some(tokio::spawn(run(location, tx)));
            self.rx = Some(rx);
        }
        match self.rx.as_mut() {
            Some(rx) => rx.poll_recv(cx),
            None => Poll::Ready(None),
        }
    }
}

impl Drop for Updates {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Aborts a task when dropped.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The receiver went away, so the connection task should end.
struct Detached;

async fn run(location: Location, tx: mpsc::UnboundedSender<Update>) {
    let mut attempt = 0_u32;
    let mut started = Started::default();
    loop {
        attempt += 1;
        if tx.send(Update::Connecting { attempt }).is_err() {
            return;
        }
        let (reason, absent) = match session(&location, &tx, &mut started).await {
            Ok(Ok(reason)) => {
                // It was connected, so the next loss starts the backoff over.
                attempt = 1;
                (reason, false)
            }
            Ok(Err(why)) => (why.reason, why.absent),
            Err(Detached) => return,
        };
        let retry_in = backoff(attempt);
        let lost = Update::Lost {
            reason,
            retry_in,
            absent,
        };
        if tx.send(lost).is_err() {
            return;
        }
        tokio::time::sleep(retry_in).await;
    }
}

/// Why a connection never got going.
#[derive(Debug)]
struct Unreached {
    /// Why, in words for the user.
    reason: String,
    /// Whether Harlo's server isn't installed on the other computer.
    absent: bool,
}

impl From<String> for Unreached {
    fn from(reason: String) -> Self {
        Self {
            reason,
            absent: false,
        }
    }
}

/// Connects once and forwards events until the connection ends.
///
/// Returns `Ok(Ok(reason))` when a connection ended after succeeding,
/// `Ok(Err(reason))` when it never got going, and `Err(Detached)` when
/// nobody is listening any more.
async fn session(
    location: &Location,
    tx: &mpsc::UnboundedSender<Update>,
    started: &mut Started,
) -> Result<Result<String, Unreached>, Detached> {
    // A tunnel to another computer stays open while the connection lasts.
    let (client, _tunnel) = match reach(location, started).await {
        Ok(reached) => reached,
        Err(why) => return Ok(Err(why)),
    };
    let (server, version, home, unattended) = match client.info().await {
        Ok(info) => (info.name, info.version, info.home, info.unattended),
        Err(e) => return Ok(Err(describe(&e).into())),
    };
    // A server from before servers told their home is asked over SSH;
    // without an answer, sessions there need a folder chosen for them.
    let home = match (home, location) {
        (None, Location::Ssh { target }) => ssh::home(target).await.ok(),
        (home, _) => home,
    };
    let mut events = match client.events().await {
        Ok(events) => events,
        Err(e) => return Ok(Err(describe(&e).into())),
    };
    // Drain the stream at once into a channel that never pushes back.
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    let _drain = AbortOnDrop(tokio::spawn(async move {
        while let Some(item) = events.next().await {
            if event_tx.send(item).is_err() {
                return;
            }
        }
    }));
    let snapshot = match load(&client).await {
        Ok(snapshot) => snapshot,
        Err(e) => return Ok(Err(describe(&e).into())),
    };
    let connected = Connected {
        client,
        server,
        version,
        home,
        unattended,
        snapshot,
    };
    tx.send(Update::Connected(Arc::new(connected)))
        .map_err(|_closed| Detached)?;
    while let Some(item) = event_rx.recv().await {
        match item {
            Ok(event) => tx.send(Update::Event(event)).map_err(|_closed| Detached)?,
            Err(e) => return Ok(Ok(describe(&e))),
        }
    }
    Ok(Ok("the server closed the connection".to_owned()))
}

/// Finds and checks the server for `location`, with the tunnel that
/// reaches it on another computer.
async fn reach(
    location: &Location,
    started: &mut Started,
) -> Result<(Client, Option<ssh::Tunnel>), Unreached> {
    match location {
        Location::Server { url, password } => Ok((
            Client::new(Endpoint::new(url.clone(), password.clone())),
            None,
        )),
        Location::Local => {
            if let Some(client) = local().await? {
                return Ok((client, None));
            }
            // Started when none answers; never stopped.
            if started.again(Instant::now()) {
                start_local().await?;
                if let Some(client) = local().await? {
                    return Ok((client, None));
                }
            }
            Err("Harlo's server isn't running".to_owned().into())
        }
        Location::Ssh { target } => {
            let mut service = ssh::registered(target).await?;
            // Started there as here; never stopped.
            if service.is_none() {
                // Asked on every try: it may be put there meanwhile.
                if !ssh::installed(target).await? {
                    return Err(Unreached {
                        reason: format!(
                            "Harlo's server isn't installed on {}: put harlo-server in \
                             ~/.local/bin there, and Harlo starts it",
                            ssh::destination(target)
                        ),
                        absent: true,
                    });
                }
                if started.again(Instant::now()) {
                    ssh::start_service(target).await?;
                    service = ssh::registered(target).await?;
                }
            }
            let Some(service) = service else {
                return Err(format!(
                    "Harlo's server isn't running on {}",
                    ssh::destination(target)
                )
                .into());
            };
            let tunnel = ssh::Tunnel::open(target, service.endpoint.url()).await?;
            let client = Client::new(service.endpoint.at(tunnel.url()));
            Ok((client, Some(tunnel)))
        }
    }
}

/// Returns a client for Harlo's registered server, if it answers.
async fn local() -> Result<Option<Client>, String> {
    let path = registration();
    let service =
        read_registration(&path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let Some(service) = service else {
        return Ok(None);
    };
    let client = Client::new(service.endpoint);
    Ok(client.info().await.is_ok().then_some(client))
}

/// `$XDG_STATE_HOME/harlo/service.json`, where Harlo's server registers.
fn registration() -> PathBuf {
    crate::paths::state()
        .unwrap_or_else(|| PathBuf::from(".local/state/harlo"))
        .join("service.json")
}

/// The `harlo-server` program: `HARLO_SERVER_BIN`, else the one beside
/// this program, else the one on `PATH`.
///
/// An AppImage's own files go away when its window closes, while the server
/// keeps running; so from an AppImage, the server runs from a copy of its
/// own, one per version, in Harlo's data folder.
#[must_use]
pub fn server_program() -> PathBuf {
    if let Some(program) = std::env::var_os("HARLO_SERVER_BIN").filter(|v| !v.is_empty()) {
        return PathBuf::from(program);
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|me| Some(me.parent()?.join("harlo-server")))
        .filter(|p| p.is_file());
    let Some(beside) = beside else {
        return PathBuf::from("harlo-server");
    };
    if std::env::var_os("APPIMAGE").is_some_and(|a| !a.is_empty()) {
        let copies = crate::paths::data()
            .unwrap_or_else(|| std::env::temp_dir().join("harlo"))
            .join("server");
        if let Ok(copy) = server_copy(&beside, &copies, env!("CARGO_PKG_VERSION")) {
            return copy;
        }
    }
    beside
}

/// The file of the `harlo-server` program on this computer, the one
/// [`server_program`] names; none when there isn't one.
#[must_use]
pub fn server_file() -> Option<PathBuf> {
    let program = server_program();
    if program.is_file() {
        return Some(program);
    }
    which::which(&program).ok()
}

/// The name of a `harlo-server` built for older systems than this one,
/// beside this computer's own.
const PORTABLE_SERVER: &str = "harlo-server-portable";

/// The `harlo-server` to install on other computers.
///
/// A server built from source runs only where the C library is at least
/// as new as this computer's. `tools/portable-server.sh` builds one for
/// older systems beside it, which is the one to send when it's there; a
/// released Harlo's own server is such a build already.
#[must_use]
pub fn server_for_others() -> Option<PathBuf> {
    server_file().map(|own| portable_beside(&own))
}

/// The build for older systems beside the server `own`, else `own`.
#[must_use]
pub fn portable_beside(own: &Path) -> PathBuf {
    let portable = own.with_file_name(PORTABLE_SERVER);
    if portable.is_file() {
        portable
    } else {
        own.to_owned()
    }
}

/// `bundled`, copied into `folder/<version>/harlo-server` unless it's there.
///
/// # Errors
///
/// When the copy can't be made.
pub fn server_copy(bundled: &Path, folder: &Path, version: &str) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = folder.join(version);
    let copy = dir.join("harlo-server");
    if copy.is_file() {
        return Ok(copy);
    }
    std::fs::create_dir_all(&dir)?;
    // Whole or not at all: under another name first.
    let part = dir.join(format!("harlo-server.{}", std::process::id()));
    std::fs::copy(bundled, &part)?;
    std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&part, &copy).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    Ok(copy)
}

/// Whether process `pid` runs `harlo-server`, an old copy replaced on disk
/// included.
fn is_server(pid: u32) -> bool {
    crate::process::program(pid).is_some_and(|exe| {
        exe.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("harlo-server"))
    })
}

/// How long a stopped server may take to exit.
const STOP_WAIT: Duration = Duration::from_secs(15);

/// Stops Harlo's server on this computer and starts it again, the current
/// version: what an update asks for, at the user's word. Its sessions'
/// runs stop; followers reconnect.
///
/// # Errors
///
/// When it doesn't stop in time, or doesn't start again.
pub async fn restart_local() -> Result<(), String> {
    let pid = read_registration(&registration())
        .map_err(|e| format!("Couldn't read the server's registration: {e}"))?
        .and_then(|s| s.pid)
        // Only a process that is Harlo's server: a stale registration's
        // number may belong to another program by now.
        .filter(|pid| is_server(*pid));
    if let Some(pid) = pid {
        let stopped = tokio::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .map_err(|e| format!("Couldn't stop the server: {e}"))?;
        if stopped.success() {
            let deadline = tokio::time::Instant::now() + STOP_WAIT;
            // (Ended, even if whoever started it hasn't noticed yet.)
            while crate::process::running(pid) {
                if tokio::time::Instant::now() > deadline {
                    return Err("The server didn't stop in time.".to_owned());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    start_local().await
}

/// Starts Harlo's server, unless one answers.
async fn start_local() -> Result<(), String> {
    let program = server_program();
    let output = tokio::process::Command::new(&program)
        .args(["service", "start"])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                "Harlo's server isn't installed (no `harlo-server` beside Harlo or on PATH)"
                    .to_owned()
            }
            _ => format!("couldn't start Harlo's server: {e}"),
        })?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("couldn't start Harlo's server: {}", stderr.trim()))
    }
}

/// Loads everything the sidebar needs.
///
/// # Errors
///
/// Fails when the server can't be reached or answers with an error.
pub async fn load(client: &Client) -> Result<Snapshot, Error> {
    let (projects, sessions, active) =
        tokio::try_join!(client.projects(), client.root_sessions(), client.active())?;
    let git: Vec<&str> = projects
        .iter()
        .filter(|p| p.git)
        .map(|p| p.id.as_str())
        .collect();
    let folders = try_join_all(git.iter().map(|id| client.worktrees(id))).await?;
    let worktrees = git.into_iter().map(str::to_owned).zip(folders).collect();
    // Only a working session can wait for the user.
    let (permissions, forms) = tokio::try_join!(
        try_join_all(active.iter().map(|id| client.permissions(id))),
        try_join_all(active.iter().map(|id| client.forms(id))),
    )?;
    Ok(Snapshot {
        projects,
        worktrees,
        sessions,
        active,
        permissions: permissions.into_iter().flatten().collect(),
        forms: forms.into_iter().flatten().collect(),
    })
}

/// Runs a [`Fetch`] the workspace asked for.
///
/// # Errors
///
/// Fails when the server can't be reached or answers with an error other
/// than "not found" for a session, which means it was deleted.
pub async fn fetch(client: &Client, what: Fetch) -> Result<Fetched, Error> {
    match what {
        Fetch::Session(id) => match client.session(&id).await {
            Ok(session) => Ok(Fetched::Session(id, Some(Box::new(session)))),
            Err(e) if e.http_status() == Some(404) => Ok(Fetched::Session(id, None)),
            Err(e) => Err(e),
        },
        Fetch::Projects => Ok(Fetched::Projects(client.projects().await?)),
        Fetch::Worktrees(project) => {
            let folders = client.worktrees(&project).await?;
            Ok(Fetched::Worktrees(project, folders))
        }
        Fetch::Inbox(id) => {
            let items = client.inbox(&id).await?;
            Ok(Fetched::Inbox(id, items))
        }
        Fetch::Permissions(id) => {
            let waiting = client.permissions(&id).await?;
            Ok(Fetched::Permissions(id, waiting))
        }
        Fetch::Forms(id) => {
            let waiting = client.forms(&id).await?;
            Ok(Fetched::Forms(id, waiting))
        }
        Fetch::Children(id) => {
            let children = client.child_sessions(&id).await?;
            Ok(Fetched::Children(id, children))
        }
    }
}

/// Describes a connection error for the location picker.
fn describe(error: &Error) -> String {
    if error.is_unauthorized() {
        "the server rejected the password".to_owned()
    } else if error.is_transport() {
        "can't reach the server".to_owned()
    } else {
        error.to_string()
    }
}

/// 1 s, 2 s, 4 s, 8 s, then 10 s between attempts.
fn backoff(attempt: u32) -> Duration {
    let secs = 1_u64 << attempt.saturating_sub(1).min(4);
    Duration::from_secs(secs).min(MAX_BACKOFF)
}

/// What a folder offers: models, agents, commands, skills and MCP resources.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    /// Enabled models, in the server's order.
    pub models: Vec<Model>,
    /// The model new sessions use, when one is configured.
    pub default_model: Option<Model>,
    /// Agents a session can run, and subagents a prompt can name.
    pub agents: Vec<Agent>,
    /// Slash commands.
    pub commands: Vec<Command>,
    /// Skills a prompt can load.
    pub skills: Vec<Skill>,
    /// Resources MCP servers offer.
    pub resources: Vec<McpResource>,
    /// Whether agents here have the todo tool, which the configuration
    /// turns on with `experimental.todo`.
    pub todo_tool: bool,
}

impl Catalog {
    /// Returns the model `provider_id`/`id`, if it's offered.
    #[must_use]
    pub fn model(&self, provider_id: &str, id: &str) -> Option<&Model> {
        self.models
            .iter()
            .find(|m| m.provider_id == provider_id && m.id == id)
    }

    /// Agents a session can run, in the server's order.
    pub fn primary_agents(&self) -> impl Iterator<Item = &Agent> {
        self.agents.iter().filter(|a| a.primary)
    }
}

/// Loads what `directory` offers, all lists at once.
///
/// MCP resources are optional: when they fail to load (no MCP servers, or
/// one that's down), the list is empty rather than failing the rest.
///
/// # Errors
///
/// Fails when the server can't be reached or a list doesn't decode.
pub async fn catalog(client: &Client, directory: &str) -> Result<Catalog, Error> {
    let mut catalog = load_catalog(client, directory).await?;
    // The first request for a folder can arrive while the server is still
    // starting that folder's instance, and gets an empty agent list. There's
    // always a primary agent once it's up, so empty means "ask again".
    for _ in 0..CATALOG_RETRIES {
        if !catalog.agents.is_empty() {
            break;
        }
        tokio::time::sleep(CATALOG_RETRY_DELAY).await;
        catalog = load_catalog(client, directory).await?;
    }
    Ok(catalog)
}

/// How many times a catalog without agents is loaded again.
///
/// With [`CATALOG_RETRY_DELAY`], about two seconds: a folder's instance
/// starts well within that. A folder that still has no agents keeps the
/// empty list, and the agent picker stays hidden.
const CATALOG_RETRIES: u32 = 10;

/// The wait before loading a catalog without agents again.
const CATALOG_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

async fn load_catalog(client: &Client, directory: &str) -> Result<Catalog, Error> {
    let (models, default_model, agents, commands, skills, resources, setup) = futures_util::join!(
        client.models(directory),
        client.default_model(directory),
        client.agents(directory),
        client.commands(directory),
        client.skills(directory),
        client.mcp_resources(directory),
        client.setup(directory),
    );
    // Without the configuration, commands still run; they just don't say how.
    let setup = setup.unwrap_or_default();
    let mut commands = commands?;
    for command in &mut commands {
        if let Some(how) = setup.commands.get(&command.name) {
            command.agent.clone_from(&how.agent);
            command.subagent = how.subagent;
        }
    }
    Ok(Catalog {
        models: models?,
        default_model: default_model?,
        agents: agents?,
        commands,
        skills: skills?,
        resources: resources.unwrap_or_default(),
        todo_tool: setup.todo_tool,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_that_goes_is_started_again_but_not_over_and_over() {
        let mut started = Started::default();
        let now = Instant::now();
        assert!(started.again(now));
        assert!(!started.again(now + Duration::from_secs(5)));
        assert!(!started.again(now + START_AGAIN / 2));
        assert!(started.again(now + START_AGAIN), "a minute later");
        assert!(!started.again(now + START_AGAIN + Duration::from_secs(5)));
    }
}
