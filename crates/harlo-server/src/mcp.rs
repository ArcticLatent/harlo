//! MCP servers: the ones the config names (`mcp.servers`), those added
//! while the server runs, and those a client hosts over a WebSocket (such
//! as Harlo's own tools).
//!
//! A server connects the first time a folder that names it is listed or
//! runs a turn, and stays connected while its entry is unchanged. Folders
//! that name the same entry share one connection, unless the server is a
//! program started in the folder: then each folder has its own. Its
//! tools reach agents through Code Mode (`tools.<server>.<tool>`) unless
//! its entry says `codemode: false`; then each is offered on its own as
//! `<server>_<tool>`.
//!
//! A server that offers resources gets one more tool, `read_resource`,
//! which reads one by its uri or lists them; a resource mentioned in a
//! prompt is read the same way and sent with it.
//!
//! A call reports the server's progress notices as it runs, and has its
//! full time again after each one. A server that asks a person something
//! while a call runs (an elicitation) asks in the session that made the
//! call, as a form; nobody answering declines.
//!
//! A connection that failed is tried again when a turn starts in a folder
//! that names the server, half a minute after it failed and twice as long
//! after each further failure, up to ten minutes. Nothing is tried while
//! no turn starts, and a server that needs a sign-in waits for it.

// Rust guideline compliant 2026-10-09

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, StreamExt as _};
use harlo_engine::codemode::{Direct, Namespace, ToolInfo, offered_name};
use rmcp::handler::client::progress::ProgressDispatcher;
use rmcp::model::{
    CallToolRequest, CallToolRequestParams, CancelledNotificationParam, ClientConfig,
    ClientRequest, ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationCapability,
    ErrorData, FormElicitationCapability, ProgressNotificationParam, ReadResourceRequestParams,
    RequestId, ServerResult, UrlElicitationCapability,
};
use rmcp::service::{
    NotificationContext, Peer, PeerRequestOptions, RoleClient, RunningService, RxJsonRpcMessage,
    ServiceError, TxJsonRpcMessage,
};
use rmcp::transport::auth::{AuthClient, AuthorizationManager};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{ClientHandler, ServiceExt as _};
use serde_json::{Map, Value, json};
use tokio::time::error::Elapsed;
use tokio_util::sync::CancellationToken;

use crate::server::{Refusal, Server, lock};

mod prompts;

/// How long a server has to start, unless its entry says.
const STARTUP: Duration = Duration::from_secs(30);

/// How long a server that failed is left before a turn tries it again: a
/// computer that woke before its network, or a server started a moment
/// late, shouldn't need the person to reconnect it by hand. Doubled with
/// each try in a row that fails, up to [`RETRY_MOST`], so one that is gone
/// for good costs next to nothing.
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// The longest a failed server is left between tries.
const RETRY_MOST: Duration = Duration::from_mins(10);

/// Names another [`RETRY_AFTER`], in milliseconds, for tests: theirs
/// can't wait half a minute.
const RETRY_VAR: &str = "HARLO_MCP_RETRY_MS";

/// How long a turn waits for a server it is trying again. One that
/// answers is there in a moment; one that doesn't mustn't hold up every
/// turn for its whole startup time.
const RETRY_WAIT: Duration = Duration::from_secs(2);

/// The tool Harlo adds to a server that offers resources, unless the
/// server has a tool of that name itself.
const READ_RESOURCE: &str = "read_resource";

/// How many of a server's resources the description of [`READ_RESOURCE`]
/// names; it goes with every request, and the tool lists them all.
const NAMED: usize = 8;

/// How long a tool call may take, unless its entry says.
const EXECUTION: Duration = Duration::from_mins(5);

/// The most pictures one tool result brings the model: each costs about as
/// much as a page of text.
const PICTURES: usize = 4;

/// The largest picture a tool result brings the model, in base64 bytes
/// (about 3.7 MB of picture): what providers take in one image.
const PICTURE_BYTES: usize = 5 * 1024 * 1024;

/// The longest side a picture goes to the model with as it is.
const PICTURE_SIDE: u32 = 2048;

/// The longest side of a picture shrunk for the model.
const SHRUNK_SIDE: u32 = 1568;

/// The `_meta` key a client-hosted server reads the calling session from.
const SESSION_KEY: &str = "harlo/sessionID";

/// How a server stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Pending,
    Connected,
    Failed(String),
    NeedsAuth(String),
}

/// What's known of a connected server.
#[derive(Default)]
struct State {
    status: Option<Status>,
    tools: Vec<Value>,
    resources: Vec<Value>,
    templates: Vec<Value>,
    /// The prompts it offers, as commands.
    prompts: Vec<Value>,
    peer: Option<Peer<RoleClient>>,
    /// When it failed, while it stands failed.
    failed_at: Option<Instant>,
    /// How many tries in a row have failed before this one.
    attempt: u32,
}

