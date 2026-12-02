//! The tools Code Mode scripts can call on this server, and the progress
//! clients see while a script runs: each call as it starts and ends, and
//! what an MCP server says of the call that's running.

// Rust guideline compliant 2026-10-09

use std::sync::{Arc, Mutex};

use harlo_engine::codemode::{Answer, Answered, Call, Catalog, Direct, Namespace, ToolInfo};
use harlo_engine::now;
use serde_json::{Value, json};

use crate::server::{Server, lock};

/// The tools a session's (or an automation's) scripts can call.
#[derive(Debug)]
pub(crate) struct ServerCatalog {
    /// The server.
    server: Arc<Server>,
    /// The session the script runs for, if any.
    session: Option<String>,
    /// The MCP servers its scripts reach.
    links: Vec<Arc<crate::mcp::Link>>,
    /// Each script's calls as clients last saw them.
    shown: Mutex<Vec<Shown>>,
}

/// A script's calls as clients last saw them: the script's step and call,
/// and its calls in order.
#[derive(Debug)]
struct Shown {
    message: String,
    call: String,
    calls: Vec<Call>,
}

/// How many scripts' calls a catalog keeps for progress. Scripts of one
/// turn run one after another; a few cover subagents' at once.
const SHOWN_SCRIPTS: usize = 8;

/// A tool of the `automation` namespace.
fn tool(name: &str, description: &str, signature: &str) -> ToolInfo {
    ToolInfo {
        name: name.to_owned(),
        description: description.to_owned(),
        signature: signature.to_owned(),
    }
}

impl ServerCatalog {
    /// The tools of session `session` (none for an automation's own
    /// scripts), with MCP servers `links`.
    pub(crate) fn new(
        server: Arc<Server>,
        session: Option<String>,
        links: Vec<Arc<crate::mcp::Link>>,
    ) -> Self {
        Self {
            server,
            session,
            links,
            shown: Mutex::new(Vec::new()),
        }
    }

    /// Notes that MCP tool `tool` (`<server>.<tool>`) said `said` of how
    /// it's going, on the script whose running call it is, and tells
    /// clients.
    fn reported(&self, tool: &str, said: String) {
        let found = {
            let mut shown = lock(&self.shown);
            shown
                .iter_mut()
                .rev()
                .find(|s| {
                    s.calls
                        .last()
                        .is_some_and(|c| c.status == "running" && c.tool == tool)
                })
                .map(|s| {
                    if let Some(call) = s.calls.last_mut() {
                        call.progress = Some(said);
                    }
                    (s.message.clone(), s.call.clone(), s.calls.clone())
                })
        };
        if let Some((message, call, calls)) = found {
            self.tell(&message, &call, &calls);
        }
    }

    /// Tells clients script call `call` of step `message` has made `calls`.
    fn tell(&self, message: &str, call: &str, calls: &[Call]) {
        let Some(session) = &self.session else {
            return;
        };
        self.server.emit(
            "session.tool.progress",
            json!({
                "sessionID": session, "assistantMessageID": message, "id": call,
                "metadata": { "toolCalls": calls },
            }),
            None,
            None,
        );
    }

    /// Runs automation tool `tool` with `args`.
    fn automation(&self, tool: &str, mut args: Value) -> Result<Value, String> {
        let server = &self.server;
        let id = || args["id"].as_str().unwrap_or_default().to_owned();
        match tool {
            "list" => {
                let all = server.automation_list(None).map_err(|e| e.to_string())?;
                Ok(json!({ "now": now(), "automations": all }))
            }
            "create" => {
                if args.get("sessionID").is_none()
                    && let Some(session) = &self.session
                {
                    args["sessionID"] = json!(session);
                }
                let new = serde_json::from_value(args).map_err(|e| {
                    format!("The automation doesn't read: {e}. Give name, trigger and action.")
                })?;
                server.create_automation(new).map_err(|e| e.to_string())
            }
            "pause" => server
                .set_automation_status(&id(), "paused")
                .map_err(|e| e.to_string()),
            "resume" => server
                .set_automation_status(&id(), "active")
                .map_err(|e| e.to_string()),
            "delete" => server
                .delete_automation(&id())
                .map(|()| json!({ "deleted": id() }))
                .map_err(|e| e.to_string()),
            other => Err(format!("There's no tool automation.{other}.")),
        }
    }
}

impl ServerCatalog {
    /// Whether `namespace` is a plugin's to give: the server's own and an
    /// MCP server's of the same name come first.
    fn plugins(&self, namespace: &str) -> bool {
        !["automation", "project"].contains(&namespace)
            && !self.links.iter().any(|link| link.name == namespace)
    }

    /// Runs tool `tool` of the plugin whose namespace is `namespace`, which
    /// may call the session's own tools through `tools`.
    async fn plugin(
        &self,
        namespace: &str,
        tool: &str,
        args: Value,
        tools: Option<&dyn harlo_engine::codemode::SessionTools>,
    ) -> Result<Value, String> {
        let program = self
            .server
            .plugin_program(namespace)
            .filter(|_| self.plugins(namespace))
            .ok_or_else(|| format!("There's no namespace {namespace}."))?;
        let session = self
            .session
            .as_deref()
            .and_then(|id| self.server.session(id).ok());
        let session = session
            .as_ref()
            .map(|s| (s.id.as_str(), s.location.directory.as_str()));
        let within = crate::plugins::code::Within {
            session,
            directory: None,
            tools,
        };
        program
            .call(
                &self.server,
                crate::plugins::code::Kind::Tool,
                tool,
                args,
                within,
            )
            .await
    }

