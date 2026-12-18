//! The client's own view of the server's data: sessions, messages, approvals, questions.
//!
//! These types hold what Harlo uses and nothing more. They are built from the
//! wire types, which stay private to this crate, so a wire change
//! shows up here as a compile error instead of rippling into the app.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use serde_json::Value;

use crate::wire as g;

/// The server's version and addresses, from `GET /api/info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    /// What the server is: `Harlo`, or `OpenCode` for a server that speaks
    /// the same API without saying it is Harlo's.
    pub name: String,
    /// Its version, such as `2.3.2`.
    pub version: String,
    /// Addresses the server listens on.
    pub urls: Vec<String>,
    /// The home folder on the server's computer, when it tells it.
    pub home: Option<String>,
    /// Whether it runs sessions in Unattended mode. An older server reads
    /// the mode's rule as one it doesn't know, and keeps asking.
    pub unattended: bool,
}

impl From<g::ServerInfo> for ServerInfo {
    fn from(v: g::ServerInfo) -> Self {
        Self {
            name: "OpenCode".to_owned(),
            version: v.version,
            urls: v.urls,
            home: None,
            unattended: false,
        }
    }
}

/// A project: a folder the server works in, usually a git repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Project ID.
    pub id: String,
    /// The project's main folder.
    pub directory: String,
    /// A name the user gave the project, if any.
    pub name: Option<String>,
    /// Whether the folder is under git.
    pub git: bool,
    /// The colour its mark takes, one of [`PROJECT_COLORS`], if chosen.
    pub color: Option<String>,
    /// An image the user chose as its icon: a URL, often a `data:` one.
    pub icon: Option<String>,
    /// The command a new worktree of it runs once it's made.
    pub start: Option<String>,
    /// When it was last worked in, in milliseconds since the Unix epoch.
    ///
    /// A folder has a second project once its repository's history begins
    /// or begins again; the one worked in last is the folder's own.
    pub active: i64,
}

/// The colours a project's mark can take, by their names.
pub const PROJECT_COLORS: [&str; 9] = [
    "orange", "yellow", "cyan", "green", "red", "pink", "blue", "purple", "gray",
];

impl From<g::Project> for Project {
    fn from(v: g::Project) -> Self {
        let filled = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
        let icon = v.icon.unwrap_or_default();
        Self {
            id: v.id.to_string(),
            directory: v.canonical.to_string(),
            name: filled(v.name),
            git: v.vcs.is_some_and(|vcs| vcs.as_str() == "git"),
            // Older names for two of the colours.
            color: filled(icon.color).map(|c| match c.as_str() {
                "mint" => "cyan".to_owned(),
                "lime" => "green".to_owned(),
                _ => c,
            }),
            icon: filled(icon.override_),
            start: filled(v.commands.and_then(|c| c.start)),
            active: v.time.active,
        }
    }
}

/// A change to a project's settings; fields left `None` stay as they are,
/// and an empty string clears one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectChange {
    /// Its name.
    pub name: Option<String>,
    /// Its colour, one of [`PROJECT_COLORS`].
    pub color: Option<String>,
    /// Its icon image's URL.
    pub icon: Option<String>,
    /// The command a new worktree runs.
    pub start: Option<String>,
}

impl ProjectChange {
    /// The request body: only the fields that change.
    pub(crate) fn json(&self) -> Value {
        let mut body = serde_json::Map::new();
        if let Some(name) = &self.name {
            body.insert("name".into(), name.as_str().into());
        }
        let mut icon = serde_json::Map::new();
        if let Some(color) = &self.color {
            icon.insert("color".into(), color.as_str().into());
        }
        if let Some(image) = &self.icon {
            icon.insert("override".into(), image.as_str().into());
        }
        if !icon.is_empty() {
            body.insert("icon".into(), icon.into());
        }
        if let Some(start) = &self.start {
            body.insert("commands".into(), serde_json::json!({ "start": start }));
        }
        body.into()
    }
}

/// A model, by provider and model ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRef {
    /// Provider ID, such as `anthropic`.
    pub provider_id: String,
    /// Model ID within the provider.
    pub id: String,
    /// Reasoning level, such as `high`; `None` uses the model's default.
    pub variant: Option<String>,
}

impl From<g::ModelRef> for ModelRef {
    fn from(v: g::ModelRef) -> Self {
        Self {
            provider_id: v.provider_id.to_string(),
            id: v.id,
            // The server reports "default" when no reasoning level was chosen.
            variant: v.variant.filter(|s| !s.is_empty() && s != "default"),
        }
    }
}

/// Tokens a model read and wrote, as its provider counted them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    /// Tokens read fresh.
    pub input: u64,
    /// Tokens written, those spent reasoning included.
    pub output: u64,
    /// Of the output, the tokens spent reasoning, when the provider says.
    pub reasoning: u64,
    /// Tokens read from the provider's cache.
    pub cache_read: u64,
    /// Tokens written to the provider's cache.
    pub cache_write: u64,
}

impl Tokens {
    /// Returns every token counted, read or written.
    ///
    /// For one step, this is how much of the context window the step filled.
    /// Reasoning is part of the output, so it isn't added again.
    #[must_use]
    pub fn total(self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

impl From<g::TokenUsageInfo> for Tokens {
    fn from(v: g::TokenUsageInfo) -> Self {
        Self {
            input: count(v.input),
            output: count(v.output),
            reasoning: count(v.reasoning),
            cache_read: count(v.cache.read),
            cache_write: count(v.cache.write),
        }
    }
}

/// Turns a count the schema gives as a number into a whole one; nonsense is 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded, finite and not negative, so it fits; counts beyond u64 don't occur"
)]
pub(crate) fn count(n: f64) -> u64 {
    if n.is_finite() && n > 0.0 {
        n.round() as u64
    } else {
        0
    }
}

/// What a session's model sees now: the messages since the last compaction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionContext {
    /// How many messages are in it.
    pub messages: usize,
    /// The latest step's tokens: how full its context window was.
    pub last_step: Option<Tokens>,
    /// The model the latest step ran on.
    pub model: Option<ModelRef>,
    /// The agent the latest step ran as.
    pub agent: Option<String>,
    /// Instruction files the server loaded during the session, such as a
    /// subfolder's `AGENTS.md` once the agent worked there. Absolute paths.
    pub loaded: Vec<String>,
    /// The notes included in the session's current prompt.
    ///
    /// Empty if none have been used, absent when memory is off or the
    /// server predates this field.
    pub memory: Option<String>,
    /// Tokens the finished steps wrote, for those whose times are known.
    pub written: u64,
    /// How long those steps took to write them.
    pub writing: Duration,
}