/// One server connection.
pub(crate) struct Link {
    /// Its name.
    pub(crate) name: String,
    /// Whether its tools go through Code Mode.
    codemode: bool,
    /// Whether a client hosts it, so calls say which session made them.
    hosted: bool,
    startup: Duration,
    execution: Duration,
    /// When it was started.
    started: Instant,
    state: Mutex<State>,
    /// Hands the server's progress notices to the calls they're for.
    progress: ProgressDispatcher,
    /// The calls in flight, by number, with the session that made each.
    callers: Mutex<Vec<(u64, String)>>,
    /// Numbers calls, for their progress tokens.
    numbered: AtomicU64,
    /// How many questions of the server wait for a person's answer, and
    /// what tells its calls that one was answered.
    asked: AtomicUsize,
    answered: tokio::sync::Notify,
    /// Ends the connection.
    cancel: CancellationToken,
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Link {
    /// A link to server `name`, as entry `spec` describes it.
    fn new(name: &str, spec: &Value, hosted: bool) -> Self {
        let millis = |key: &str, default: Duration| {
            spec["timeout"][key]
                .as_u64()
                .map_or(default, Duration::from_millis)
        };
        Self {
            name: name.to_owned(),
            codemode: spec["codemode"].as_bool().unwrap_or(true),
            hosted,
            startup: millis("startup", STARTUP),
            execution: millis("execution", EXECUTION),
            started: Instant::now(),
            state: Mutex::new(State {
                status: Some(Status::Pending),
                ..State::default()
            }),
            progress: ProgressDispatcher::new(),
            callers: Mutex::new(Vec::new()),
            numbered: AtomicU64::new(0),
            asked: AtomicUsize::new(0),
            answered: tokio::sync::Notify::new(),
            cancel: CancellationToken::new(),
        }
    }

    /// The session of the call that started last among those in flight:
    /// the one a server's question during a call is for.
    fn caller(&self) -> Option<String> {
        lock(&self.callers)
            .last()
            .map(|(_, session)| session.clone())
    }

    /// The session that question `request`, sent during a call, is for.
    ///
    /// A client that hosts tools knows which session called, and names it:
    /// calls of several can be in flight at once.
    fn asking(&self, request: &Value) -> Option<String> {
        let named = request["_meta"][SESSION_KEY]
            .as_str()
            .filter(|_| self.hosted)
            .filter(|named| {
                lock(&self.callers)
                    .iter()
                    .any(|(_, session)| session == named)
            });
        named.map_or_else(|| self.caller(), |named| Some(named.to_owned()))
    }

    fn status(&self) -> Status {
        lock(&self.state).status.clone().unwrap_or(Status::Pending)
    }

    fn set_status(&self, status: Status) {
        let mut state = lock(&self.state);
        state.failed_at = matches!(status, Status::Failed(_)).then(Instant::now);
        state.status = Some(status);
    }

    /// Notes it's connected through `peer`.
    fn connected(&self, peer: Peer<RoleClient>) {
        let mut state = lock(&self.state);
        state.peer = Some(peer);
        state.status = Some(Status::Connected);
        state.failed_at = None;
        state.attempt = 0;
    }

    /// The count of this try when it failed long enough ago to be tried
    /// again; none while it stands any other way.
    fn due(&self) -> Option<u32> {
        let state = lock(&self.state);
        let failed_at = state.failed_at?;
        (failed_at.elapsed() >= retry_after(state.attempt)).then_some(state.attempt)
    }

    /// Until when a turn waits for it while it is starting: its startup
    /// time on a first start, a moment when it is being tried again.
    fn awaited(&self) -> Instant {
        let patience = if lock(&self.state).attempt > 0 {
            self.startup.min(RETRY_WAIT)
        } else {
            self.startup
        };
        self.started + patience
    }

    /// How it stands, as clients read it.
    fn status_json(&self) -> Value {
        match self.status() {
            Status::Pending => json!({ "status": "pending" }),
            Status::Connected => json!({ "status": "connected" }),
            Status::Failed(error) => json!({ "status": "failed", "error": error }),
            Status::NeedsAuth(error) => json!({ "status": "needs_auth", "error": error }),
        }
    }

    /// Asks the server for its tools and resources again.
    ///
    /// A list it can't give now stays as it was. Fails when it hasn't
    /// answered within its startup time.
    async fn refresh(&self, peer: &Peer<RoleClient>) -> Result<(), Elapsed> {
        /// A list as JSON, unless the server refused it.
        fn listed<T: serde::Serialize>(
            what: &str,
            server: &str,
            list: Result<Vec<T>, ServiceError>,
        ) -> Option<Vec<Value>> {
            list.map(|l| values(&l))
                .inspect_err(|e| {
                    tracing::info!(name: "mcp.unlisted", server, what, error = %e, "an MCP server gave no list");
                })
                .ok()
        }
        let offers_prompts = peer
            .peer_info()
            .is_some_and(|info| info.capabilities.prompts.is_some());
        let name = self.name.as_str();
        let (tools, resources, templates, prompts) = tokio::time::timeout(self.startup, async {
            let tools = listed("tools", name, peer.list_all_tools().await);
            let resources = listed("resources", name, peer.list_all_resources().await);
            let templates = listed("templates", name, peer.list_all_resource_templates().await);
            let prompts = if offers_prompts {
                listed("prompts", name, peer.list_all_prompts().await)
            } else {
                None
            };
            (tools, resources, templates, prompts)
        })
        .await?;
        let mut state = lock(&self.state);
        if let Some(tools) = tools {
            state.tools = tools;
        }
        if let Some(resources) = resources {
            state.resources = resources;
        }
        if let Some(templates) = templates {
            state.templates = templates;
        }
        if let Some(prompts) = prompts {
            state.prompts = prompts;
        }
        Ok(())
    }

    /// Calls tool `tool` with `args`, for session `session`; returns the
    /// server's result as it sent it. Each progress notice it sends on the
    /// way goes to `report`, as words.
    async fn result(
        &self,
        tool: &str,
        args: Value,
        session: Option<&str>,
        report: Option<&Report<'_>>,
    ) -> Result<Value, String> {
        let peer = lock(&self.state)
            .peer
            .clone()
            .ok_or_else(|| format!("The MCP server {} isn't connected.", self.name))?;
        if tool == READ_RESOURCE && resource_tool(&lock(&self.state)).is_some() {
            return self.read_resource(&peer, &args).await;
        }
        let mut params = json!({ "name": tool, "arguments": args });
        if self.hosted
            && let Some(session) = session
        {
            params["_meta"] = json!({ SESSION_KEY: session });
        }
        let params: CallToolRequestParams = serde_json::from_value(params)
            .map_err(|e| format!("The arguments don't fit {tool}: {e}"))?;
        let number = self.numbered.fetch_add(1, Ordering::Relaxed);
        let _caller = session.map(|session| Caller::new(self, number, session));
        let request = ClientRequest::CallToolRequest(CallToolRequest::new(params));
        // (Its time is counted below.)
        let handle = peer
            .send_request_with_option(request, PeerRequestOptions::no_options())
            .await
            .map_err(|e| format!("{}.{tool} failed: {e}", self.name))?;
        // The client picks the call's progress token as it sends it; a
        // server answers the request only once it has read it, by which
        // time this listens.
        let mut notices = self.progress.subscribe(handle.progress_token.clone()).await;
        let mut abandoned = Abandoned {
            peer: Some(peer.clone()),
            id: handle.id.clone(),
        };
        let response = handle.await_response();
        tokio::pin!(response);
        // A call that says how it's going has its full time again after
        // each notice: a long render or download isn't cut off while it
        // still makes progress. So does one whose question a person
        // answers, as the time they take isn't the call's.
        let mut late = Instant::now() + self.execution;
        let response = loop {
            tokio::select! {
                done = &mut response => break done,
                () = self.answered.notified() => late = Instant::now() + self.execution,
                () = tokio::time::sleep_until(late.into()) => {
                    if self.asked.load(Ordering::Relaxed) == 0 {
                        return Err(format!("{}.{tool} took too long.", self.name));
                    }
                    late = Instant::now() + self.execution;
                }
                Some(notice) = notices.next() => {
                    late = Instant::now() + self.execution;
                    if let Some(report) = report {
                        report(progress_said(&notice));
                    }
                }
            }
        };
        abandoned.peer = None;
        match response {
            Ok(ServerResult::CallToolResult(result)) => {
                Ok(serde_json::to_value(result).unwrap_or_default())
            }
            Ok(_) => Err(format!(
                "{}.{tool} answered with something else.",
                self.name
            )),
            Err(e) => Err(format!("{}.{tool} failed: {e}", self.name)),
        }
    }

    /// Reads the resource `args` names by `uri`, or lists what the server
    /// offers when it names none; returns it in a tool result's form.
    async fn read_resource(&self, peer: &Peer<RoleClient>, args: &Value) -> Result<Value, String> {
        let Some(uri) = args["uri"].as_str().filter(|uri| !uri.is_empty()) else {
            let state = lock(&self.state);
            let offered = json!({ "resources": state.resources, "templates": state.templates });
            return Ok(json!({ "content": [{ "type": "text", "text": offered.to_string() }] }));
        };
        let content: Vec<Value> = self
            .contents(peer, uri)
            .await?
            .iter()
            .map(|part| {
                let mime = part["mimeType"].as_str().unwrap_or_default();
                match (part["text"].as_str(), part["blob"].as_str()) {
                    (Some(text), _) => json!({ "type": "text", "text": text }),
                    (None, Some(blob)) if mime.starts_with("image/") => {
                        json!({ "type": "image", "data": blob, "mimeType": mime })
                    }
                    _ => json!({ "type": "text", "text": format!("({mime}: not text)") }),
                }
            })
            .collect();
        Ok(json!({ "content": content }))
    }

    /// What the server gives for the resource at `uri`: its parts, each
    /// with `text` or a base64 `blob`, as the server sent them.
    async fn contents(&self, peer: &Peer<RoleClient>, uri: &str) -> Result<Vec<Value>, String> {
        let params: ReadResourceRequestParams = serde_json::from_value(json!({ "uri": uri }))
            .map_err(|e| format!("That isn't a resource's uri: {e}"))?;
        let read = tokio::time::timeout(self.execution, peer.read_resource(params))
            .await
            .map_err(|_late| format!("Reading {uri} from {} took too long.", self.name))?
            .map_err(|e| format!("{} couldn't read {uri}: {e}", self.name))?;
        let read = serde_json::to_value(read).unwrap_or_default();
        Ok(read["contents"].as_array().cloned().unwrap_or_default())
    }
}

/// How long a server whose last `attempt` tries in a row failed is left
/// before the next.
/// Where a call's progress goes, as words such as `node 3: 8/20`.
pub(crate) type Report<'a> = dyn Fn(String) + Send + Sync + 'a;

/// A call in flight on a link, for the session that made it; forgotten
/// when dropped.
struct Caller<'a> {
    link: &'a Link,
    number: u64,
}

impl<'a> Caller<'a> {
    /// Notes call `number` of `session` on `link`.
    fn new(link: &'a Link, number: u64, session: &str) -> Self {
        lock(&link.callers).push((number, session.to_owned()));
        Self { link, number }
    }
}

impl Drop for Caller<'_> {
    fn drop(&mut self) {
        lock(&self.link.callers).retain(|(number, _)| *number != self.number);
    }
}

/// A call whose caller stopped waiting: the server is told to stop it.
struct Abandoned {
    /// The server's peer; `None` once the call has ended.
    peer: Option<Peer<RoleClient>>,
    id: RequestId,
}

impl Drop for Abandoned {
    fn drop(&mut self) {
        let Some(peer) = self.peer.take() else {
            return;
        };
        let cancelled = CancelledNotificationParam::new(
            Some(self.id.clone()),
            Some("The call was stopped.".to_owned()),
        );
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = peer.notify_cancelled(cancelled).await;
            });
        }
    }
}

/// A question of a server's that waits for a person: the server's calls
/// aren't late meanwhile.
struct Asked<'a>(&'a Link);

impl<'a> Asked<'a> {
    fn new(link: &'a Link) -> Self {
        link.asked.fetch_add(1, Ordering::Relaxed);
        Self(link)
    }
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.0.asked.fetch_sub(1, Ordering::Relaxed);
        self.0.answered.notify_waiters();
    }
}