    /// Runs `tool` of `namespace`, which may call the session's own tools
    /// through `tools`, and returns its answer with the pictures it came
    /// with and the view a plugin draws of it.
    async fn called(
        &self,
        namespace: &str,
        tool: &str,
        args: Value,
        tools: Option<&dyn harlo_engine::codemode::SessionTools>,
    ) -> Result<Answered, String> {
        if namespace == "automation" {
            return Ok(Answered::new(self.automation(tool, args)?));
        }
        let session = self.session.as_deref();
        let path = format!("{namespace}.{tool}");
        let report = |said: String| self.reported(&path, said);
        let seen = crate::mcp::call_seen(
            &self.links,
            namespace,
            tool,
            args.clone(),
            session,
            Some(&report),
        )
        .await;
        let Some(seen) = seen else {
            let value = self.plugin(namespace, tool, args, tools).await?;
            let (value, view) = crate::plugins::view::split(namespace, value);
            return Ok(Answered {
                value,
                pictures: Vec::new(),
                view,
            });
        };
        let (value, pictures) = seen?;
        let session = self
            .session
            .as_deref()
            .and_then(|id| self.server.session(id).ok());
        let place = session
            .as_ref()
            .map(|s| (s.id.as_str(), s.location.directory.as_str()));
        let view = self
            .server
            .mcp_view(namespace, tool, &args, &value, place)
            .await;
        Ok(Answered {
            value,
            pictures,
            view,
        })
    }
}

impl Catalog for ServerCatalog {
    fn namespaces(&self) -> Vec<Namespace> {
        let mut all = vec![Namespace {
            name: "automation".to_owned(),
            description: "Prompts, commands and scripts this server runs on a schedule.".to_owned(),
            tools: vec![
                tool(
                    "list",
                    "Lists the automations and the server's time.",
                    "({}): {now: number, automations: Automation[]}",
                ),
                tool(
                    "create",
                    "Makes an automation. trigger is {type:\"at\", at:\"in 10 minutes\"}, \
                     {type:\"every\", every:\"1 hour\"} or {type:\"cron\", cron:\"0 9 * * 1-5\"}, \
                     with an optional tz; action is {type:\"prompt\", prompt}, \
                     {type:\"shell\", command} or {type:\"code\", code, args?}. A command is \
                     kept as given: whether it may write outside the sandbox is decided by \
                     the rules when it runs, not when it is made. A code script \
                     sees state (kept from its last return), runs, now and args, and returns \
                     {state?, done?: true, send?: {prompt}}.",
                    "({name: string, trigger: object, action: object}): Automation",
                ),
                tool(
                    "pause",
                    "Pauses an automation.",
                    "({id: string}): Automation",
                ),
                tool(
                    "resume",
                    "Resumes a paused automation.",
                    "({id: string}): Automation",
                ),
                tool(
                    "delete",
                    "Removes an automation.",
                    "({id: string}): {deleted: string}",
                ),
            ],
        }];
        all.extend(crate::mcp::namespaces(&self.links));
        all.extend(
            self.server
                .plugin_programs()
                .iter()
                .filter(|program| self.plugins(&program.namespace))
                .map(|program| program.listed()),
        );
        all
    }

    fn direct(&self) -> Vec<Direct> {
        crate::mcp::direct(&self.links)
    }

    fn call<'a>(&'a self, namespace: &'a str, tool: &'a str, args: Value) -> Answer<'a> {
        Box::pin(async move { Ok(self.called(namespace, tool, args, None).await?.value) })
    }

    fn reaches_session(&self) -> bool {
        self.server
            .plugin_programs()
            .iter()
            .any(|program| program.reaches_session() && self.plugins(&program.namespace))
    }

    fn call_within<'a>(
        &'a self,
        namespace: &'a str,
        tool: &'a str,
        args: Value,
        session: &'a dyn harlo_engine::codemode::SessionTools,
    ) -> harlo_engine::codemode::Seen<'a> {
        Box::pin(self.called(namespace, tool, args, Some(session)))
    }

    fn call_seen<'a>(
        &'a self,
        namespace: &'a str,
        tool: &'a str,
        args: Value,
    ) -> harlo_engine::codemode::Seen<'a> {
        Box::pin(self.called(namespace, tool, args, None))
    }

    fn progress(&self, message: &str, call: &str, calls: &[Call]) {
        let mut calls = calls.to_vec();
        {
            let mut shown = lock(&self.shown);
            if let Some(seen) = shown
                .iter_mut()
                .find(|s| s.message == message && s.call == call)
            {
                // A call still running keeps what it last said.
                let same = calls.len() == seen.calls.len();
                if let (true, Some(now), Some(before)) = (same, calls.last_mut(), seen.calls.last())
                    && now.status == "running"
                    && now.tool == before.tool
                {
                    now.progress.clone_from(&before.progress);
                }
                seen.calls.clone_from(&calls);
            } else {
                if shown.len() == SHOWN_SCRIPTS {
                    shown.remove(0);
                }
                shown.push(Shown {
                    message: message.to_owned(),
                    call: call.to_owned(),
                    calls: calls.clone(),
                });
            }
        }
        self.tell(message, call, &calls);
    }
}