impl SessionContext {
    /// Returns how fast the model wrote, in tokens a second, across the
    /// finished steps; `None` before one finished.
    #[must_use]
    pub fn speed(&self) -> Option<f64> {
        let seconds = self.writing.as_secs_f64();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a rate shown to one decimal needs no more than f64's precision"
        )]
        (seconds > 0.0 && self.written > 0).then(|| self.written as f64 / seconds)
    }

    /// Reads `/context`'s messages and the notes included alongside them.
    pub(crate) fn from_json(response: &Value) -> Self {
        let messages = response["data"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut context = Self {
            messages: messages.len(),
            memory: response["memory"].as_str().map(str::to_owned),
            ..Self::default()
        };
        for message in messages {
            match message["type"].as_str() {
                Some("assistant") => {
                    if let Ok(tokens) =
                        serde_json::from_value::<g::TokenUsageInfo>(message["tokens"].clone())
                    {
                        let tokens: Tokens = tokens.into();
                        context.last_step = Some(tokens);
                        if let Some(took) = writing(&message["time"]) {
                            context.written += tokens.output;
                            context.writing += took;
                        }
                    }
                    if let Ok(model) =
                        serde_json::from_value::<g::ModelRef>(message["model"].clone())
                    {
                        context.model = Some(model.into());
                    }
                    if let Some(agent) = message["agent"].as_str() {
                        context.agent = Some(agent.to_owned());
                    }
                }
                Some("synthetic" | "system") => {
                    let paths = message["metadata"]["instruction"]["paths"].as_array();
                    for path in paths.into_iter().flatten().filter_map(Value::as_str) {
                        if !context.loaded.iter().any(|p| p == path) {
                            context.loaded.push(path.to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
        context
    }
}

/// How long a finished step wrote for, from its `time`: from its first token
/// when the server noted it, otherwise from its start.
fn writing(time: &Value) -> Option<Duration> {
    let end = time["completed"].as_f64()?;
    let start = time["firstToken"]
        .as_f64()
        .or_else(|| time["created"].as_f64())?;
    let millis = end - start;
    (millis.is_finite() && millis > 0.0).then(|| Duration::from_secs_f64(millis / 1_000.0))
}

/// A session as listed by the server.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// Session ID (`ses_…`).
    pub id: String,
    /// Title, once the server has named the session.
    pub title: Option<String>,
    /// Folder the session works in.
    pub directory: String,
    /// Project the folder belongs to.
    pub project_id: String,
    /// Parent session, for subagent sessions.
    pub parent_id: Option<String>,
    /// The agent the session runs, such as `build`, once one is chosen.
    pub agent: Option<String>,
    /// The model the session uses, once one is chosen.
    pub model: Option<ModelRef>,
    /// Creation time, in milliseconds since the Unix epoch.
    pub created: f64,
    /// Last change, in milliseconds since the Unix epoch.
    pub updated: f64,
    /// When it was archived, in milliseconds since the Unix epoch, if it was.
    pub archived: Option<f64>,
    /// When its last run ended, in milliseconds since the Unix epoch, if
    /// it has run.
    pub idle: Option<f64>,
    /// How its last run ended: `succeeded`, `failed` or `interrupted`.
    pub outcome: Option<String>,
    /// A staged undo, when one is waiting to be kept or cancelled.
    pub revert: Option<Revert>,
    /// The session's own permission rules, applied after its agent's.
    pub permissions: Vec<Rule>,
    /// What the session has cost so far, in US dollars.
    pub cost: f64,
    /// Every token the session's steps have read and written so far.
    pub tokens: Tokens,
}

impl From<g::SessionInfo> for Session {
    fn from(v: g::SessionInfo) -> Self {
        Self {
            id: v.id.to_string(),
            title: v.title,
            directory: v.location.directory.to_string(),
            project_id: v.project_id.to_string(),
            parent_id: v.parent_id.map(|p| p.to_string()),
            agent: v.agent.map(|a| a.to_string()),
            model: v.model.map(ModelRef::from),
            created: v.time.created,
            updated: v.time.updated,
            archived: v.time.archived,
            idle: v.time.idle,
            outcome: v.outcome.map(|o| o.to_string()),
            revert: v.revert.map(Revert::from),
            permissions: v
                .permissions
                .map(|rules| rules.0.into_iter().map(Rule::from).collect())
                .unwrap_or_default(),
            cost: *v.cost,
            tokens: v.tokens.into(),
        }
    }
}

/// What a permission rule does with the actions it matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Do it without asking.
    Allow,
    /// Refuse it.
    Deny,
    /// Ask the user first.
    Ask,
}

impl Effect {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Ask => "ask",
        }
    }
}

/// A permission rule: what `effect` an `action` on a `resource` gets.
///
/// Both may be glob patterns, such as `*`. Where several rules match, the
/// last one wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The action, such as `shell`, `edit` or `*`.
    pub action: String,
    /// What it acts on, such as a command or a path pattern.
    pub resource: String,
    /// What happens when it matches.
    pub effect: Effect,
}

impl Rule {
    /// A rule giving `effect` to `action` on any resource.
    #[must_use]
    pub fn any(action: &str, effect: Effect) -> Self {
        Self {
            action: action.to_owned(),
            resource: "*".to_owned(),
            effect,
        }
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::json!({
            "action": self.action,
            "resource": self.resource,
            "effect": self.effect.as_str(),
        })
    }
}

impl From<g::PermissionRule> for Rule {
    fn from(v: g::PermissionRule) -> Self {
        Self {
            action: v.action,
            resource: v.resource,
            effect: match v.effect {
                g::PermissionEffect::Allow => Effect::Allow,
                g::PermissionEffect::Deny => Effect::Deny,
                g::PermissionEffect::Ask => Effect::Ask,
            },
        }
    }
}

/// A stretch of a session's timeline, and where the one before it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    /// Its messages, oldest first.
    pub messages: Vec<Message>,
    /// Where the messages before these start, when there are any: what
    /// `Client::earlier_messages` takes.
    pub earlier: Option<String>,
    /// Prompts before the newest page, empty on older servers and subsequent pages.
    pub earlier_prompts: Vec<PromptPreview>,
    /// How long each model step worked, its tool calls included, by message
    /// ID; without the steps still under way.
    pub took: HashMap<String, Duration>,
}

/// How long the step stored as `message` worked, from its start to the last
/// thing it finished.
pub(crate) fn step_took(message: &Value) -> Option<Duration> {
    let time = &message["time"];
    let start = time["created"].as_f64()?;
    let parts = message["content"].as_array().map_or(&[][..], Vec::as_slice);
    let end = parts
        .iter()
        .map(|part| &part["time"]["completed"])
        .chain([&time["completed"]])
        .filter_map(Value::as_f64)
        .reduce(f64::max)?;
    Duration::try_from_secs_f64((end - start) / 1_000.0).ok()
}

/// A prompt's place and label before its history page is loaded.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct PromptPreview {
    /// The message ID.
    pub id: String,
    /// A short preview of the first nonempty line.
    pub text: String,
}