/// A progress notice in words: its message, or how far of how much when
/// it has none.
fn progress_said(notice: &ProgressNotificationParam) -> String {
    let number = |n: f64| {
        if n.fract() == 0.0 && n.abs() < 1e15 {
            format!("{n:.0}")
        } else {
            format!("{n:.1}")
        }
    };
    match notice.message.as_deref().map(str::trim) {
        Some(message) if !message.is_empty() => message.to_owned(),
        _ => match notice.total {
            Some(total) => format!("{}/{}", number(notice.progress), number(total)),
            None => number(notice.progress),
        },
    }
}

/// The form that asks a person what an elicitation of server `server`, if
/// it's to be named, asks with `request` (as JSON), with ID `id`, in session `session`: a field
/// per property of its schema, or a link to open for a URL request.
fn elicitation_form(server: Option<&str>, id: &str, session: &str, request: &Value) -> Value {
    let message = request["message"].as_str().unwrap_or_default().trim();
    let title = match server {
        Some(server) if message.is_empty() => format!("{server} asks"),
        Some(server) => format!("{server}: {message}"),
        None => message.to_owned(),
    };
    let fields: Vec<Value> = if let Some(url) = request["url"].as_str() {
        vec![json!({ "key": "url", "type": "external", "url": url, "title": "Open" })]
    } else {
        let schema = &request["requestedSchema"];
        let required: Vec<&str> = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        schema["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, property)| {
                elicitation_field(key, property, required.contains(&key.as_str()))
            })
            .collect()
    };
    json!({
        "id": id,
        "sessionID": session,
        "title": title,
        "metadata": { "kind": "elicitation", "server": server },
        "fields": fields,
    })
}

/// A form field for property `key` of an elicitation's schema.
fn elicitation_field(key: &str, property: &Value, required: bool) -> Value {
    // Choices: `enum` (with `enumNames`), or `oneOf`/`anyOf` of
    // `{const, title}`; a multiple choice keeps them under `items`.
    let choices = |schema: &Value| -> Vec<Value> {
        if let Some(values) = schema["enum"].as_array() {
            let names = schema["enumNames"].as_array();
            return values
                .iter()
                .enumerate()
                .filter_map(|(at, value)| {
                    let value = value.as_str()?;
                    let label = names
                        .and_then(|n| n.get(at))
                        .and_then(Value::as_str)
                        .unwrap_or(value);
                    Some(json!({ "value": value, "label": label }))
                })
                .collect();
        }
        schema["oneOf"]
            .as_array()
            .or_else(|| schema["anyOf"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|option| {
                let value = option["const"].as_str()?;
                let label = option["title"].as_str().unwrap_or(value);
                Some(json!({ "value": value, "label": label }))
            })
            .collect()
    };
    let kind = property["type"].as_str().unwrap_or("string");
    let mut field = json!({ "key": key, "required": required });
    match kind {
        "number" | "integer" | "boolean" => {
            field["type"] = json!(kind);
            for limit in ["minimum", "maximum", "default"] {
                if !property[limit].is_null() {
                    field[limit] = property[limit].clone();
                }
            }
        }
        "array" => {
            field["type"] = json!("multiselect");
            field["options"] = json!(choices(&property["items"]));
            for limit in ["minItems", "maxItems", "default"] {
                if !property[limit].is_null() {
                    field[limit] = property[limit].clone();
                }
            }
        }
        _ => {
            field["type"] = json!("string");
            field["options"] = json!(choices(property));
            if let Some(default) = property["default"].as_str() {
                field["default"] = json!(default);
            }
        }
    }
    // A property without a title is asked by its name.
    field["title"] = json!(property["title"].as_str().unwrap_or(key));
    if let Some(description) = property["description"].as_str() {
        field["description"] = json!(description);
    }
    field
}

/// What a person answered elicitation `request` (as JSON), in the types
/// its schema asks for: numbers as numbers, yes or no as booleans, a
/// multiple choice as a list. `answers` has a list per property, in the
/// schema's order; an empty one wasn't answered and is left out.
fn elicited_content(request: &Value, answers: &[Vec<String>]) -> Value {
    let mut content = Map::new();
    let properties = request["requestedSchema"]["properties"].as_object();
    for ((key, property), given) in properties.into_iter().flatten().zip(answers) {
        let Some(first) = given.first() else {
            continue;
        };
        let value = match property["type"].as_str().unwrap_or("string") {
            // A form may send a whole number as `4.0`.
            "integer" => {
                let said = first.trim();
                said.parse::<i64>()
                    .ok()
                    .or_else(|| {
                        let (whole, fraction) = said.split_once('.')?;
                        fraction
                            .bytes()
                            .all(|b| b == b'0')
                            .then(|| whole.parse::<i64>().ok())
                            .flatten()
                    })
                    .map(Value::from)
            }
            "number" => first.trim().parse::<f64>().ok().map(Value::from),
            "boolean" => match first.trim() {
                "true" | "yes" | "Yes" => Some(Value::Bool(true)),
                "false" | "no" | "No" => Some(Value::Bool(false)),
                _ => None,
            },
            "array" => Some(json!(given)),
            _ => Some(Value::String(first.clone())),
        };
        if let Some(value) = value {
            content.insert(key.clone(), value);
        }
    }
    Value::Object(content)
}

fn retry_after(attempt: u32) -> Duration {
    let first = std::env::var(RETRY_VAR)
        .ok()
        .and_then(|millis| millis.parse().ok())
        .map_or(RETRY_AFTER, Duration::from_millis);
    first
        .saturating_mul(2_u32.saturating_pow(attempt))
        .min(RETRY_MOST)
}

/// What [`READ_RESOURCE`] says of itself on a server that stands as
/// `state`; none when the server offers nothing to read, or has a tool of
/// that name itself.
fn resource_tool(state: &State) -> Option<String> {
    let offered = state.resources.len() + state.templates.len();
    if offered == 0 || state.tools.iter().any(|t| t["name"] == READ_RESOURCE) {
        return None;
    }
    let resources = state.resources.iter().map(|r| {
        let uri = r["uri"].as_str().unwrap_or_default();
        match r["name"]
            .as_str()
            .filter(|name| !name.is_empty() && *name != uri)
        {
            Some(name) => format!("{uri} ({name})"),
            None => uri.to_owned(),
        }
    });
    let templates = state
        .templates
        .iter()
        .map(|t| t["uriTemplate"].as_str().unwrap_or_default().to_owned());
    let named: Vec<String> = resources.chain(templates).take(NAMED).collect();
    let more = match offered - named.len() {
        0 => String::new(),
        more => format!(", and {more} more"),
    };
    Some(format!(
        "Reads a resource this server offers, by its uri; with no uri, lists them all. Offered: {}{more}.",
        named.join(", ")
    ))
}

/// `list` as JSON values.
fn values<T: serde::Serialize>(list: &[T]) -> Vec<Value> {
    list.iter()
        .filter_map(|v| serde_json::to_value(v).ok())
        .collect()
}

/// A tool result as a value: its structured content, its text read as
/// JSON when it is JSON, or its text.
fn answer(result: &Value) -> Result<Value, String> {
    let text: Vec<String> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|block| match block["type"].as_str() {
            Some("text") => block["text"].as_str().unwrap_or_default().to_owned(),
            Some("resource") => match block["resource"]["text"].as_str() {
                Some(text) => text.to_owned(),
                // A file sent whole: what it is, for the model to ask for.
                None => format!(
                    "(file {} {})",
                    block["resource"]["uri"].as_str().unwrap_or_default(),
                    block["resource"]["mimeType"].as_str().unwrap_or_default()
                )
                .replace(" )", ")"),
            },
            // A link to a resource the server offers, which the model
            // can read through the server's resource tool.
            Some("resource_link") => {
                let uri = block["uri"].as_str().unwrap_or_default();
                let name = block["name"].as_str().unwrap_or(uri);
                match block["description"].as_str() {
                    Some(about) if !about.is_empty() => format!("{name} <{uri}>: {about}"),
                    _ => format!("{name} <{uri}>"),
                }
            }
            Some(other) => format!(
                "({other} {})",
                block["mimeType"].as_str().unwrap_or_default()
            ),
            None => String::new(),
        })
        .collect();
    let text = text.join("\n");
    if result["isError"].as_bool() == Some(true) {
        return Err(text);
    }
    if let Some(structured) = result.get("structuredContent").filter(|v| !v.is_null()) {
        return Ok(structured.clone());
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// The pictures in a tool result, for the model to look at: the first
/// few, pictures sent whole as resources too. One too large for a
/// provider is sent shrunk; one that can't be read then is left out.
fn pictures(result: &Value) -> Vec<harlo_engine::attachment::File> {
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| match block["type"].as_str() {
            Some("image") => Some((block["data"].as_str()?, block["mimeType"].as_str()?)),
            Some("resource") => Some((
                block["resource"]["blob"].as_str()?,
                block["resource"]["mimeType"].as_str()?,
            )),
            _ => None,
        })
        .filter(|(_, mime)| mime.starts_with("image/"))
        .filter_map(|(data, mime)| fitted(data, mime))
        .take(PICTURES)
        .map(|(data, mime)| harlo_engine::attachment::File {
            data,
            mime,
            source: json!({ "type": "inline" }),
            name: None,
            mention: None,
        })
        .collect()
}

/// Picture `data` (base64) of type `mime` as a provider takes it: as it
/// is when it is small enough, else shrunk to [`SHRUNK_SIDE`] as JPEG (PNG
/// when it has see-through parts). `None` when it is too large and can't
/// be read. A small one that can't be read goes as it is: the provider
/// says what it makes of it.
fn fitted(data: &str, mime: &str) -> Option<(String, String)> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    let small = data.len() <= PICTURE_BYTES;
    let as_it_is = || Some((data.to_owned(), mime.to_owned()));
    let Ok(bytes) = STANDARD.decode(data.trim()) else {
        return if small { as_it_is() } else { None };
    };
    let side = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok())
        .map(|(width, height)| width.max(height));
    match side {
        Some(side) if small && side <= PICTURE_SIDE => return as_it_is(),
        None if small => return as_it_is(),
        _ => {}
    }
    let picture = image::load_from_memory(&bytes).ok()?;
    let shrunk = picture.resize(
        SHRUNK_SIDE,
        SHRUNK_SIDE,
        image::imageops::FilterType::Triangle,
    );
    let mut out = std::io::Cursor::new(Vec::new());
    let mime = if shrunk.color().has_alpha() {
        shrunk.write_to(&mut out, image::ImageFormat::Png).ok()?;
        "image/png"
    } else {
        image::DynamicImage::ImageRgb8(shrunk.to_rgb8())
            .write_to(&mut out, image::ImageFormat::Jpeg)
            .ok()?;
        "image/jpeg"
    };
    let data = STANDARD.encode(out.into_inner());
    (data.len() <= PICTURE_BYTES).then(|| (data, mime.to_owned()))
}

