//! One phone's connection: its hello, then its requests as the server calls
//! and the server's events as the phone's.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::response::{Html, Response};
use axum::routing::get;
use futures_util::{SinkExt as _, StreamExt as _};
use harlo_client::{Attachment, Delivery, ModelRef, Prompt};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;

use super::aside::{self, Aside};
use super::pictures;
use super::requests;
use super::rows::{self, Rows};
use super::{Hub, Online, Sealed, Server, key_bytes, lock, now_secs, random_id};
use super::{views, work};
use crate::composer::{self, Draft, Outgoing};
use crate::server::{Catalog, Client};
use crate::workspace::{Event, EventKind, Message};

/// What the phone calls the agent behind every session: Harlo's own,
/// which the phone app names and draws as Harlo.
const HARNESS: &str = "harlo";

/// The largest message a phone may send: a few photos.
const MAX_MESSAGE: usize = 32 * 1024 * 1024;

/// How long a phone has to say hello.
const HELLO_WAIT: Duration = Duration::from_secs(20);

/// How long a phone may say nothing before its connection is over. The app
/// says something every 30 seconds, but a network that drops it tells
/// nobody. Long enough for photos on a slow one, when nothing else arrives.
const QUIET: Duration = Duration::from_secs(120);

/// How long after a session's messages couldn't be loaded they're asked for
/// again.
const RELOAD_AGAIN: Duration = Duration::from_secs(2);

/// The most photos, and bytes of them, a connection holds for messages that
/// haven't come yet.
const MOST_UPLOADS: usize = 20;
const MOST_UPLOADED: usize = 48 * 1024 * 1024;

/// How often changed rows and sessions go out: often enough to look live,
/// seldom enough that streamed text isn't a frame per word.
const FLUSH_EVERY: Duration = Duration::from_millis(120);

/// How long a phone has to take its connection's end.
const CLOSING: Duration = Duration::from_secs(3);

/// What every connection runs on: frames from the phone in, frames to it out.
#[derive(Debug)]
pub struct Link {
    /// Frames from the phone; closed when it hangs up.
    pub incoming: mpsc::Receiver<String>,
    /// Frames to the phone; dropping it ends the connection.
    pub outgoing: mpsc::Sender<String>,
}

/// The direct server's routes: `/ws` for phones.
pub(crate) fn router(hub: Arc<Hub>) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/ws", get(upgrade))
        .with_state(hub)
}

/// What a browser shows at a pairing link: the code is for the Harlo app.
async fn page() -> Html<&'static str> {
    Html(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <title>Harlo</title><body style=\"font:17px system-ui;margin:2em;max-width:30em\">\
         <h1>Harlo</h1><p>This code pairs a phone with Harlo. Scan it with the Harlo app instead \
         of the camera.</p>",
    )
}

async fn upgrade(ws: WebSocketUpgrade, State(hub): State<Arc<Hub>>) -> Response {
    ws.max_message_size(MAX_MESSAGE)
        .on_upgrade(move |socket| websocket(socket, hub))
}

/// A direct WebSocket as a [`Link`].
async fn websocket(socket: WebSocket, hub: Arc<Hub>) {
    let (mut sink, mut stream) = socket.split();
    let (in_tx, incoming) = mpsc::channel(64);
    let (outgoing, mut out_rx) = mpsc::channel::<String>(64);
    let reader = async move {
        while let Some(Ok(message)) = stream.next().await {
            match message {
                WsMessage::Text(text) => {
                    if in_tx.send(text.to_string()).await.is_err() {
                        break;
                    }
                }
                WsMessage::Close(_) => break,
                _ => {}
            }
        }
    };
    let writer = async move {
        while let Some(text) = out_rx.recv().await {
            // A phone that's gone takes nothing, and doesn't say so.
            let sent = tokio::time::timeout(QUIET, sink.send(WsMessage::Text(text.into())));
            if !matches!(sent.await, Ok(Ok(()))) {
                break;
            }
        }
        let _ = tokio::time::timeout(CLOSING, sink.close()).await;
    };
    // The socket closing ends the reader, which closes the link's incoming;
    // the connection ending closes the writer.
    tokio::join!(connection(Link { incoming, outgoing }, hub), async {
        tokio::select! {
            () = reader => {}
            () = writer => {}
        }
    });
}

async fn send_plain(link: &Link, v: &Value) -> bool {
    link.outgoing.send(v.to_string()).await.is_ok()
}

/// Sends each of `messages` sealed; `false` when the phone hung up, or takes
/// nothing any more.
async fn send_all(link: &Link, sealed: &mut Sealed, messages: &[Value]) -> bool {
    for message in messages {
        let sent = tokio::time::timeout(QUIET, link.outgoing.send(sealed.seal(message)));
        if !matches!(sent.await, Ok(Ok(()))) {
            return false;
        }
    }
    true
}

/// Turns a phone away, then lets it hang up: closing at once can lose the
/// reason on the way.
///
/// With `proof`, the phone can tell that Harlo itself says so.
async fn deny(link: &mut Link, reason: &str, proof: Option<String>) {
    let mut denied = json!({ "type": "denied", "reason": reason });
    if let Some(proof) = proof {
        denied["proof"] = json!(proof);
    }
    if send_plain(link, &denied).await {
        let _ = tokio::time::timeout(CLOSING, async {
            while link.incoming.recv().await.is_some() {}
        })
        .await;
    }
}

/// What shows a phone that Harlo, and not something in between, says it
/// isn't paired: the random `nonce` of its hello, sealed for its key.
///
/// The app forgets its pairing only then. `None` for an app that sent none.
fn proof(hub: &Hub, key: &[u8; 32], hello: &Value) -> Option<String> {
    /// The longest nonce: a phone's has 24 characters.
    const MOST_NONCE: usize = 64;
    let nonce = hello["nonce"].as_str()?;
    (1..=MOST_NONCE).contains(&nonce.len()).then(|| {
        let said = json!({ "denied": nonce }).to_string();
        hub.identity.channel(key).seal(said.as_bytes())
    })
}