/// One entry in a session's timeline.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Something the user sent.
    User {
        /// Message ID (`msg_…`).
        id: String,
        /// The prompt text.
        text: String,
        /// Names of the files and images sent with it.
        attachments: Vec<String>,
        /// The pictures among them, with their bytes.
        pictures: Vec<Picture>,
        /// Names of the skills loaded with it.
        skills: Vec<String>,
    },
    /// One model step: text, reasoning and tool calls.
    Assistant {
        /// Message ID (`msg_…`).
        id: String,
        /// The agent that took the step, such as `build`.
        agent: String,
        /// The model that took it, when the message says.
        model: Option<ModelRef>,
        /// The parts, in order.
        parts: Vec<Part>,
        /// Files this step changed, relative to the session folder.
        files: Vec<String>,
    },
    /// The end of a run.
    Idle {
        /// Message ID (`msg_…`).
        id: String,
        /// `succeeded`, `failed` or `interrupted`.
        outcome: String,
        /// Why it failed, in the provider's words, when it did.
        error: Option<String>,
    },
    /// The conversation was summarized to free up context.
    Compaction {
        /// Message ID (`msg_…`).
        id: String,
        /// `running`, `completed` or `failed`.
        status: String,
        /// The summary, once written.
        summary: Option<String>,
        /// Why it failed, when it did.
        error: Option<String>,
    },
    /// A skill was loaded into the session.
    Skill {
        /// Message ID (`msg_…`).
        id: String,
        /// The skill's name.
        name: String,
    },
    /// A subagent this session started reported back.
    Report {
        /// Message ID (`msg_…`).
        id: String,
        /// What it said.
        report: Report,
    },
    /// A note the server added that it describes for people, such as a
    /// goal's start; the note itself is for the agent.
    Note {
        /// Message ID (`msg_…`).
        id: String,
        /// What it says, for people.
        text: String,
        /// What it's about.
        about: About,
    },
    /// A shell command the user ran in the session, with no model.
    Shell {
        /// Message ID (`msg_…`).
        id: String,
        /// The command and how it went.
        run: ShellRun,
    },
    /// A message kind Harlo doesn't show yet, such as an agent switch.
    Other {
        /// Message ID (`msg_…`).
        id: String,
        /// The note's message type.
        kind: String,
    },
}

impl Message {
    /// Returns the message ID.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::User { id, .. }
            | Self::Assistant { id, .. }
            | Self::Idle { id, .. }
            | Self::Compaction { id, .. }
            | Self::Skill { id, .. }
            | Self::Report { id, .. }
            | Self::Note { id, .. }
            | Self::Shell { id, .. }
            | Self::Other { id, .. } => id,
        }
    }

    /// What the server said in the person's place: a subagent's report, a
    /// note for people, or words for the agent alone.
    fn synthetic(id: String, kind: String, value: &Value) -> Self {
        let described = value["description"].as_str().map(str::trim);
        let from_shell = value["metadata"]["source"] == "shell";
        let state = &value["metadata"]["state"];
        if from_shell
            && let Some(command) = described
            && let Some((output, exit)) = background_output(&value["text"])
        {
            let failed = state == "error" || exit.is_some_and(|code| code != 0);
            let label = if state == "cancelled" {
                "Background command stopped"
            } else if failed {
                "Background command failed"
            } else {
                "Background command finished"
            };
            return Self::Note {
                id,
                text: label.to_owned(),
                about: About::Background {
                    command: command.to_owned(),
                    output: output.to_owned(),
                    exit,
                    failed,
                },
            };
        }
        match described {
            // A command that never started says so, by the command.
            _ if from_shell && state == "error" => Self::Note {
                id,
                text: format!("Couldn't start {}", described.unwrap_or("the command")),
                about: About::Other,
            },
            // A background command's end says how it ended, then the
            // command.
            Some(command) if from_shell => Self::Note {
                id,
                text: if state == "cancelled" {
                    "Background command stopped"
                } else {
                    "Background command finished"
                }
                .to_owned(),
                about: About::Command(command.to_owned()),
            },
            _ => match Report::from_json(value) {
                Some(report) => Self::Report { id, report },
                // A described note shows as one line; the rest, such as a
                // goal's continuations, are the agent's alone.
                None => match described {
                    Some(text) if !text.is_empty() => Self::Note {
                        id,
                        text: text.to_owned(),
                        about: if value["metadata"]["source"] == "undo" {
                            About::Undo
                        } else {
                            About::Other
                        },
                    },
                    _ => Self::Other { id, kind },
                },
            },
        }
    }

    pub(crate) fn from_json(value: Value) -> Result<Self, serde_json::Error> {
        let id = value["id"].as_str().unwrap_or_default().to_owned();
        let kind = value["type"].as_str().unwrap_or_default().to_owned();
        Ok(match kind.as_str() {
            "user" => {
                let attachments = value["files"]
                    .as_array()
                    .map(|files| {
                        files
                            .iter()
                            .map(|f| attachment_name(f).to_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                let skills = skill_names(&value["skills"]);
                let pictures = Picture::from_files(&value["files"]);
                let m: g::SessionMessageUser = serde_json::from_value(value)?;
                Self::User {
                    id,
                    text: m.text,
                    attachments,
                    pictures,
                    skills,
                }
            }
            "assistant" => {
                // The typed message keeps an error's words, not its kind.
                let kinds: Vec<Option<String>> = value["content"]
                    .as_array()
                    .map(|parts| {
                        parts
                            .iter()
                            .map(|part| part["state"]["error"]["type"].as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let m: g::SessionMessageAssistant = serde_json::from_value(value)?;
                let mut parts: Vec<Part> = m.content.into_iter().map(Part::from).collect();
                for (part, kind) in parts.iter_mut().zip(kinds) {
                    if let Part::Tool(call) = part
                        && call.status == ToolStatus::Failed
                    {
                        call.failure = Some(Failure::of(kind.as_deref()));
                    }
                }
                Self::Assistant {
                    id,
                    agent: m.agent.0,
                    model: Some(ModelRef::from(m.model)),
                    parts,
                    files: m
                        .snapshot
                        .map(|s| s.files.into_iter().map(|f| f.to_string()).collect())
                        .unwrap_or_default(),
                }
            }
            "idle" => {
                let m: g::SessionMessageIdle = serde_json::from_value(value)?;
                Self::Idle {
                    id,
                    outcome: m.outcome.to_string(),
                    error: m.error.map(|error| error.message),
                }
            }
            "compaction" => Self::Compaction {
                id,
                status: value["status"].as_str().unwrap_or("running").to_owned(),
                summary: value["summary"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned),
                error: value["error"]["message"].as_str().map(str::to_owned),
            },
            "skill" => Self::Skill {
                id,
                name: value["name"].as_str().unwrap_or_default().to_owned(),
            },
            "shell" => Self::Shell {
                id,
                run: ShellRun::from_json(&value, &value["output"]),
            },
            "synthetic" => Self::synthetic(id, kind, &value),
            _ => Self::Other { id, kind },
        })
    }
}

/// Removes the agent-facing envelope from a server report.
fn background_body(text: &str) -> Option<&str> {
    let (_, body) = text
        .trim()
        .strip_prefix("<background-result ")?
        .split_once("\">\n")?;
    body.strip_suffix("\n</background-result>")
}

/// Extracts output and the optional exit status from a shell report.
fn background_output(text: &Value) -> Option<(&str, Option<i32>)> {
    // Commands may contain newlines and redirects. Only a closing quote
    // followed by `>` ends the header; quotes in attributes are escaped.
    let body = background_body(text.as_str()?)?;
    if let Some((output, code)) = body.rsplit_once("\n\nExit code: ")
        && let Ok(code) = code.parse()
    {
        return Some((output, Some(code)));
    }
    Some((body, None))
}

/// What a note in a session is about, which says how to draw it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum About {
    /// Anything else: a goal's start, a skill loaded.
    #[default]
    Other,
    /// A background command, which the note names.
    Command(String),
    /// A finished background job with its own output.
    Background {
        /// The original command from the server's description.
        command: String,
        /// What it printed, without the message envelope.
        output: String,
        /// Exit status, if the command exited on its own.
        exit: Option<i32>,
        /// Whether the job errored or returned a nonzero exit status.
        failed: bool,
    },
    /// A turn that was undone.
    Undo,
}

/// A shell command the user ran in a session, and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellRun {
    /// The command's ID (`sh_…`), the same in its message and its events.
    pub shell_id: String,
    /// The command.
    pub command: String,
    /// Whether it still runs, and how it ended.
    pub status: ShellStatus,
    /// Its exit code, once it exited.
    pub exit: Option<i64>,
    /// What it printed, once it ended: its last part when it printed a lot.
    pub output: String,
    /// Whether `output` is only the last part.
    pub truncated: bool,
}

/// Where a shell command is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellStatus {
    /// Still running.
    Running,
    /// It exited by itself.
    Exited,
    /// It ran out of time and was stopped.
    Timeout,
    /// It was stopped.
    Killed,
}

impl ShellRun {
    /// Reads a command from a shell message or `Shell.Info`, with its
    /// output from `output` (`{ output, truncated }`), when there is one.
    pub(crate) fn from_json(shell: &Value, output: &Value) -> Self {
        Self {
            shell_id: shell["shellID"]
                .as_str()
                .or_else(|| shell["id"].as_str())
                .unwrap_or_default()
                .to_owned(),
            command: shell["command"].as_str().unwrap_or_default().to_owned(),
            status: match shell["status"].as_str() {
                Some("exited") => ShellStatus::Exited,
                Some("timeout") => ShellStatus::Timeout,
                Some("killed") => ShellStatus::Killed,
                _ => ShellStatus::Running,
            },
            #[expect(clippy::cast_possible_truncation, reason = "exit codes are small")]
            exit: shell["exit"].as_i64().or_else(|| {
                shell["exit"]
                    .as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f as i64)
            }),
            output: output["output"].as_str().unwrap_or_default().to_owned(),
            truncated: output["truncated"].as_bool().unwrap_or_default(),
        }
    }
}

/// A session's goal: an objective the `/goal` command keeps the
/// agent working toward, round after round, until a reviewer finds it met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    /// The goal's ID; a new goal gets a new one.
    pub id: String,
    /// What the agent works toward, as the user wrote it.
    pub objective: String,
    /// Whether it's being worked on, paused or reached.
    pub status: GoalStatus,
    /// Why it last changed: the reviewer's reason, or what paused it.
    pub reason: Option<String>,
    /// Rounds since it was set or last resumed.
    pub rounds: u32,
    /// The most rounds it gets before it pauses.
    pub max_rounds: u32,
}