/// A JSON Schema type as TypeScript writes it.
fn type_of(schema: &Value) -> String {
    match schema["type"].as_str() {
        Some("string") => "string".to_owned(),
        Some("number" | "integer") => "number".to_owned(),
        Some("boolean") => "boolean".to_owned(),
        Some("array") => format!("{}[]", type_of(&schema["items"])),
        Some("object") => object_type(schema),
        _ => "unknown".to_owned(),
    }
}

/// An object schema as a TypeScript object type.
pub(crate) fn object_type(schema: &Value) -> String {
    let required: HashSet<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let fields: Vec<String> = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, field)| {
            let optional = if required.contains(name.as_str()) {
                ""
            } else {
                "?"
            };
            format!("{name}{optional}: {}", type_of(field))
        })
        .collect();
    format!("{{{}}}", fields.join(", "))
}

/// The Code Mode namespaces `links` offer.
pub(crate) fn namespaces(links: &[Arc<Link>]) -> Vec<Namespace> {
    links
        .iter()
        .filter(|l| l.codemode && l.status() == Status::Connected)
        .map(|l| Namespace {
            name: l.name.clone(),
            description: format!("The tools of the MCP server {}.", l.name),
            tools: {
                let state = lock(&l.state);
                let reader = resource_tool(&state).map(|description| ToolInfo {
                    name: READ_RESOURCE.to_owned(),
                    description,
                    signature: "({uri?: string}): unknown".to_owned(),
                });
                state
                    .tools
                    .iter()
                    .map(|t| ToolInfo {
                        name: t["name"].as_str().unwrap_or_default().to_owned(),
                        description: t["description"].as_str().unwrap_or_default().to_owned(),
                        signature: format!("({}): unknown", object_type(&t["inputSchema"])),
                    })
                    .chain(reader)
                    .collect()
            },
        })
        .collect()
}

/// The tools `links` offer on their own, each under a name of its own:
/// providers refuse a request that names two tools alike.
pub(crate) fn direct(links: &[Arc<Link>]) -> Vec<Direct> {
    let mut taken = HashSet::new();
    let mut tools = offered(links);
    tools.retain(|tool| {
        let new = taken.insert(tool.name.clone());
        if !new {
            tracing::warn!(name: "mcp.tool.twice", tool = %tool.name, server = %tool.namespace, "two MCP tools have one name; the later one is left out");
        }
        new
    });
    tools
}

