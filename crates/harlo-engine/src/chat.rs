//! Talking to a model's server: OpenAI-compatible chat completions, what
//! most model servers speak (`llama.cpp`, Ollama, vLLM, LM Studio,
//! `OpenRouter`, …), and through [`crate::messages`] and
//! [`crate::responses`] the two other APIs providers use.
//!
//! [`prepare`] makes a request for a provider's API and [`stream`] sends it
//! and reports the reply's pieces as they come: text, reasoning and tool
//! calls, each started, grown and ended. The reply's blocks come back in
//! order with the usage and why it ended.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{Map, Value, json};
use sse_stream::SseByteStream;
use tokio_util::sync::CancellationToken;

use crate::catalog::Wire;
use crate::message::{Cache, Message, Part, Tokens, ToolState};
use crate::{Error, ModelRef, ProviderSpec};

/// The longest the server may stay silent during a reply.
const IDLE: Duration = Duration::from_mins(5);

/// How long a finished reply's stream is read on for its closing bytes.
/// They come with the last event or right behind it; a server that sends
/// none in this time loses its connection, and nothing else.
const CLOSING: Duration = Duration::from_secs(2);

/// The HTTP client every model request goes through.
///
/// One for the process, so a step uses the connection the step before it
/// opened: a client of its own for each request opened a connection, with
/// its TLS handshake, for every step of every turn. Shared for speed only;
/// nothing reads state from it.
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(reqwest::Client::new);

/// The same for a model's server on this computer, which a proxy set for
/// the internet couldn't reach.
static LOCAL_HTTP: LazyLock<reqwest::Client> =
    LazyLock::new(|| (reqwest::Client::builder().no_proxy().build()).unwrap_or_default());

/// The client for requests to `base`.
fn client_for(base: &str) -> &'static reqwest::Client {
    let local = reqwest::Url::parse(base).is_ok_and(|url| {
        let host = url.host_str().unwrap_or_default();
        // (An IPv6 address comes in brackets.)
        let host = host.trim_start_matches('[').trim_end_matches(']');
        host == "localhost"
            || (host.parse::<std::net::IpAddr>()).is_ok_and(|address| address.is_loopback())
    });
    if local { &LOCAL_HTTP } else { &HTTP }
}

/// Where a request goes.
#[derive(Debug, Clone)]
pub struct Endpoint {
    /// The API's base URL, up to `/chat/completions` (or `/messages`,
    /// `/responses`).
    pub base_url: String,
    /// The key.
    pub api_key: Option<String>,
    /// Headers the model or its variant adds.
    pub headers: Vec<(String, String)>,
    /// The API the server speaks.
    pub wire: Wire,
    /// The provider and model asked, whose reasoning signatures the reply
    /// carries.
    pub signer: (String, String),
}

/// The request for `model` of `provider` after `history`, with `system` as
/// its instructions and `tools` offered: where it goes and its body, with
/// the secrets in it replaced where the provider keeps them out.
pub(crate) fn prepare(
    provider: &ProviderSpec,
    model: &ModelRef,
    system: &str,
    history: &[Message],
    tools: &[Value],
) -> (Endpoint, Value) {
    let spec = provider.models.iter().find(|m| m.id == model.model);
    let (extra, mut headers) = spec
        .map(|m| m.request_extras(model.variant.as_deref()))
        .unwrap_or_default();
    let output = spec.and_then(|m| m.output);
    let at = Signer {
        provider: &provider.id,
        model: &model.model,
    };
    let mut body = match &provider.wire {
        Wire::Chat => request(&model.model, system, history, tools, &extra),
        Wire::Messages => crate::messages::request(at, output, system, history, tools, &extra),
        Wire::Responses => {
            let system = crate::responses::System::of(system, at, provider.system_first);
            let body = crate::responses::request(at, system, history, tools, &extra);
            crate::responses::name_session(&body, &mut headers);
            body
        }
        Wire::Unsupported(_) => Value::Null,
    };
    if let Some(vault) = &provider.secrets {
        vault.hide(&mut body);
    }
    let endpoint = Endpoint {
        base_url: provider.base_url.clone(),
        api_key: provider.api_key.clone(),
        headers,
        wire: provider.wire.clone(),
        signer: (provider.id.clone(), model.model.clone()),
    };
    (endpoint, body)
}

/// Whose reasoning blocks go back to the model: those its provider and
/// model signed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Signer<'a> {
    pub provider: &'a str,
    pub model: &'a str,
}