/// Where a goal stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalStatus {
    /// The agent works toward it.
    Active,
    /// Paused, by the user or because it stopped making progress.
    Paused,
    /// The reviewer found it met.
    Complete,
}

impl Goal {
    /// Reads a goal as the server sends it; `None` for `null`.
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let status = match value["status"].as_str()? {
            "active" => GoalStatus::Active,
            "paused" => GoalStatus::Paused,
            "complete" => GoalStatus::Complete,
            _ => return None,
        };
        let count = |key: &str| {
            value[key]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or_default()
        };
        Some(Self {
            id: value["id"].as_str()?.to_owned(),
            objective: value["objective"].as_str().unwrap_or_default().to_owned(),
            status,
            reason: value["reason"]
                .as_str()
                .filter(|r| !r.trim().is_empty())
                .map(str::to_owned),
            rounds: count("rounds"),
            max_rounds: count("maxRounds"),
        })
    }
}

/// What a subagent said when it went idle, as the session that started it heard.
///
/// The server sends one each time the child session goes idle, so a child
/// given more work reports again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The child session's ID.
    pub child: String,
    /// The agent's name for people, such as `Explore`.
    pub agent: String,
    /// The task's short label.
    pub task: String,
    /// How its work ended, as the server says: `completed`, `failed`, …
    pub state: String,
    /// What it said, without the server's wrapping.
    pub text: String,
}

impl Report {
    /// Reads a synthetic message, or a live one's data, that a subagent sent.
    ///
    /// Returns `None` for the server's other notes to the agent.
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let metadata = &value["metadata"];
        if metadata["source"] != "subagent" {
            return None;
        }
        let child = metadata["childID"].as_str()?.to_owned();
        let text = value["text"].as_str().unwrap_or_default();
        Some(Self {
            agent: metadata["agent"].as_str().unwrap_or("Subagent").to_owned(),
            task: value["description"].as_str().unwrap_or_default().to_owned(),
            state: metadata["state"].as_str().unwrap_or("completed").to_owned(),
            text: unwrap_report(text).to_owned(),
            child,
        })
    }
}

/// Trims current and legacy subagent report wrappers.
fn unwrap_report(text: &str) -> &str {
    let text = text.trim();
    if let Some(body) = background_body(text) {
        return body.trim();
    }
    let Some(rest) = text.strip_prefix("<subagent") else {
        return text;
    };
    let inner = rest.split_once('>').map_or(rest, |(_, inner)| inner);
    inner
        .trim_end()
        .strip_suffix("</subagent>")
        .unwrap_or(inner)
        .trim()
}

/// The name an attachment shows: its name, or the last part of its URI.
/// A picture sent with a prompt or returned by a tool, with its bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// The name it was sent or read under, such as `screenshot.png`.
    pub name: String,
    /// Its media type, such as `image/png`.
    pub mime: String,
    /// The encoded picture, as sent.
    pub data: Arc<[u8]>,
    /// A hash of its bytes: the same for the same picture, wherever it's
    /// read from, so it can stand for it.
    pub key: u64,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("name", &self.name)
            .field("mime", &self.mime)
            .field("bytes", &self.data.len())
            .field("key", &self.key)
            .finish()
    }
}

impl Picture {
    /// The pictures among a prompt's `{data, mime, name}` files.
    pub(crate) fn from_files(files: &Value) -> Vec<Self> {
        let decode = |file: &Value| {
            let mime = file["mime"].as_str()?;
            let data = base64::engine::general_purpose::STANDARD
                .decode(file["data"].as_str()?)
                .ok()?;
            Self::new(attachment_name(file), mime, data)
        };
        files
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(decode)
            .collect()
    }

    /// The pictures among a tool's results, given inline as `data:` URIs.
    pub(crate) fn from_tool(content: &[g::ToolContent]) -> Vec<Self> {
        content
            .iter()
            .filter_map(|item| match item {
                g::ToolContent::FileContent(file) => Self::from_uri(
                    file.name.as_deref().unwrap_or("picture"),
                    &file.mime,
                    &file.uri,
                ),
                g::ToolContent::TextContent(_) => None,
            })
            .collect()
    }