fn offered(links: &[Arc<Link>]) -> Vec<Direct> {
    links
        .iter()
        .filter(|l| !l.codemode && l.status() == Status::Connected)
        .flat_map(|l| {
            let state = lock(&l.state);
            let reader = resource_tool(&state).map(|description| Direct {
                name: offered_name(&l.name, READ_RESOURCE),
                description,
                parameters: json!({ "type": "object", "properties": { "uri": { "type": "string" } } }),
                namespace: l.name.clone(),
                tool: READ_RESOURCE.to_owned(),
            });
            state
                .tools
                .iter()
                .map(|t| {
                    let tool = t["name"].as_str().unwrap_or_default().to_owned();
                    Direct {
                        name: offered_name(&l.name, &tool),
                        description: t["description"].as_str().unwrap_or_default().to_owned(),
                        parameters: t["inputSchema"].clone(),
                        namespace: l.name.clone(),
                        tool,
                    }
                })
                .chain(reader)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Calls tool `tool` of server `namespace` among `links`, and returns its
/// answer with the pictures it came with.
pub(crate) async fn call_seen(
    links: &[Arc<Link>],
    namespace: &str,
    tool: &str,
    args: Value,
    session: Option<&str>,
    report: Option<&Report<'_>>,
) -> Option<Result<(Value, Vec<harlo_engine::attachment::File>), String>> {
    let link = links.iter().find(|l| l.name == namespace)?;
    let result = match link.result(tool, args, session, report).await {
        Ok(result) => result,
        Err(e) => return Some(Err(e)),
    };
    let answered = match answer(&result) {
        Ok(value) => value,
        Err(e) => return Some(Err(e)),
    };
    // Reading and shrinking a large picture takes a moment.
    let seen = tokio::task::spawn_blocking(move || pictures(&result))
        .await
        .unwrap_or_default();
    Some(Ok((answered, seen)))
}

/// Follows a server's notices that its lists changed.
struct Watch {
    link: Weak<Link>,
    server: Weak<Server>,
}

impl Watch {
    /// Asks a person what `request` asks, in the session whose call is in
    /// flight; declines when there's none or nobody answers.
    async fn elicit(&self, request: ElicitRequestParams) -> ElicitResult {
        let declined = ElicitResult::new(ElicitationAction::Decline);
        let (Some(link), Some(server)) = (self.link.upgrade(), self.server.upgrade()) else {
            return declined;
        };
        let request = serde_json::to_value(&request).unwrap_or_default();
        let Some(session) = link.asking(&request) else {
            return declined;
        };
        let Ok(directory) = server
            .session(&session)
            .map(|found| found.location.directory.clone())
        else {
            return declined;
        };
        let id = harlo_engine::ascending_id("frm");
        // What a window asks for its own tools says all there is to say.
        let from = (!link.hosted).then_some(link.name.as_str());
        let form = elicitation_form(from, &id, &session, &request);
        let Some(answered) = server.ask_form(&session, &directory, &id, form) else {
            return declined;
        };
        let waiting = Asked::new(&link);
        let answered = answered.await;
        drop(waiting);
        match answered {
            Ok(Some(answers)) => ElicitResult::new(ElicitationAction::Accept)
                .with_content(elicited_content(&request, &answers)),
            Ok(None) => declined,
            // The run ended before anyone answered.
            Err(_) => ElicitResult::new(ElicitationAction::Cancel),
        }
    }

    /// Reads the lists again and tells clients.
    async fn changed(&self, peer: &Peer<RoleClient>, kind: &str) {
        let (Some(link), Some(server)) = (self.link.upgrade(), self.server.upgrade()) else {
            return;
        };
        if link.refresh(peer).await.is_err() {
            tracing::warn!(name: "mcp.relist.late", server = %link.name, "an MCP server changed its lists and didn't give them in time");
            return;
        }
        server.emit(kind, json!({ "server": link.name }), None, None);
    }
}

impl ClientHandler for Watch {
    fn get_info(&self) -> ClientConfig {
        let mut config = ClientConfig::default();
        "harlo".clone_into(&mut config.client_info.name);
        env!("CARGO_PKG_VERSION").clone_into(&mut config.client_info.version);
        let mut elicitation = ElicitationCapability::new();
        elicitation.form = Some(FormElicitationCapability::new());
        elicitation.url = Some(UrlElicitationCapability::new());
        config.capabilities.elicitation = Some(elicitation);
        config
    }

    async fn on_progress(
        &self,
        params: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        if let Some(link) = self.link.upgrade() {
            link.progress.handle_notification(params).await;
        }
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _context: rmcp::service::RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        Ok(self.elicit(request).await)
    }

    async fn on_tool_list_changed(&self, context: NotificationContext<RoleClient>) {
        self.changed(&context.peer, "mcp.status.changed").await;
    }

    async fn on_resource_list_changed(&self, context: NotificationContext<RoleClient>) {
        self.changed(&context.peer, "mcp.resources.changed").await;
    }

    async fn on_prompt_list_changed(&self, context: NotificationContext<RoleClient>) {
        self.changed(&context.peer, "mcp.status.changed").await;
    }
}

/// What a connection that failed said, as the person reads it.
///
/// The MCP library words a failure with the Rust types it passed through
/// and the step it was at, such as `Send message error Transport [<type>]
/// error: <what>, when send initialize request`; only what went wrong is
/// kept, and an address nothing answered at is named plainly.
fn plain(said: &str) -> String {
    let what = said.split_once("] error: ").map_or(said, |(_, what)| what);
    let what = what
        .split_once(", when send ")
        .map_or(what, |(what, _)| what);
    let unreached = what
        .split_once("error sending request for url (")
        .and_then(|(_, rest)| rest.split_once(')'));
    match unreached {
        Some((url, _)) => format!("Couldn't reach {url}."),
        None => what.trim().to_owned(),
    }
}

/// Starts server entry `spec`, in `directory` unless it names a `cwd`.
async fn start(
    watch: Watch,
    spec: &Value,
    directory: &str,
    cancel: CancellationToken,
) -> Result<RunningService<RoleClient, Watch>, Status> {
    let failed = |e: &dyn fmt::Display| Status::Failed(plain(&e.to_string()));
    match spec["type"].as_str() {
        Some("local") => {
            let parts: Vec<&str> = spec["command"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let (program, args) = parts
                .split_first()
                .ok_or_else(|| Status::Failed("Its entry has no command.".to_owned()))?;
            let mut command = tokio::process::Command::new(program);
            command
                .args(args)
                .current_dir(spec["cwd"].as_str().unwrap_or(directory));
            for (name, value) in spec["environment"].as_object().into_iter().flatten() {
                command.env(name, value.as_str().unwrap_or_default());
            }
            let (transport, _) = TokioChildProcess::builder(command)
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| Status::Failed(format!("Couldn't start {program}: {e}")))?;
            watch
                .serve_with_ct(transport, cancel)
                .await
                .map_err(|e| failed(&e))
        }
        Some("remote") => {
            let url = spec["url"].as_str().unwrap_or_default();
            let headers: HashMap<_, _> = spec["headers"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(name, value)| {
                    Some((
                        reqwest::header::HeaderName::from_bytes(name.as_bytes()).ok()?,
                        reqwest::header::HeaderValue::from_str(value.as_str()?).ok()?,
                    ))
                })
                .collect();
            let config = StreamableHttpClientTransportConfig::with_uri(url).custom_headers(headers);
            let read = |e: &dyn fmt::Display| {
                let said = e.to_string();
                if crate::mcp_auth::wants_sign_in(&said) {
                    Status::NeedsAuth(said)
                } else {
                    Status::Failed(plain(&said))
                }
            };
            if let Some(manager) = signed_in(&watch, spec, url).await? {
                let client = AuthClient::new(reqwest::Client::default(), manager);
                let transport = StreamableHttpClientTransport::with_client(client, config);
                return watch
                    .serve_with_ct(transport, cancel)
                    .await
                    .map_err(|e| read(&e));
            }
            let transport = StreamableHttpClientTransport::from_config(config);
            watch
                .serve_with_ct(transport, cancel)
                .await
                .map_err(|e| read(&e))
        }
        _ => Err(Status::Failed(
            "Its entry is neither local nor remote.".to_owned(),
        )),
    }
}

/// The sign-in remote server entry `spec` at `url` has, ready to use,
/// when one was kept.
///
/// # Errors
///
/// When the kept sign-in can't be used, which asks for a new one.
async fn signed_in(
    watch: &Watch,
    spec: &Value,
    url: &str,
) -> Result<Option<AuthorizationManager>, Status> {
    let (Some(id), Some(server), Some(link)) = (
        crate::mcp_auth::integration_id(spec),
        watch.server.upgrade(),
        watch.link.upgrade(),
    ) else {
        return Ok(None);
    };
    if !server.has_credential(&id) {
        return Ok(None);
    }
    let again = |e: &dyn fmt::Display| Status::NeedsAuth(format!("Sign in again: {e}"));
    let mut manager = AuthorizationManager::new(url)
        .await
        .map_err(|e| again(&e))?;
    manager.set_credential_store(crate::mcp_auth::Kept::new(
        Arc::downgrade(&server),
        &id,
        &link.name,
    ));
    if manager
        .initialize_from_store()
        .await
        .map_err(|e| again(&e))?
    {
        Ok(Some(manager))
    } else {
        Ok(None)
    }
}

/// What tells one connection from another.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    /// The server's name.
    name: String,
    /// Its entry, as JSON text.
    spec: String,
    /// The folder it starts in, when that's the folder that names it;
    /// empty for a server that's the same from anywhere.
    place: String,
}

impl Key {
    /// The key of server `name` with entry `spec`, as `directory` names it.
    fn new(directory: &str, name: &str, spec: &Value) -> Self {
        // A program started without a folder of its own runs in the folder
        // that names it, and works on that folder.
        let local = spec["type"].as_str() == Some("local") && spec["cwd"].as_str().is_none();
        Self {
            name: name.to_owned(),
            spec: spec.to_string(),
            place: if local {
                directory.to_owned()
            } else {
                String::new()
            },
        }
    }
}

/// A connection, and the folders using it.
struct Held {
    link: Arc<Link>,
    folders: HashSet<String>,
}

/// Stops the connections in `links` that `gone` picks, and forgets them.
fn stop(links: &mut HashMap<Key, Held>, gone: impl Fn(&Key, &Held) -> bool) {
    links.retain(|key, held| {
        let gone = gone(key, held);
        if gone {
            held.link.cancel.cancel();
        }
        !gone
    });
}

/// The connections, and what was changed while the server runs.
#[derive(Default)]
pub(crate) struct Mcp {
    /// Configured servers' links.
    links: Mutex<HashMap<Key, Held>>,
    /// Servers clients host, by name.
    hosted: Mutex<BTreeMap<String, Arc<Link>>>,
    /// Servers turned off until connected again.
    off: Mutex<HashSet<String>>,
    /// Servers added while running, by name.
    added: Mutex<BTreeMap<String, Value>>,
}

impl fmt::Debug for Mcp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mcp").finish_non_exhaustive()
    }
}

/// Whether entry `spec` is turned off.
fn disabled(spec: &Value) -> bool {
    spec["disabled"].as_bool() == Some(true) || spec["enabled"].as_bool() == Some(false)
}

impl Server {
    /// Server `name` as `directory` names it, when it's already connected
    /// there; none otherwise. Nothing is started: a plugin's panel asks
    /// this every few seconds, and only a session starts a server.
    pub(crate) fn mcp_connected(&self, directory: &str, name: &str) -> Option<Arc<Link>> {
        if lock(&self.mcp.off).contains(name) {
            return None;
        }
        let spec = self.mcp_entries(directory).remove(name)?;
        let key = Key::new(directory, name, &spec);
        let links = lock(&self.mcp.links);
        let held = links.get(&key)?;
        (held.folders.contains(directory) && held.link.status() == Status::Connected)
            .then(|| Arc::clone(&held.link))
    }

    /// The servers `directory`'s config names, with those added since.
    fn mcp_entries(&self, directory: &str) -> BTreeMap<String, Value> {
        let mut entries: BTreeMap<String, Value> = self
            .folder(directory)
            .config
            .mcp
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        entries.extend(lock(&self.mcp.added).clone());
        entries
    }

