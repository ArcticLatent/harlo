//! Claude Code as a model (Claude Agent).
//!
//! A turn hands the person's message to the `claude` program, which works
//! with its own tools under the person's Claude plan, and its steps come
//! back as the session's.
//!
//! Claude Code asks before acting; each request goes through the turn's
//! permission rules and, when they say ask, to the person. It's set to ask
//! before the calls it would otherwise make unasked too (a command it takes
//! for read-only, a read or a search in its folder), so the rules decide
//! those as well. Its questions reach the person the same way, and their
//! answers go back with the request. Its session continues from turn to
//! turn (`--resume`).
//!
//! A message sent to steer the turn is written to it while it works: it
//! takes the message in after the call it's making, and says so by
//! repeating it (`--replay-user-messages`). One it hadn't taken in when the
//! turn ended is reported, to be said again next time.
//!
//! What Harlo offers a session beyond files, commands and the web (the
//! todo list, subagents, skills, schedules, tool servers, background
//! commands, notes) it gets as tools of Harlo's ([`own`]), which stand in
//! for its own subagents and skills.
//!
//! It can also search the web for a turn on another model, with its own
//! `WebSearch` tool and nothing else.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio_util::sync::CancellationToken;

use crate::config::{ModelRef, ModelSpec};
use crate::message::Message;
use crate::message::{
    Assistant, Cache, ErrorInfo, Part, Snapshot, StepTime, Tokens, ToolState, ToolTime,
};
use crate::question::{Asked, Question};
use crate::rules::{Effect, OUTSIDE, Rule, decide};
use crate::secrets::Vault;
use crate::turn::{Answer, Ask, CallOf, Event, Gate, Outcome, Sink, Steering, Turn, now};
use crate::{Error, id};

mod own;
pub mod project;

use own::Own;

/// The provider ID Claude Code's models are under.
pub const PROVIDER: &str = "claude-agent";

/// One turn for Claude Code.
#[derive(Debug, Clone)]
pub struct ClaudeTurn {
    /// The program to run, usually `claude`.
    pub program: PathBuf,
    /// The folder it works in.
    pub cwd: PathBuf,
    /// The agent the steps are recorded under.
    pub agent: String,
    /// The model, with the effort as its variant.
    pub model: ModelRef,
    /// What to send.
    pub prompt: String,
    /// The pictures and files sent with it, each from [`attached`].
    pub attached: Vec<Value>,
    /// Claude Code's session to continue.
    pub resume: Option<String>,
    /// The permission rules its requests go through, in layers.
    pub rules: Vec<(String, Vec<Rule>)>,
    /// Where it picks up what people send to steer it while it works.
    pub steering: Option<Arc<dyn Steering>>,
    /// Where the folder's files are recorded around a step that changes
    /// them, so the step can be undone; `None` records nothing.
    pub shadow: Option<crate::snapshot::Shadow>,
    /// What's added to Claude Code's own system prompt: the agent's own
    /// prompt and the notes kept for the project. Empty adds nothing.
    pub system: String,
    /// The session's turn as Harlo's own engine would run it, whose tools
    /// Claude Code is offered where it has none of its own for the same
    /// thing; `None` offers none.
    pub own: Option<Turn>,
    /// The context size, in tokens, Claude Code compacts its conversation
    /// at; `None` leaves it to Claude Code's own setting.
    pub compact_at: Option<u64>,
    /// Whether the project's own Claude Code settings are in use.
    pub project: ProjectSettings,
    /// The models whose prices are known, by the names Claude Code gives
    /// them in its messages; a step on any other counts as free.
    pub prices: Vec<ModelSpec>,
}

impl ClaudeTurn {
    /// What keeps secrets out of what Claude Code is given, when they are
    /// hidden.
    fn vault(&self) -> Option<Arc<Vault>> {
        self.own.as_ref()?.provider.secrets.clone()
    }
}

impl ClaudeTurn {
    /// Its permission rules, as they are decided from.
    fn layers(&self) -> Vec<(&str, &[Rule])> {
        self.rules
            .iter()
            .map(|(name, rules)| (name.as_str(), rules.as_slice()))
            .collect()
    }
}

/// Whether Claude Code uses the settings a project brings: see [`project`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectSettings {
    /// It does, as it would by itself.
    Used,
    /// The person hasn't allowed them: it reads the person's own only.
    ///
    /// It then doesn't read the project's instructions, commands, agents
    /// and skills either, so what holds the instructions has to be sent.
    Withheld,
}

impl ProjectSettings {
    /// Has `command` leave the project's settings out, when they are.
    fn hold(self, command: &mut Command) {
        if self == Self::Withheld {
            command.args(["--setting-sources", "user"]);
        }
    }
}

/// How a Claude Code turn went.
#[derive(Debug)]
pub struct Ran {
    /// How it ended.
    pub outcome: Outcome,
    /// Claude Code's session, to continue next time.
    pub session: Option<String>,
    /// Whether it took in what it was sent to begin with.
    pub took_prompt: bool,
    /// The IDs of the steering messages it hadn't taken in when it ended.
    pub unheard: Vec<String>,
    /// The model's context window in tokens, as Claude Code reported it
    /// when the turn ended; `None` when it didn't.
    pub window: Option<u64>,
}

/// How often what steers the turn is looked for while Claude Code works.
///
/// Claude Code takes a message in between two of its calls, so a look a
/// few times a second loses nothing; each look is a lock and no more.
const STEER_EVERY: Duration = Duration::from_millis(400);

/// How long Claude Code has to end once its turn is over, or it was asked
/// to stop, before it's ended with what it runs. It takes a fraction of a
/// second; the turn isn't over for the person until then.
const LEAVES: Duration = Duration::from_secs(3);

/// How long Claude Code has to begin on a steering message it was handed
/// too late for the turn that just ended, before the turn is given up as
/// over. It begins at once; this only bounds a version that never does.
const LATE_STEER: Duration = Duration::from_secs(20);

/// Claude Code's tools it's told to ask about.
///
/// Left to itself it runs a command it takes for read-only, reads and
/// searches the folder it works in, and uses what its own settings allow,
/// without asking anyone: a rule that asks before commands, or refuses a
/// file, would never see those calls.
const ASKED: &[&str] = &[
    "Bash",
    "Read",
    "Glob",
    "Grep",
    "Edit",
    "Write",
    "NotebookEdit",
    "WebFetch",
];

/// Claude Code's tools it's started without, as they come to nothing here.
///
/// Every request carries the description of each tool, and these four were
/// 30% of the text a session opened with (measured 2026-12-24,
/// `tools/bench/HISTORY.md`). A wake-up and a workflow go on
/// after the turn, and Claude Code ends with it; findings are drawn by its
/// own window; and the agents listed are its own, where Harlo's helpers do
/// that work.
const OF_NO_USE: &[&str] = &["ScheduleWakeup", "Workflow", "ReportFindings", "ListAgents"];

/// The settings that have Claude Code ask about [`ASKED`]: what asks comes
/// before what any of its settings files allows.
fn asks() -> String {
    json!({ "permissions": { "ask": ASKED } }).to_string()
}

/// What Claude Code is told where commands and edits run without asking.
///
/// It says something like it to itself in the modes where it asks about
/// nothing, but Harlo never starts it in one: every call goes through
/// Harlo's rules. Untold, it reads and edits a file at a time, and each
/// step sends the whole conversation again (measured 2026-12-24,
/// `tools/bench/HISTORY.md`).
const BY_SHELL: &str = "(A note from Harlo, the app this session runs in, not from the person: \
    commands and edits run without asking here. Work through the Bash tool where that takes \
    fewer steps: read several places with one command, and make several small changes with one \
    short script. Use Edit or Write where a script would be fragile.)";

/// The message that starts `turn`: what the person said, after
/// [`BY_SHELL`] where that holds.
///
/// The note is sent with the message, not in the system prompt: a person
/// can change the session's permissions between turns, and a changed system
/// prompt has the provider read the whole conversation anew. It comes
/// first, as Claude Code looks for a command of its own at the end.
fn opening_message(turn: &ClaudeTurn) -> Value {
    let mut message = said_by_person(&turn.prompt, &turn.attached);
    if crate::rules::edits_by_shell(&turn.layers())
        && let Some(content) = message["message"]["content"].as_array_mut()
    {
        content.insert(0, json!({ "type": "text", "text": BY_SHELL }));
    }
    message
}

/// What Claude Code is told once in a turn, with the first secret replaced.
///
/// Its Edit tool looks for the text to replace before anyone can put a
/// secret in it, so one there is never found.
const SECRETS: &str = "(A note from Harlo, the app this session runs in, not from the person: \
    words like HARLO_SECRET_… stand for secrets kept from you. Write one as it is where the \
    secret belongs, in a file or a command, and the real value is put in. In Edit's old_string \
    one is never found: match the rest of the line, or change the line with a command.)";

/// The name of the callback Claude Code hands each tool's output to before
/// its model reads it.
const AFTER_TOOL: &str = "after-tool";

/// How long, in seconds, Claude Code waits for that callback: past it the
/// model would read the output as it is, and the answer can wait behind a
/// question to the person.
const AFTER_TOOL_WAIT: u32 = 7 * 24 * 60 * 60;