    /// The pictures among a tool event's raw `content` list.
    pub(crate) fn from_tool_json(content: &Value) -> Vec<Self> {
        content
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["type"] == "file")
            .filter_map(|item| {
                Self::from_uri(
                    item["name"].as_str().unwrap_or("picture"),
                    item["mime"].as_str()?,
                    item["uri"].as_str()?,
                )
            })
            .collect()
    }

    /// A picture from a `data:<mime>;base64,<bytes>` URI; `None` for any
    /// other URI, such as a file on the server's machine.
    pub(crate) fn from_uri(name: &str, mime: &str, uri: &str) -> Option<Self> {
        let (_, data) = uri.strip_prefix("data:")?.split_once(";base64,")?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(data)
            .ok()?;
        Self::new(name.rsplit('/').next().unwrap_or(name), mime, data)
    }

    /// A picture named `name` from its encoded bytes.
    ///
    /// `None` unless `mime` is a picture's media type, such as `image/png`.
    #[must_use]
    pub fn new(name: &str, mime: &str, data: Vec<u8>) -> Option<Self> {
        use std::hash::{Hash as _, Hasher as _};
        if !mime.starts_with("image/") {
            return None;
        }
        let mut hasher = std::hash::DefaultHasher::new();
        data.hash(&mut hasher);
        Some(Self {
            name: name.to_owned(),
            mime: mime.to_owned(),
            data: data.into(),
            key: hasher.finish(),
        })
    }
}

pub(crate) fn attachment_name(file: &Value) -> &str {
    file["name"]
        .as_str()
        .or_else(|| file["source"]["uri"].as_str())
        .or_else(|| file["uri"].as_str())
        .map_or("attachment", |name| name.rsplit('/').next().unwrap_or(name))
}

/// A piece of an assistant message.
#[expect(
    clippy::large_enum_variant,
    reason = "most of a step's parts are tool calls, and a box each would only add an allocation"
)]
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// Answer text (Markdown).
    Text(String),
    /// The model's reasoning.
    Reasoning(String),
    /// A tool call.
    Tool(ToolCall),
}

impl From<g::SessionMessageAssistantContentItem> for Part {
    fn from(v: g::SessionMessageAssistantContentItem) -> Self {
        match v {
            g::SessionMessageAssistantContentItem::Text(t) => Self::Text(t.text),
            g::SessionMessageAssistantContentItem::Reasoning(r) => Self::Reasoning(r.text),
            g::SessionMessageAssistantContentItem::Tool(t) => {
                let mut pictures = Vec::new();
                let mut error = None;
                let mut calls = Vec::new();
                let mut answers = Vec::new();
                let (status, input, files, child) = match t.state {
                    g::SessionMessageAssistantToolState::Streaming(_) => {
                        (ToolStatus::Streaming, Value::Null, Vec::new(), None)
                    }
                    // A script reports its calls and changed files as it runs.
                    g::SessionMessageAssistantToolState::Running(s) => {
                        calls = script_calls(&s.metadata);
                        let files = proposed_files(&s.metadata);
                        (ToolStatus::Running, Value::Object(s.input), files, None)
                    }
                    g::SessionMessageAssistantToolState::Completed(s) => {
                        let files = proposed_files(&s.metadata);
                        let child = child_session(&s.metadata);
                        calls = script_calls(&s.metadata);
                        answers = answers_given(&s.metadata);
                        pictures = Picture::from_tool(&s.content);
                        (ToolStatus::Completed, Value::Object(s.input), files, child)
                    }
                    // A failed script's files really changed, so they stay.
                    g::SessionMessageAssistantToolState::Error(s) => {
                        pictures = Picture::from_tool(&s.content);
                        error = Some(s.error.message);
                        calls = script_calls(&s.metadata);
                        let files = proposed_files(&s.metadata);
                        (ToolStatus::Failed, Value::Object(s.input), files, None)
                    }
                };
                let took_ms = t.time.completed.map(|end| (end - t.time.created).max(0.0));
                Self::Tool(ToolCall {
                    id: t.id,
                    name: t.name,
                    status,
                    input,
                    took_ms,
                    files,
                    child,
                    pictures,
                    failure: (status == ToolStatus::Failed).then_some(Failure::Tool),
                    error,
                    calls,
                    answers,
                })
            }
        }
    }
}

/// A tool call inside an assistant message.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Call ID, as the model named it.
    pub id: String,
    /// Tool name, such as `edit` or `shell`.
    pub name: String,
    /// Where the call is.
    pub status: ToolStatus,
    /// The call's arguments.
    pub input: Value,
    /// How long the call took, in milliseconds, once it finished.
    pub took_ms: Option<f64>,
    /// The files it changed, such as an edit's, once it finished.
    pub files: Vec<FileDiff>,
    /// The child session it started, for a call handing work to a subagent.
    pub child: Option<String>,
    /// The pictures it returned, such as a picture it read.
    pub pictures: Vec<Picture>,
    /// Why it failed, in the tool's words, when it did.
    pub error: Option<String>,
    /// How it failed, when it did.
    pub failure: Option<Failure>,
    /// The tools a Code Mode script (`execute`) called, in the order they
    /// started; empty for other tools.
    pub calls: Vec<ScriptCall>,
    /// What the person answered a `question` call, one answer per
    /// question in the order asked; empty for other tools.
    pub answers: Vec<String>,
}

/// How a tool call that failed came to an end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The tool itself failed.
    Tool,
    /// The person declined it when asked to allow it.
    Declined,
    /// A permission rule refused it.
    Denied,
    /// It never ran: an earlier call was refused, or the run was stopped.
    Skipped,
}

impl Failure {
    /// The failure a stored error's `type` names.
    pub(crate) fn of(kind: Option<&str>) -> Self {
        match kind {
            Some("rejected") => Self::Declined,
            Some("denied") => Self::Denied,
            Some("skipped" | "aborted") => Self::Skipped,
            _ => Self::Tool,
        }
    }
}