    /// The link to server `name` with entry `spec`, started if it's new.
    fn mcp_link(self: &Arc<Self>, directory: &str, name: &str, spec: &Value) -> Arc<Link> {
        let key = Key::new(directory, name, spec);
        let mut links = lock(&self.mcp.links);
        // The entry this folder had by the name before is left, and stops
        // once no folder uses it. Another folder's stays as it is.
        links.retain(|k, held| {
            if k.name != name || *k == key || !held.folders.remove(directory) {
                return true;
            }
            if held.folders.is_empty() {
                held.link.cancel.cancel();
            }
            !held.folders.is_empty()
        });
        if let Some(held) = links.get_mut(&key) {
            held.folders.insert(directory.to_owned());
            return Arc::clone(&held.link);
        }
        let link = Arc::new(Link::new(name, spec, false));
        links.insert(
            key,
            Held {
                link: Arc::clone(&link),
                folders: HashSet::from([directory.to_owned()]),
            },
        );
        drop(links);
        let (server, spec, directory) = (Arc::clone(self), spec.clone(), directory.to_owned());
        let started = Arc::clone(&link);
        tokio::spawn(async move {
            server.run_link(started, &spec, &directory).await;
        });
        link
    }

    /// Starts server `name` of `directory` afresh when its connection
    /// failed long enough ago; gives the new link.
    fn mcp_again(self: &Arc<Self>, directory: &str, name: &str, spec: &Value) -> Option<Arc<Link>> {
        let link = {
            let mut links = lock(&self.mcp.links);
            let held = links.get_mut(&Key::new(directory, name, spec))?;
            let attempt = held.link.due()?;
            held.link.cancel.cancel();
            let link = Arc::new(Link::new(name, spec, false));
            lock(&link.state).attempt = attempt + 1;
            held.link = Arc::clone(&link);
            link
        };
        tracing::info!(name: "mcp.retried", server = %name, "trying a failed MCP server again");
        self.emit("mcp.status.changed", json!({ "server": name }), None, None);
        let (server, spec, directory) = (Arc::clone(self), spec.clone(), directory.to_owned());
        let started = Arc::clone(&link);
        tokio::spawn(async move {
            server.run_link(started, &spec, &directory).await;
        });
        Some(link)
    }

    /// Connects `link` and follows it until it ends.
    async fn run_link(self: Arc<Self>, link: Arc<Link>, spec: &Value, directory: &str) {
        let watch = Watch {
            link: Arc::downgrade(&link),
            server: Arc::downgrade(&self),
        };
        let started = tokio::time::timeout(
            link.startup,
            // (The library cancels the token it is given once the
            // connection ends: a child of the link's, so that the link's
            // own still says whether Harlo ended it.)
            start(watch, spec, directory, link.cancel.child_token()),
        )
        .await
        .unwrap_or_else(|_late| Err(Status::Failed("It took too long to start.".to_owned())));
        self.follow(link, started).await;
    }

    /// Keeps `started`'s tools on `link` and notes when it ends.
    async fn follow(
        &self,
        link: Arc<Link>,
        started: Result<RunningService<RoleClient, Watch>, Status>,
    ) {
        let service = match started {
            Ok(service) => service,
            Err(status) => {
                tracing::warn!(name: "mcp.failed", server = %link.name, status = ?status, "an MCP server didn't start");
                link.set_status(status);
                self.emit(
                    "mcp.status.changed",
                    json!({ "server": link.name }),
                    None,
                    None,
                );
                return;
            }
        };
        let peer = service.peer().clone();
        if link.refresh(&peer).await.is_err() {
            let why = "It started, but didn't say in time what it offers.";
            link.set_status(Status::Failed(why.to_owned()));
            self.emit(
                "mcp.status.changed",
                json!({ "server": link.name }),
                None,
                None,
            );
            // (That it ended is no news worth more than why.)
            let _ = service.cancel().await;
            return;
        }
        link.connected(peer);
        self.emit(
            "mcp.status.changed",
            json!({ "server": link.name }),
            None,
            None,
        );
        let _ = service.waiting().await;
        lock(&link.state).peer = None;
        if !link.cancel.is_cancelled() {
            link.set_status(Status::Failed("The server stopped.".to_owned()));
            self.emit(
                "mcp.status.changed",
                json!({ "server": link.name }),
                None,
                None,
            );
        }
    }

    /// Ends the connections of the servers that no longer apply where they
    /// did: taken out of the configuration, turned off there, brought by a
    /// plugin that's gone, or used in a folder that is.
    fn mcp_sweep(&self) {
        let used: BTreeSet<String> = lock(&self.mcp.links)
            .values()
            .flat_map(|held| held.folders.iter().cloned())
            .collect();
        // (Reading a folder's configuration takes other locks.)
        let named: HashMap<String, HashSet<Key>> = used
            .into_iter()
            .map(|directory| {
                let entries = if std::path::Path::new(&directory).is_dir() {
                    self.mcp_entries(&directory)
                } else {
                    BTreeMap::new()
                };
                let keys = entries
                    .iter()
                    .filter(|(_, spec)| !disabled(spec))
                    .map(|(name, spec)| Key::new(&directory, name, spec))
                    .collect();
                (directory, keys)
            })
            .collect();
        let mut links = lock(&self.mcp.links);
        for (key, held) in links.iter_mut() {
            // (A folder that began to use one meanwhile keeps it.)
            held.folders
                .retain(|folder| named.get(folder).is_none_or(|keys| keys.contains(key)));
        }
        stop(&mut links, |_, held| held.folders.is_empty());
    }

    /// The servers `directory` names and how each stands; starts those
    /// not yet started.
    pub(crate) fn mcp_servers(self: &Arc<Self>, directory: &str) -> Vec<Value> {
        self.mcp_sweep();
        let off = lock(&self.mcp.off).clone();
        self.mcp_entries(directory)
            .iter()
            .map(|(name, spec)| {
                let status = if disabled(spec) || off.contains(name) {
                    json!({ "status": "disabled" })
                } else {
                    self.mcp_link(directory, name, spec).status_json()
                };
                let mut entry = json!({ "name": name, "status": status });
                if let Some(id) = crate::mcp_auth::integration_id(spec) {
                    entry["integrationID"] = json!(id);
                }
                entry
            })
            .collect()
    }