/// The request that has Claude Code hand over what each tool returned.
fn hand_over_results() -> Value {
    json!({ "type": "control_request", "request_id": "harlo-hooks", "request": {
        "subtype": "initialize",
        "hooks": { "PostToolUse": [{
            "matcher": "", "hookCallbackIds": [AFTER_TOOL], "timeout": AFTER_TOOL_WAIT,
        }] },
    } })
}

/// The command that starts Claude Code for `turn`, offered Harlo's tools
/// `own`.
fn command(turn: &ClaudeTurn, own: Option<&Own>) -> Command {
    let mut command = Command::new(&turn.program);
    command.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        // (Only these say how much a message came to: see `counted`.)
        "--include-partial-messages",
        "--replay-user-messages",
        "--permission-prompt-tool",
        "stdio",
        "--settings",
        &asks(),
        "--model",
        &turn.model.model,
    ]);
    turn.project.hold(&mut command);
    if let Some(effort) = &turn.model.variant {
        command.args(["--effort", effort]);
    }
    if let Some(session) = &turn.resume {
        command.args(["--resume", session]);
    }
    if !turn.system.is_empty() {
        command.args(["--append-system-prompt", &turn.system]);
    }
    command
        .arg("--disallowedTools")
        .args(OF_NO_USE)
        .args(own.map(Own::replaced).unwrap_or_default());
    if let Some(own) = own {
        command.args(["--mcp-config", &Own::servers()]);
        if own.runs_background() {
            command.env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1");
        }
    }
    // (Over its own settings, where its `/autocompact` keeps a window.)
    if let Some(window) = turn.compact_at {
        command.env("CLAUDE_CODE_AUTO_COMPACT_WINDOW", window.to_string());
    }
    command
        .current_dir(&turn.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // (A group of its own, so what it runs can be stopped with it.)
    #[cfg(unix)]
    command.process_group(0);
    command
}

/// A permission request as the engine names it: the action and what it
/// acts on, a file by where it is, links followed.
fn action_of(cwd: &Path, tool: &str, input: &Value) -> (String, String) {
    let path = |key: &str| {
        let named = input[key].as_str().unwrap_or_default();
        crate::tools::place(named, cwd).shown
    };
    match tool {
        "Bash" => (
            "shell".to_owned(),
            input["command"].as_str().unwrap_or_default().to_owned(),
        ),
        "Edit" | "Write" | "MultiEdit" => ("edit".to_owned(), path("file_path")),
        "NotebookEdit" => ("edit".to_owned(), path("notebook_path")),
        "Read" => ("read".to_owned(), path("file_path")),
        "Glob" | "Grep" => (
            tool.to_lowercase(),
            input["pattern"].as_str().unwrap_or_default().to_owned(),
        ),
        "WebFetch" => (
            "webfetch".to_owned(),
            input["url"].as_str().unwrap_or_default().to_owned(),
        ),
        "WebSearch" => (
            "websearch".to_owned(),
            input["query"].as_str().unwrap_or_default().to_owned(),
        ),
        other => (other.to_owned(), "*".to_owned()),
    }
}

/// Everything a request is decided as, in the order it's decided: each an
/// action and the names of what it acts on, the strictest deciding.
///
/// A file outside the folder the turn works in is first decided as
/// reaching outside it, by its real path, as the engine's own file tools
/// are; then comes the request's own action. A file named by a link has
/// that name too.
fn decided_as(cwd: &Path, tool: &str, input: &Value) -> Vec<(String, Vec<String>)> {
    let file = match tool {
        "Read" | "Edit" | "Write" | "MultiEdit" => input["file_path"].as_str(),
        "NotebookEdit" => input["notebook_path"].as_str(),
        "Glob" | "Grep" => input["path"].as_str(),
        _ => None,
    };
    let mut all = Vec::new();
    if let Some(file) = file.filter(|f| !f.is_empty()) {
        let real = crate::tools::real_path(&cwd.join(file));
        if !real.starts_with(crate::tools::real_path(cwd)) {
            let searched = matches!(tool, "Glob" | "Grep") && real.is_dir();
            let resource = if searched {
                format!("{}/*", real.display())
            } else {
                real.display().to_string()
            };
            all.push((OUTSIDE.to_owned(), vec![resource]));
        }
    }
    let (action, resource) = action_of(cwd, tool, input);
    let link = file
        .filter(|_| !matches!(tool, "Glob" | "Grep"))
        .and_then(|file| crate::tools::place(file, cwd).link);
    all.push((action, std::iter::once(resource).chain(link).collect()));
    all
}

/// Claude Code's tool for asking the person.
const QUESTION_TOOL: &str = "AskUserQuestion";

/// The questions in a call of Claude Code's question tool.
///
/// They read as the engine's own do, except that picking several is
/// `multiSelect`.
fn questions_of(input: &Value) -> Result<Vec<Question>, String> {
    let none = Map::new();
    let mut questions = crate::question::parse(input.as_object().unwrap_or(&none))?;
    for (question, asked) in questions
        .iter_mut()
        .zip(input["questions"].as_array().into_iter().flatten())
    {
        question.multiple = asked["multiSelect"].as_bool().unwrap_or(question.multiple);
    }
    Ok(questions)
}

/// The question tool's input with the person's answers, as Claude Code
/// reads them: `answers`, each question's text with the labels chosen,
/// several joined by commas.
fn answered_input(input: &Value, questions: &[Question], answers: &[Vec<String>]) -> Value {
    let chosen: Map<String, Value> = questions
        .iter()
        .zip(answers)
        .map(|(q, a)| (q.question.clone(), Value::String(a.join(", "))))
        .collect();
    let mut input = input.as_object().cloned().unwrap_or_default();
    input.insert("answers".to_owned(), Value::Object(chosen));
    Value::Object(input)
}

/// What asking about a call came to, kept until Claude Code reports how
/// the call ended: it says only that the call failed, not who refused it.
enum Decided {
    /// The person declined it, with what they said.
    Declined(Option<String>),
    /// A rule refused it, with the refusal as the model reads it.
    Denied(String),
    /// The person answered its questions: the picks for each.
    Answered(Vec<Vec<String>>),
}

impl Decided {
    /// The error a refused call ends with; `None` for an answered one.
    fn refusal(&self) -> Option<ErrorInfo> {
        let (kind, message) = match self {
            Self::Declined(said) => ("rejected", declined(said.as_deref())),
            Self::Denied(said) => ("denied", said.clone()),
            Self::Answered(_) => return None,
        };
        Some(ErrorInfo {
            kind: kind.to_owned(),
            message,
        })
    }
}

/// What the model is told of a call the person declined, with what they
/// `said` if anything.
fn declined(said: Option<&str>) -> String {
    said.map_or_else(
        || "The person declined this call.".to_owned(),
        |said| format!("The person declined this call and said: {said}"),
    )
}

/// A failed call's words without the tags Claude Code wraps them in.
fn error_text(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("<tool_use_error>")
        .and_then(|inner| inner.strip_suffix("</tool_use_error>"))
        .map_or(text, str::trim)
}

/// The text of a tool result's content.
fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The step under way, and what's known of it.
struct Step {
    assistant: Assistant,
    /// Claude Code's ID for the model message it stands for.
    claude: String,
    /// The folder's files as its first call that changes them found them.
    start: Option<String>,
    /// The files its calls were let write, relative to the folder.
    files: Vec<String>,
    /// The model that answered, by the name its maker gives it.
    model: String,
    /// The tokens written to the cache to be kept an hour.
    kept_long: u64,
}

impl Step {
    /// Takes in what Claude Code's `message` says the step used, and what
    /// that costs at `prices`.
    fn count(&mut self, message: &Value, prices: &[ModelSpec]) {
        let usage = &message["usage"];
        let number = |k: &str| usage[k].as_u64().unwrap_or(0);
        self.assistant.tokens = Tokens {
            input: number("input_tokens"),
            output: number("output_tokens"),
            reasoning: 0,
            cache: Cache {
                read: number("cache_read_input_tokens"),
                write: number("cache_creation_input_tokens"),
            },
        };
        message["model"]
            .as_str()
            .unwrap_or_default()
            .clone_into(&mut self.model);
        self.kept_long = usage["cache_creation"]["ephemeral_1h_input_tokens"]
            .as_u64()
            .unwrap_or(0);
        self.assistant.cost = cost(prices, &self.model, &self.assistant.tokens, self.kept_long);
    }
}

/// What a step of `model` that used `tokens` costs at `prices`, `kept_long`
/// of those it wrote to the cache kept there an hour; nothing when its
/// price isn't known.
fn cost(prices: &[ModelSpec], model: &str, tokens: &Tokens, kept_long: u64) -> f64 {
    let spec = prices.iter().find(|spec| spec.id == model);
    let Some(price) = spec.and_then(|spec| spec.price_for(tokens)) else {
        return 0.0;
    };
    // (A price list has what a cache entry of five minutes costs; one of an
    // hour costs twice what the input does.)
    let long = Tokens {
        input: kept_long.saturating_mul(2),
        ..Tokens::default()
    };
    let mut rest = *tokens;
    rest.cache.write = rest.cache.write.saturating_sub(kept_long);
    price.of(&rest) + price.of(&long)
}