/// What the person answered a `question` call, from its metadata: one
/// answer per question, several picks joined by commas.
pub(crate) fn answers_given(metadata: &serde_json::Map<String, Value>) -> Vec<String> {
    metadata
        .get("answers")
        .and_then(Value::as_array)
        .map(|answers| {
            answers
                .iter()
                .map(|picks| {
                    picks
                        .as_array()
                        .map(|picks| {
                            picks
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A tool a Code Mode script called, or a `fetch` it made.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptCall {
    /// The tool's path as the script called it, such as `github.search`,
    /// or `fetch`.
    pub tool: String,
    /// [`ToolStatus::Running`], [`ToolStatus::Completed`] or
    /// [`ToolStatus::Failed`].
    pub status: ToolStatus,
    /// Its arguments as the server shows them, shortened; `Null` when it
    /// didn't say.
    pub input: Value,
    /// How far it has come, as its tool last said while running, such as
    /// `node 3: 8/20`; `None` once it ends or when the tool says nothing.
    pub progress: Option<String>,
    /// What a plugin drew of its answer, once it answered.
    pub view: Option<crate::CallView>,
}

/// Where a tool call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    /// The model is still writing its arguments.
    Streaming,
    /// The tool is running.
    Running,
    /// The tool finished.
    Completed,
    /// The tool failed.
    Failed,
}

/// A pending request to approve an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permission {
    /// Request ID (`per_…`).
    pub id: String,
    /// Session that asked.
    pub session_id: String,
    /// What it wants to do, such as `shell` or `edit`.
    pub action: String,
    /// What it acts on: commands, paths, …
    pub resources: Vec<String>,
    /// Patterns "Allow always" would save.
    pub save: Vec<String>,
    /// Why it's asking, when the tool says.
    pub message: Option<String>,
    /// The changes an edit would make, one per file.
    pub files: Vec<FileDiff>,
    /// The tool call that asks, as its message ID and call ID, when the server says.
    pub call: Option<(String, String)>,
    /// What the call would do, in the words of the plugin its tool is of,
    /// completing "Allow the agent to …", such as "download a model".
    pub wants: Option<String>,
    /// What the call would act on, as names and values: what its plugin
    /// said, or else the call's input.
    pub facts: Vec<CallFact>,
}

/// One thing a call would act on, as a [`Permission`] names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallFact {
    /// Its name, such as `File`.
    pub label: String,
    /// Its value as shown, which its plugin may have shortened.
    pub value: String,
    /// The whole value, to copy, when its plugin shortened it.
    pub full: Option<String>,
}

impl CallFact {
    /// A fact named `label` with `value`, shown whole.
    #[must_use]
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            full: None,
        }
    }
}

/// The most facts a request shows of a call's input.
const INPUT_FACTS: usize = 8;

/// The longest a fact read from a call's input shows, in characters.
const FACT_LENGTH: usize = 300;

/// What a call would do, as its plugin said, from a request's metadata.
fn asked_wants(metadata: &serde_json::Map<String, Value>) -> Option<String> {
    let wants = metadata.get("described")?["wants"].as_str()?.trim();
    (!wants.is_empty()).then(|| wants.to_owned())
}

/// What a call would act on, from a request's metadata: the details its
/// plugin gave, or else the call's input, a fact for each of its fields.
fn asked_facts(metadata: &serde_json::Map<String, Value>) -> Vec<CallFact> {
    let said: Vec<CallFact> = (metadata.get("described"))
        .and_then(|d| d["details"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|d| {
            Some(CallFact {
                full: d["full"].as_str().map(str::to_owned),
                ..CallFact::new(d["key"].as_str()?, d["value"].as_str()?)
            })
        })
        .collect();
    if !said.is_empty() {
        return said;
    }
    let Some(Value::Object(input)) = metadata.get("input") else {
        return Vec::new();
    };
    input
        .iter()
        .filter(|(_, v)| !v.is_null())
        .take(INPUT_FACTS)
        .map(|(key, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            let text = match text.char_indices().nth(FACT_LENGTH) {
                Some((at, _)) => format!("{}…", &text[..at]),
                None => text,
            };
            CallFact::new(key.replace('_', " "), text)
        })
        .collect()
}

/// The tool call a permission request came from, as message ID and call ID.
fn asking_call(source: Option<g::PermissionSource>) -> Option<(String, String)> {
    source.map(|g::PermissionSource::Tool { id, message_id }| (message_id, id))
}

/// The child session a finished `subagent` call started, from its metadata.
pub(crate) fn child_session(metadata: &serde_json::Map<String, Value>) -> Option<String> {
    metadata
        .get("sessionID")
        .and_then(Value::as_str)
        .filter(|id| id.starts_with("ses"))
        .map(str::to_owned)
}

/// Reads the calls a Code Mode script made, from its `toolCalls` metadata.
pub(crate) fn script_calls(metadata: &serde_json::Map<String, Value>) -> Vec<ScriptCall> {
    let Some(calls) = metadata.get("toolCalls").and_then(Value::as_array) else {
        return Vec::new();
    };
    calls
        .iter()
        .filter_map(|c| {
            let status = match c["status"].as_str()? {
                "completed" => ToolStatus::Completed,
                "error" => ToolStatus::Failed,
                _ => ToolStatus::Running,
            };
            Some(ScriptCall {
                tool: c["tool"].as_str()?.to_owned(),
                status,
                input: c.get("input").cloned().unwrap_or(Value::Null),
                progress: (status == ToolStatus::Running)
                    .then(|| c["progress"].as_str().map(str::to_owned))
                    .flatten(),
                view: c.get("view").and_then(crate::CallView::from_json),
            })
        })
        .collect()
}

/// Reads the file changes an edit request carries in its metadata.
pub(crate) fn proposed_files(metadata: &serde_json::Map<String, Value>) -> Vec<FileDiff> {
    let Some(files) = metadata.get("files").and_then(Value::as_array) else {
        return Vec::new();
    };
    files
        .iter()
        .filter_map(|f| {
            Some(FileDiff {
                file: f["file"].as_str()?.to_owned(),
                patch: f["patch"].as_str().unwrap_or_default().to_owned(),
                additions: f["additions"].as_u64().unwrap_or_default(),
                deletions: f["deletions"].as_u64().unwrap_or_default(),
                status: f["status"].as_str().unwrap_or("modified").to_owned(),
            })
        })
        .collect()
}

impl From<g::PermissionRequest> for Permission {
    fn from(v: g::PermissionRequest) -> Self {
        Self {
            id: v.id.to_string(),
            session_id: v.session_id.to_string(),
            files: proposed_files(&v.metadata),
            action: v.action,
            resources: v.resources,
            save: v.save,
            call: asking_call(v.source),
            wants: asked_wants(&v.metadata),
            facts: asked_facts(&v.metadata),
            message: v.message,
        }
    }
}

impl From<g::PermissionAskedData> for Permission {
    fn from(v: g::PermissionAskedData) -> Self {
        Self {
            id: v.id.to_string(),
            session_id: v.session_id.to_string(),
            files: proposed_files(&v.metadata),
            action: v.action,
            resources: v.resources,
            save: v.save,
            call: asking_call(v.source),
            wants: asked_wants(&v.metadata),
            facts: asked_facts(&v.metadata),
            message: v.message,
        }
    }
}

/// An answer to a [`Permission`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionReply {
    /// Allow this request only.
    Once,
    /// Allow it, and the same tool without asking for the rest of the
    /// script that called it.
    Script,
    /// Allow it and save the proposed patterns for the project.
    Always,
    /// Reject it, and every other pending request in the session.
    Reject,
}

impl PermissionReply {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Script => "script",
            Self::Always => "always",
            Self::Reject => "reject",
        }
    }
}

/// A pending question from the agent, shown as a form.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    /// Form ID (`frm_…`).
    pub id: String,
    /// Session that asked.
    pub session_id: String,
    /// Form title.
    pub title: String,
    /// The questions, in order. Fields of a kind this client doesn't know are left out.
    pub fields: Vec<Field>,
}

impl Form {
    pub(crate) fn from_json(value: &Value) -> Self {
        Self {
            id: value["id"].as_str().unwrap_or_default().to_owned(),
            session_id: value["sessionID"].as_str().unwrap_or_default().to_owned(),
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            fields: value["fields"]
                .as_array()
                .map(|a| a.iter().filter_map(Field::from_json).collect())
                .unwrap_or_default(),
        }
    }
}

