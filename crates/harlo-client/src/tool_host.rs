//! Tools a client offers the server's agents: an MCP server the client hosts
//! over a WebSocket the server opens to it, with the tools
//! available to every session on the server while the socket stays open.
//!
//! The server shows them to agents in its Code Mode catalog, under the name
//! the client attaches with, such as `tools.editor.open_file`.

// Rust guideline compliant 2026-10-09

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ElicitRequestParams,
    ElicitationAction, ErrorData, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ProgressNotificationParam, ProgressToken, ServerCapabilities,
    ServerConfig, Tool,
};
use rmcp::service::{Peer, RequestContext, RoleServer, RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::{ServerHandler, ServiceExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{self, Message};

use crate::Error;
use crate::client::Client;

/// The `_meta` key the server sends the calling session's ID under.
const SESSION_KEY: &str = "harlo/sessionID";

/// How often the server hears that a call goes on while a person is asked:
/// well within the minutes it gives a call that says nothing.
const STILL_HERE: Duration = Duration::from_mins(1);

/// One tool a client offers.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    /// Its name, as agents call it after the client's name.
    pub name: String,
    /// What it does and when to use it, for the model.
    pub description: String,
    /// The JSON Schema of its input: an object.
    pub input_schema: Value,
}

/// What a tool call gives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolAnswer {
    /// Its text.
    pub text: String,
    /// A picture for the model to look at: a PNG, in base64.
    pub picture: Option<String>,
}

impl From<String> for ToolAnswer {
    fn from(text: String) -> Self {
        Self {
            text,
            picture: None,
        }
    }
}

/// What a tool call returns: what it gives, or why it failed.
pub type ToolOutcome = Result<ToolAnswer, String>;

/// A tool call under way.
pub type ToolRun = Pin<Box<dyn Future<Output = ToolOutcome> + Send>>;

/// The tools a client offers and how it runs them.
pub trait ToolHost: Send + Sync + 'static {
    /// The tools, as agents see them.
    fn tools(&self) -> Vec<ToolSpec>;

    /// Runs the tool named `name` with `input`, for the session with ID
    /// `session` when the server says which one called.
    ///
    /// `person` can be asked something in that session meanwhile. The run
    /// is dropped when the call is stopped.
    fn call(&self, name: String, input: Value, session: Option<String>, person: Person) -> ToolRun;
}

/// The person whose agent called a tool, to ask them something in the
/// session the call came from.
#[derive(Debug, Clone)]
pub struct Person {
    peer: Peer<RoleServer>,
    session: Option<String>,
    /// What the server knows the call by, to hear that it goes on.
    token: Option<ProgressToken>,
}

impl Person {
    /// Asks `question`, to be answered with one of `choices`, and waits for
    /// the answer as long as it takes.
    ///
    /// Returns `None` when the person dismissed the question, or it can't be
    /// asked.
    pub async fn asks(&self, question: &str, choices: &[&str]) -> Option<String> {
        let schema = json!({
            "type": "object",
            "properties": { "answer": { "type": "string", "title": "Answer", "enum": choices } },
            "required": ["answer"],
        });
        let mut request = json!({ "mode": "form", "message": question, "requestedSchema": schema });
        if let Some(session) = &self.session {
            request["_meta"] = json!({ SESSION_KEY: session });
        }
        let request: ElicitRequestParams = serde_json::from_value(request).ok()?;
        let answer = self.peer.create_elicitation(request);
        tokio::pin!(answer);
        let mut waited = 0.0;
        loop {
            tokio::select! {
                answered = &mut answer => {
                    let answered = answered.ok()?;
                    let content = answered.content.filter(|_| {
                        answered.action == ElicitationAction::Accept
                    })?;
                    return content["answer"].as_str().map(ToOwned::to_owned);
                }
                () = tokio::time::sleep(STILL_HERE) => {
                    waited += 1.0;
                    if let Some(token) = self.token.clone() {
                        let mut notice = ProgressNotificationParam::new(token, waited);
                        notice.message = Some("Waiting for your answer".to_owned());
                        // Fails only once the connection is gone, which the
                        // answer tells as well.
                        let _ = self.peer.notify_progress(notice).await;
                    }
                }
            }
        }
    }
}

/// The MCP side of a [`ToolHost`].
struct Handler {
    /// The name the tools are offered under: the server names them after the
    /// server's name, so it's the same.
    name: String,
    /// The tools.
    host: Arc<dyn ToolHost>,
}

impl ServerHandler for Handler {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info = Implementation::new(&self.name, env!("CARGO_PKG_VERSION"));
        info
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        let tools = self
            .host
            .tools()
            .into_iter()
            .map(|spec| {
                let schema = match spec.input_schema {
                    Value::Object(map) => map,
                    _ => JsonObject::new(),
                };
                Tool::new(spec.name, spec.description, Arc::new(schema))
            })
            .collect();
        std::future::ready(Ok(ListToolsResult::with_all_items(tools)))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let session = context
            .meta
            .get(SESSION_KEY)
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let input = request.arguments.map_or(Value::Null, Value::Object);
        let person = Person {
            peer: context.peer.clone(),
            session: session.clone(),
            token: context.meta.get_progress_token(),
        };
        let run = self
            .host
            .call(request.name.into_owned(), input, session, person);
        let outcome = tokio::select! {
            outcome = run => outcome,
            () = context.ct.cancelled() => Err("The call was stopped.".to_owned()),
        };
        let result = match outcome {
            Ok(answer) => {
                let mut blocks = vec![ContentBlock::text(answer.text)];
                blocks.extend(
                    answer
                        .picture
                        .map(|png| ContentBlock::image(png, "image/png")),
                );
                CallToolResult::success(blocks)
            }
            Err(why) => CallToolResult::error(vec![ContentBlock::text(why)]),
        };
        Ok(result.into())
    }
}

impl Client {
    /// Offers `host`'s tools to the server's agents under `name` until the
    /// connection ends.
    ///
    /// The tools are available to every session on the server while this
    /// runs; they go away when it returns or is dropped.
    ///
    /// # Errors
    ///
    /// Fails when the server can't be reached, rejects the password, or the
    /// connection breaks.
    pub async fn host_tools(
        &self,
        directory: &str,
        name: &str,
        host: Arc<dyn ToolHost>,
    ) -> Result<(), Error> {
        let socket = self
            .open_socket(
                "/api/experimental/client-mcp",
                &[("location[directory]", directory), ("name", name)],
            )
            .await?;
        let (sink, stream) = socket.split();
        // One JSON-RPC message per text frame each way.
        let sink = sink.with(|message: TxJsonRpcMessage<RoleServer>| async move {
            serde_json::to_string(&message)
                .map(|text| Message::Text(text.into()))
                .map_err(|e| tungstenite::Error::Io(std::io::Error::other(e)))
        });
        let stream = stream.filter_map(|frame| async move {
            match frame {
                Ok(Message::Text(text)) => {
                    serde_json::from_str::<RxJsonRpcMessage<RoleServer>>(&text).ok()
                }
                _ => None,
            }
        });
        let handler = Handler {
            name: name.to_owned(),
            host,
        };
        let service = handler
            .serve((Box::pin(sink), Box::pin(stream)))
            .await
            .map_err(|e| Error::other(format!("couldn't offer the tools: {e}")))?;
        service
            .waiting()
            .await
            .map(drop)
            .map_err(|e| Error::other(format!("the tools stopped: {e}")))
    }
}