/// Whether Claude Code's tool `tool` leaves the folder's files as they
/// are, so there's nothing of it to undo.
fn only_looks(tool: &str) -> bool {
    if let Some(own) = own::name(tool) {
        return crate::tools::only_looks(own);
    }
    matches!(
        tool,
        "Read"
            | "Glob"
            | "Grep"
            | "WebFetch"
            | "WebSearch"
            | "AskUserQuestion"
            | "TodoWrite"
            | "ToolSearch"
            | "ListAgents"
    )
}

/// What a run keeps while it reads Claude Code's output.
struct Reading<'a, S: Sink> {
    turn: &'a ClaudeTurn,
    sink: &'a S,
    /// Harlo's tools, when it's offered them.
    own: Option<Own>,
    step: Option<Step>,
    /// Claude Code's ID for the model message it's reporting piece by
    /// piece; `None` before the first.
    streaming: Option<String>,
    session: Option<String>,
    /// Actions allowed from now on in this run (answered "always").
    always: Vec<(String, Vec<String>)>,
    /// What asking about a call came to, by the call's ID, until the call
    /// ends.
    decided: HashMap<String, Decided>,
    /// Whether Claude Code repeats what it takes in, which a version
    /// before `--replay-user-messages` doesn't.
    replays: bool,
    /// Whether it took in the turn's first message.
    took_prompt: bool,
    /// The steering messages written to it and not yet taken in, by ID.
    steers: VecDeque<String>,
    /// Since when it's waited on to begin a turn for a late steering
    /// message.
    waiting: Option<tokio::time::Instant>,
    /// The model's context window, from the last result.
    window: Option<u64>,
    /// Keeps secrets out of what Claude Code is given; none gives it
    /// everything as it is.
    secrets: Option<Arc<Vault>>,
    /// The words of the secrets its model wrote itself this turn, which are
    /// left as it wrote them.
    said: HashSet<String>,
    /// Whether it was told what the words are.
    told: bool,
}

impl<'a, S: Sink> Reading<'a, S> {
    /// A run of `turn` that hasn't said anything yet.
    fn new(
        turn: &'a ClaudeTurn,
        sink: &'a S,
        own: Option<Own>,
        secrets: Option<Arc<Vault>>,
    ) -> Self {
        Self {
            turn,
            sink,
            own,
            step: None,
            streaming: None,
            session: turn.resume.clone(),
            always: Vec::new(),
            decided: HashMap::new(),
            replays: false,
            took_prompt: false,
            steers: VecDeque::new(),
            waiting: None,
            window: None,
            secrets,
            said: HashSet::new(),
            told: false,
        }
    }

    /// `message` from the person without its secrets, with what stands for
    /// them explained the first time.
    fn without_secrets(&mut self, mut message: Value) -> Value {
        if let Some(vault) = &self.secrets
            && vault.hide_in(&mut message["message"]["content"], &self.said)
            && !std::mem::replace(&mut self.told, true)
            && let Some(content) = message["message"]["content"].as_array_mut()
        {
            // (Before the rest, as with `BY_SHELL`.)
            content.insert(0, json!({ "type": "text", "text": SECRETS }));
        }
        message
    }

    /// What Claude Code's model is to read of what a tool returned, `event`
    /// saying what that was: nothing said leaves it as it is.
    fn after_tool(&mut self, event: &Value) -> Value {
        let mut output = event["tool_response"].clone();
        let hidden = self
            .secrets
            .as_ref()
            .is_some_and(|vault| vault.hide_in(&mut output, &self.said));
        if !hidden {
            return json!({});
        }
        let mut said = json!({ "hookEventName": "PostToolUse", "updatedToolOutput": output });
        if !std::mem::replace(&mut self.told, true) {
            said["additionalContext"] = json!(SECRETS);
        }
        json!({ "hookSpecificOutput": said })
    }

    /// The answer that lets Claude Code call `tool` with `input`, with the
    /// secrets in place of their words; or that tells its model why one
    /// can't be put in.
    fn let_through(&mut self, tool: &str, call: &str, input: &Value) -> Value {
        let history = self.own.as_ref().map(Own::history).unwrap_or_default();
        let handed = match &self.secrets {
            Some(vault) => vault.handing(tool, input, history),
            None => Ok(None),
        };
        match handed {
            Ok(revealed) => json!({
                "behavior": "allow", "updatedInput": revealed.as_ref().unwrap_or(input),
            }),
            Err(why) => {
                let said = why.to_string();
                self.decided
                    .insert(call.to_owned(), Decided::Denied(said.clone()));
                json!({ "behavior": "deny", "message": said })
            }
        }
    }
    /// Writes what people sent to steer the turn to Claude Code, which
    /// takes each in after the call it's making.
    async fn steer(&mut self, stdin: &mut ChildStdin) {
        let steers = self
            .turn
            .steering
            .as_ref()
            .map(|s| s.take())
            .unwrap_or_default();
        for message in steers {
            let (id, said) = match &message {
                Message::User {
                    id,
                    text,
                    skills,
                    files,
                    ..
                } => {
                    // (A skill loaded with it is read before its text.)
                    let mut whole: String = skills.iter().map(|s| s.text.as_str()).collect();
                    whole.push_str(text);
                    let with: Vec<Value> = files.iter().filter_map(attached).collect();
                    (id, said_by_person(&whole, &with))
                }
                Message::Synthetic { id, text, .. } => (id, said_by_person(text, &[])),
                _ => continue,
            };
            let said = self.without_secrets(said);
            if send(stdin, &said).await.is_ok() {
                self.steers.push_back(id.clone());
            }
        }
    }

    /// The step for Claude Code's message `claude`, started if new.
    fn step_for(&mut self, claude: &str) -> &mut Step {
        if self.step.as_ref().is_some_and(|s| s.claude != claude) {
            self.end_step(None);
        }
        let (sink, turn) = (self.sink, self.turn);
        self.step.get_or_insert_with(|| {
            let message = id::ascending_id("msg");
            let created = now();
            sink.emit(Event::StepStarted {
                message: message.clone(),
                agent: turn.agent.clone(),
                model: turn.model.clone(),
                time: created,
            });
            sink.emit(Event::FirstToken {
                message: message.clone(),
            });
            Step {
                assistant: Assistant {
                    id: message,
                    time: StepTime {
                        created,
                        first_token: Some(created),
                        ..StepTime::default()
                    },
                    agent: turn.agent.clone(),
                    model: turn.model.clone(),
                    content: Vec::new(),
                    finish: None,
                    raw_finish: None,
                    cost: 0.0,
                    tokens: Tokens::default(),
                    error: None,
                    snapshot: None,
                },
                claude: claude.to_owned(),
                start: None,
                files: Vec::new(),
                model: String::new(),
                kept_long: 0,
            }
        })
    }

    /// Records the folder's files before the step under way first changes
    /// them, and notes the file `tool` is about to write.
    ///
    /// Claude Code asks before every call that changes something, and runs
    /// it only once answered: recorded here, the files are as the call
    /// finds them.
    async fn before_change(&mut self, tool: &str, input: &Value) {
        let (Some(shadow), Some(step)) = (&self.turn.shadow, self.step.as_mut()) else {
            return;
        };
        if only_looks(tool) {
            return;
        }
        if step.start.is_none() {
            step.start = track(shadow).await;
        }
        let (action, file) = action_of(&self.turn.cwd, tool, input);
        if action == "edit" && !step.files.contains(&file) {
            step.files.push(file);
        }
    }

    /// Ends the step under way, failed with `error` when given, with the
    /// folder's files recorded as it leaves them when it changed them.
    async fn close(&mut self, error: Option<ErrorInfo>) {
        if let (Some(shadow), Some(step)) = (&self.turn.shadow, self.step.as_mut())
            && let Some(start) = step.start.take()
        {
            step.assistant.snapshot = Some(Snapshot {
                start: Some(start),
                end: track(shadow).await,
                files: std::mem::take(&mut step.files),
            });
        }
        self.end_step(error);
    }

    /// Ends the step under way, failed with `error` when given.
    fn end_step(&mut self, error: Option<ErrorInfo>) {
        let Some(mut step) = self.step.take() else {
            return;
        };
        let at = now();
        let failed = error.is_some();
        let assistant = &mut step.assistant;
        for part in &mut assistant.content {
            if let Part::Tool {
                id, state, time, ..
            } = part
                && matches!(state, ToolState::Running { .. })
            {
                // (Declined without a reason, the turn stops before
                // Claude Code reports the call.)
                let refused = self.decided.remove(id).and_then(|d| d.refusal());
                *state = ToolState::Error {
                    input: state.input().clone(),
                    error: refused.unwrap_or_else(|| ErrorInfo {
                        kind: "aborted".to_owned(),
                        message: "It ended before the call did.".to_owned(),
                    }),
                    metadata: Map::new(),
                };
                time.completed = Some(at);
            }
        }
        let called = assistant
            .content
            .iter()
            .any(|p| matches!(p, Part::Tool { .. }));
        assistant.finish = Some(
            if failed {
                "error"
            } else if called {
                "tool-calls"
            } else {
                "stop"
            }
            .to_owned(),
        );
        assistant.error = error;
        assistant.time.streamed.get_or_insert(at);
        assistant.time.completed = Some(at);
        self.sink.emit(Event::StepEnded {
            step: Box::new(step.assistant),
        });
    }