/// One question in a [`Form`].
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The key its answer is sent under.
    pub key: String,
    /// A short heading.
    pub title: Option<String>,
    /// The question itself, or more about it.
    pub description: Option<String>,
    /// Whether it must be answered.
    pub required: bool,
    /// Whether it's kept out of sight; its default is sent as is.
    pub hidden: bool,
    /// It's asked only when all of these hold.
    pub when: Vec<Condition>,
    /// What kind of answer it takes.
    pub kind: FieldKind,
}

/// The kind of answer a [`Field`] takes.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    /// Text, or one of `options`; with `custom`, other text too.
    Text {
        /// Choices to pick from; none means free text.
        options: Vec<Choice>,
        /// Whether text other than the options is accepted.
        custom: bool,
        /// Shown in an empty text box.
        placeholder: Option<String>,
        /// The answer given when the user doesn't change it.
        default: Option<String>,
    },
    /// A number, whole when `integer`.
    Number {
        /// Whether only whole numbers are accepted.
        integer: bool,
        /// The smallest accepted value.
        minimum: Option<f64>,
        /// The largest accepted value.
        maximum: Option<f64>,
        /// The answer given when the user doesn't change it.
        default: Option<f64>,
    },
    /// Yes or no.
    Boolean {
        /// The answer given when the user doesn't change it.
        default: Option<bool>,
    },
    /// Any number of `options`; with `custom`, other text too.
    Multiselect {
        /// Choices to pick from.
        options: Vec<Choice>,
        /// Whether text other than the options is accepted.
        custom: bool,
        /// The fewest choices accepted.
        min_items: Option<u64>,
        /// The most choices accepted.
        max_items: Option<u64>,
        /// The choices made when the user doesn't change them.
        default: Vec<String>,
    },
    /// Something to do elsewhere, such as signing in, at `url`.
    External {
        /// Where to go.
        url: String,
    },
}

/// One choice offered by a [`Field`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The answer sent when it's chosen.
    pub value: String,
    /// The name shown.
    pub label: String,
    /// More about it.
    pub description: Option<String>,
}

/// A condition on another field's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    /// The other field's key.
    pub key: String,
    /// Whether the answer must equal `value` (or differ from it).
    pub equal: bool,
    /// The answer compared against.
    pub value: Answer,
}

/// An answer to one [`Field`].
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Text, or a chosen option's value.
    Text(String),
    /// A number.
    Number(f64),
    /// Yes or no.
    Boolean(bool),
    /// Several choices.
    List(Vec<String>),
}

impl Answer {
    fn from_json(value: &Value) -> Option<Self> {
        Some(match value {
            Value::String(s) => Self::Text(s.clone()),
            Value::Number(n) => Self::Number(n.as_f64()?),
            Value::Bool(b) => Self::Boolean(*b),
            Value::Array(items) => Self::List(
                items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_owned))
                    .collect(),
            ),
            _ => return None,
        })
    }

    pub(crate) fn json(&self) -> Value {
        match self {
            Self::Text(s) => Value::from(s.as_str()),
            Self::Number(n) => Value::from(*n),
            Self::Boolean(b) => Value::from(*b),
            Self::List(items) => Value::from(items.clone()),
        }
    }
}