/// The pairing code and the phone's name in its hello.
///
/// Sealed for Harlo's key, which was in the QR code, nothing in between can
/// read the code and pair with it itself. An app from before Harlo took it
/// that way sends both as they are.
fn pairing(hub: &Hub, key: &[u8; 32], hello: &Value) -> (String, String) {
    let opened = hello["sealed"].as_str().map(|sealed| {
        let bytes = hub.identity.channel(key).open(sealed).unwrap_or_default();
        serde_json::from_slice::<Value>(&bytes).unwrap_or_default()
    });
    let from = opened.as_ref().unwrap_or(hello);
    let text = |what: &str| from[what].as_str().map(str::to_owned);
    (
        text("code").unwrap_or_default(),
        text("name").unwrap_or_else(|| "Phone".to_owned()),
    )
}

/// A phone's hello: its device and key, or `None` when it's turned away.
async fn greet(link: &mut Link, hub: &Hub) -> Option<(super::Device, [u8; 32])> {
    let Ok(Some(text)) = tokio::time::timeout(HELLO_WAIT, link.incoming.recv()).await else {
        return None;
    };
    let hello: Value = serde_json::from_str(&text).unwrap_or_default();
    let key_b64 = hello["key"].as_str().unwrap_or_default().to_owned();
    let Ok(key) = key_bytes(&key_b64) else {
        deny(link, "That isn't a phone's hello.", None).await;
        return None;
    };
    let known = lock(&hub.devices).find_by_key(&key_b64).cloned();
    if let Some(device) = known {
        return Some((device, key));
    }
    let (code, name) = pairing(hub, &key, &hello);
    if code.is_empty() || !hub.take_code(&code) {
        let reason = if code.is_empty() {
            "This phone isn't paired, or was removed. Pair it again from Harlo."
        } else {
            "That pairing code was used or has expired. Show a new QR code in Harlo."
        };
        deny(link, reason, proof(hub, &key, &hello)).await;
        return None;
    }
    let added = lock(&hub.devices).add(&name, &key_b64, now_secs());
    match added {
        Ok(device) => {
            hub.bump_devices();
            Some((device, key))
        }
        Err(e) => {
            deny(link, &e, None).await;
            None
        }
    }
}

/// What this Harlo does for a phone that an older one didn't, by the names
/// the app looks for: a session's pictures, a refusal's reason passed on
/// to the agent, the plan's limits, plugins' views (panels, actions, their
/// pictures and videos), and a message's photos sent ahead of it, one at a
/// time.
const FEATURES: [&str; 5] = ["pictures", "reasons", "limits", "views", "uploads"];

/// One phone's connection, from its hello to its last frame.
pub(crate) async fn connection(mut link: Link, hub: Arc<Hub>) {
    let Some((device, key)) = greet(&mut link, &hub).await else {
        return;
    };
    lock(&hub.devices).touch(&device.id, now_secs());
    let id = random_id(12);
    let sealed = Sealed::new(hub.identity.channel(&key), id.clone());
    // (`activities`: whether a lock-screen activity can be followed now.
    // Its updates go through the relay, so without one the app starts none.)
    let ready = json!({ "type": "ready", "conn": id, "name": hub.name, "device": device.name,
                        "endpoints": hub.endpoints(), "features": FEATURES,
                        "activities": hub.push.is_some() });
    if !send_plain(&link, &ready).await {
        return;
    }
    let online = hub.online(&device.id);
    let (later_tx, later) = mpsc::unbounded_channel();
    let mut conn = Conn {
        hub: Arc::clone(&hub),
        device,
        key_b64: super::b64(&key),
        wants_sessions: false,
        wants_limits: false,
        sessions_dirty: false,
        open: None,
        uploads: Vec::new(),
        later_tx,
    };
    conn.run(link, sealed, later, &online).await;
}

/// Something that finished off the connection's loop.
enum Later {
    /// A reply that took a while.
    Reply(Value),
    /// A session's messages, loaded again, or `None` when they couldn't be;
    /// and what they were asked for at (a [`Rows::mark`]).
    Reloaded(String, u64, Option<Vec<Message>>),
    /// An event that took a while to put together.
    Event(Value),
    /// How full a session's context is, looked up again.
    Context(String, ContextFill),
}

/// The session a phone has open.
struct Open {
    key: String,
    /// How full its context is, for the phone's context bar.
    context: ContextFill,
    rows: Rows,
    /// The rows the phone has.
    sent: Vec<Value>,
    /// How many earlier rows it doesn't have.
    earlier: usize,
    dirty: bool,
    /// Its messages are being loaded again.
    reloading: bool,
    /// When to load them again, for a reason that came since, or because
    /// they couldn't be.
    reload_at: Option<Instant>,
    /// Its background work and goal.
    aside: Aside,
    /// The `jobs` and `todos` events the phone has.
    sent_jobs: Value,
    sent_todos: Value,
}

/// What a phone's connection keeps between its requests.
struct Conn {
    hub: Arc<Hub>,
    device: super::Device,
    key_b64: String,
    wants_sessions: bool,
    /// Whether the phone asked for the plan's limits, and so hears of
    /// each newer reading.
    wants_limits: bool,
    sessions_dirty: bool,
    open: Option<Open>,
    /// Photos sent ahead of their message, by the IDs given for them.
    uploads: Vec<(String, Attachment)>,
    later_tx: mpsc::UnboundedSender<Later>,
}

/// Answers a request about session `key` that isn't about following it:
/// its folder's work, or plugins' views.
async fn elsewhere(op: &str, server: &Server, key: &str, m: &Value) -> Value {
    if let Some(reply) = work::answer(op, server, key, m).await {
        return reply;
    }
    views::answer(op, server, key, m)
        .await
        .unwrap_or_else(|| error(format!("Harlo doesn't do `{op}` from a phone.")))
}

/// A reply that says what went wrong.
fn error(text: impl Into<String>) -> Value {
    json!({ "error": text.into() })
}

/// The status a session shows on a phone.
fn status(server: &Server, id: &str) -> &'static str {
    let workspace = lock(&server.workspace);
    if workspace.needs_user(id) {
        "input"
    } else if workspace.is_busy(id) {
        "busy"
    } else {
        "idle"
    }
}

/// The logo the phone shows for a session's model, by the server's
/// provider `id`: the phone app's images are named as Harlo's logos are.
/// A provider without one goes as it is, and the phone shows a plain tile.
fn maker(id: &str) -> String {
    crate::makers::logo(id).unwrap_or(id).to_owned()
}

/// A folder as the phone shows it: under the home folder of the server's
/// computer as `~/…`.
fn tilde(server: &Server, directory: &str) -> String {
    let rest = server
        .home
        .as_deref()
        .and_then(|home| directory.strip_prefix(home));
    match rest {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => directory.to_owned(),
    }
}