    /// Takes a piece of a model message, for the count at the message's end.
    ///
    /// Each block Claude Code reports of a message carries the count as it
    /// stood when the message began, with next to none of its output. What
    /// it came to is said once, after its last block.
    fn counted(&mut self, piece: &Value) {
        match piece["type"].as_str() {
            Some("message_start") => {
                self.streaming = piece["message"]["id"].as_str().map(str::to_owned);
            }
            Some("message_delta") => {
                let usage = &piece["usage"];
                let streaming = self.streaming.as_deref();
                if let Some(step) = self
                    .step
                    .as_mut()
                    .filter(|s| Some(s.claude.as_str()) == streaming)
                    && let Some(output) = usage["output_tokens"].as_u64()
                {
                    let assistant = &mut step.assistant;
                    assistant.tokens.output = output;
                    assistant.tokens.reasoning = usage["output_tokens_details"]["thinking_tokens"]
                        .as_u64()
                        .unwrap_or(0);
                    assistant.cost = cost(
                        &self.turn.prices,
                        &step.model,
                        &assistant.tokens,
                        step.kept_long,
                    );
                }
            }
            _ => {}
        }
    }

    /// Takes a model message from Claude Code.
    fn assistant(&mut self, message: &Value) {
        let claude = message["id"].as_str().unwrap_or_default().to_owned();
        if let Some(vault) = &self.secrets {
            self.said.extend(vault.said_in(&message["content"]));
        }
        let (sink, prices) = (self.sink, &self.turn.prices);
        let step = self.step_for(&claude);
        let id = step.assistant.id.clone();
        if message["usage"].is_object() {
            step.count(message, prices);
        }
        for block in message["content"].as_array().into_iter().flatten() {
            let at = step.assistant.content.len();
            match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default().to_owned();
                    sink.emit(Event::TextStarted {
                        message: id.clone(),
                        at,
                    });
                    sink.emit(Event::TextDelta {
                        message: id.clone(),
                        at,
                        delta: text.clone(),
                    });
                    sink.emit(Event::TextEnded {
                        message: id.clone(),
                        at,
                        text: text.clone(),
                    });
                    step.assistant.content.push(Part::Text { text });
                }
                Some("thinking") => {
                    let text = block["thinking"].as_str().unwrap_or_default().to_owned();
                    sink.emit(Event::ReasoningStarted {
                        message: id.clone(),
                        at,
                    });
                    sink.emit(Event::ReasoningDelta {
                        message: id.clone(),
                        at,
                        delta: text.clone(),
                    });
                    sink.emit(Event::ReasoningEnded {
                        message: id.clone(),
                        at,
                        text: text.clone(),
                    });
                    step.assistant.content.push(Part::Reasoning {
                        text,
                        signature: None,
                    });
                }
                Some("tool_use") => {
                    let call = block["id"].as_str().unwrap_or_default().to_owned();
                    // (One of Harlo's tools is shown as it is in Harlo.)
                    let (name, input) = own::shown(
                        block["name"].as_str().unwrap_or_default(),
                        block["input"].as_object().cloned().unwrap_or_default(),
                    );
                    sink.emit(Event::ToolInputStarted {
                        message: id.clone(),
                        call: call.clone(),
                        name: name.clone(),
                    });
                    sink.emit(Event::ToolInputEnded {
                        message: id.clone(),
                        call: call.clone(),
                        text: Value::Object(input.clone()).to_string(),
                    });
                    sink.emit(Event::ToolCalled {
                        message: id.clone(),
                        call: call.clone(),
                        name: name.clone(),
                        input: input.clone(),
                    });
                    step.assistant.content.push(Part::Tool {
                        id: call,
                        name,
                        state: ToolState::Running {
                            input,
                            metadata: Map::new(),
                        },
                        time: ToolTime {
                            created: now(),
                            ..ToolTime::default()
                        },
                    });
                }
                _ => {}
            }
        }
    }

    /// Takes tool results from Claude Code.
    fn results(&mut self, message: &Value) {
        let Some(step) = self.step.as_mut() else {
            return;
        };
        if step.assistant.time.streamed.is_none() {
            step.assistant.time.streamed = Some(now());
            self.sink.emit(Event::StepStreamed {
                step: Box::new(step.assistant.clone()),
            });
        }
        let message_id = step.assistant.id.clone();
        for block in message["content"].as_array().into_iter().flatten() {
            if block["type"] != "tool_result" {
                continue;
            }
            let call = block["tool_use_id"].as_str().unwrap_or_default();
            let text = result_text(&block["content"]);
            for part in &mut step.assistant.content {
                let Part::Tool {
                    id, state, time, ..
                } = part
                else {
                    continue;
                };
                // (A call of Harlo's own tool ended where it ran, with
                // more than Claude Code repeats of it.)
                if id != call || !matches!(state, ToolState::Running { .. }) {
                    continue;
                }
                let input = state.input().clone();
                let failed = block["is_error"].as_bool() == Some(true);
                *state = match self.decided.remove(call) {
                    Some(decided) if failed => ToolState::Error {
                        input,
                        error: decided.refusal().unwrap_or_else(|| ErrorInfo {
                            kind: "tool".to_owned(),
                            message: error_text(&text).to_owned(),
                        }),
                        metadata: Map::new(),
                    },
                    None if failed => ToolState::Error {
                        input,
                        error: ErrorInfo {
                            kind: "tool".to_owned(),
                            message: error_text(&text).to_owned(),
                        },
                        metadata: Map::new(),
                    },
                    decided => {
                        let mut metadata = Map::new();
                        if let Some(Decided::Answered(answers)) = decided {
                            metadata.insert("answers".to_owned(), json!(answers));
                        }
                        ToolState::Completed {
                            input,
                            content: vec![json!({ "type": "text", "text": text })],
                            metadata,
                        }
                    }
                };
                time.completed = Some(now());
                self.sink.emit(Event::ToolEnded {
                    message: message_id.clone(),
                    call: call.to_owned(),
                    state: state.clone(),
                });
            }
        }
    }

    /// Answers Claude Code's request to use a tool; `None` lets the turn
    /// go on, `Some` stops it.
    async fn permission(
        &mut self,
        request: &Value,
        gate: &impl Gate,
        stop: &CancellationToken,
    ) -> (Value, bool) {
        let tool = request["tool_name"].as_str().unwrap_or_default();
        let input = &request["input"];
        if tool == QUESTION_TOOL {
            return self.question(request, gate, stop).await;
        }
        // (A call of Harlo's own tool is decided where it runs.)
        if self.own.is_some() && own::name(tool).is_some() {
            return (json!({ "behavior": "allow", "updatedInput": input }), false);
        }
        // (The turn outlives this call: its rules are read while the
        // answers kept for the turn change.)
        let turn = self.turn;
        let layers = turn.layers();
        let call = request["tool_use_id"].as_str().unwrap_or_default();
        for (action, resources) in decided_as(&turn.cwd, tool, input) {
            if self.always.contains(&(action.clone(), resources.clone())) {
                continue;
            }
            let strictest = resources
                .iter()
                .map(|resource| (resource, decide(&layers, &action, resource)))
                .max_by_key(|(_, decision)| match decision.effect {
                    Effect::Allow => 0,
                    Effect::Ask => 1,
                    Effect::Deny => 2,
                });
            let Some((resource, decision)) = strictest else {
                continue;
            };
            let why = decision.why();
            match decision.effect {
                Effect::Allow => continue,
                Effect::Deny => {
                    let said = format!("Refused: {action} on {resource} isn't allowed ({why}).");
                    self.decided
                        .insert(call.to_owned(), Decided::Denied(said.clone()));
                    return (json!({ "behavior": "deny", "message": said }), false);
                }
                Effect::Ask => {}
            }
            let message = self
                .step
                .as_ref()
                .map(|s| s.assistant.id.clone())
                .unwrap_or_default();
            let ask = Ask {
                id: id::ascending_id("per"),
                message,
                call: call.to_owned(),
                action: action.clone(),
                resources: resources.clone(),
                save: crate::rules::save_patterns(&action, &resources),
                metadata: input.as_object().cloned().unwrap_or_default(),
                why: format!("Asks because {why}."),
            };
            let answer = tokio::select! {
                a = gate.ask(ask) => a,
                () = stop.cancelled() => Answer::Reject(None),
            };
            match answer {
                // (It has no scripts: allowed for this one call.)
                Answer::Once | Answer::Script => {}
                Answer::Always => self.always.push((action, resources)),
                Answer::Reject(said) => {
                    // Without a reason there's nothing to go on: the turn stops.
                    let stops = said.is_none();
                    let message = declined(said.as_deref());
                    self.decided
                        .insert(call.to_owned(), Decided::Declined(said));
                    let mut answer = json!({ "behavior": "deny", "message": message });
                    if stops {
                        answer["interrupt"] = json!(true);
                    }
                    return (answer, stops);
                }
            }
        }
        (self.let_through(tool, call, input), false)
    }
}

