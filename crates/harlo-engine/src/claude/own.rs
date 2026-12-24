//! Harlo's own tools, served to Claude Code.
//!
//! Claude Code works with its own tools for files, commands and the web.
//! What it has none of, or has only for itself (a todo list the person
//! sees, subagents with sessions of their own, the skills, schedules and
//! servers Harlo is set up with, commands that outlive the turn, notes),
//! it gets from Harlo: as a tool server it reaches over the channel it
//! already talks to Harlo on, so nothing listens anywhere for it.
//!
//! A call of one of these tools runs as the same call would in a turn of
//! Harlo's own: decided by the turn's rules, asked about where they say
//! to, and shown under the tool's own name.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;

use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use crate::message::{ErrorInfo, Message, ToolState};
use crate::turn::{CallOf, Gate, Turn, call_outside, offered, permitted};

/// The name Claude Code knows the server of Harlo's tools by.
const SERVER: &str = "harlo";

/// What Claude Code puts before the name of a tool of that server.
const PREFIX: &str = "mcp__harlo__";

/// Harlo's tools that Claude Code has its own of, which it keeps to.
const THEIRS: &[&str] = &[
    "read",
    "write",
    "edit",
    "glob",
    "grep",
    "shell",
    "webfetch",
    "websearch",
    "question",
];

/// The name Harlo's shell tool is offered under, for the one thing Claude
/// Code's own can't do: a command that carries on after the turn.
const BACKGROUND: &str = "background_shell";

/// Claude Code's own tools for what Harlo's subagent tool does.
const THEIR_SUBAGENTS: &[&str] = &["Task", "Agent", "TaskStop"];

/// Claude Code's own tool for what Harlo's skill tool does.
const THEIR_SKILLS: &[&str] = &["Skill"];

/// Claude Code's own tools for what Harlo's schedules do: theirs end with
/// the turn, as Claude Code itself does here.
const THEIR_SCHEDULES: &[&str] = &["CronCreate", "CronDelete", "CronList"];

/// The group of tools Harlo's schedules are, among those a script calls.
const SCHEDULES: &str = "automation";

/// How much of a skill's description the server's instructions carry.
const SKILL_SAID: usize = 120;

/// Harlo's name for Claude Code's tool `tool`, when it is one of Harlo's.
pub(super) fn name(tool: &str) -> Option<&str> {
    tool.strip_prefix(PREFIX)
}

/// The name and input a call of Claude Code's tool `tool` is shown under:
/// Harlo's own for one of Harlo's tools, as they came for any other.
pub(super) fn shown(tool: &str, mut input: Map<String, Value>) -> (String, Map<String, Value>) {
    match name(tool) {
        Some(BACKGROUND) => {
            input.insert("background".to_owned(), Value::Bool(true));
            ("shell".to_owned(), input)
        }
        Some(own) => (own.to_owned(), input),
        None => (tool.to_owned(), input),
    }
}

/// The definition of Harlo's shell tool for commands that keep running.
fn background() -> Value {
    json!({
        "name": BACKGROUND,
        "description": "Runs a shell command in the background and carries on, for servers and \
            long builds: it outlives this turn, the person sees it among the session's \
            background commands, and its output comes to you as a message when it ends. Use \
            your own shell tool for a command you wait for.",
        "parameters": { "type": "object", "properties": {
            "command": { "type": "string" },
            "description": { "type": "string", "description": "What the command does, in a few words." }
        }, "required": ["command"] }
    })
}

/// The first sentence of `text`.
fn opening(text: &str) -> &str {
    let line = text.lines().next().unwrap_or_default();
    line.find(". ").map_or(line, |at| &line[..=at])
}

/// What a call's end `state` is to Claude Code: a tool result.
fn result(state: &ToolState) -> Value {
    match state {
        ToolState::Completed { content, .. } => {
            let blocks: Vec<Value> = content.iter().filter_map(block).collect();
            json!({ "content": blocks })
        }
        ToolState::Error { error, .. } => said(&error.message, true),
        ToolState::Running { .. } => said("The call didn't end.", true),
    }
}

/// A tool result of the text `text`, failed when `failed`.
fn said(text: &str, failed: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
}