impl Field {
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let number = |key: &str| value[key].as_f64();
        let choices = || -> Vec<Choice> {
            value["options"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|o| {
                            Some(Choice {
                                value: o["value"].as_str()?.to_owned(),
                                label: o["label"].as_str()?.to_owned(),
                                description: o["description"].as_str().map(str::to_owned),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let custom = value["custom"].as_bool().unwrap_or(false);
        let kind = match value["type"].as_str()? {
            "string" => FieldKind::Text {
                options: choices(),
                custom,
                placeholder: text("placeholder"),
                default: text("default"),
            },
            kind @ ("number" | "integer") => FieldKind::Number {
                integer: kind == "integer",
                minimum: number("minimum"),
                maximum: number("maximum"),
                default: number("default"),
            },
            "boolean" => FieldKind::Boolean {
                default: value["default"].as_bool(),
            },
            "multiselect" => FieldKind::Multiselect {
                options: choices(),
                custom,
                min_items: value["minItems"].as_u64(),
                max_items: value["maxItems"].as_u64(),
                default: value["default"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
            },
            "external" => FieldKind::External { url: text("url")? },
            _ => return None,
        };
        let when = value["when"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| {
                        Some(Condition {
                            key: c["key"].as_str()?.to_owned(),
                            equal: c["op"].as_str()? == "eq",
                            value: Answer::from_json(&c["value"])?,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            key: value["key"].as_str()?.to_owned(),
            title: text("title"),
            description: text("description"),
            required: value["required"].as_bool().unwrap_or(false),
            hidden: value["hidden"].as_bool().unwrap_or(false),
            when,
            kind,
        })
    }
}

/// How a prompt reaches a busy session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Into the current turn, at the next step.
    Steer,
    /// After the current turn ends.
    Queue,
}

impl Delivery {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Steer => "steer",
            Self::Queue => "queue",
        }
    }
}

/// Work waiting in a session's inbox: a queued prompt, a compaction, …
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxItem {
    /// Item ID (the future message ID).
    pub id: String,
    /// `user`, `synthetic`, `compaction` or `move`.
    pub kind: String,
    /// The prompt text, for a queued prompt.
    pub text: Option<String>,
    /// Names of the files and images sent with a queued prompt.
    pub attachments: Vec<String>,
    /// The pictures among them, with their bytes.
    pub pictures: Vec<Picture>,
    /// Names of the skills loaded with a queued prompt.
    pub skills: Vec<String>,
    /// How it will be delivered.
    pub delivery: Delivery,
}

/// Names of the skills in a list of `{id, name?}` objects.
fn skill_names(list: &Value) -> Vec<String> {
    list.as_array()
        .map(|skills| {
            skills
                .iter()
                .filter_map(|s| s["name"].as_str().or_else(|| s["id"].as_str()))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

impl InboxItem {
    pub(crate) fn from_json(value: &Value) -> Self {
        Self {
            id: value["id"].as_str().unwrap_or_default().to_owned(),
            kind: value["type"].as_str().unwrap_or_default().to_owned(),
            text: value["payload"]["text"].as_str().map(str::to_owned),
            attachments: value["payload"]["files"]
                .as_array()
                .map(|files| {
                    files
                        .iter()
                        .map(|f| attachment_name(f).to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            pictures: Picture::from_files(&value["payload"]["files"]),
            skills: skill_names(&value["payload"]["skills"]),
            delivery: if value["delivery"] == "queue" {
                Delivery::Queue
            } else {
                Delivery::Steer
            },
        }
    }
}

/// One file's change, as a unified diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// Path relative to the session folder.
    pub file: String,
    /// Unified diff text.
    pub patch: String,
    /// Lines added.
    pub additions: u64,
    /// Lines removed.
    pub deletions: u64,
    /// `added`, `deleted` or `modified`.
    pub status: String,
}

impl From<g::FileDiffInfo> for FileDiff {
    fn from(v: g::FileDiffInfo) -> Self {
        Self {
            file: v.file,
            patch: v.patch,
            additions: v.additions.try_into().unwrap_or_default(),
            deletions: v.deletions.try_into().unwrap_or_default(),
            status: v.status.to_string(),
        }
    }
}

/// A staged undo: the boundary it returns to and the file changes it makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revert {
    /// The first message the undo removes.
    pub message_id: String,
    /// What restoring the files changes, relative to the files right now.
    ///
    /// Empty when the undo was staged without applying files.
    pub files: Vec<FileDiff>,
}

impl From<g::SessionRevert> for Revert {
    fn from(v: g::SessionRevert) -> Self {
        Self {
            message_id: v.message_id.to_string(),
            files: v.files.into_iter().map(FileDiff::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_total_counts_reasoning_once_as_part_of_the_output() {
        let step = Tokens {
            input: 1_000,
            output: 500,
            reasoning: 300,
            cache_read: 4_000,
            cache_write: 200,
        };
        assert_eq!(step.total(), 5_700);
    }

    #[test]
    fn a_step_took_until_the_last_thing_it_did() {
        let step = |time: Value, parts: Value| json!({ "time": time, "content": parts });
        let ended = json!({ "created": 1_000.0, "completed": 4_000.0 });
        assert_eq!(
            step_took(&step(ended.clone(), json!([]))),
            Some(Duration::from_secs(3))
        );
        // A call goes on after the model has said all it had to.
        let call =
            json!([{ "type": "tool", "time": { "created": 3_500.0, "completed": 9_000.0 } }]);
        assert_eq!(step_took(&step(ended, call)), Some(Duration::from_secs(8)));
        let running = json!({ "created": 1_000.0 });
        assert_eq!(step_took(&step(running, json!([]))), None);
    }

    #[test]
    fn a_contexts_speed_counts_finished_steps_from_their_first_token() {
        let step = |time: Value, output: u64| {
            json!({
                "type": "assistant", "time": time,
                "tokens": {
                    "input": 10, "output": output, "reasoning": 0,
                    "cache": { "read": 0, "write": 0 },
                },
            })
        };
        let messages = [
            // Two seconds of writing, after a second's wait.
            step(
                json!({ "created": 1_000.0, "firstToken": 2_000.0, "completed": 4_000.0 }),
                100,
            ),
            // No first token noted: timed from its start.
            step(json!({ "created": 5_000.0, "completed": 7_000.0 }), 60),
            // Still under way: not counted.
            step(json!({ "created": 8_000.0 }), 999),
        ];
        let context = SessionContext::from_json(&json!({ "data": messages }));
        assert_eq!(context.memory, None, "older servers don't report memory");
        assert_eq!(context.written, 160);
        assert_eq!(context.writing, Duration::from_secs(4));
        assert_eq!(context.speed(), Some(40.0));
        assert_eq!(
            SessionContext::default().speed(),
            None,
            "nothing finished yet"
        );
    }

    fn tool(state: &Value) -> Value {
        json!({
            "type": "tool", "id": "call_1", "name": "shell",
            "time": { "created": 1.0, "completed": 2.0 }, "state": state,
        })
    }

    fn step(content: &[Value]) -> Vec<Part> {
        let message = json!({
            "id": "msg_1", "type": "assistant", "agent": "build",
            "model": { "id": "gpt", "providerID": "openai" },
            "time": { "created": 1.0 }, "content": content,
        });
        match Message::from_json(message).expect("a step") {
            Message::Assistant { parts, model, .. } => {
                assert_eq!(model.expect("its model").id, "gpt");
                parts
            }
            other => panic!("an assistant message: {other:?}"),
        }
    }

    #[test]
    fn a_failed_call_says_how_it_failed() {
        let failed = |kind: &str| {
            tool(&json!({
                "status": "error", "input": {},
                "error": { "type": kind, "message": "no" },
            }))
        };
        let parts = step(&[
            failed("rejected"),
            failed("denied"),
            failed("skipped"),
            failed("tool"),
        ]);
        let how: Vec<Option<Failure>> = parts
            .iter()
            .map(|part| match part {
                Part::Tool(call) => call.failure,
                _ => None,
            })
            .collect();
        assert_eq!(
            how,
            [
                Some(Failure::Declined),
                Some(Failure::Denied),
                Some(Failure::Skipped),
                Some(Failure::Tool)
            ]
        );
    }

    #[test]
    fn an_answered_question_carries_its_answers() {
        let parts = step(&[tool(&json!({
            "status": "completed", "input": {}, "content": [],
            "metadata": { "answers": [["Feet"], ["S", "L"]] },
        }))]);
        assert!(matches!(&parts[0], Part::Tool(call)
            if call.answers == ["Feet", "S, L"] && call.failure.is_none()));
    }

    #[test]
    fn a_background_command_with_nonzero_exit_is_not_a_success() {
        let message = Message::from_json(json!({
            "id": "msg_1", "type": "synthetic", "description": "check > log",
            "metadata": { "source": "shell", "state": "completed" },
            "text": "<background-result kind=\"shell\" command=\"check > log\">\nfailed\n\nExit code: 7\n</background-result>"
        })).expect("a note");
        assert!(
            matches!(message, Message::Note { text, .. } if text == "Background command failed")
        );
    }

    #[test]
    fn an_empty_background_result_keeps_the_multiline_command_and_exit() {
        let command = "echo \"hello\" > log\ntrue";
        let message = Message::from_json(json!({
            "id": "msg_1", "type": "synthetic", "description": command,
            "metadata": { "source": "shell", "state": "completed" },
            "text": "<background-result kind=\"shell\" command=\"echo &quot;hello&quot; > log\ntrue\">\n\n\nExit code: 0\n</background-result>"
        })).expect("a note");
        assert!(matches!(message, Message::Note {
            about: About::Background { command: cmd, output, exit: Some(0), failed: false }, ..
        } if cmd == command && output.is_empty()));
    }

    #[test]
    fn only_a_server_report_loses_its_envelope() {
        let text = "<background-result kind=\"subagent\" description=\"review\">\nAll done.\n</background-result>";
        let message = |kind: &str| {
            Message::from_json(json!({
                "id": "msg_1", "type": kind, "text": text, "time": { "created": 0.0 },
                "metadata": { "source": "subagent", "childID": "ses_child" }
            }))
            .expect("a message")
        };
        assert!(
            matches!(message("synthetic"), Message::Report { report, .. } if report.text == "All done.")
        );
        assert!(matches!(message("user"), Message::User { text: prompt, .. } if prompt == text));
    }

    #[test]
    fn a_background_commands_end_names_the_command() {
        let note = |state: &str| {
            Message::from_json(json!({
                "id": "msg_1", "type": "synthetic", "text": "<background-result/>",
                "description": "python3 -m http.server",
                "metadata": { "source": "shell", "state": state },
            }))
            .expect("a note")
        };
        assert!(
            matches!(note("cancelled"), Message::Note { text, about: About::Command(command), .. }
            if text == "Background command stopped" && command == "python3 -m http.server")
        );
        assert!(
            matches!(note("completed"), Message::Note { text, about: About::Command(_), .. }
            if text == "Background command finished")
        );
        assert!(
            matches!(note("error"), Message::Note { text, about: About::Other, .. }
            if text == "Couldn't start python3 -m http.server")
        );
    }
}