impl<S: Sink> Reading<'_, S> {
    /// Puts Claude Code's questions to the person and answers with their choices.
    ///
    /// Claude Code asks leave for its question tool like for any other, and
    /// reads the answers from the input it's handed back: let through as it
    /// came, the tool reports that nobody chose anything. Dismissed, the turn
    /// stops, as a declined call without a reason does.
    async fn question(
        &mut self,
        request: &Value,
        gate: &impl Gate,
        stop: &CancellationToken,
    ) -> (Value, bool) {
        if crate::rules::unattended_turn(&self.turn.rules) {
            return (
                json!({ "behavior": "deny", "message": crate::turn::UNATTENDED_QUESTION }),
                false,
            );
        }
        let input = &request["input"];
        let questions = match questions_of(input) {
            Ok(questions) => questions,
            Err(said) => return (json!({ "behavior": "deny", "message": said }), false),
        };
        let asked = Asked {
            id: id::ascending_id("frm"),
            message: self
                .step
                .as_ref()
                .map(|s| s.assistant.id.clone())
                .unwrap_or_default(),
            call: request["tool_use_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            questions: questions.clone(),
        };
        let answers = tokio::select! {
            a = gate.question(asked) => a,
            () = stop.cancelled() => None,
        };
        let Some(answers) = answers else {
            return (
                json!({ "behavior": "deny", "message": "The person dismissed this question.",
                        "interrupt": true }),
                true,
            );
        };
        let back = answered_input(input, &questions, &answers);
        if let Some(call) = request["tool_use_id"].as_str() {
            self.decided
                .insert(call.to_owned(), Decided::Answered(answers));
        }
        (json!({ "behavior": "allow", "updatedInput": back }), false)
    }

    /// Answers `message`, which Claude Code sends the server of Harlo's
    /// tools, running the call it asks for; with whether the turn stops:
    /// a person refused the call without a reason.
    async fn served(
        &mut self,
        message: &Value,
        gate: &impl Gate,
        stop: &CancellationToken,
    ) -> (Value, bool) {
        // (A notice takes no answer of its own; its request is still met.)
        let quiet = json!({ "jsonrpc": "2.0", "result": {} });
        if message["method"] != "tools/call" {
            let answer = self.own.as_ref().and_then(|own| own.answer(message));
            return (answer.unwrap_or(quiet), false);
        }
        // The call is the one Claude Code names, or else the last one of
        // this tool still under way.
        let (tool, _, named) = Own::asked(message);
        let under_way = self.step.as_ref();
        let call = named.map(str::to_owned).or_else(|| {
            under_way?
                .assistant
                .content
                .iter()
                .rev()
                .find_map(|p| match p {
                    Part::Tool {
                        id,
                        name,
                        state: ToolState::Running { .. },
                        ..
                    } if *name == tool => Some(id.clone()),
                    _ => None,
                })
        });
        let call = call.unwrap_or_default();
        let message_id = under_way
            .map(|s| s.assistant.id.clone())
            .unwrap_or_default();
        self.began(&call);
        let Some(own) = self.own.as_mut() else {
            return (quiet, false);
        };
        let at = CallOf {
            message: &message_id,
            call: &call,
        };
        let (state, mut answer, halt) = own.call(message, at, gate, stop).await;
        self.ended(&call, &state);
        if let Some(vault) = &self.secrets
            && vault.hide_in(&mut answer["result"]["content"], &self.said)
            && !std::mem::replace(&mut self.told, true)
            && let Some(content) = answer["result"]["content"].as_array_mut()
        {
            content.push(json!({ "type": "text", "text": SECRETS }));
        }
        (answer, halt)
    }

    /// Notes that the step's call `call` began to run.
    fn began(&mut self, call: &str) {
        for part in self.step.iter_mut().flat_map(|s| &mut s.assistant.content) {
            if let Part::Tool { id, time, .. } = part
                && id == call
            {
                time.ran = Some(now());
            }
        }
    }

    /// Ends the step's call `call` as `ended`.
    fn ended(&mut self, call: &str, ended: &ToolState) {
        let Some(step) = self.step.as_mut() else {
            return;
        };
        for part in &mut step.assistant.content {
            if let Part::Tool {
                id, state, time, ..
            } = part
                && id == call
            {
                *state = ended.clone();
                time.completed = Some(now());
                self.sink.emit(Event::ToolEnded {
                    message: step.assistant.id.clone(),
                    call: call.to_owned(),
                    state: ended.clone(),
                });
            }
        }
    }

    /// Takes one event from Claude Code; how the turn ended, once it has.
    async fn take(
        &mut self,
        event: &Value,
        stdin: &mut ChildStdin,
        gate: &impl Gate,
        stop: &CancellationToken,
    ) -> Option<Outcome> {
        match event["type"].as_str() {
            Some("system") => {
                if let Some(session) = event["session_id"].as_str() {
                    self.session = Some(session.to_owned());
                }
            }
            Some("assistant") => {
                // (A version that doesn't repeat messages: it began, so it
                // took the first one in.)
                self.took_prompt = true;
                // Another model message: the step before it is over.
                let claude = event["message"]["id"].as_str().unwrap_or_default();
                if self.step.as_ref().is_some_and(|s| s.claude != claude) {
                    self.close(None).await;
                }
                self.assistant(&event["message"]);
            }
            Some("stream_event") => self.counted(&event["event"]),
            // What it took in, repeated: the turn's first message, then
            // each steering message as it reaches it.
            Some("user") if event["isReplay"] == true => {
                if self.replays {
                    self.steers.pop_front();
                }
                self.replays = true;
                self.took_prompt = true;
            }
            Some("user") => self.results(&event["message"]),
            Some("control_request") if event["request"]["subtype"] == "can_use_tool" => {
                let request = &event["request"];
                // (A call is where Claude Code can be held: it makes its
                // next request once this one ran.)
                if let Some(ended) = crate::turn::out_of_money(gate, stop).await {
                    let answer = json!({ "behavior": "deny", "interrupt": true,
                        "message": "The session is at its spending limit." });
                    let _ = send(stdin, &answered(event, &answer)).await;
                    self.close(None).await;
                    return Some(ended);
                }
                let tool = request["tool_name"].as_str().unwrap_or_default();
                self.before_change(tool, &request["input"]).await;
                let (answer, halt) = self.permission(request, gate, stop).await;
                if send(stdin, &answered(event, &answer)).await.is_err() || halt {
                    self.close(None).await;
                    return Some(Outcome::Interrupted);
                }
            }
            Some("control_request")
                if event["request"]["subtype"] == "mcp_message" && self.own.is_some() =>
            {
                let (answer, halt) = self.served(&event["request"]["message"], gate, stop).await;
                let answer = json!({ "mcp_response": answer });
                if send(stdin, &answered(event, &answer)).await.is_err() || halt {
                    self.close(None).await;
                    return Some(Outcome::Interrupted);
                }
            }
            Some("control_request")
                if event["request"]["subtype"] == "hook_callback"
                    && event["request"]["callback_id"] == AFTER_TOOL =>
            {
                let answer = self.after_tool(&event["request"]["input"]);
                let _ = send(stdin, &answered(event, &answer)).await;
            }
            Some("control_request") => {
                let reply = json!({ "type": "control_response", "response": {
                    "subtype": "error", "request_id": event["request_id"],
                    "error": "Harlo doesn't answer this request.",
                } });
                let _ = send(stdin, &reply).await;
            }
            Some("result") => {
                if let Some(session) = event["session_id"].as_str() {
                    self.session = Some(session.to_owned());
                }
                self.window = context_window(&event["modelUsage"]).or(self.window);
                let error = event["is_error"].as_bool() == Some(true)
                    || event["subtype"].as_str().is_some_and(|s| s != "success");
                if error {
                    let why = event["result"]
                        .as_str()
                        .or_else(|| event["subtype"].as_str())
                        .unwrap_or("Claude Code failed.")
                        .to_owned();
                    self.close(Some(ErrorInfo {
                        kind: "provider".to_owned(),
                        message: why.clone(),
                    }))
                    .await;
                    return Some(Outcome::Failed(Error::provider(why)));
                }
                self.close(None).await;
                // A steering message it hasn't taken in gets a turn of its
                // own, which begins at once.
                if self.replays && !self.steers.is_empty() {
                    self.waiting = Some(tokio::time::Instant::now() + LATE_STEER);
                    return None;
                }
                return Some(Outcome::Succeeded);
            }
            _ => {}
        }
        None
    }
}

/// The reply that answers Claude Code's request `event` with `answer`.
fn answered(event: &Value, answer: &Value) -> Value {
    json!({ "type": "control_response", "response": {
        "subtype": "success", "request_id": event["request_id"], "response": answer,
    } })
}

/// How long a short answer may take.
const ANSWER_TIME: Duration = Duration::from_secs(30);

/// How long writing a summary of a conversation may take.
const SUMMARY_TIME: Duration = Duration::from_secs(300);