/// One part of a tool's answer as a block of a tool result: text, or a
/// picture Claude Code can look at.
fn block(part: &Value) -> Option<Value> {
    if part["type"] == "text" {
        return Some(json!({ "type": "text", "text": part["text"] }));
    }
    let mime = part["mime"].as_str().filter(|m| m.starts_with("image/"))?;
    let (_, data) = part["uri"].as_str()?.split_once(";base64,")?;
    Some(json!({ "type": "image", "data": data, "mimeType": mime }))
}

/// A turn's own tools, as Claude Code is offered them.
#[derive(Debug)]
pub(super) struct Own {
    /// The turn they run in.
    turn: Turn,
    /// Their definitions, under the names they're offered by.
    tools: Vec<Value>,
}

impl Own {
    /// The tools of `turn` that Claude Code has none of its own for, less
    /// what the turn's rules refuse; `None` when that leaves nothing.
    pub(super) fn new(turn: Turn) -> Option<Self> {
        let mut tools: Vec<Value> = offered(&turn)
            .into_iter()
            .filter(|tool| !THEIRS.contains(&tool["name"].as_str().unwrap_or_default()))
            .collect();
        if turn.jobs.is_some() && permitted(&turn, "shell") {
            tools.push(background());
        }
        (!tools.is_empty()).then_some(Self { turn, tools })
    }

    /// The session's conversation.
    pub(super) fn history(&self) -> &[Message] {
        &self.turn.history
    }

    /// Whether the tool named `tool` is offered.
    fn offers(&self, tool: &str) -> bool {
        self.tools.iter().any(|t| t["name"] == tool)
    }

    /// Whether commands can be left running through Harlo, so Claude Code
    /// keeps none in a background of its own, which ends with the turn.
    pub(super) fn runs_background(&self) -> bool {
        self.offers(BACKGROUND)
    }

    /// The servers Claude Code is started with: this one, which it
    /// reaches through whoever started it.
    pub(super) fn servers() -> String {
        json!({ "mcpServers": { SERVER: { "type": "sdk", "name": SERVER } } }).to_string()
    }