/// What waits on the user in a session: approvals, then questions.
fn waiting(server: &Server, id: &str) -> Vec<Value> {
    let workspace = lock(&server.workspace);
    workspace
        .permissions(id)
        .iter()
        .map(requests::permission)
        .chain(workspace.forms(id).iter().map(requests::form))
        .collect()
}

/// The projects phones see, in the sidebar's order.
fn projects(server: &Server) -> Vec<crate::sessions::Project> {
    lock(&server.workspace).sidebar(SystemTime::now())
}

/// The projects a new session can start in: the sidebar's, without the
/// group of sessions started without one (the phone offers the home
/// folder for that).
fn real_projects(server: &Server) -> Vec<crate::sessions::Project> {
    let mut projects = projects(server);
    projects.retain(|p| !p.other);
    projects
}

/// Every session as the phone's list shows it (the phone's `SessionSummary`).
fn summaries(hub: &Hub, server: &Server) -> Vec<Value> {
    let projects = projects(server);
    let mut out = Vec::new();
    for project in &projects {
        let lists =
            std::iter::once(&project.sessions).chain(project.worktrees.iter().map(|w| &w.sessions));
        for summary in lists.flatten() {
            let (modified, directory, model) = {
                let workspace = lock(&server.workspace);
                let session = workspace.session(&summary.id);
                (
                    session.map_or(0.0, |s| s.updated / 1000.0),
                    session.map(|s| s.directory.clone()).unwrap_or_default(),
                    session.and_then(|s| s.model.clone()),
                )
            };
            #[expect(
                clippy::cast_possible_truncation,
                reason = "seconds since the epoch fit in i64"
            )]
            let modified = modified as i64;
            out.push(json!({
                "key": summary.id,
                "title": if summary.title.is_empty() { "New session" } else { summary.title.as_str() },
                "project": project.name,
                "harness": HARNESS,
                "status": status(server, &summary.id),
                "modified": modified,
                "where": tilde(server, &directory),
                "requests": waiting(server, &summary.id),
                "pinned": hub.pinned(&summary.id),
                "modelName": model.as_ref().map(|m| m.id.clone()).unwrap_or_default(),
                "maker": model.map(|m| maker(&m.provider_id)).unwrap_or_default(),
            }));
        }
    }
    out
}

/// A session's title, model and cost (the phone's `SessionInfo`).
/// How full a session's context is: the latest step's tokens, and the
/// model's window (0 when unknown).
#[derive(Debug, Clone, Copy, Default)]
struct ContextFill {
    tokens: u64,
    window: u64,
}

/// Returns how full session `key`'s context is now.
async fn context_fill(server: &Server, key: &str) -> ContextFill {
    let tokens = server
        .client
        .context(key)
        .await
        .ok()
        .and_then(|c| c.last_step)
        .map_or(0, harlo_client::Tokens::total);
    let (directory, model) = {
        let workspace = lock(&server.workspace);
        let Some(session) = workspace.session(key) else {
            return ContextFill::default();
        };
        (session.directory.clone(), session.model.clone())
    };
    let window = match model {
        Some(m) => crate::server::catalog(&server.client, &directory)
            .await
            .ok()
            .and_then(|c| {
                c.model(&m.provider_id, &m.id)
                    .and_then(|known| known.context)
            })
            .unwrap_or(0),
        None => 0,
    };
    ContextFill { tokens, window }
}

fn meta(server: &Server, key: &str, context: ContextFill) -> Value {
    let workspace = lock(&server.workspace);
    let Some(session) = workspace.session(key) else {
        return json!({ "ev": "meta", "key": key });
    };
    let model = session.model.clone();
    json!({
        "contextTokens": context.tokens, "contextWindow": context.window,
        "ev": "meta", "key": key,
        "title": session.title.clone().unwrap_or_default(),
        "model": model.as_ref().map(|m| m.id.clone()).unwrap_or_default(),
        "modelId": model.as_ref().map(|m| format!("{}/{}", m.provider_id, m.id)).unwrap_or_default(),
        "maker": model.as_ref().map(|m| maker(&m.provider_id)).unwrap_or_default(),
        "thinking": model.and_then(|m| m.variant).unwrap_or_default(),
        "cost": session.cost,
    })
}

/// The messages waiting for a session's agent: steering, then follow-ups.
fn queue(server: &Server, key: &str) -> Value {
    let workspace = lock(&server.workspace);
    let texts = |delivery: Delivery| -> Vec<String> {
        workspace
            .inbox(key)
            .iter()
            .filter(|i| i.kind == "user" && i.delivery == delivery)
            .filter_map(|i| i.text.clone())
            .collect()
    };
    json!({ "ev": "queue", "key": key, "steering": texts(Delivery::Steer), "followUp": texts(Delivery::Queue) })
}

/// A photo a phone sent (`{ data, mimeType }`, base64) as an attachment.
fn photo(sent: &Value) -> Option<Attachment> {
    let mime = sent["mimeType"].as_str().filter(|mime| {
        matches!(
            *mime,
            "image/jpeg" | "image/png" | "image/gif" | "image/webp"
        )
    })?;
    let bytes = super::unb64(sent["data"].as_str()?).ok()?;
    Some(Attachment::inline(mime, &bytes, "Photo"))
}

/// `provider/model` as a model, without a reasoning level.
fn model_ref(text: &str) -> Option<ModelRef> {
    let (provider, id) = text.split_once('/')?;
    Some(ModelRef {
        provider_id: provider.to_owned(),
        id: id.to_owned(),
        variant: None,
    })
}