/// What Claude Code is told when it summarizes a conversation it's handed
/// as text.
const SUMMARY_PROMPT: &str = "You write summaries of conversations between a person and a \
                              coding agent, for the agent that carries on the work.";

/// One request to Claude Code that leaves nothing behind: it's offered no
/// tools, and its session isn't saved.
struct Once<'a> {
    program: &'a Path,
    model: &'a str,
    /// Instructions in place of Claude Code's own.
    system: Option<&'a str>,
    /// The session of its own to answer from.
    resume: Option<&'a str>,
    /// The folder it runs in: the one its session was made in.
    cwd: PathBuf,
    /// Whether the settings of the project there are in use.
    project: ProjectSettings,
    /// How long it may take.
    limit: Duration,
}

impl Once<'_> {
    /// Asks `prompt` and returns the answer.
    ///
    /// # Errors
    ///
    /// When Claude Code can't be started, fails, answers nothing, takes
    /// longer than allowed or is stopped.
    async fn ask(&self, prompt: &str, stop: &CancellationToken) -> Result<String, String> {
        let program = self.program;
        let mut command = Command::new(program);
        command
            .args(["-p", "--output-format", "json", "--model", self.model])
            .args(["--tools", "", "--no-session-persistence"]);
        self.project.hold(&mut command);
        if let Some(system) = self.system {
            command.args(["--system-prompt", system]);
        }
        if let Some(session) = self.resume {
            command.args(["--resume", session]);
        }
        let mut child = command
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("Couldn't start Claude Code ({}): {e}", program.display()))?;
        let Some(mut stdin) = child.stdin.take() else {
            return Err("Claude Code's pipes didn't open.".to_owned());
        };
        let read = async move {
            stdin
                .write_all(prompt.as_bytes())
                .await
                .map_err(|e| format!("Claude Code stopped listening: {e}"))?;
            drop(stdin);
            let out = child
                .wait_with_output()
                .await
                .map_err(|e| format!("Claude Code didn't finish: {e}"))?;
            let said: Value = serde_json::from_slice(&out.stdout)
                .map_err(|e| format!("Claude Code's answer couldn't be read: {e}"))?;
            match said["result"].as_str().map(str::trim) {
                Some(text) if said["is_error"] != true && !text.is_empty() => Ok(text.to_owned()),
                Some(why) if !why.is_empty() => Err(format!("Claude Code couldn't answer: {why}")),
                _ => Err("Claude Code answered nothing.".to_owned()),
            }
        };
        // (Dropped when stopped or late, the request ends with it.)
        tokio::select! {
            done = tokio::time::timeout(self.limit, read) => done.unwrap_or_else(|_| {
                Err(format!("Claude Code didn't answer within {} seconds.", self.limit.as_secs()))
            }),
            () = stop.cancelled() => Err("Stopped.".to_owned()),
        }
    }
}

/// Asks Claude Code (`program`) for one short answer to `prompt`.
///
/// It answers under `system` on its quickest model: no tools, none of its
/// own instructions and no session kept. It's how a session on Claude Code
/// gets its name.
///
/// # Errors
///
/// When Claude Code can't be started, fails, answers nothing or takes over
/// half a minute.
pub async fn answer(program: &Path, system: &str, prompt: &str) -> Result<String, String> {
    let once = Once {
        program,
        model: "haiku",
        system: Some(system),
        resume: None,
        // (Away from the project, whose instructions a name doesn't need.)
        cwd: std::env::temp_dir(),
        project: ProjectSettings::Withheld,
        limit: ANSWER_TIME,
    };
    once.ask(prompt, &CancellationToken::new()).await
}

/// Asks Claude Code (`program`) on `model` for a plain answer to `prompt`
/// under `system`, taking at most `limit`.
///
/// It's offered no tools and runs away from any project, and its session
/// isn't kept: the prompt carries whatever came before.
///
/// # Errors
///
/// When Claude Code can't be started, fails, answers nothing or takes
/// longer than `limit`.
pub async fn answer_on(
    program: &Path,
    model: &ModelRef,
    system: &str,
    prompt: &str,
    limit: Duration,
) -> Result<String, String> {
    let once = Once {
        program,
        model: &model.model,
        system: Some(system),
        resume: None,
        cwd: std::env::temp_dir(),
        project: ProjectSettings::Withheld,
        limit,
    };
    once.ask(prompt, &CancellationToken::new()).await
}

/// Asks Claude Code (`program`) on `model` to answer `prompt` with a
/// summary of a conversation.
///
/// With `resume`, the conversation is the session of its own that it
/// holds, tool calls and all, which it reads from its cache; without, the
/// prompt has to carry the conversation. `cwd` is the folder the session
/// works in, whose project settings are in use as `project` says. The
/// request itself isn't kept in the session.
///
/// # Errors
///
/// When Claude Code can't be started, fails, writes nothing, takes over
/// five minutes or is stopped.
pub async fn summarize(
    program: &Path,
    (cwd, project): (&Path, ProjectSettings),
    model: &ModelRef,
    resume: Option<&str>,
    prompt: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    let once = Once {
        program,
        model: &model.model,
        system: resume.is_none().then_some(SUMMARY_PROMPT),
        resume,
        cwd: cwd.to_path_buf(),
        project,
        limit: SUMMARY_TIME,
    };
    once.ask(prompt, stop).await
}

/// What Claude Code is told when it searches for another model's turn.
const SEARCH_PROMPT: &str = "You are a web search relay. Call the WebSearch tool exactly once, \
                             with the user's message as the query, verbatim. Do not answer from \
                             memory and do not call any other tool.";

/// How long a search may take.
const SEARCH_TIME: std::time::Duration = std::time::Duration::from_secs(60);

/// Searches the web for `query` with Claude Code (`program`): its
/// `WebSearch` tool alone, on its quickest model. It's stopped once the
/// search comes back.
///
/// # Errors
///
/// When Claude Code can't be started, fails, takes over a minute, or
/// ends without searching.
pub async fn search(
    program: &std::path::Path,
    query: &str,
) -> Result<crate::tools::Output, String> {
    let mut child = Command::new(program)
        .args([
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--model",
            "haiku",
            "--system-prompt",
            SEARCH_PROMPT,
            "--tools",
            "WebSearch",
            "--allowedTools",
            "WebSearch",
            "--no-session-persistence",
            // (Everyone can write where it runs.)
            "--setting-sources",
            "user",
        ])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Couldn't start Claude Code ({}): {e}", program.display()))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("Claude Code's pipes didn't open.".to_owned());
    };
    let read = async move {
        stdin
            .write_all(query.as_bytes())
            .await
            .map_err(|e| format!("Claude Code stopped listening: {e}"))?;
        drop(stdin);
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if event["type"] == "user"
                && let Some(results) = event["tool_use_result"]["results"].as_array()
            {
                return Ok(searched(query, results));
            }
            if event["type"] == "result" && event["is_error"] == true {
                let said = event["result"].as_str().unwrap_or("it failed");
                return Err(format!("Claude Code couldn't search: {said}"));
            }
        }
        Err("Claude finished without searching the web.".to_owned())
    };
    tokio::time::timeout(SEARCH_TIME, read)
        .await
        .unwrap_or_else(|_| Err("Claude didn't finish the web search within a minute.".to_owned()))
}

/// The search for `query` as the model reads it, from Claude Code's
/// `WebSearch` results: lists of links, and its notes on them.
fn searched(query: &str, results: &[Value]) -> crate::tools::Output {
    let mut parts: Vec<String> = Vec::new();
    for r in results {
        match r {
            Value::String(text) if !text.trim().is_empty() => parts.push(text.trim().to_owned()),
            _ => parts.extend(
                r["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|link| {
                        let url = link["url"].as_str()?;
                        let title = link["title"]
                            .as_str()
                            .filter(|t| !t.is_empty())
                            .unwrap_or(url);
                        Some(format!("## [{title}]({url})"))
                    }),
            ),
        }
    }
    let text = if parts.is_empty() {
        format!("The search for \"{query}\" found nothing.")
    } else {
        parts.join("\n\n")
    };
    let mut metadata = Map::new();
    metadata.insert("provider".to_owned(), json!(PROVIDER));
    crate::tools::Output {
        text,
        metadata,
        changed: Vec::new(),
        pictures: Vec::new(),
    }
}

/// Writes one line of JSON to Claude Code.
async fn send(stdin: &mut ChildStdin, value: &Value) -> Result<(), Error> {
    let mut line = value.to_string();
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| Error::provider(format!("Claude Code stopped listening: {e}")))
}