    /// Claude Code's own tools that Harlo's stand in for here.
    pub(super) fn replaced(&self) -> Vec<&'static str> {
        let mut theirs = Vec::new();
        if self.offers("subagent") {
            theirs.extend(THEIR_SUBAGENTS);
        }
        if self.offers("skill") {
            theirs.extend(THEIR_SKILLS);
        }
        if self.offers("execute") && self.groups().iter().any(|g| g.name == SCHEDULES) {
            theirs.extend(THEIR_SCHEDULES);
        }
        theirs
    }

    /// The groups of tools a script run with `execute` can call.
    fn groups(&self) -> Vec<crate::codemode::Namespace> {
        self.turn
            .code
            .as_ref()
            .map(|catalog| catalog.namespaces())
            .unwrap_or_default()
    }

    /// What Claude Code is told of these tools before it has looked any of
    /// them up: what each is for, and the skills, agents and groups of
    /// tools there are.
    fn instructions(&self) -> String {
        let mut text = "Harlo, the app this session runs in, offers these tools. Use them for \
            what they cover: the person sees their work in Harlo."
            .to_owned();
        for tool in &self.tools {
            let name = tool["name"].as_str().unwrap_or_default();
            let what = opening(tool["description"].as_str().unwrap_or_default());
            let _ = write!(text, "\n- {name}: {what}");
            match name {
                "skill" => {
                    for skill in self.turn.skills.iter().filter(|s| s.offered()) {
                        let about = skill.description.as_deref().unwrap_or_default();
                        let about: String = about.chars().take(SKILL_SAID).collect();
                        let _ = write!(text, "\n  - {}: {about}", skill.id);
                    }
                }
                "subagent" => {
                    let agents: Vec<&str> = self
                        .turn
                        .subagent_agents
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect();
                    let _ = write!(text, " Agents: {}.", agents.join(", "));
                }
                "execute" => {
                    text.push_str(" What it reaches:");
                    for group in self.groups() {
                        let about = opening(&group.description);
                        let _ = write!(text, "\n  - {}: {about}", group.name);
                    }
                }
                _ => {}
            }
        }
        text
    }

    /// The tools, as a tool server lists them.
    fn listed(&self) -> Value {
        let tools: Vec<Value> = self
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool["name"], "description": tool["description"],
                    "inputSchema": tool["parameters"],
                })
            })
            .collect();
        json!({ "tools": tools })
    }

    /// Answers Claude Code's message `message` to the server, which isn't
    /// a call of a tool; `None` for one that takes no answer.
    pub(super) fn answer(&self, message: &Value) -> Option<Value> {
        let id = message.get("id")?;
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": message["params"]["protocolVersion"],
                "capabilities": { "tools": {} },
                "serverInfo": { "name": SERVER, "version": env!("CARGO_PKG_VERSION") },
                "instructions": self.instructions(),
            }),
            "tools/list" => self.listed(),
            "ping" => json!({}),
            other => {
                return Some(json!({ "jsonrpc": "2.0", "id": id, "error": {
                    "code": -32601, "message": format!("Harlo's tools don't answer {other}."),
                } }));
            }
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    /// The call a `tools/call` message asks for: the tool by Harlo's name,
    /// its input as Harlo's tool takes it, and Claude Code's ID for the
    /// call when it says it.
    pub(super) fn asked(message: &Value) -> (String, Map<String, Value>, Option<&str>) {
        let params = &message["params"];
        let input = params["arguments"].as_object().cloned().unwrap_or_default();
        let tool = format!("{PREFIX}{}", params["name"].as_str().unwrap_or_default());
        let (tool, input) = shown(&tool, input);
        let call = params["_meta"]["claudecode/toolUseId"].as_str();
        (tool, input, call)
    }

    /// Runs the call `at` of the tool a `tools/call` message names, as a
    /// turn of Harlo's own would; returns how it ended, the answer to the
    /// message, and whether the turn stops with it.
    pub(super) async fn call(
        &mut self,
        message: &Value,
        at: CallOf<'_>,
        gate: &impl Gate,
        stop: &CancellationToken,
    ) -> (ToolState, Value, bool) {
        let offered = message["params"]["name"].as_str().unwrap_or_default();
        let (tool, input, _) = Self::asked(message);
        // Older conversations can still call the original save tool.
        let legacy = offered == "remember" && self.offers("memory_save");
        let (state, halt) = if self.offers(offered) || legacy {
            call_outside(&mut self.turn, &tool, input, at, gate, stop).await
        } else {
            let error = ErrorInfo {
                kind: "tool".to_owned(),
                message: format!("There is no tool called `{offered}`."),
            };
            let state = ToolState::Error {
                input,
                error,
                metadata: Map::new(),
            };
            (state, false)
        };
        let answer = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result(&state) });
        (state, answer, halt)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures_util::future::BoxFuture;

    use super::*;
    use crate::config::{ModelRef, ProviderSpec};
    use crate::question::Asked;
    use crate::skills::Skill;
    use crate::subagent::{Request, Subagents};
    use crate::turn::{Answer, Ask};

    /// Lets every call run.
    struct Person;

    impl Gate for Person {
        fn ask(&self, _ask: Ask) -> impl Future<Output = Answer> + Send {
            std::future::ready(Answer::Once)
        }

        fn question(&self, _asked: Asked) -> impl Future<Output = Option<Vec<Vec<String>>>> + Send {
            std::future::ready(None)
        }
    }

    /// Starts every child as `ses_child`.
    #[derive(Debug)]
    struct Children;

    impl Subagents for Children {
        fn start<'a>(
            &'a self,
            _message: &'a str,
            _call: &'a str,
            _request: Request,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(std::future::ready(Ok("ses_child".to_owned())))
        }
    }

    /// A turn with a todo list, one skill and one agent to hand tasks to.
    fn turn() -> Turn {
        Turn {
            cwd: "/p".into(),
            agent: "build".into(),
            model: ModelRef {
                provider: "claude-agent".into(),
                model: "opus".into(),
                variant: None,
            },
            access: None,
            provider: ProviderSpec {
                id: "claude-agent".into(),
                name: "Claude Agent".into(),
                base_url: String::new(),
                api_key: None,
                models: Vec::new(),
                wire: crate::catalog::Wire::Chat,
                system_first: false,
                secrets: None,
            },
            system: String::new(),
            rules: Vec::new(),
            history: Vec::new(),
            shadow: None,
            memory: None,
            steering: None,
            files: None,
            jobs: None,
            code: None,
            script_tools: false,
            outline: false,
            progress_updates: false,
            search: None,
            subagents: Some(Arc::new(Children)),
            subagent_agents: vec![("explore".to_owned(), "Finds things.".to_owned())],
            todo: true,
            skills: vec![Skill {
                id: "release".to_owned(),
                name: "release".to_owned(),
                description: Some("Cuts a release.".to_owned()),
                path: "/p/.harlo/skills/release/SKILL.md".into(),
                content: "Tag it, then build it.".to_owned(),
                autoinvoke: true,
            }],
            compact_at: None,
            sealed: Vec::new(),
            sandbox: None,
            hidden_desktop: None,
        }
    }

    /// A catalog of Harlo's schedules alone.
    #[derive(Debug)]
    struct Schedules;

    impl crate::codemode::Catalog for Schedules {
        fn namespaces(&self) -> Vec<crate::codemode::Namespace> {
            vec![crate::codemode::Namespace {
                name: "automation".to_owned(),
                description: "Prompts this server runs on a schedule. More.".to_owned(),
                tools: Vec::new(),
            }]
        }

        fn call<'a>(
            &'a self,
            _namespace: &'a str,
            _tool: &'a str,
            _args: Value,
        ) -> crate::codemode::Answer<'a> {
            Box::pin(std::future::ready(Ok(Value::Null)))
        }
    }

    #[test]
    fn harlos_schedules_stand_in_for_claude_codes_own() {
        let mut turn = turn();
        turn.code = Some(Arc::new(Schedules));
        let own = Own::new(turn).expect("tools");
        assert!(own.offers("execute"));
        let replaced = own.replaced();
        for theirs in ["CronCreate", "CronDelete", "CronList"] {
            assert!(replaced.contains(&theirs), "{replaced:?}");
        }
        let told = own.instructions();
        assert!(
            told.contains(
                "What it reaches:\n  - automation: Prompts this server runs on a schedule."
            ),
            "{told}"
        );
    }

    /// A message asking the server to call `tool` with `arguments`.
    fn calling(tool: &str, arguments: &Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call",
                "params": { "name": tool, "arguments": arguments } })
    }

    #[test]
    fn claude_code_is_offered_what_it_has_none_of_its_own_for() {
        let own = Own::new(turn()).expect("tools");
        let listed = own
            .answer(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
            .expect("an answer");
        let tools = listed["result"]["tools"].as_array().expect("tools");
        let mut names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        names.sort_unstable();
        // (Files, commands and the web are its own; no jobs, no memory here.)
        assert_eq!(names, ["skill", "subagent", "todowrite"]);
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
        // Its own subagents and skills make way for Harlo's.
        assert_eq!(own.replaced(), ["Task", "Agent", "TaskStop", "Skill"]);
        assert!(!own.runs_background());
        // It's told what there is before it looks a tool up.
        let begun = own
            .answer(&json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
                             "params": { "protocolVersion": "2025-06-18" } }))
            .expect("an answer");
        assert_eq!(begun["result"]["protocolVersion"], "2025-06-18");
        let told = begun["result"]["instructions"].as_str().expect("text");
        assert!(
            told.contains("\n- todowrite: Writes the session's todo list"),
            "{told}"
        );
        assert!(told.contains("\n  - release: Cuts a release."), "{told}");
        assert!(told.contains("Agents: explore."), "{told}");
        // A notice takes no answer.
        let notice = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(own.answer(&notice), None);
    }

    #[test]
    fn a_turn_whose_rules_refuse_them_all_offers_nothing() {
        let mut turn = turn();
        turn.todo = false;
        turn.skills.clear();
        turn.subagents = None;
        assert!(Own::new(turn).is_none());
    }

    #[tokio::test]
    async fn a_call_runs_as_harlos_own_tool() {
        let mut own = Own::new(turn()).expect("tools");
        let at = CallOf {
            message: "msg_1",
            call: "toolu_1",
        };
        let stop = CancellationToken::new();
        let todos = json!({ "todos": [{ "content": "Tag it", "status": "in_progress" }] });
        let (state, answer, halt) = own
            .call(&calling("todowrite", &todos), at, &Person, &stop)
            .await;
        assert!(!halt);
        let ToolState::Completed { metadata, .. } = &state else {
            panic!("the list wasn't kept: {state:?}");
        };
        assert_eq!(metadata["todos"][0]["content"], "Tag it");
        assert_eq!(answer["id"], 7);
        assert!(answer["result"]["isError"].is_null(), "{answer}");

        let task = json!({ "agent": "explore", "description": "Find it", "prompt": "Where?" });
        let (state, answer, _) = own
            .call(&calling("subagent", &task), at, &Person, &stop)
            .await;
        let ToolState::Completed { metadata, .. } = &state else {
            panic!("no child was started: {state:?}");
        };
        assert_eq!(metadata["sessionID"], "ses_child");
        let said = answer["result"]["content"][0]["text"]
            .as_str()
            .expect("text");
        assert!(said.contains("ses_child"), "{said}");

        // A tool it has its own of isn't run for it here.
        let (state, answer, _) = own
            .call(
                &calling("read", &json!({ "path": "a.txt" })),
                at,
                &Person,
                &stop,
            )
            .await;
        assert!(matches!(state, ToolState::Error { .. }));
        assert_eq!(answer["result"]["isError"], true);
    }

    #[test]
    fn harlos_tools_are_shown_under_their_own_names() {
        let input = json!({ "command": "npm run dev" })
            .as_object()
            .cloned()
            .expect("an object");
        let (tool, shown_input) = shown("mcp__harlo__background_shell", input.clone());
        assert_eq!(tool, "shell");
        assert_eq!(shown_input["background"], true);
        assert_eq!(shown_input["command"], "npm run dev");
        assert_eq!(shown("mcp__harlo__todowrite", Map::new()).0, "todowrite");
        // Claude Code's own, and another server's, stay as they are.
        assert_eq!(shown("Bash", input.clone()), ("Bash".to_owned(), input));
        assert_eq!(shown("mcp__other__x", Map::new()).0, "mcp__other__x");
    }

    #[test]
    fn a_call_is_read_with_the_id_claude_code_gives_it() {
        let message = json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "background_shell", "arguments": { "command": "make watch" },
            "_meta": { "claudecode/toolUseId": "toolu_1", "progressToken": 4 },
        } });
        let (tool, input, call) = Own::asked(&message);
        assert_eq!(tool, "shell");
        assert_eq!(input["background"], true);
        assert_eq!(call, Some("toolu_1"));
    }

    #[test]
    fn an_answer_goes_back_as_text_and_pictures() {
        let state = ToolState::Completed {
            input: Map::new(),
            content: vec![
                json!({ "type": "text", "text": "A chart." }),
                json!({ "type": "file", "uri": "data:image/png;base64,AAAA", "mime": "image/png", "name": "a.png" }),
                json!({ "type": "file", "uri": "data:application/pdf;base64,BBBB", "mime": "application/pdf" }),
            ],
            metadata: Map::new(),
        };
        assert_eq!(
            result(&state),
            json!({ "content": [
                { "type": "text", "text": "A chart." },
                { "type": "image", "data": "AAAA", "mimeType": "image/png" },
            ] })
        );
        let failed = ToolState::Error {
            input: Map::new(),
            error: ErrorInfo {
                kind: "denied".to_owned(),
                message: "Refused.".to_owned(),
            },
            metadata: Map::new(),
        };
        assert_eq!(result(&failed)["isError"], true);
        assert_eq!(result(&failed)["content"][0]["text"], "Refused.");
    }

    #[test]
    fn a_description_opens_with_its_first_sentence() {
        assert_eq!(
            opening("Writes the list. Keep one.\n\n- Send it."),
            "Writes the list."
        );
        assert_eq!(opening("Loads a skill"), "Loads a skill");
    }
}