impl Signer<'_> {
    /// A reasoning block's signature, `kept` with whose it is.
    pub fn sign(&self, wire: &str, kept: &Value) -> Value {
        json!({ "wire": wire, "provider": self.provider, "model": self.model, "kept": kept })
    }

    /// What signature `signature` keeps, when this provider and model made
    /// it over `wire`.
    pub fn mine<'v>(&self, wire: &str, signature: Option<&'v Value>) -> Option<&'v Value> {
        let s = signature?;
        (s["wire"] == wire && s["provider"] == self.provider && s["model"] == self.model)
            .then(|| &s["kept"])
    }
}

/// A picture part as chat completions send it (`image_url` with a data
/// URL): its type and base64 data; or its URL when it isn't data.
pub(crate) fn picture(part: &Value) -> Option<Result<(String, String), String>> {
    let url = part["image_url"]["url"].as_str()?;
    Some(
        url.strip_prefix("data:")
            .and_then(|rest| rest.split_once(";base64,"))
            .map(|(mime, data)| (mime.to_owned(), data.to_owned()))
            .ok_or_else(|| url.to_owned()),
    )
}

/// A piece of the reply as it streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    /// The first token came.
    FirstToken,
    /// A text block began at `at` in the step's content.
    TextStarted { at: usize },
    /// More of block `at`'s text.
    TextDelta { at: usize, delta: String },
    /// Block `at`'s text is complete.
    TextEnded { at: usize, text: String },
    /// A reasoning block began at `at`.
    ReasoningStarted { at: usize },
    /// More of block `at`'s reasoning.
    ReasoningDelta { at: usize, delta: String },
    /// Block `at`'s reasoning is complete.
    ReasoningEnded { at: usize, text: String },
    /// A tool call began.
    CallStarted { id: String, name: String },
    /// A tool call's arguments are complete, as the model wrote them.
    CallEnded { id: String, arguments: String },
}

/// A block of the reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    Text(String),
    /// Reasoning, with what the provider needs back to continue from it.
    Reasoning(String, Option<Value>),
    Call {
        id: String,
        name: String,
        arguments: String,
    },
}

/// The whole reply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Reply {
    pub blocks: Vec<Block>,
    pub tokens: Tokens,
    /// The server's finish reason, such as `stop` or `tool_calls`.
    pub finish: Option<String>,
}

/// The request's body: the system prompt, the history and the tools,
/// then the model's and variant's own fields over them.
pub(crate) fn request(
    model: &str,
    system: &str,
    history: &[Message],
    tools: &[Value],
    extra: &Map<String, Value>,
) -> Value {
    let mut messages = vec![json!({ "role": "system", "content": system })];
    messages.extend(chat_messages(history));
    let mut body = json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    if !tools.is_empty() {
        let functions: Vec<Value> = tools
            .iter()
            .map(|t| json!({ "type": "function", "function": { "name": t["name"], "description": t["description"], "parameters": t["parameters"] } }))
            .collect();
        body["tools"] = json!(functions);
        body["tool_choice"] = json!("auto");
    }
    if let Value::Object(fields) = &mut body {
        fields.extend(extra.clone());
    }
    body
}