/// Runs `turn` through Claude Code, reporting to `sink` and asking
/// `gate`, until it ends or `stop`.
pub async fn run(
    mut turn: ClaudeTurn,
    sink: &impl Sink,
    gate: &impl Gate,
    stop: &CancellationToken,
) -> Ran {
    let unstarted = |outcome, session| Ran {
        outcome,
        session,
        took_prompt: false,
        unheard: Vec::new(),
        window: None,
    };
    let failed = |why: String, session| unstarted(Outcome::Failed(Error::provider(why)), session);
    if let Some(ended) = crate::turn::out_of_money(gate, stop).await {
        return unstarted(ended, turn.resume.clone());
    }
    let secrets = turn.vault();
    if let Some(vault) = &secrets {
        turn.system = vault.hidden(&turn.system).into_owned();
    }
    let own = turn.own.take().and_then(Own::new);
    let mut child = match command(&turn, own.as_ref()).spawn() {
        Ok(child) => child,
        Err(e) => {
            return failed(
                format!(
                    "Couldn't start Claude Code ({}): {e}",
                    turn.program.display()
                ),
                turn.resume.clone(),
            );
        }
    };
    let group = child.id().and_then(|pid| i32::try_from(pid).ok());
    let (Some(mut stdin), Some(stdout), stderr) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return failed("Claude Code's pipes didn't open.".to_owned(), None);
    };
    // What it says on stderr is kept for when it fails.
    let said = tokio::spawn(all_of(stderr));
    let mut reading = Reading::new(&turn, sink, own, secrets);
    let opening = reading.without_secrets(opening_message(&turn));
    let hooks = reading.secrets.is_some().then(hand_over_results);
    for message in hooks.iter().chain([&opening]) {
        if let Err(e) = send(&mut stdin, message).await {
            return failed(e.to_string(), turn.resume.clone());
        }
    }
    let mut lines = BufReader::new(stdout).lines();
    let mut look = tokio::time::interval(STEER_EVERY);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let outcome = loop {
        let late = reading.waiting;
        let line = tokio::select! {
            line = lines.next_line() => line,
            _ = look.tick(), if turn.steering.is_some() => {
                reading.steer(&mut stdin).await;
                continue;
            }
            () = tokio::time::sleep_until(late.unwrap_or_else(tokio::time::Instant::now)),
                if late.is_some() => break Outcome::Succeeded,
            () = stop.cancelled() => {
                crate::tools::shell::ask_to_end(group);
                reading.close(Some(ErrorInfo { kind: "aborted".to_owned(), message: "Stopped.".to_owned() })).await;
                break Outcome::Interrupted;
            }
        };
        let Ok(Some(line)) = line else {
            let _ = child.wait().await;
            let error = ended_early(&said.await.unwrap_or_default());
            reading
                .close(Some(ErrorInfo {
                    kind: "provider".to_owned(),
                    message: error.clone(),
                }))
                .await;
            break Outcome::Failed(Error::provider(error));
        };
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // (It's at work again: on the late steering message.)
        reading.waiting = None;
        if let Some(outcome) = reading.take(&event, &mut stdin, gate, stop).await {
            break outcome;
        }
    };
    // It ends by itself once there's nothing more to hear, and writes down
    // the end of its session first: killed at once, it could lose what the
    // next turn continues from.
    drop(stdin);
    let _ = tokio::time::timeout(LEAVES, child.wait()).await;
    crate::tools::shell::kill_group(group);
    // A version that doesn't say what it took in is taken to have heard
    // what it was sent.
    let unheard = if reading.replays {
        reading.steers.into_iter().collect()
    } else {
        Vec::new()
    };
    Ran {
        outcome,
        session: reading.session,
        took_prompt: reading.took_prompt,
        unheard,
        window: reading.window,
    }
}

/// The context window of the model that held the conversation, from a
/// result's `modelUsage`: the model that read the most, since a turn can
/// also call a smaller one for side work.
fn context_window(usage: &Value) -> Option<u64> {
    let read = |m: &Value| {
        [
            "inputTokens",
            "cacheReadInputTokens",
            "cacheCreationInputTokens",
        ]
        .iter()
        .filter_map(|k| m[k].as_u64())
        .sum::<u64>()
    };
    usage
        .as_object()?
        .values()
        .filter(|m| m["contextWindow"].as_u64().is_some_and(|w| w > 0))
        .max_by_key(|m| read(m))?["contextWindow"]
        .as_u64()
}