impl Conn {
    /// Serves the phone until it hangs up or is removed.
    async fn run(
        &mut self,
        mut link: Link,
        mut sealed: Sealed,
        mut later: mpsc::UnboundedReceiver<Later>,
        online: &Online,
    ) {
        let mut events = self.hub.events.subscribe();
        let mut sessions = self.hub.sessions.subscribe();
        let mut servers = self.hub.server.subscribe();
        let mut devices = self.hub.devices_changed.subscribe();
        let mut limits = self.hub.limits.subscribe();
        let mut questions = self.hub.questions.subscribe();
        let mut tick = tokio::time::interval(FLUSH_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let out: Vec<Value> = tokio::select! {
                frame = link.incoming.recv() => {
                    let Some(text) = frame else { break };
                    online.heard();
                    let Ok(message) = sealed.open(&text) else { break };
                    self.request(&message).await
                }
                Some(done) = later.recv() => self.finished(done),
                event = events.recv() => match event {
                    Ok(event) => self.event(&event),
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        self.reload();
                        Vec::new()
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                Ok(()) = sessions.changed() => {
                    self.sessions_dirty = true;
                    Vec::new()
                }
                Ok(()) = servers.changed() => {
                    servers.borrow_and_update();
                    self.reload();
                    Vec::new()
                }
                Ok(()) = devices.changed() => {
                    devices.borrow_and_update();
                    if lock(&self.hub.devices).find_by_key(&self.key_b64).is_none() {
                        let _ = link.outgoing.send(sealed.seal(&json!({ "ev": "revoked" }))).await;
                        break;
                    }
                    Vec::new()
                }
                Ok(()) = limits.changed() => {
                    let mut reading = limits.borrow_and_update().clone();
                    if self.wants_limits {
                        reading["ev"] = json!("limits");
                        vec![reading]
                    } else {
                        Vec::new()
                    }
                }
                Ok(()) = questions.changed() => {
                    questions.borrow_and_update();
                    // Their rows go out with the next flush.
                    if let Some(open) = &mut self.open {
                        open.dirty = true;
                    }
                    Vec::new()
                }
                _ = tick.tick() => {
                    if online.quiet_for() > QUIET {
                        break;
                    }
                    self.flush()
                }
            };
            if !send_all(&link, &mut sealed, &out).await {
                break;
            }
        }
        lock(&self.hub.devices).touch(&self.device.id, now_secs());
    }

    /// Changed rows and sessions, as events.
    fn flush(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        let due = |open: &Open| open.reload_at.is_some_and(|at| at <= Instant::now());
        if self.open.as_ref().is_some_and(due) {
            self.reload();
        }
        if self.sessions_dirty && self.wants_sessions {
            self.sessions_dirty = false;
            if let Some(server) = self.hub.current() {
                out.push(json!({ "ev": "sessions", "sessions": summaries(&self.hub, &server) }));
            }
        }
        if let Some(open) = &mut self.open
            && open.dirty
        {
            open.dirty = false;
            let (now, earlier) = open.rows.for_phone();
            let moved = earlier != open.earlier;
            if moved || open.sent.is_empty() {
                out.push(
                    json!({ "ev": "reset", "key": open.key, "rows": now, "earlier": earlier }),
                );
            } else {
                let changes = rows::changes(&open.sent, &now);
                if !changes.is_empty() {
                    out.push(json!({ "ev": "rows", "key": open.key, "changes": changes }));
                }
            }
            open.sent = now;
            open.earlier = earlier;
            // What stands beside the conversation follows from its rows.
            let waits = self
                .hub
                .current()
                .is_some_and(|s| lock(&s.workspace).needs_user(&open.key));
            let mut jobs = open.aside.event(&open.key, open.rows.entries(), waits);
            add_questions(&self.hub, &open.key, &mut jobs);
            if jobs != open.sent_jobs {
                out.push(jobs.clone());
                open.sent_jobs = jobs;
            }
            let todos = aside::todos_event(&open.key, open.rows.entries());
            if todos != open.sent_todos {
                out.push(todos.clone());
                open.sent_todos = todos;
            }
        }
        out
    }

    /// Looks up how full the open session's context is again, off the loop.
    fn refill(&self) {
        let (Some(open), Some(server)) = (&self.open, self.hub.current()) else {
            return;
        };
        let (key, later) = (open.key.clone(), self.later_tx.clone());
        tokio::spawn(async move {
            let fill = context_fill(&server, &key).await;
            let _ = later.send(Later::Context(key, fill));
        });
    }

    /// Loads the open session's messages again, off the loop.
    fn reload(&mut self) {
        let (Some(open), Some(server)) = (&mut self.open, self.hub.current()) else {
            return;
        };
        if open.reloading {
            // What's on its way may have been read before this.
            open.reload_at = Some(Instant::now());
            return;
        }
        open.reloading = true;
        open.reload_at = None;
        let (key, later) = (open.key.clone(), self.later_tx.clone());
        let asked = open.rows.mark();
        tokio::spawn(async move {
            let messages = server.client.messages(&key).await.ok();
            let _ = later.send(Later::Reloaded(key, asked, messages));
        });
    }

    fn finished(&mut self, done: Later) -> Vec<Value> {
        match done {
            Later::Reply(reply) => vec![reply],
            Later::Reloaded(key, asked, messages) => {
                if let Some(open) = &mut self.open
                    && open.key == key
                {
                    open.reloading = false;
                    if let Some(messages) = messages {
                        let busy = (self.hub.current())
                            .is_some_and(|server| lock(&server.workspace).is_busy(&key));
                        open.rows.reload(&messages, asked, busy);
                        open.dirty = true;
                    } else {
                        open.reload_at.get_or_insert(Instant::now() + RELOAD_AGAIN);
                    }
                }
                Vec::new()
            }
            Later::Context(key, fill) => {
                let (Some(open), Some(server)) = (&mut self.open, self.hub.current()) else {
                    return Vec::new();
                };
                if open.key != key
                    || (open.context.window, open.context.tokens) == (fill.window, fill.tokens)
                {
                    return Vec::new();
                }
                open.context = fill;
                vec![meta(&server, &key, fill)]
            }
            // (Only for the session still open.)
            Later::Event(event) => match &self.open {
                Some(open) if event["key"] == open.key.as_str() => vec![event],
                _ => Vec::new(),
            },
        }
    }

    /// The events for the phone that a server event makes.
    fn event(&mut self, event: &Event) -> Vec<Value> {
        let Some(open) = &mut self.open else {
            return Vec::new();
        };
        // A model's entry can change while a session is open, such as when
        // a model's context window becomes known at the end of a turn.
        if matches!(event.kind, EventKind::CatalogChanged) {
            self.refill();
            return Vec::new();
        }
        if event.kind.session_id() != Some(open.key.as_str()) {
            return Vec::new();
        }
        let key = open.key.clone();
        let reload = open.rows.apply(&event.kind, event.time);
        if let EventKind::StepEnded { tokens, .. } = &event.kind {
            open.context.tokens = tokens.total();
        }
        let context = open.context;
        open.dirty = true;
        let mut out = Vec::new();
        let server = self.hub.current();
        match &event.kind {
            EventKind::Busy { .. } | EventKind::Done { .. } => {
                let status = match (&event.kind, &server) {
                    (EventKind::Busy { .. }, _) => "busy",
                    (_, Some(s)) if lock(&s.workspace).needs_user(&key) => "input",
                    _ => "idle",
                };
                out.push(json!({ "ev": "status", "key": key, "status": status }));
            }
            EventKind::PermissionAsked(p) => {
                out.push(
                    json!({ "ev": "request", "key": key, "request": requests::permission(p) }),
                );
            }
            EventKind::FormCreated(f) => {
                out.push(json!({ "ev": "request", "key": key, "request": requests::form(f) }));
            }
            EventKind::PermissionReplied { request_id, .. } => {
                out.push(json!({ "ev": "cleared", "key": key, "id": request_id }));
            }
            EventKind::FormSettled { form_id, .. } => {
                out.push(json!({ "ev": "cleared", "key": key, "id": form_id }));
            }
            EventKind::SessionRenamed { .. }
            | EventKind::ModelSelected { .. }
            | EventKind::UsageUpdated { .. }
            | EventKind::StepEnded { .. } => {
                if let Some(s) = &server {
                    out.push(meta(s, &key, context));
                }
            }
            EventKind::InboxAdded { .. }
            | EventKind::InboxRemoved { .. }
            | EventKind::InboxDeliveryChanged { .. } => {
                if let Some(s) = &server {
                    out.push(queue(s, &key));
                }
            }
            EventKind::JobUpdated(job) => open.aside.job_changed(job),
            EventKind::GoalChanged { goal, .. } => open.aside.goal_changed(goal.as_ref()),
            _ => {}
        }
        if reload {
            self.reload();
        }
        out
    }

    /// The reply to a phone's request, with its ID, and the events that follow it.
    async fn request(&mut self, message: &Value) -> Vec<Value> {
        let id = message["id"].clone();
        let op = message["op"].as_str().unwrap_or_default();
        let (mut reply, after) = match self.hub.current() {
            // The theme is the desktop's, so it's there without the server.
            _ if op == "theme" => (self.hub.theme(), Vec::new()),
            // The limits are this computer's, whatever the server does.
            _ if op == "limits" => {
                self.wants_limits = true;
                super::limits::refresh(&self.hub, super::limits::FRESH_FOR);
                (self.hub.limits.current(), Vec::new())
            }
            None if op == "ping" => (json!({ "pong": true }), Vec::new()),
            None => (
                error("Harlo isn't connected to its server right now."),
                Vec::new(),
            ),
            Some(server) => self.answer(op, message, &server).await,
        };
        if reply.is_null() {
            return after;
        }
        reply["id"] = id;
        std::iter::once(reply).chain(after).collect()
    }

    /// Does the one thing the row `row` beside session `key`'s
    /// conversation offers: Stop, Pause, Resume, or a side question's
    /// Dismiss.
    async fn job_action(&self, client: &Client, key: &str, row: &str) -> Value {
        let acted = match self.hub.questions.dismiss(key, row) {
            // (Already gone is as good as dismissed.)
            Some(_) => Ok(()),
            None => aside::act(client, key, row).await,
        };
        match acted {
            Ok(()) => json!({ "ok": true }),
            Err(why) => error(why),
        }
    }

    /// Answers one request; `Null` when the reply comes later.
    async fn answer(&mut self, op: &str, m: &Value, server: &Arc<Server>) -> (Value, Vec<Value>) {
        let key = m["key"].as_str().unwrap_or_default();
        let client = &server.client;
        let done = |r: Result<(), harlo_client::Error>| match r {
            Ok(()) => json!({ "ok": true }),
            Err(e) => error(e.to_string()),
        };
        let reply = match op {
            "ping" => json!({ "pong": true }),
            "sessions" => {
                self.wants_sessions = true;
                self.sessions_dirty = false;
                json!({ "sessions": summaries(&self.hub, server) })
            }
            "open" => return self.open(key, server).await,
            "upload" => self.take_upload(m),
            "send" | "new" => match self.photos(&m["images"]) {
                Ok(files) if op == "send" => {
                    self.spawn_send(m.clone(), files, Arc::clone(server));
                    Value::Null
                }
                Ok(files) => {
                    self.spawn_new(m.clone(), files, Arc::clone(server));
                    Value::Null
                }
                Err(why) => error(why),
            },
            "abort" => done(client.interrupt(key).await),
            "answer" => self.reply(key, m, client).await,
            "projects" => choices(server).await,
            "rename" => done(
                client
                    .set_title(key, m["name"].as_str().unwrap_or_default())
                    .await,
            ),
            "archive" => done(
                client
                    .set_archived(key, m["archived"].as_bool().unwrap_or(true))
                    .await,
            ),
            "models" => models(server, key).await,
            "setModel" => {
                let model = ModelRef {
                    provider_id: m["provider"].as_str().unwrap_or_default().to_owned(),
                    id: m["model"].as_str().unwrap_or_default().to_owned(),
                    variant: None,
                };
                done(client.set_model(key, &model).await)
            }
            "thinking" => thinking(server, key).await,
            "setThinking" => {
                let current = lock(&server.workspace)
                    .session(key)
                    .and_then(|s| s.model.clone());
                match current {
                    Some(mut model) => {
                        let level = m["level"].as_str().unwrap_or_default();
                        model.variant = (!level.is_empty()).then(|| level.to_owned());
                        done(client.set_model(key, &model).await)
                    }
                    None => error("The session has no model yet."),
                }
            }
            "activity" => {
                let token = m["token"].as_str().unwrap_or_default();
                let sandbox = m["sandbox"].as_bool() == Some(true);
                match super::activity::register(&self.hub, &self.device, key, token, sandbox) {
                    Ok(()) => json!({ "ok": true }),
                    Err(why) => error(why),
                }
            }
            "pin" => match self.hub.pin(key, m["pinned"].as_bool().unwrap_or(true)) {
                Ok(()) => {
                    self.sessions_dirty = true;
                    json!({ "ok": true })
                }
                Err(e) => error(format!("Couldn't keep the pin: {e}")),
            },
            "background" => done(
                client
                    .move_to_background(key, m["call"].as_str().unwrap_or_default())
                    .await,
            ),
            "jobAction" => {
                self.job_action(client, key, m["row"].as_str().unwrap_or_default())
                    .await
            }
            "picture" => self.picture(key, m).await,
            "push" => {
                if lock(&self.hub.devices).set_push(&self.device.id, m) {
                    self.hub.bump_devices();
                    json!({ "ok": true })
                } else {
                    error("That isn't a push token.")
                }
            }
            other => elsewhere(other, server, key, m).await,
        };
        (reply, Vec::new())
    }

    /// Opens a session: the reply, then its rows, status, details and what
    /// waits on the user.
    async fn open(&mut self, key: &str, server: &Arc<Server>) -> (Value, Vec<Value>) {
        let messages = match server.client.messages(key).await {
            Ok(messages) => messages,
            Err(e) => {
                return (
                    error(format!("Couldn't open that session: {e}")),
                    Vec::new(),
                );
            }
        };
        let rows = Rows::from_messages(&messages);
        let (now, earlier) = rows.for_phone();
        let context = context_fill(server, key).await;
        let directory = folder_of(server, key);
        let beside = Aside::load(&server.client, key, directory.as_deref()).await;
        let waits = lock(&server.workspace).needs_user(key);
        let mut jobs = beside.event(key, rows.entries(), waits);
        add_questions(&self.hub, key, &mut jobs);
        let todos = aside::todos_event(key, rows.entries());
        let mut after = vec![
            json!({ "ev": "reset", "key": key, "rows": now, "earlier": earlier }),
            json!({ "ev": "status", "key": key, "status": status(server, key) }),
            meta(server, key, context),
            queue(server, key),
            jobs.clone(),
            todos.clone(),
        ];
        after.extend(
            waiting(server, key)
                .into_iter()
                .map(|r| json!({ "ev": "request", "key": key, "request": r })),
        );
        self.open = Some(Open {
            key: key.to_owned(),
            context,
            rows,
            sent: now,
            earlier,
            dirty: false,
            reloading: false,
            reload_at: None,
            aside: beside,
            sent_jobs: jobs,
            sent_todos: todos,
        });
        // What can be typed after "/" in its folder, once the server says.
        if let Some(directory) = directory {
            let (server, key, later) = (Arc::clone(server), key.to_owned(), self.later_tx.clone());
            tokio::spawn(async move {
                if let Ok(catalog) = crate::server::catalog(&server.client, &directory).await {
                    let _ = later.send(Later::Event(commands(&key, &catalog)));
                }
            });
        }
        (json!({ "key": key, "harness": HARNESS }), after)
    }

    /// One of the open session's pictures, drawn to fit a phone, off the
    /// loop: decoding a large one takes a moment.
    async fn picture(&self, key: &str, m: &Value) -> Value {
        let name = m["path"].as_str().unwrap_or_default();
        let found = self
            .open
            .as_ref()
            .filter(|open| open.key == key)
            .and_then(|open| open.rows.picture(name))
            .cloned();
        let Some(picture) = found else {
            return error("That picture isn't in the session any more.");
        };
        let thumb = m["size"] == "thumb";
        tokio::task::spawn_blocking(move || pictures::fitted(&picture.data, thumb))
            .await
            .unwrap_or_else(|_| Err("Harlo couldn't read that picture.".to_owned()))
            .unwrap_or_else(error)
    }

    /// Keeps a photo sent ahead of its message, and answers with its ID.
    ///
    /// All of a message's photos in one frame can be more than a relay
    /// passes on at once.
    fn take_upload(&mut self, m: &Value) -> Value {
        let Some(photo) = photo(m) else {
            return error("That isn't a photo Harlo can read.");
        };
        // One whose message never came makes room.
        let held = |uploads: &[(String, Attachment)]| -> usize {
            uploads.iter().map(|(_, photo)| photo.uri.len()).sum()
        };
        while self.uploads.len() >= MOST_UPLOADS
            || (!self.uploads.is_empty() && held(&self.uploads) + photo.uri.len() > MOST_UPLOADED)
        {
            self.uploads.remove(0);
        }
        let id = random_id(12);
        self.uploads.push((id.clone(), photo));
        json!({ "upload": id })
    }

    /// A message's photos: each in it, or sent ahead of it and named by the
    /// ID that [`Conn::take_upload`] gave.
    ///
    /// # Errors
    ///
    /// When one sent ahead isn't here any more.
    fn photos(&mut self, list: &Value) -> Result<Vec<Attachment>, String> {
        let mut photos = Vec::new();
        for named in list.as_array().into_iter().flatten() {
            if let Some(id) = named["upload"].as_str() {
                let at = (self.uploads.iter().position(|(kept, _)| kept == id))
                    .ok_or("A photo got lost on the way. Send the message again.")?;
                photos.push(self.uploads.remove(at).1);
            } else {
                photos.extend(photo(named));
            }
        }
        for (i, photo) in photos.iter_mut().enumerate() {
            photo.name = Some(format!("Photo {}", i + 1));
        }
        Ok(photos)
    }

    /// Answers an approval or a question.
    async fn reply(&self, key: &str, m: &Value, client: &harlo_client::Client) -> Value {
        let request = m["requestId"].as_str().unwrap_or_default();
        let answer = &m["answer"];
        let result = if request.starts_with("per") {
            let reply = requests::permission_reply(answer);
            // A reason goes with a refusal only.
            let reason = (reply == harlo_client::PermissionReply::Reject)
                .then(|| requests::refusal_reason(answer))
                .flatten();
            client.reply_permission(key, request, reply, reason).await
        } else {
            let forms = match client.forms(key).await {
                Ok(forms) => forms,
                Err(e) => return error(e.to_string()),
            };
            let Some(form) = forms.iter().find(|f| f.id == request) else {
                // Answered elsewhere already: nothing is left to do.
                return json!({ "ok": true });
            };
            match requests::form_answers(form, answer) {
                Some(answers) => client.reply_form(key, request, &answers).await,
                None => client.cancel_form(key, request).await,
            }
        };
        match result {
            Ok(()) => json!({ "ok": true }),
            Err(e) if e.is_settled() => json!({ "ok": true }),
            Err(e) => error(e.to_string()),
        }
    }

    /// Sends a phone's message, off the loop.
    fn spawn_send(&self, m: Value, files: Vec<Attachment>, server: Arc<Server>) {
        let later = self.later_tx.clone();
        let hub = Arc::clone(&self.hub);
        tokio::spawn(async move {
            let key = m["key"].as_str().unwrap_or_default();
            let mut reply = match send(&hub, &server, key, &m, files).await {
                Ok(()) => json!({ "ok": true }),
                Err(e) => error(e),
            };
            reply["id"] = m["id"].clone();
            let _ = later.send(Later::Reply(reply));
        });
    }

    /// Starts a session with the phone's first message, off the loop.
    fn spawn_new(&self, m: Value, files: Vec<Attachment>, server: Arc<Server>) {
        let later = self.later_tx.clone();
        let hub = Arc::clone(&self.hub);
        tokio::spawn(async move {
            let mut reply = match start(&hub, &server, &m, files).await {
                Ok(key) => json!({ "key": key, "harness": HARNESS }),
                Err(e) => error(e),
            };
            reply["id"] = m["id"].clone();
            let _ = later.send(Later::Reply(reply));
        });
    }
}

/// Adds session `key`'s side questions to its `jobs` event.
fn add_questions(hub: &Hub, key: &str, jobs: &mut Value) {
    if let Some(items) = jobs["items"].as_array_mut() {
        items.extend(hub.questions.rows(key));
    }
}

/// Sends `m`'s text with the photos `files` to session `key`, as its `mode`
/// says.
///
/// A side question (`/btw`) is asked without touching the run, and a
/// command of the user's own (`!ls`) is started: neither waits for it.
async fn send(
    hub: &Arc<Hub>,
    server: &Server,
    key: &str,
    m: &Value,
    files: Vec<Attachment>,
) -> Result<(), String> {
    let text = m["text"].as_str().unwrap_or_default();
    if text.trim().is_empty() && files.is_empty() {
        return Err("The message is empty.".to_owned());
    }
    let mode = m["mode"].as_str().unwrap_or_default();
    let delivery = if mode == "followUp" {
        Delivery::Queue
    } else {
        Delivery::Steer
    };
    let client = &server.client;
    let outgoing = match typed(server, key, text, delivery).await {
        Outgoing::Aside(question) => {
            return super::questions::ask(hub, client, key, &question);
        }
        // (With photos, it's a message for the agent.)
        Outgoing::Shell(command) if files.is_empty() => {
            let (client, key) = (client.clone(), key.to_owned());
            // The server answers once the command ends, which can be
            // long; its row comes with the server's events.
            tokio::spawn(async move {
                let _ = client.run_shell(&key, &command).await;
            });
            return Ok(());
        }
        outgoing => outgoing,
    };
    if mode == "stopAndSend" {
        client.interrupt(key).await.map_err(|e| e.to_string())?;
    }
    let sent = match outgoing {
        Outgoing::Command { name, arguments } => {
            client.run_command(key, &name, &arguments, delivery).await
        }
        Outgoing::Compact => client.compact(key).await,
        Outgoing::Prompt(mut prompt) => {
            prompt.files.extend(files);
            client.prompt(key, &prompt).await
        }
        // (A side question was asked above; what is left is a command
        // sent with photos, which goes to the agent as it was typed.)
        Outgoing::Aside(_) | Outgoing::Shell(_) => {
            let mut prompt = Prompt::new(text, delivery);
            prompt.files = files;
            client.prompt(key, &prompt).await
        }
    };
    sent.map_err(|e| e.to_string())
}

/// What a phone's message is: a prompt, or, when it starts with the name
/// of one of the folder's commands or skills, that, as the window reads
/// what's typed in it.
async fn typed(server: &Server, key: &str, text: &str, delivery: Delivery) -> Outgoing {
    let plain = || Outgoing::Prompt(Prompt::new(text, delivery));
    let first = text.trim_start();
    if first.starts_with(composer::SHELL) {
        // (A command needs nothing of the folder's catalog.)
        return composer::outgoing(text, &Draft::default(), &Catalog::default(), "", delivery);
    }
    if !first.starts_with('/') {
        return plain();
    }
    let Some(directory) = folder_of(server, key) else {
        return plain();
    };
    match crate::server::catalog(&server.client, &directory).await {
        Ok(catalog) => composer::outgoing(text, &Draft::default(), &catalog, &directory, delivery),
        Err(_) => plain(),
    }
}

/// The `commands` event for session `key`: what can be typed after "/" in
/// its folder, as the window's menu lists it.
fn commands(key: &str, catalog: &crate::server::Catalog) -> Value {
    let mut list: Vec<Value> = catalog
        .commands
        .iter()
        .map(
            |c| json!({ "name": c.name, "description": c.description.clone().unwrap_or_default() }),
        )
        .collect();
    if !catalog.commands.iter().any(|c| c.name == composer::COMPACT) {
        list.push(json!({ "name": composer::COMPACT,
                          "description": "Summarize the conversation to free up context" }));
    }
    list.push(json!({ "name": composer::ASIDE,
                      "description": "Ask a side question, without adding it to the conversation" }));
    list.extend(catalog.skills.iter().map(|s| {
        json!({ "name": s.name,
                "description": s.description.clone().unwrap_or_else(|| "Skill".to_owned()) })
    }));
    json!({ "ev": "commands", "key": key, "commands": list })
}

/// Starts a session in the chosen project with its first message.
async fn start(
    hub: &Arc<Hub>,
    server: &Server,
    m: &Value,
    files: Vec<Attachment>,
) -> Result<String, String> {
    let asks = m["text"]
        .as_str()
        .and_then(|text| text.trim_start().strip_prefix('/'))
        .and_then(|rest| rest.split_whitespace().next())
        == Some(composer::ASIDE);
    if asks {
        return Err(
            "Open a session first: a side question asks about its conversation.".to_owned(),
        );
    }
    let index = m["project"].as_i64().unwrap_or(-1);
    let directory = match usize::try_from(index) {
        Ok(i) => real_projects(server)
            .get(i)
            .map(|p| p.directory.clone())
            .ok_or_else(|| "That project is gone.".to_owned())?,
        Err(_) => server
            .home
            .clone()
            .ok_or_else(|| "Choose a project for the session.".to_owned())?,
    };
    let client = &server.client;
    let session = client
        .create_session(&directory)
        .await
        .map_err(|e| e.to_string())?;
    let agent = m["agent"].as_str().unwrap_or_default();
    if !agent.is_empty() {
        client
            .set_agent(&session.id, agent)
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Some(model) = model_ref(m["model"].as_str().unwrap_or_default()) {
        client
            .set_model(&session.id, &model)
            .await
            .map_err(|e| e.to_string())?;
    }
    // The approval mode picked on the phone, before its first message runs.
    let approval = m["approval"].as_str().unwrap_or_default();
    if !approval.is_empty() {
        super::work::put_in_mode(server, &session.id, approval).await?;
    }
    send(hub, server, &session.id, m, files).await?;
    Ok(session.id)
}

/// The folder a session works in.
fn folder_of(server: &Server, key: &str) -> Option<String> {
    lock(&server.workspace)
        .session(key)
        .map(|s| s.directory.clone())
}

/// What a new session can be: the projects, agents and models.
async fn choices(server: &Server) -> Value {
    let projects = real_projects(server);
    let first = projects
        .first()
        .map(|p| p.directory.clone())
        .or_else(|| server.home.clone());
    let catalog = match &first {
        Some(directory) => crate::server::catalog(&server.client, directory)
            .await
            .unwrap_or_default(),
        None => crate::server::Catalog::default(),
    };
    let agents: Vec<Value> = catalog
        .primary_agents()
        .map(|a| json!({ "id": a.id, "label": a.name }))
        .collect();
    let models: Vec<Value> = catalog
        .models
        .iter()
        .map(|m| {
            json!({ "id": format!("{}/{}", m.provider_id, m.id), "name": m.name,
                    "maker": maker(&m.provider_id) })
        })
        .collect();
    let agent_models: serde_json::Map<String, Value> = catalog
        .primary_agents()
        .map(|a| (a.id.clone(), Value::from(models.clone())))
        .collect();
    // A new session starts with no rules of its own: the agent's ("write").
    let approvals: serde_json::Map<String, Value> = catalog
        .primary_agents()
        .map(|a| (a.id.clone(), Value::from("write")))
        .collect();
    let list: Vec<Value> = projects
        .iter()
        .enumerate()
        .map(|(i, p)| {
            json!({ "id": i, "name": p.name, "where": tilde(server, &p.directory), "approvals": approvals })
        })
        .collect();
    json!({
        "projects": list,
        "agents": agents,
        "defaultAgent": catalog.primary_agents().next().map(|a| a.id.clone()).unwrap_or_default(),
        "models": [],
        "agentModels": agent_models,
        "approvals": approvals,
    })
}

/// The models a session can switch to.
async fn models(server: &Server, key: &str) -> Value {
    let Some(directory) = folder_of(server, key) else {
        return error("That session is gone.");
    };
    match crate::server::catalog(&server.client, &directory).await {
        Ok(catalog) => {
            let models: Vec<Value> = catalog
                .models
                .iter()
                .map(|m| json!({ "provider": m.provider_id, "id": m.id, "name": m.name,
                                 "reasoning": !m.variants.is_empty(), "providerName": m.provider_id }))
                .collect();
            json!({ "models": models })
        }
        Err(e) => error(e.to_string()),
    }
}

/// The reasoning levels the session's model offers.
async fn thinking(server: &Server, key: &str) -> Value {
    let (Some(directory), Some(model)) = (
        folder_of(server, key),
        lock(&server.workspace)
            .session(key)
            .and_then(|s| s.model.clone()),
    ) else {
        return json!({ "levels": [] });
    };
    match crate::server::catalog(&server.client, &directory).await {
        Ok(catalog) => json!({
            "levels": catalog.model(&model.provider_id, &model.id).map(|m| m.variants.clone()).unwrap_or_default(),
        }),
        Err(e) => error(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::push::APP_OPEN;
    use super::super::{Identity, Phone, Settings};
    use super::*;
    use crate::server::Location;

    /// A phone that drops off the network says nothing about it: it's told
    /// of approvals by notification again soon, and let go after a while.
    #[tokio::test(start_paused = true)]
    async fn a_phone_that_went_quiet_isnt_taken_for_an_open_app() {
        let folder = tempfile::tempdir().expect("scratch folder");
        let phone = Phone::start(Settings {
            folder: folder.path().to_owned(),
            name: "Test computer".to_owned(),
            // Nothing answers there: the phone only pings.
            location: Location::Server {
                url: "http://127.0.0.1:9".to_owned(),
                password: None,
            },
            hidden: Vec::new(),
            listen: "127.0.0.1:0".parse().expect("an address"),
            paused: false,
            push: None,
            theme: Value::Null,
            claude: None,
        })
        .await
        .expect("phone access starts");
        let key = Identity::generate();
        let harlo = key_bytes(&phone.public_key()).expect("Harlo's key");
        let (to_harlo, incoming) = mpsc::channel(8);
        let (outgoing, mut from_harlo) = mpsc::channel(8);
        let hub = Arc::clone(&phone.hub);
        let served = tokio::spawn(connection(Link { incoming, outgoing }, Arc::clone(&hub)));

        // The code goes sealed: nobody on the way can pair with it.
        let code = json!({ "code": phone.offer().code, "name": "Phone" }).to_string();
        let sealed = key.channel(&harlo).seal(code.as_bytes());
        let hello = json!({ "type": "hello", "key": key.public_b64(), "sealed": sealed });
        to_harlo.send(hello.to_string()).await.expect("hello");
        let ready: Value =
            serde_json::from_str(&from_harlo.recv().await.expect("an answer")).expect("JSON");
        assert_eq!(
            (&ready["type"], &ready["device"]),
            (&json!("ready"), &json!("Phone"))
        );
        let id = ready["conn"].as_str().expect("an ID").to_owned();
        let mut channel = Sealed::new(key.channel(&harlo), id);
        assert_eq!(hub.heard_within(APP_OPEN).len(), 1);

        // Two pings missed: notifications go to it again.
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(hub.heard_within(APP_OPEN), [""; 0]);
        assert_eq!(phone.connected().len(), 1);

        // It was only slow.
        let ping = channel.seal(&json!({ "op": "ping", "id": 1 }));
        to_harlo.send(ping).await.expect("a ping");
        let answer = channel.open(&from_harlo.recv().await.expect("an answer"));
        assert_eq!(answer.expect("opens")["pong"], true);
        assert_eq!(hub.heard_within(APP_OPEN).len(), 1);

        // Never heard from again.
        served.await.expect("let go");
        assert_eq!(phone.connected().len(), 0);
        assert!(!to_harlo.is_closed() || from_harlo.recv().await.is_none());
    }
}