/// The session's messages as chat completions' messages: each step's text
/// and calls, then a `tool` message per call with its result.
fn chat_messages(history: &[Message]) -> Vec<Value> {
    let mut out = Vec::new();
    for message in crate::compaction::since_summary(history) {
        match message {
            Message::Compaction(c) => {
                if let Some(summary) = c.summary.as_ref().filter(|_| c.status == "completed") {
                    let text = format!("{}{summary}", crate::compaction::SUMMARY_HEADING);
                    out.push(json!({ "role": "user", "content": text }));
                }
            }
            Message::User {
                text,
                skills,
                files,
                ..
            } => {
                let mut said: String = skills.iter().map(|s| s.text.as_str()).collect();
                said.push_str(text);
                let attached: Vec<Value> = files
                    .iter()
                    .filter_map(crate::attachment::File::content)
                    .collect();
                if attached.is_empty() {
                    out.push(json!({ "role": "user", "content": said }));
                } else {
                    let mut content = Vec::with_capacity(attached.len() + 1);
                    if !said.is_empty() {
                        content.push(json!({ "type": "text", "text": said }));
                    }
                    content.extend(attached);
                    out.push(json!({ "role": "user", "content": content }));
                }
            }
            Message::Synthetic { text, .. } => {
                out.push(json!({ "role": "user", "content": text }));
            }
            Message::Assistant(step) => {
                let text: String = step
                    .content
                    .iter()
                    .filter_map(|p| match p {
                        Part::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                let calls: Vec<Value> = step
                    .content
                    .iter()
                    .filter_map(|p| match p {
                        Part::Tool { id, name, state, .. } => Some(json!({
                            "id": id,
                            "type": "function",
                            "function": { "name": name, "arguments": Value::Object(state.input().clone()).to_string() },
                        })),
                        _ => None,
                    })
                    .collect();
                if text.is_empty() && calls.is_empty() {
                    continue;
                }
                let mut m = json!({ "role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) } });
                if !calls.is_empty() {
                    m["tool_calls"] = json!(calls);
                }
                out.push(m);
                let mut pictures = Vec::new();
                for part in &step.content {
                    if let Part::Tool { id, state, .. } = part {
                        out.push(json!({ "role": "tool", "tool_call_id": id, "content": result_text(state) }));
                        pictures.extend(result_pictures(state));
                    }
                }
                // Tool messages carry text only: pictures follow as the
                // person's message.
                if !pictures.is_empty() {
                    let mut content =
                        vec![json!({ "type": "text", "text": "The pictures the tools returned:" })];
                    content.extend(pictures);
                    out.push(json!({ "role": "user", "content": content }));
                }
            }
            // (A person's command reaches the model as the synthetic
            // message that follows it.)
            Message::Idle { .. } | Message::Shell(_) => {}
        }
    }
    out
}

/// The pictures a call returned, as image parts.
pub(crate) fn result_pictures(state: &ToolState) -> Vec<Value> {
    let ToolState::Completed {
        content, metadata, ..
    } = state
    else {
        return Vec::new();
    };
    if metadata.contains_key(crate::compaction::CLEARED) {
        return Vec::new();
    }
    content
        .iter()
        .filter(|c| {
            c["type"] == "file" && c["mime"].as_str().is_some_and(|m| m.starts_with("image/"))
        })
        .filter_map(|c| c["uri"].as_str())
        .map(|uri| json!({ "type": "image_url", "image_url": { "url": uri } }))
        .collect()
}

/// What the model is told a call returned.
pub(crate) fn result_text(state: &ToolState) -> String {
    match state {
        // (Cleared from a conversation taken up again after a long pause.)
        ToolState::Completed { metadata, .. }
            if metadata.contains_key(crate::compaction::CLEARED) =>
        {
            crate::compaction::CLEARED_NOTE.to_owned()
        }
        ToolState::Completed { content, .. } => content
            .iter()
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        ToolState::Error { error, .. } => format!("Error: {}", error.message),
        // (A call cut off by a stop or a restart.)
        ToolState::Running { .. } => {
            "The call was interrupted before it finished; it may have partly run.".to_owned()
        }
    }
}

/// Sends `body` to `to` and streams the reply, reporting its pieces to
/// `on` as they come.
///
/// # Errors
///
/// Fails when the server can't be reached, refuses the request, reports an
/// error in its stream, goes silent for five minutes, speaks an API the
/// engine doesn't, or `stop` is cancelled.
pub(crate) async fn stream(
    to: &Endpoint,
    body: &Value,
    stop: &CancellationToken,
    on: &mut (dyn FnMut(Piece) + Send),
) -> Result<Reply, Error> {
    let base = &to.base_url;
    let client = client_for(base);
    let mut req = match &to.wire {
        Wire::Chat => client.post(format!("{base}/chat/completions")),
        Wire::Messages => client
            .post(format!("{base}/messages"))
            .header("anthropic-version", "2023-06-01"),
        Wire::Responses => client.post(format!("{base}/responses")),
        Wire::Unsupported(package) => {
            return Err(Error::provider(format!(
                "Harlo's server can't talk to this provider yet: it speaks {package}."
            )));
        }
    }
    .json(body);
    if let Some(key) = &to.api_key {
        req = match &to.wire {
            Wire::Messages => req.header("x-api-key", key),
            // Azure takes its keys in a header of its own.
            Wire::Responses if base.contains(".azure.com") => req.header("api-key", key),
            _ => req.bearer_auth(key),
        };
    }
    for (name, value) in &to.headers {
        req = req.header(name.as_str(), value.as_str());
    }
    let response = tokio::select! {
        () = stop.cancelled() => return Err(Error::stopped()),
        r = req.send() => r.map_err(|e| Error::unreachable(format!("Couldn't reach {base}: {e}")))?,
    };
    let status = response.status();
    if !status.is_success() {
        return Err(rejection(response, stop).await);
    }
    let mut events = SseByteStream::new(response.bytes_stream());
    let mut reply = Assembler {
        signer: Some((
            match &to.wire {
                Wire::Messages => "messages",
                _ => "responses",
            },
            to.signer.clone(),
        )),
        ..Assembler::default()
    };
    // Whether the server said that the reply is over, not just left.
    let mut said = false;
    loop {
        let next = tokio::select! {
            () = stop.cancelled() => return Err(Error::stopped()),
            n = tokio::time::timeout(IDLE, events.next()) => n,
        };
        let Ok(next) = next else {
            return Err(Error::broken(
                "The model's server sent nothing for five minutes during the reply.",
            ));
        };
        let Some(item) = next else { break };
        let sse = item.map_err(|e| Error::broken(format!("The reply's stream broke: {e}")))?;
        let Some(data) = sse.data else { continue };
        if data.trim() == "[DONE]" {
            said = true;
            break;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let more = match &to.wire {
            Wire::Messages => crate::messages::take(&mut reply, &chunk, on)?,
            Wire::Responses => crate::responses::take(&mut reply, &chunk, on)?,
            _ => {
                if let Some(e) = chunk.get("error").filter(|e| !e.is_null()) {
                    return Err(reported_in_chat(e));
                }
                reply.take(&chunk, on);
                true
            }
        };
        if !more {
            said = true;
            break;
        }
    }
    // A server or a proxy that goes away can end the stream as if all of
    // it had come. Half an answer, or a call with half its arguments, isn't
    // the model's reply. (Some servers give the reason and no last word.)
    if !said && reply.finish.is_none() {
        return Err(Error::broken(
            "The reply's stream ended before the model had finished.",
        ));
    }
    // The reply is whole, but the stream's closing bytes may still be on
    // their way, and a connection left with bytes unread is closed, not
    // used again. They are read behind the turn's back, which waits for
    // nothing.
    tokio::spawn(async move {
        let _ =
            tokio::time::timeout(CLOSING, async { while events.next().await.is_some() {} }).await;
    });
    Ok(reply.finish(on))
}

/// The error `e` a chat completions stream carried in place of a chunk.
fn reported_in_chat(e: &Value) -> Error {
    let said = e["message"]
        .as_str()
        .or_else(|| e.as_str())
        .unwrap_or("the request failed");
    reported(e["type"].as_str().or_else(|| e["code"].as_str()), said)
}

/// What a model's server names, in the type or code of an error it
/// reports in its stream, a failure on its own side that may pass: it is
/// busy, limited, or broke. In lower case; a name that holds one counts.
///
/// These are the names the servers of `OpenAI` and Anthropic use
/// (`server_error`, `rate_limit_exceeded`, `overloaded_error`,
/// `api_error`, `timeout_error`) and what others built like them say.
const PASSING: &[&str] = &[
    "overloaded",
    "server_error",
    "api_error",
    "internal",
    "rate_limit",
    "timeout",
    "unavailable",
];

/// An error the model's server reported in its stream, of the type or
/// code `kind` when it gave one, in its words `said`.
///
/// A server that is busy or failed on its side says so here as often as
/// with an HTTP status, having already answered 200. Such an error may
/// pass when the model is asked again; any other won't. A server that
/// names no kind and says it is overloaded counts as busy.
pub(crate) fn reported(kind: Option<&str>, said: &str) -> Error {
    let message = format!("The model's server reported an error: {said}");
    let kind = kind.unwrap_or_default().to_lowercase();
    let passes = PASSING.iter().any(|name| kind.contains(name))
        || said.to_lowercase().contains("overloaded");
    if passes {
        Error::passing(message)
    } else {
        Error::provider(message)
    }
}

/// Collects safe correlation details before consuming the error body.
async fn rejection(response: reqwest::Response, stop: &CancellationToken) -> Error {
    let status = response.status().as_u16();
    let headers = response.headers();
    let wait = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    let request_id = headers
        .get("x-request-id")
        .or_else(|| headers.get("request-id"))
        .and_then(|v| v.to_str().ok())
        .filter(|id| request_id_shape(id))
        .map(str::to_owned);
    let text = tokio::select! {
        () = stop.cancelled() => return Error::stopped(),
        body = response.text() => body.unwrap_or_default(),
    };
    refusal(status, &text, wait, request_id.as_deref())
}

/// Only the provider's usual hexadecimal request IDs, never arbitrary header text.
fn request_id_shape(id: &str) -> bool {
    let hex = id.strip_prefix("req_").unwrap_or(id);
    (hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        || (hex.len() == 36
            && hex.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            }))
}

/// Keeps the provider's explanation for the user, not the log. A specific
/// error code or parameter is not an unexplained gateway rejection.
fn refusal(status: u16, text: &str, wait: Option<Duration>, request_id: Option<&str>) -> Error {
    let body: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let detail = &body["error"];
    let said = detail["message"]
        .as_str()
        .or_else(|| detail.as_str())
        .or_else(|| body["message"].as_str())
        .map_or_else(|| text.chars().take(300).collect(), str::to_owned);
    let opaque = status == 400
        && said.trim().eq_ignore_ascii_case("Bad Request")
        && [detail, &body].iter().all(|v| {
            ["code", "param", "type", "detail", "errors"]
                .iter()
                .all(|k| v[*k].is_null())
        });
    let message = format!("The model's server refused the request ({status}): {said}");
    let mut error = Error::refused(status, message, wait);
    error.request_id = request_id.map(str::to_owned);
    error.opaque_bad_request = opaque;
    // Providers may echo the prompt or the key in any error field.
    tracing::warn!(name: "model.refused", status, request_id, opaque,
        overflow = error.is_overflow(), retry_after = wait.map(|w| w.as_secs()),
        "model request rejected before streaming");
    error
}

/// Builds the reply from its pieces, whichever API they came in.
#[derive(Default)]
pub(crate) struct Assembler {
    blocks: Vec<Block>,
    /// The text or reasoning block still growing.
    open: Option<usize>,
    /// A call's key in the stream → its block.
    calls: HashMap<String, usize>,
    pub tokens: Tokens,
    pub finish: Option<String>,
    started: bool,
    /// The wire, provider and model signatures are kept with.
    signer: Option<(&'static str, (String, String))>,
}

impl Assembler {
    fn take(&mut self, chunk: &Value, on: &mut (dyn FnMut(Piece) + Send)) {
        if let Some(u) = chunk.get("usage").filter(|u| u.is_object()) {
            self.tokens = tokens(u);
        }
        let Some(choice) = chunk["choices"].get(0) else {
            return;
        };
        let d = &choice["delta"];
        let reasoning = d["reasoning_content"]
            .as_str()
            .or_else(|| d["reasoning"].as_str())
            .unwrap_or_default();
        if !reasoning.is_empty() {
            self.grow(true, reasoning, on);
        }
        if let Some(text) = d["content"].as_str().filter(|t| !t.is_empty()) {
            self.grow(false, text, on);
        }
        for c in d["tool_calls"].as_array().into_iter().flatten() {
            let key = c["index"].as_u64().unwrap_or(0).to_string();
            if !self.calls.contains_key(&key) {
                self.call_started(
                    key.clone(),
                    c["id"].as_str().unwrap_or_default(),
                    c["function"]["name"].as_str().unwrap_or_default(),
                    on,
                );
            }
            if let Some(a) = c["function"]["arguments"].as_str() {
                self.call_grew(&key, a);
            }
        }
        if let Some(f) = choice["finish_reason"].as_str() {
            self.finish = Some(f.to_owned());
        }
    }

    /// A tool call began; `key` names it in later pieces.
    pub fn call_started(
        &mut self,
        key: String,
        id: &str,
        name: &str,
        on: &mut (dyn FnMut(Piece) + Send),
    ) {
        self.first(on);
        self.close(on);
        let at = self.blocks.len();
        let id = Some(id)
            .filter(|s| !s.is_empty())
            .map_or_else(|| crate::id::ascending_id("call"), str::to_owned);
        on(Piece::CallStarted {
            id: id.clone(),
            name: name.to_owned(),
        });
        self.blocks.push(Block::Call {
            id,
            name: name.to_owned(),
            arguments: String::new(),
        });
        self.calls.insert(key, at);
    }

    /// More of call `key`'s arguments.
    pub fn call_grew(&mut self, key: &str, delta: &str) {
        if let Some(at) = self.calls.get(key)
            && let Some(Block::Call { arguments, .. }) = self.blocks.get_mut(*at)
        {
            arguments.push_str(delta);
        }
    }

    /// More text.
    pub fn text(&mut self, delta: &str, on: &mut (dyn FnMut(Piece) + Send)) {
        if !delta.is_empty() {
            self.grow(false, delta, on);
        }
    }

    /// More reasoning; a fresh block when `new`.
    pub fn reasoning(&mut self, delta: &str, new: bool, on: &mut (dyn FnMut(Piece) + Send)) {
        if new {
            self.close(on);
        }
        if !delta.is_empty() {
            self.grow(true, delta, on);
        }
    }

    /// Gives the last reasoning block `signature`, or adds an empty one
    /// that holds it (reasoning the server keeps to itself).
    pub fn sign(&mut self, signature: Value, on: &mut (dyn FnMut(Piece) + Send)) {
        let signature = match &self.signer {
            Some((wire, (provider, model))) => Signer { provider, model }.sign(wire, &signature),
            None => signature,
        };
        let last = self
            .blocks
            .iter_mut()
            .rev()
            .find(|b| !matches!(b, Block::Call { .. }));
        if let Some(Block::Reasoning(_, kept @ None)) = last {
            *kept = Some(signature);
            return;
        }
        self.first(on);
        self.close(on);
        // Announced like any block, so the places of later ones hold.
        let at = self.blocks.len();
        on(Piece::ReasoningStarted { at });
        self.blocks
            .push(Block::Reasoning(String::new(), Some(signature)));
        on(Piece::ReasoningEnded {
            at,
            text: String::new(),
        });
    }

    /// Ends the growing text or reasoning block, so the next piece starts
    /// another.
    pub fn end_block(&mut self, on: &mut (dyn FnMut(Piece) + Send)) {
        self.close(on);
    }

    fn first(&mut self, on: &mut (dyn FnMut(Piece) + Send)) {
        if !self.started {
            self.started = true;
            on(Piece::FirstToken);
        }
    }

    /// The open block of that kind grows, or a new one starts.
    fn grow(&mut self, reasoning: bool, delta: &str, on: &mut (dyn FnMut(Piece) + Send)) {
        self.first(on);
        let same = self.open.is_some_and(|at| {
            matches!(
                (&self.blocks[at], reasoning),
                (Block::Reasoning(..), true) | (Block::Text(_), false)
            )
        });
        if !same {
            self.close(on);
            let at = self.blocks.len();
            self.blocks.push(if reasoning {
                Block::Reasoning(String::new(), None)
            } else {
                Block::Text(String::new())
            });
            self.open = Some(at);
            on(if reasoning {
                Piece::ReasoningStarted { at }
            } else {
                Piece::TextStarted { at }
            });
        }
        let Some(at) = self.open else { return };
        if let Block::Reasoning(s, _) | Block::Text(s) = &mut self.blocks[at] {
            s.push_str(delta);
        }
        let delta = delta.to_owned();
        on(if reasoning {
            Piece::ReasoningDelta { at, delta }
        } else {
            Piece::TextDelta { at, delta }
        });
    }

    /// Ends the growing text or reasoning block.
    fn close(&mut self, on: &mut (dyn FnMut(Piece) + Send)) {
        if let Some(at) = self.open.take() {
            match &self.blocks[at] {
                Block::Text(s) => on(Piece::TextEnded {
                    at,
                    text: s.clone(),
                }),
                Block::Reasoning(s, _) => on(Piece::ReasoningEnded {
                    at,
                    text: s.clone(),
                }),
                Block::Call { .. } => {}
            }
        }
    }

    pub fn finish(mut self, on: &mut (dyn FnMut(Piece) + Send)) -> Reply {
        self.close(on);
        for block in &self.blocks {
            if let Block::Call { id, arguments, .. } = block {
                on(Piece::CallEnded {
                    id: id.clone(),
                    arguments: arguments.clone(),
                });
            }
        }
        Reply {
            blocks: self.blocks,
            tokens: self.tokens,
            finish: self.finish,
        }
    }
}

/// Usage as chat completions report it, counted as Harlo counts it: input
/// without the cached part, output with reasoning.
fn tokens(u: &Value) -> Tokens {
    let prompt = u["prompt_tokens"].as_u64().unwrap_or(0);
    let cached = u["prompt_tokens_details"]["cached_tokens"]
        .as_u64()
        .or_else(|| u["cached_tokens"].as_u64())
        .unwrap_or(0);
    Tokens {
        input: prompt.saturating_sub(cached),
        output: u["completion_tokens"].as_u64().unwrap_or(0),
        reasoning: u["completion_tokens_details"]["reasoning_tokens"]
            .as_u64()
            .unwrap_or(0),
        cache: Cache {
            read: cached,
            write: 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unexplained_bad_requests_qualify_for_recovery() {
        for text in ["Bad Request", r#"{"error":{"message":"Bad Request"}}"#] {
            let error = refusal(400, text, None, None);
            assert!(error.opaque_bad_request);
            assert!(!error.is_retryable(), "not a general retry");
        }
        for text in [
            "Unknown parameter",
            r#"{"error":{"message":"Bad Request","code":"invalid_input"}}"#,
            r#"{"error":{"message":"Bad Request","type":"invalid_request_error"}}"#,
            r#"{"message":"Bad Request","detail":"unsupported model"}"#,
        ] {
            assert!(!refusal(400, text, None, None).opaque_bad_request);
        }
    }

    #[test]
    fn recovery_metadata_does_not_copy_the_body_or_untrusted_header_text() {
        let id = "req_fedcba9876543210fedcba9876543210";
        assert!(request_id_shape(id));
        for text in [
            "Bearer secret",
            "req_secret",
            "user text",
            "sk-0123456789abcdef0123456789abcdef",
        ] {
            assert!(!request_id_shape(text));
        }
        let refused = refusal(401, "private prompt", None, Some(id));
        assert_eq!(
            refused.with_request_id("Refreshed"),
            format!("Refreshed (request {id})")
        );
    }

    #[test]
    fn an_image_only_message_has_no_empty_text_part() {
        let mut prompt = crate::generate::user("");
        if let Message::User { files, .. } = &mut prompt {
            files.push(crate::attachment::File::new(
                &[1, 2],
                "image/png",
                json!({"type":"inline"}),
                None,
            ));
        }
        let messages = chat_messages(&[prompt]);
        assert_eq!(
            messages[0]["content"],
            json!([{
                "type": "image_url", "image_url": { "url": "data:image/png;base64,AQI=" }
            }])
        );
    }

    #[test]
    fn an_error_in_the_stream_may_pass_only_when_the_server_failed_on_its_side() {
        for kind in [
            "overloaded_error",
            "server_error",
            "api_error",
            "rate_limit_exceeded",
            "timeout_error",
            "service_unavailable",
            "Internal_Server_Error",
        ] {
            assert!(reported(Some(kind), "failed").is_retryable(), "{kind}");
        }
        // Named by no kind, but said in words.
        let busy = "Our servers are currently overloaded. Please try again later.";
        assert!(reported(None, busy).is_retryable());
        for kind in [
            "invalid_request_error",
            "authentication_error",
            "context_length_exceeded",
            "insufficient_quota",
        ] {
            assert!(!reported(Some(kind), "failed").is_retryable(), "{kind}");
        }
        assert!(!reported(None, "the request failed").is_retryable());
        assert_eq!(
            reported(Some("server_error"), "It broke.").to_string(),
            "The model's server reported an error: It broke."
        );
    }

    /// A model's server on this computer that counts the connections
    /// opened to it. It answers each request with a short reply, and sends
    /// the stream's closing bytes a moment after the reply's last event.
    async fn counting_model() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::Ordering;

        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let port = listener.local_addr().expect("address").port();
        let opened = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&opened);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(async move {
                    let mut got: Vec<u8> = Vec::new();
                    let mut buffer = [0_u8; 4096];
                    loop {
                        // One request: its head, then the body the head announces.
                        let head_end = loop {
                            if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                                break at + 4;
                            }
                            match stream.read(&mut buffer).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => got.extend_from_slice(&buffer[..n]),
                            }
                        };
                        let head = String::from_utf8_lossy(&got[..head_end]).to_ascii_lowercase();
                        let length: usize = head
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length:"))
                            .and_then(|value| value.trim().parse().ok())
                            .unwrap_or(0);
                        while got.len() < head_end + length {
                            match stream.read(&mut buffer).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => got.extend_from_slice(&buffer[..n]),
                            }
                        }
                        got.drain(..head_end + length);
                        let events = "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\n\
                                      data: [DONE]\n\n";
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                             Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{events}\r\n",
                            events.len()
                        );
                        if stream.write_all(reply.as_bytes()).await.is_err() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        if stream.write_all(b"0\r\n\r\n").await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (port, opened)
    }

    #[tokio::test]
    async fn a_step_uses_the_connection_the_step_before_opened() {
        let (port, opened) = counting_model().await;
        let to = Endpoint {
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: None,
            headers: Vec::new(),
            wire: Wire::Chat,
            signer: ("fake".into(), "fake-coder".into()),
        };
        let stop = CancellationToken::new();
        for _ in 0..3 {
            let reply = stream(&to, &json!({}), &stop, &mut |_| {})
                .await
                .expect("a reply");
            assert_eq!(reply.blocks, [Block::Text("Hi".into())]);
            // (As long as the quickest tool takes between two steps.)
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(opened.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    fn fed(chunks: &[Value]) -> (Reply, Vec<Piece>) {
        let mut pieces = Vec::new();
        let mut a = Assembler::default();
        let mut on = |p| pieces.push(p);
        for c in chunks {
            a.take(c, &mut on);
        }
        let reply = a.finish(&mut on);
        (reply, pieces)
    }

    #[test]
    fn text_reasoning_and_calls_come_in_order() {
        let (reply, pieces) = fed(&[
            json!({ "choices": [{ "delta": { "reasoning_content": "think" } }] }),
            json!({ "choices": [{ "delta": { "content": "Hel" } }] }),
            json!({ "choices": [{ "delta": { "content": "lo" } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c1", "function": { "name": "edit", "arguments": "{\"pa" } }] } }] }),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": "th\":\"a\"}" } }] }, "finish_reason": "tool_calls" }] }),
            json!({ "choices": [], "usage": { "prompt_tokens": 10, "completion_tokens": 5, "prompt_tokens_details": { "cached_tokens": 4 } } }),
        ]);
        assert_eq!(
            reply.blocks,
            [
                Block::Reasoning("think".into(), None),
                Block::Text("Hello".into()),
                Block::Call {
                    id: "c1".into(),
                    name: "edit".into(),
                    arguments: "{\"path\":\"a\"}".into()
                },
            ]
        );
        assert_eq!(
            (
                reply.tokens.input,
                reply.tokens.cache.read,
                reply.tokens.output
            ),
            (6, 4, 5)
        );
        assert_eq!(reply.finish.as_deref(), Some("tool_calls"));
        assert_eq!(pieces[0], Piece::FirstToken);
        assert!(pieces.contains(&Piece::TextEnded {
            at: 1,
            text: "Hello".into()
        }));
        assert_eq!(
            pieces.last(),
            Some(&Piece::CallEnded {
                id: "c1".into(),
                arguments: "{\"path\":\"a\"}".into()
            })
        );
    }

    #[test]
    fn history_becomes_calls_then_their_results() {
        use crate::message::{Assistant, Created, StepTime, ToolTime};
        let mut input = serde_json::Map::new();
        input.insert("path".into(), json!("a.txt"));
        let step = Assistant {
            id: "m".into(),
            time: StepTime::default(),
            agent: "build".into(),
            model: crate::ModelRef {
                provider: "p".into(),
                model: "m".into(),
                variant: None,
            },
            content: vec![Part::Tool {
                id: "c1".into(),
                name: "read".into(),
                state: ToolState::Running {
                    input,
                    metadata: serde_json::Map::new(),
                },
                time: ToolTime::default(),
            }],
            finish: None,
            raw_finish: None,
            cost: 0.0,
            tokens: Tokens::default(),
            error: None,
            snapshot: None,
        };
        let history = [
            Message::User {
                id: "u".into(),
                time: Created { created: 0 },
                text: "hi".into(),
                skills: Vec::new(),
                files: Vec::new(),
            },
            Message::Assistant(Box::new(step)),
        ];
        let extra = json!({ "reasoning_effort": "high" });
        let body = request(
            "m",
            "sys",
            &history,
            &[],
            extra.as_object().expect("object"),
        );
        assert_eq!(body["reasoning_effort"], "high", "a variant's fields");
        let messages = body["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 4);
        assert_eq!(
            messages[2]["tool_calls"][0]["function"]["arguments"],
            "{\"path\":\"a.txt\"}"
        );
        assert!(
            messages[3]["content"]
                .as_str()
                .is_some_and(|c| c.contains("interrupted")),
            "{}",
            messages[3]
        );
        assert!(body.get("tools").is_none());
    }
}