/// Everything Claude Code writes on `stderr`, until it closes it.
async fn all_of(stderr: Option<tokio::process::ChildStderr>) -> String {
    let mut text = String::new();
    if let Some(stderr) = stderr {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

/// What to say of a Claude Code that ended before its turn did, from what
/// it wrote on stderr.
fn ended_early(stderr: &str) -> String {
    let last = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("it gave no reason");
    format!("Claude Code ended without finishing: {last}")
}

/// Records the folder's files; `None`, logged, when that fails, and the
/// step simply can't be undone.
async fn track(shadow: &crate::snapshot::Shadow) -> Option<String> {
    match shadow.track().await {
        Ok(id) => Some(id),
        Err(why) => {
            tracing::warn!(name: "snapshot.failed", why, "couldn't record the folder's files");
            None
        }
    }
}

/// A message from the person, as Claude Code reads one: its text, then
/// what was sent with it.
fn said_by_person(text: &str, attached: &[Value]) -> Value {
    let mut content = vec![json!({ "type": "text", "text": text })];
    content.extend(attached.iter().cloned());
    json!({ "type": "user", "session_id": "",
        "message": { "role": "user", "content": content },
        "parent_tool_use_id": null })
}

/// A picture or a file sent with a message, as Claude Code reads one: a
/// picture as an image, text under its name; none for other kinds.
#[must_use]
pub fn attached(file: &crate::attachment::File) -> Option<Value> {
    crate::messages::block(&file.content()?)
}

/// The models Claude Code offers, asked of `program` in `cwd`: ID, name
/// and effort levels.
///
/// # Errors
///
/// When Claude Code can't start or doesn't answer.
pub async fn models(
    program: &std::path::Path,
    cwd: &std::path::Path,
) -> Result<Vec<(String, String, Vec<String>)>, String> {
    let mut child = Command::new(program)
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
        ])
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Couldn't start Claude Code: {e}"))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("Claude Code's pipes didn't open.".to_owned());
    };
    let asked = json!({ "type": "control_request", "request_id": "harlo-models",
                        "request": { "subtype": "initialize" } });
    send(&mut stdin, &asked).await.map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(stdout).lines();
    let answered = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if event["type"] == "control_response"
                && event["response"]["request_id"] == "harlo-models"
            {
                return Some(event["response"]["response"]["models"].clone());
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
    .ok_or_else(|| "Claude Code didn't list its models.".to_owned())?;
    let _ = child.start_kill();
    Ok(answered
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["value"].as_str()?.to_owned();
            let name = m["displayName"].as_str().unwrap_or(&id).to_owned();
            let efforts = m["supportedEffortLevels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e.as_str().map(str::to_owned))
                .collect();
            Some((id, name, efforts))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_costs_what_its_model_does_and_an_hours_cache_twice_the_input() {
        let price = |from, input, cache_write| crate::config::Price {
            from,
            input,
            output: 25.0,
            cache_read: 0.5,
            cache_write,
        };
        let prices = [ModelSpec {
            id: "claude-opus".to_owned(),
            prices: vec![price(None, 5.0, 6.25), price(Some(200_000), 10.0, 12.5)],
            ..ModelSpec::default()
        }];
        let used = |write| Tokens {
            input: 1_000,
            output: 2_000,
            reasoning: 0,
            cache: Cache {
                read: 100_000,
                write,
            },
        };
        // In millionths of a dollar: 5,000 in, 50,000 out, 50,000 read.
        let about = |dollars: f64, millionths: f64| (dollars * 1e6 - millionths).abs() < 1.0;
        let hour = cost(&prices, "claude-opus", &used(10_000), 10_000);
        assert!(about(hour, 105_000.0 + 100_000.0), "{hour}");
        let minutes = cost(&prices, "claude-opus", &used(10_000), 0);
        assert!(about(minutes, 105_000.0 + 62_500.0), "{minutes}");
        // A long context has prices of its own, for all of it.
        let long = cost(&prices, "claude-opus", &used(100_000), 100_000);
        assert!(about(long, 10_000.0 + 100_000.0 + 2_000_000.0), "{long}");
        let unknown = cost(&prices, "claude-else", &used(10_000), 0);
        assert!(about(unknown, 0.0), "{unknown}");
    }

    /// A chat answer goes to Claude Code on the model asked, with the
    /// instructions given, no tools and no session kept; the prompt goes
    /// in on its input.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_answer_on_a_model_asks_claude_code_with_no_tools() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("scratch");
        let seen = dir.path().join("seen");
        let program = dir.path().join("claude");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\ncat >> '{}'\nprintf '{{\"result\":\" Hello there. \"}}'\n",
                seen.display(),
                seen.display()
            ),
        )
        .expect("stand-in");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))
            .expect("runnable");
        let model = ModelRef {
            provider: PROVIDER.to_owned(),
            model: "sonnet".to_owned(),
            variant: None,
        };
        let answer = answer_on(&program, &model, "Be brief.", "hi", Duration::from_secs(10))
            .await
            .expect("an answer");
        assert_eq!(answer, "Hello there.");
        let seen = std::fs::read_to_string(&seen).expect("what it was asked");
        let lines: Vec<&str> = seen.lines().collect();
        for (flag, value) in [
            ("--model", "sonnet"),
            ("--tools", ""),
            ("--system-prompt", "Be brief."),
        ] {
            let at = lines.iter().position(|l| *l == flag).expect(flag);
            assert_eq!(lines[at + 1], value, "{seen}");
        }
        assert!(lines.contains(&"--no-session-persistence"), "{seen}");
        assert_eq!(lines.last(), Some(&"hi"), "{seen}");
    }

    #[test]
    fn the_context_window_is_the_conversations_models() {
        let usage = json!({
            "claude-haiku": { "inputTokens": 900, "cacheReadInputTokens": 0,
                              "contextWindow": 200_000 },
            "claude-opus": { "inputTokens": 12, "cacheReadInputTokens": 41_000,
                             "cacheCreationInputTokens": 800, "contextWindow": 1_000_000 },
        });
        assert_eq!(context_window(&usage), Some(1_000_000));
        assert_eq!(context_window(&json!({ "m": { "inputTokens": 5 } })), None);
        assert_eq!(context_window(&Value::Null), None);
    }

    #[test]
    fn requests_read_as_actions() {
        let cwd = std::path::Path::new("/p");
        assert_eq!(
            action_of(cwd, "Bash", &json!({ "command": "ls" })),
            ("shell".to_owned(), "ls".to_owned())
        );
        assert_eq!(
            action_of(cwd, "Edit", &json!({ "file_path": "/p/src/a.rs" })),
            ("edit".to_owned(), "src/a.rs".to_owned())
        );
        assert_eq!(
            action_of(cwd, "mcp__x__y", &json!({})),
            ("mcp__x__y".to_owned(), "*".to_owned())
        );
        assert_eq!(
            action_of(
                cwd,
                "NotebookEdit",
                &json!({ "notebook_path": "/p/n.ipynb" })
            ),
            ("edit".to_owned(), "n.ipynb".to_owned())
        );
        assert_eq!(
            result_text(&json!([{ "type": "text", "text": "a" }, { "type": "text", "text": "b" }])),
            "a\nb"
        );
    }

    #[test]
    fn a_file_outside_the_folder_is_decided_as_reaching_outside_first() {
        let dir = tempfile::tempdir().expect("dir");
        let project = dir.path().join("project");
        let other = dir.path().join("other");
        std::fs::create_dir_all(&project).expect("project");
        std::fs::create_dir_all(&other).expect("other");
        std::os::unix::fs::symlink(&other, project.join("link")).expect("link");
        let real = other.canonicalize().expect("real");
        let own = |action: &str, resource: &str| (action.to_owned(), vec![resource.to_owned()]);
        let outside = |resource: String| (OUTSIDE.to_owned(), vec![resource]);

        // Inside the folder: the request's own action alone.
        let inside = project.join("src/a.rs");
        assert_eq!(
            decided_as(&project, "Read", &json!({ "file_path": inside })),
            [own("read", "src/a.rs")]
        );
        assert_eq!(
            decided_as(&project, "Bash", &json!({ "command": "ls" })),
            [own("shell", "ls")]
        );
        assert_eq!(
            decided_as(&project, "Grep", &json!({ "pattern": "x" })),
            [own("grep", "x")]
        );

        // Outside it, by the real path: through a link, and a search of a folder.
        let key = real.join("key");
        assert_eq!(
            decided_as(&project, "Edit", &json!({ "file_path": key })),
            [
                outside(real.join("key").display().to_string()),
                own("edit", &key.display().to_string())
            ]
        );
        // Named by a link, it's also decided by that name.
        let whole = key.display().to_string();
        assert_eq!(
            decided_as(
                &project,
                "Read",
                &json!({ "file_path": project.join("link/key") })
            ),
            [
                outside(whole.clone()),
                ("read".to_owned(), vec![whole, "link/key".to_owned()])
            ]
        );
        assert_eq!(
            decided_as(&project, "Glob", &json!({ "pattern": "*", "path": other }))[0],
            outside(format!("{}/*", real.display()))
        );
    }

    #[test]
    fn a_message_goes_with_its_pictures_and_files() {
        let picture =
            crate::attachment::File::new(&[1, 2], "image/png", json!({"type":"inline"}), None);
        let notes = crate::attachment::File::new(
            b"alpha\n",
            "text/plain",
            json!({"type":"inline"}),
            Some("a.txt".into()),
        );
        let binary = crate::attachment::File::new(&[0xff], "application/zip", json!({}), None);
        let with: Vec<Value> = [picture, notes, binary]
            .iter()
            .filter_map(attached)
            .collect();
        let message = said_by_person("look", &with);
        let content = message["message"]["content"].as_array().expect("blocks");
        assert_eq!(content.len(), 3, "the text, the picture and the file");
        assert_eq!(content[0], json!({ "type": "text", "text": "look" }));
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["source"]["media_type"], "image/png");
        assert_eq!(content[1]["source"]["data"], "AQI=");
        assert_eq!(content[2]["text"], "\n\nAttached file: a.txt\n\nalpha\n");
    }

    #[test]
    fn claude_code_is_set_to_ask_before_what_it_would_run_unasked() {
        let turn = ClaudeTurn {
            program: "claude".into(),
            cwd: "/p".into(),
            agent: "build".into(),
            model: ModelRef {
                provider: PROVIDER.into(),
                model: "opus".into(),
                variant: None,
            },
            prompt: String::new(),
            attached: Vec::new(),
            resume: None,
            rules: Vec::new(),
            steering: None,
            shadow: None,
            system: "Review, don't change.".into(),
            own: None,
            compact_at: None,
            prices: Vec::new(),
            project: ProjectSettings::Used,
        };
        let command = command(&turn, None);
        let args: Vec<_> = command
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let at = args.iter().position(|a| a == "--settings").expect("set");
        let settings: Value = serde_json::from_str(&args[at + 1]).expect("JSON");
        assert_eq!(
            settings["permissions"]["ask"],
            json!([
                "Bash",
                "Read",
                "Glob",
                "Grep",
                "Edit",
                "Write",
                "NotebookEdit",
                "WebFetch"
            ])
        );
        // The agent's own prompt goes with Claude Code's; with none of
        // Harlo's tools to offer, it's started with no server of them.
        let at = args
            .iter()
            .position(|a| a == "--append-system-prompt")
            .expect("its prompt");
        assert_eq!(args[at + 1], "Review, don't change.");
        assert!(!args.iter().any(|a| a == "--mcp-config"), "{args:?}");
        // What comes to nothing here is left out all the same.
        let at = args
            .iter()
            .position(|a| a == "--disallowedTools")
            .expect("left out");
        assert_eq!(args[at + 1..], OF_NO_USE[..], "{args:?}");
        assert!(!args.iter().any(|a| a == "--setting-sources"), "{args:?}");
        // Its own compaction setting stands, unless the model has a window.
        let window = |turn: &ClaudeTurn| {
            super::command(turn, None)
                .as_std()
                .get_envs()
                .find(|(k, _)| *k == "CLAUDE_CODE_AUTO_COMPACT_WINDOW")
                .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(window(&turn), None);
        let turn = ClaudeTurn {
            compact_at: Some(300_000),
            ..turn
        };
        assert_eq!(window(&turn).as_deref(), Some("300000"));
    }

    #[test]
    fn a_refusal_says_who_refused_and_a_failure_loses_its_tags() {
        let declined = Decided::Declined(Some("Not here".to_owned()))
            .refusal()
            .expect("a refusal");
        assert_eq!(declined.kind, "rejected");
        assert_eq!(
            declined.message,
            "The person declined this call and said: Not here"
        );
        let silent = Decided::Declined(None).refusal().expect("a refusal");
        assert_eq!(silent.message, "The person declined this call.");
        let denied = Decided::Denied("Refused: shell on rm isn't allowed.".to_owned())
            .refusal()
            .expect("a refusal");
        assert_eq!(denied.kind, "denied");
        assert!(Decided::Answered(Vec::new()).refusal().is_none());

        assert_eq!(
            error_text("<tool_use_error>File has not been read yet.</tool_use_error>\n"),
            "File has not been read yet."
        );
        assert_eq!(error_text("exit code 2"), "exit code 2");
        assert_eq!(error_text("<tool_use_error>half"), "<tool_use_error>half");
    }

    #[test]
    fn questions_read_and_answers_go_back_by_question() {
        let input = json!({ "questions": [
            { "question": "Which colour?", "header": "Colour", "multiSelect": false,
              "options": [{ "label": "Red" }, { "label": "Blue", "description": "Like the sea" }] },
            { "question": "Which sizes?", "multiSelect": true,
              "options": [{ "label": "S" }, { "label": "L" }] },
        ] });
        let questions = questions_of(&input).expect("questions");
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0].options[1].label, "Blue");
        assert!(!questions[0].multiple);
        assert!(questions[1].multiple, "multiSelect is picking several");

        let answers = [
            vec!["Blue".to_owned()],
            vec!["S".to_owned(), "L".to_owned()],
        ];
        let back = answered_input(&input, &questions, &answers);
        assert_eq!(back["questions"], input["questions"], "the questions stay");
        assert_eq!(
            back["answers"],
            json!({ "Which colour?": "Blue", "Which sizes?": "S, L" })
        );
        questions_of(&json!({ "questions": [] })).expect_err("no question, nothing to ask");
    }
}