    /// The connected servers a turn in `directory` can use, after waiting
    /// for those still starting.
    pub(crate) async fn mcp_ready(self: &Arc<Self>, directory: &str) -> Vec<Arc<Link>> {
        self.mcp_sweep();
        let off = lock(&self.mcp.off).clone();
        let mut links: Vec<Arc<Link>> = self
            .mcp_entries(directory)
            .iter()
            .filter(|(name, spec)| !disabled(spec) && !off.contains(*name))
            .map(|(name, spec)| {
                let link = self.mcp_link(directory, name, spec);
                self.mcp_again(directory, name, spec).unwrap_or(link)
            })
            .collect();
        for link in &links {
            let until = link.awaited();
            while link.status() == Status::Pending && Instant::now() < until {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        links.extend(lock(&self.mcp.hosted).values().cloned());
        links.retain(|l| l.status() == Status::Connected);
        links
    }

    /// Connects server `name` again, as `directory` names it.
    ///
    /// # Errors
    ///
    /// When `directory` names no such server.
    pub(crate) fn mcp_connect(
        self: &Arc<Self>,
        directory: &str,
        name: &str,
    ) -> Result<(), Refusal> {
        let entries = self.mcp_entries(directory);
        let spec = entries.get(name).ok_or_else(|| not_found(name))?;
        lock(&self.mcp.off).remove(name);
        // A failed connection is tried again.
        stop(&mut lock(&self.mcp.links), |k, held| {
            k.name == name
                && held.folders.contains(directory)
                && held.link.status() != Status::Connected
        });
        let _ = self.mcp_link(directory, name, spec);
        self.emit("mcp.status.changed", json!({ "server": name }), None, None);
        Ok(())
    }

    /// Disconnects server `name` until it's connected again.
    ///
    /// # Errors
    ///
    /// When `directory` names no such server.
    pub(crate) fn mcp_disconnect(&self, directory: &str, name: &str) -> Result<(), Refusal> {
        if !self.mcp_entries(directory).contains_key(name) {
            return Err(not_found(name));
        }
        lock(&self.mcp.off).insert(name.to_owned());
        stop(&mut lock(&self.mcp.links), |k, _| k.name == name);
        self.emit("mcp.status.changed", json!({ "server": name }), None, None);
        Ok(())
    }

    /// Adds server `name` with entry `spec` while running, or replaces it,
    /// and connects it.
    pub(crate) fn mcp_add(self: &Arc<Self>, directory: &str, name: &str, spec: Value) {
        lock(&self.mcp.added).insert(name.to_owned(), spec.clone());
        lock(&self.mcp.off).remove(name);
        let _ = self.mcp_link(directory, name, &spec);
        drop(spec);
        self.emit("mcp.status.changed", json!({ "server": name }), None, None);
    }

    /// The entries of the servers added while running, then of those
    /// connected or connecting, by name.
    pub(crate) fn mcp_specs(&self) -> Vec<(String, Value)> {
        let mut specs: Vec<(String, Value)> = lock(&self.mcp.added)
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        specs.extend(
            lock(&self.mcp.links)
                .keys()
                .filter_map(|k| Some((k.name.clone(), serde_json::from_str(&k.spec).ok()?))),
        );
        specs
    }

    /// Connects server `name` again, everywhere, after its sign-in changed.
    pub(crate) fn mcp_signed_in(&self, name: &str) {
        stop(&mut lock(&self.mcp.links), |k, _| k.name == name);
        self.emit("mcp.status.changed", json!({ "server": name }), None, None);
    }

    /// Removes server `name` added while running.
    pub(crate) fn mcp_remove(&self, name: &str) {
        lock(&self.mcp.added).remove(name);
        stop(&mut lock(&self.mcp.links), |k, _| k.name == name);
        self.emit("mcp.status.changed", json!({ "server": name }), None, None);
    }

    /// The links to `directory`'s servers as they stand now, those turned
    /// off left out; starts those not yet started.
    fn mcp_links(self: &Arc<Self>, directory: &str) -> Vec<Arc<Link>> {
        let _ = self.mcp_servers(directory);
        let off = lock(&self.mcp.off).clone();
        let entries = self.mcp_entries(directory);
        lock(&self.mcp.links)
            .iter()
            .filter(|(k, held)| {
                entries
                    .get(&k.name)
                    .is_some_and(|spec| **k == Key::new(directory, &k.name, spec))
                    && held.folders.contains(directory)
                    && !off.contains(&k.name)
            })
            .map(|(_, held)| Arc::clone(&held.link))
            .collect()
    }

    /// The resource at `uri` as a file to send with a prompt, named
    /// `name`: read from the connected server of `directory` that offers
    /// it.
    ///
    /// # Errors
    ///
    /// When no connected server of the folder offers it, or the server
    /// can't read it.
    pub(crate) async fn mcp_file(
        self: &Arc<Self>,
        directory: &str,
        uri: &str,
        name: Option<String>,
    ) -> Result<harlo_engine::attachment::File, Refusal> {
        let offering = self.mcp_links(directory).into_iter().find_map(|link| {
            let peer = {
                let state = lock(&link.state);
                let offers = state.resources.iter().any(|r| r["uri"] == uri);
                state.peer.clone().filter(|_| offers)
            }?;
            Some((link, peer))
        });
        let Some((link, peer)) = offering else {
            return Err(Refusal::Bad(format!(
                "No connected MCP server offers {uri}."
            )));
        };
        let contents = link.contents(&peer, uri).await.map_err(Refusal::Bad)?;
        let part = contents.first().cloned().unwrap_or_default();
        let source = json!({ "type": "uri", "uri": uri });
        match (part["text"].as_str(), part["blob"].as_str()) {
            (Some(text), _) => Ok(harlo_engine::attachment::File::new(
                text.as_bytes(),
                part["mimeType"].as_str().unwrap_or("text/plain"),
                source,
                name,
            )),
            (None, Some(blob)) => Ok(harlo_engine::attachment::File {
                data: blob.to_owned(),
                mime: part["mimeType"]
                    .as_str()
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
                source,
                name,
                mention: None,
            }),
            _ => Err(Refusal::Bad(format!(
                "{} gave nothing for {uri}.",
                link.name
            ))),
        }
    }

    /// The resources and templates `directory`'s connected servers offer.
    pub(crate) fn mcp_resources(self: &Arc<Self>, directory: &str) -> Value {
        let links = self.mcp_links(directory);
        let mut resources = Vec::new();
        let mut templates = Vec::new();
        for link in &links {
            let state = lock(&link.state);
            let mark = |v: &Value| {
                let mut v = v.clone();
                v["server"] = json!(link.name);
                v
            };
            resources.extend(state.resources.iter().map(mark));
            templates.extend(state.templates.iter().map(mark));
        }
        json!({ "resources": resources, "templates": templates })
    }

    /// Takes the MCP server a client hosts over `socket` as `name`, until
    /// the socket closes.
    pub(crate) async fn host_mcp(
        self: Arc<Self>,
        name: String,
        socket: axum::extract::ws::WebSocket,
    ) {
        use axum::extract::ws::Message;
        let (sink, stream) = socket.split();
        // One JSON-RPC message per text frame each way.
        let sink = sink.with(|message: TxJsonRpcMessage<RoleClient>| async move {
            serde_json::to_string(&message)
                .map(|text| Message::Text(text.into()))
                .map_err(axum::Error::new)
        });
        let stream = stream.filter_map(|frame| async move {
            match frame {
                Ok(Message::Text(text)) => {
                    serde_json::from_str::<RxJsonRpcMessage<RoleClient>>(&text).ok()
                }
                _ => None,
            }
        });
        let link = Arc::new(Link::new(&name, &Value::Object(Map::new()), true));
        if let Some(old) = lock(&self.mcp.hosted).insert(name.clone(), Arc::clone(&link)) {
            old.cancel.cancel();
        }
        let watch = Watch {
            link: Arc::downgrade(&link),
            server: Arc::downgrade(&self),
        };
        let started = tokio::time::timeout(
            link.startup,
            watch.serve_with_ct(
                (Box::pin(sink), Box::pin(stream)),
                link.cancel.child_token(),
            ),
        )
        .await
        .map_err(|_late| Status::Failed("It took too long to start.".to_owned()))
        .and_then(|r| r.map_err(|e| Status::Failed(plain(&e.to_string()))));
        self.follow(Arc::clone(&link), started).await;
        let mut hosted = lock(&self.mcp.hosted);
        if hosted.get(&name).is_some_and(|l| Arc::ptr_eq(l, &link)) {
            hosted.remove(&name);
        }
    }
}

/// The refusal for a server no config names.
fn not_found(name: &str) -> Refusal {
    Refusal::NotFound(format!("MCP server not found: {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_connection_is_worded_without_type_names() {
        let said = "Send message error Transport \
                    [rmcp::transport::worker::WorkerTransport<rmcp::transport::\
                    streamable_http_client::StreamableHttpClientWorker<reqwest::async_impl::\
                    client::Client>>] error: Client error: error sending request for url \
                    (http://127.0.0.1:9/mcp), when send initialize request";
        assert_eq!(plain(said), "Couldn't reach http://127.0.0.1:9/mcp.");
        let said = "Send message error Transport [a::B<c::D>] error: Unexpected content type: \
                    text/html, when send initialize request";
        assert_eq!(plain(said), "Unexpected content type: text/html");
        // Anything worded another way is kept as it is.
        assert_eq!(
            plain("connection closed: initialize response"),
            "connection closed: initialize response"
        );
    }

    #[test]
    fn a_failed_server_is_left_twice_as_long_after_each_failure() {
        assert_eq!(retry_after(0), RETRY_AFTER);
        assert_eq!(retry_after(1), RETRY_AFTER * 2);
        assert_eq!(retry_after(3), RETRY_AFTER * 8);
        assert_eq!(retry_after(9), RETRY_MOST);
        assert_eq!(retry_after(u32::MAX), RETRY_MOST);
    }

    #[test]
    fn a_failed_link_is_due_once_its_wait_is_over() {
        let ago = |seconds: u64| Instant::now().checked_sub(Duration::from_secs(seconds));
        let link = Link::new("probe", &json!({}), false);
        assert_eq!(link.due(), None, "it is starting");
        link.set_status(Status::Failed("no".to_owned()));
        assert_eq!(link.due(), None, "it only just failed");
        lock(&link.state).failed_at = ago(45);
        assert_eq!(link.due(), Some(0));
        // After a try that failed too, it is left twice as long.
        lock(&link.state).attempt = 1;
        assert_eq!(link.due(), None);
        lock(&link.state).failed_at = ago(61);
        assert_eq!(link.due(), Some(1));
        // One that waits for a sign-in, or stopped being failed, isn't tried.
        link.set_status(Status::NeedsAuth("sign in".to_owned()));
        assert_eq!(link.due(), None);
        // A first start is waited for as long as it may take, a retry briefly.
        assert_eq!(link.awaited(), link.started + RETRY_WAIT);
        lock(&link.state).attempt = 0;
        assert_eq!(link.awaited(), link.started + STARTUP);
    }

    #[test]
    fn the_resource_tool_names_what_is_offered() {
        let mut state = State::default();
        assert_eq!(resource_tool(&state), None, "nothing to read");
        state.resources = (1..=10)
            .map(|n| json!({ "uri": format!("n://{n}"), "name": format!("Note {n}") }))
            .collect();
        state.templates = vec![json!({ "uriTemplate": "n://by/{id}" })];
        let said = resource_tool(&state).expect("a tool");
        assert!(
            said.contains("Offered: n://1 (Note 1), n://2 (Note 2)"),
            "{said}"
        );
        assert!(said.ends_with("n://8 (Note 8), and 3 more."), "{said}");
        // The server's own tool of that name is the one that answers.
        state.tools = vec![json!({ "name": READ_RESOURCE })];
        assert_eq!(resource_tool(&state), None);
    }

    #[test]
    fn schemas_read_as_signatures() {
        let schema = json!({
            "type": "object", "required": ["path"],
            "properties": { "path": { "type": "string" }, "lines": { "type": "array", "items": { "type": "integer" } } },
        });
        assert_eq!(object_type(&schema), "{lines?: number[], path: string}");
        assert_eq!(
            offered_name("my server", "read.file"),
            "my_server_read_file"
        );
    }

    #[test]
    fn a_results_pictures_are_kept_for_the_model() {
        let result = json!({ "content": [
            { "type": "text", "text": "The window:" },
            { "type": "image", "data": "aGVsbG8=", "mimeType": "image/png" },
            { "type": "image", "data": "x".repeat(PICTURE_BYTES + 1), "mimeType": "image/png" },
            { "type": "audio", "data": "aGVsbG8=", "mimeType": "audio/wav" },
        ] });
        let found = pictures(&result);
        assert_eq!(found.len(), 1, "the one of a size to send");
        assert_eq!(
            (found[0].mime.as_str(), found[0].data.as_str()),
            ("image/png", "aGVsbG8=")
        );
        // The text still says what came, pictures included.
        assert_eq!(
            answer(&result),
            Ok(json!(
                "The window:\n(image image/png)\n(image image/png)\n(audio audio/wav)"
            ))
        );
        let many = json!({ "content": vec![
            json!({ "type": "image", "data": "aGVsbG8=", "mimeType": "image/png" }); PICTURES + 2
        ] });
        assert_eq!(pictures(&many).len(), PICTURES);
    }

    #[test]
    fn a_large_picture_is_shrunk_for_the_model() {
        use base64::Engine as _;
        let wide = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            3000,
            1000,
            image::Rgb([40, 90, 160]),
        ));
        let mut png = std::io::Cursor::new(Vec::new());
        wide.write_to(&mut png, image::ImageFormat::Png)
            .expect("encoded");
        let data = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let result = json!({ "content": [
            { "type": "resource", "resource": { "uri": "file:///out/a.png", "mimeType": "image/png", "blob": data } },
        ] });
        let found = pictures(&result);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].mime, "image/jpeg");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&found[0].data)
            .expect("base64");
        let shrunk = image::load_from_memory(&bytes).expect("a picture");
        assert_eq!((shrunk.width(), shrunk.height()), (SHRUNK_SIDE, 523));
    }

    #[test]
    fn links_and_files_are_named_for_the_model() {
        let result = json!({ "content": [
            { "type": "resource_link", "uri": "comfy://outputs/1.png", "name": "1.png",
              "description": "The first render" },
            { "type": "resource_link", "uri": "comfy://outputs/2.png" },
            { "type": "resource", "resource": { "uri": "file:///out/a.wav", "mimeType": "audio/wav", "blob": "aGVsbG8=" } },
        ] });
        assert_eq!(
            answer(&result),
            Ok(json!(
                "1.png <comfy://outputs/1.png>: The first render\ncomfy://outputs/2.png <comfy://outputs/2.png>\n(file file:///out/a.wav audio/wav)"
            ))
        );
        assert_eq!(pictures(&result).len(), 0);
    }

    #[test]
    fn results_read_as_values() {
        let text = json!({ "content": [{ "type": "text", "text": "{\"a\":1}" }] });
        assert_eq!(answer(&text), Ok(json!({ "a": 1 })));
        let plain = json!({ "content": [{ "type": "text", "text": "hi" }] });
        assert_eq!(answer(&plain), Ok(json!("hi")));
        let error = json!({ "content": [{ "type": "text", "text": "no" }], "isError": true });
        assert_eq!(answer(&error), Err("no".to_owned()));
        let structured = json!({ "content": [], "structuredContent": { "b": 2 } });
        assert_eq!(answer(&structured), Ok(json!({ "b": 2 })));
    }

    #[test]
    fn progress_is_said_in_its_own_words_or_as_a_count() {
        let notice = |progress: f64, total: Option<f64>, message: Option<&str>| {
            let mut n = serde_json::from_value::<ProgressNotificationParam>(
                json!({ "progressToken": 1, "progress": progress }),
            )
            .expect("notice");
            n.total = total;
            n.message = message.map(str::to_owned);
            n
        };
        assert_eq!(
            progress_said(&notice(1.0, Some(7.0), Some("node 3: 8/20"))),
            "node 3: 8/20"
        );
        assert_eq!(progress_said(&notice(2.0, Some(7.0), Some("  "))), "2/7");
        assert_eq!(progress_said(&notice(0.5, None, None)), "0.5");
    }

    #[test]
    fn a_servers_question_becomes_a_form() {
        let request = json!({
            "mode": "form", "message": "Spend 4 credits?",
            "requestedSchema": { "type": "object", "required": ["confirm"], "properties": {
                "confirm": { "type": "boolean", "title": "Go ahead" },
                "size": { "type": "string", "oneOf": [
                    { "const": "s", "title": "Small" }, { "const": "l", "title": "Large" },
                ] },
                "tags": { "type": "array", "items": { "enum": ["a", "b"] }, "maxItems": 2 },
                "seed": { "type": "integer", "minimum": 0, "default": 7 },
            } },
        });
        let form = elicitation_form(Some("comfy"), "frm_1", "ses_1", &request);
        assert_eq!(form["title"], "comfy: Spend 4 credits?");
        assert_eq!(form["metadata"]["kind"], "elicitation");
        let fields = form["fields"].as_array().expect("fields");
        let field = |key: &str| fields.iter().find(|f| f["key"] == key).cloned().expect(key);
        assert_eq!(field("confirm")["type"], "boolean");
        assert_eq!(field("confirm")["required"], true);
        assert_eq!(
            field("size")["options"][1],
            json!({ "value": "l", "label": "Large" })
        );
        assert_eq!(field("tags")["type"], "multiselect");
        assert_eq!(field("tags")["maxItems"], 2);
        assert_eq!(field("seed")["default"], 7);

        let opened = elicitation_form(
            Some("cloud"),
            "frm_2",
            "ses_1",
            &json!({ "mode": "url", "message": "", "url": "https://example.com/sign-in" }),
        );
        assert_eq!(opened["title"], "cloud asks");
        assert_eq!(opened["fields"][0]["type"], "external");
    }

    #[test]
    fn answers_go_back_in_the_schemas_types() {
        let request = json!({ "requestedSchema": { "type": "object", "properties": {
            "confirm": { "type": "boolean" },
            "seed": { "type": "integer" },
            "scale": { "type": "number" },
            "tags": { "type": "array" },
            "name": { "type": "string" },
            "skipped": { "type": "string" },
        } } });
        // In the schema's order: confirm, name, scale, seed, skipped, tags.
        let answers = [
            vec!["true".to_owned()],
            vec!["lighthouse".to_owned()],
            vec!["1.5".to_owned()],
            vec!["4.0".to_owned()],
            Vec::new(),
            vec!["a".to_owned(), "b".to_owned()],
        ];
        assert_eq!(
            elicited_content(&request, &answers),
            json!({
                "confirm": true, "name": "lighthouse", "scale": 1.5, "seed": 4,
                "tags": ["a", "b"],
            })
        );
        let wrong = [Vec::new(), Vec::new(), Vec::new(), vec!["4.5".to_owned()]];
        assert_eq!(elicited_content(&request, &wrong), json!({}));
    }
}
