//! A session's timeline as rows: prompts, answers, thoughts, tool calls.
//!
//! [`entries`] flattens a session's stored messages into rows, oldest first.
//! [`Live`] turns the live event stream into changes to those rows while a
//! session works. Both give a row the same key, so when a run ends and the
//! history is reloaded, the rows that were streamed are kept as they are.
//!
//! Keys: a prompt is its message ID; text and reasoning are
//! `{message}/text/{n}` and `{message}/thought/{n}`, counted per kind within
//! the message; a tool call is `{message}/tool/{call ID}`; a subagent's
//! report is the ID of the message it arrives as; a change of model is
//! `{message}/model`, by the first step the new model took.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use harlo_client::{
    About, EventKind, Failure, FileDiff, Message, ModelRef, Part, Picture, Report, ScriptCall,
    ShellRun, ToolCall, ToolStatus,
};
use serde_json::Value;

/// The tool that hands work to a subagent in a child session.
const SUBAGENT: &str = "subagent";

/// The tool an agent keeps its todo list with; each call sends the whole list.
const TODO_WRITE: &str = "todowrite";

/// Characters a tool detail or thought summary keeps before "…".
const SUMMARY_CHARS: usize = 120;

/// One row in a session's timeline.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// Something the user sent.
    Prompt {
        /// Stable row key.
        key: String,
        /// The prompt text.
        text: String,
        /// Names of the files and images sent with it.
        attachments: Vec<String>,
        /// The pictures among them, shown under the prompt.
        pictures: Vec<Picture>,
        /// Names of the skills loaded with it.
        skills: Vec<String>,
        /// The agent that answered it, such as `build`, once a step has.
        agent: Option<String>,
        /// The model that answered it, once a step by one has.
        model: Option<ModelRef>,
    },
    /// Answer text from the model, as Markdown.
    Answer {
        /// Stable row key.
        key: String,
        /// The Markdown text.
        text: String,
    },
    /// The model's reasoning, shown as one line (see [`summarize`]).
    Thought {
        /// Stable row key.
        key: String,
        /// The whole reasoning text.
        text: String,
    },
    /// A tool call, shown as one line, with the changes it made below.
    Tool {
        /// Stable row key.
        key: String,
        /// The tool's own name, such as `edit` or `bash`.
        name: String,
        /// The tool's name for people, such as `Edit` or `Bash`.
        label: String,
        /// The call's main argument, such as a path or a command.
        detail: String,
        /// Where the call is.
        status: ToolStatus,
        /// How long it took, once finished.
        took: Option<Duration>,
        /// The files it changed, once it finished: an edit's or a write's.
        files: Vec<FileDiff>,
        /// The list a todo call wrote, once its arguments are known.
        todos: Option<Vec<Todo>>,
        /// The pictures it returned, such as a picture it read.
        pictures: Vec<Picture>,
        /// Why it failed, when it did and the tool said.
        error: Option<String>,
        /// How it failed, when it did.
        failure: Option<Failure>,
        /// What the person answered a question call, an answer per question.
        answers: Vec<String>,
        /// The whole of a command that [`detail`](Self::Tool::detail) only
        /// begins or describes; `None` when that says it all.
        command: Option<String>,
        /// A Code Mode script's code and calls; `None` for other tools.
        script: Option<Box<Script>>,
    },
    /// A model other than the one that gave the reply before answers
    /// from here on.
    Model {
        /// Stable row key.
        key: String,
        /// The model answering.
        model: ModelRef,
    },
    /// Work handed to a subagent, which runs in a child session.
    Subagent {
        /// Stable row key.
        key: String,
        /// The agent's ID, such as `explore`.
        agent: String,
        /// The task's short label.
        task: String,
        /// The child session, once known: the one started, or the one a
        /// follow-up went to.
        child: Option<String>,
        /// Where the handing over is; it finishes as soon as the child starts.
        status: ToolStatus,
    },
    /// What a subagent said when it went idle.
    Report {
        /// Stable row key.
        key: String,
        /// The report.
        report: Report,
    },
    /// A run that didn't succeed.
    Stopped {
        /// Stable row key.
        key: String,
        /// `failed` or `interrupted`.
        outcome: String,
        /// Why it failed, when the server said.
        error: Option<String>,
    },
    /// The conversation being summarized to free up context.
    Compaction {
        /// Stable row key.
        key: String,
        /// Where it is.
        state: Compaction,
    },
    /// A shell command the user ran, with what it printed.
    Shell {
        /// Stable row key: the command's ID, the same in its message and
        /// its events.
        key: String,
        /// The command and how it went.
        run: ShellRun,
    },
    /// A one-line note: a skill loaded, a retry, a failed step.
    Note {
        /// Stable row key.
        key: String,
        /// What happened.
        text: String,
        /// Whether it's a problem.
        warning: bool,
        /// What it's about.
        about: About,
    },
}

/// A Code Mode script: what it runs and the tools it has called.
#[derive(Debug, Clone, PartialEq)]
pub struct Script {
    /// The JavaScript.
    pub code: String,
    /// The tools it called, as it runs and once it ends.
    pub calls: Vec<ScriptCall>,
}

/// Where a compaction is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compaction {
    /// The summary is being written.
    Running,
    /// Done, with the summary.
    Done(String),
    /// It failed, and why.
    Failed(String),
}

impl Script {
    /// Whether a plugin drew pictures or a video under any of its calls.
    #[must_use]
    pub fn shows_media(&self) -> bool {
        self.calls
            .iter()
            .any(|call| call.view.as_ref().is_some_and(|v| v.view.shows_media()))
    }

    /// What the call it is running says of how it's going, such as
    /// `comfyui.job · node 3: 8/20`; `None` when nothing is running or
    /// the tool says nothing.
    #[must_use]
    pub fn progress(&self) -> Option<String> {
        self.running_said()
            .map(|(tool, said)| format!("{tool} · {said}"))
    }

    /// The running call's tool and what it last said of how it's going,
    /// such as `("comfyui.job", "node 3: 8/20")`; `None` when nothing is
    /// running or the tool says nothing.
    #[must_use]
    pub fn running_said(&self) -> Option<(&str, &str)> {
        let call = self.calls.last()?;
        let said = call.progress.as_deref()?;
        matches!(call.status, ToolStatus::Running | ToolStatus::Streaming)
            .then_some((call.tool.as_str(), said))
    }

    /// The call a person declined, which ended the script: its tool and
    /// what it was given, such as `comfyui.download_model ·
    /// DreamShaperXL.safetensors`.
    #[must_use]
    pub fn declined_call(&self) -> Option<String> {
        let call = self.calls.last()?;
        (call.status == ToolStatus::Failed).then(|| match call_detail(&call.input) {
            detail if detail.is_empty() => call.tool.clone(),
            detail => format!("{} · {detail}", call.tool),
        })
    }

    /// What the script does, then how the call it is running says it goes,
    /// given `detail`, the row's own words.
    #[must_use]
    pub fn words(&self, detail: &str, failed: bool) -> String {
        let title = self.title(detail, failed);
        match self.running_said() {
            None => title,
            Some((tool, said)) if title.is_empty() => format!("{tool} · {said}"),
            // The title already names the running call.
            Some((tool, said)) if title.contains(tool) => format!("{title} · {said}"),
            Some((tool, said)) => format!("{title} — {tool} · {said}"),
        }
    }

    /// What the script's row says about it, given `detail`, the row's own words.
    ///
    /// A script that says what it's for in a comment keeps those words.
    /// One whose few calls each did something that can be said plainly says
    /// that, such as `Scheduled “Morning tests” · weekdays at 09:00`.
    /// Otherwise the row names the tools it called, such as `read ×8, grep`,
    /// in the order it first called each. One that called nothing keeps its
    /// first line, unless it `failed`: then the reason under the row says
    /// more than a line of code does.
    #[must_use]
    pub fn title(&self, detail: &str, failed: bool) -> String {
        if script_purpose(&self.code).is_some() {
            return detail.to_owned();
        }
        let said: Vec<String> = self
            .calls
            .iter()
            .map_while(|call| call_said(&call.tool, &call.input))
            .collect();
        if !said.is_empty() && said.len() == self.calls.len() && said.len() <= SAID_CALLS {
            return said.join(" · ");
        }
        let mut tools: Vec<(&str, usize)> = Vec::new();
        for call in &self.calls {
            match tools.iter_mut().find(|(tool, _)| *tool == call.tool) {
                Some((_, count)) => *count += 1,
                None => tools.push((&call.tool, 1)),
            }
        }
        if tools.is_empty() {
            return if failed {
                String::new()
            } else {
                detail.to_owned()
            };
        }
        let named: Vec<String> = tools
            .iter()
            .map(|(tool, count)| match count {
                1 => (*tool).to_owned(),
                count => format!("{tool} ×{count}"),
            })
            .collect();
        named.join(", ")
    }
}

impl Entry {
    /// The row's stable key.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Prompt { key, .. }
            | Self::Answer { key, .. }
            | Self::Thought { key, .. }
            | Self::Tool { key, .. }
            | Self::Subagent { key, .. }
            | Self::Report { key, .. }
            | Self::Stopped { key, .. }
            | Self::Compaction { key, .. }
            | Self::Shell { key, .. }
            | Self::Model { key, .. }
            | Self::Note { key, .. } => key,
        }
    }

    /// Whether it's a tool call the person decided on: one they answered or
    /// declined, or one a rule of theirs refused.
    #[must_use]
    pub fn is_decision(&self) -> bool {
        matches!(
            self,
            Self::Tool { failure, answers, .. }
                if !answers.is_empty()
                    || matches!(failure, Some(Failure::Declined | Failure::Denied))
        )
    }

    /// Whether it's a script that made something to look at: a plugin drew
    /// pictures or a video under one of its calls, such as a generated image.
    #[must_use]
    pub fn shows_media(&self) -> bool {
        matches!(self, Self::Tool { script: Some(script), .. } if script.shows_media())
    }

    /// Whether it's a tool call that hasn't finished.
    #[must_use]
    pub fn is_running_tool(&self) -> bool {
        matches!(
            self,
            Self::Tool {
                status: ToolStatus::Streaming | ToolStatus::Running,
                ..
            }
        )
    }
}

/// An item on an agent's todo list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Todo {
    /// What's to be done.
    pub content: String,
    /// Where it stands.
    pub status: TodoStatus,
}

/// Where a todo stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodoStatus {
    /// Not started.
    Pending,
    /// Being worked on.
    InProgress,
    /// Done.
    Completed,
    /// Dropped.
    Cancelled,
}

impl TodoStatus {
    fn parse(status: &str) -> Option<Self> {
        Some(match status {
            "pending" => Self::Pending,
            "in_progress" => Self::InProgress,
            "completed" => Self::Completed,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }

    /// Whether nothing more will happen to it: it's done or dropped.
    #[must_use]
    pub fn is_settled(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled)
    }
}

/// The list a `todowrite` call's arguments hold, or `None` for any other call.
///
/// Items with an unknown status are left out.
fn todo_list(name: &str, input: &Value) -> Option<Vec<Todo>> {
    if name != TODO_WRITE {
        return None;
    }
    let items = input["todos"].as_array()?;
    Some(
        items
            .iter()
            .filter_map(|item| {
                Some(Todo {
                    content: item["content"].as_str()?.trim().to_owned(),
                    status: TodoStatus::parse(item["status"].as_str()?)?,
                })
            })
            .collect(),
    )
}

/// The agent's todo list as it stands: the one its last todo call wrote.
///
/// `None` when it hasn't written one; a call that failed doesn't count.
pub fn current_todos<'a, I>(entries: I) -> Option<&'a [Todo]>
where
    I: IntoIterator<Item = &'a Entry>,
    I::IntoIter: DoubleEndedIterator,
{
    entries.into_iter().rev().find_map(|entry| match entry {
        Entry::Tool {
            todos: Some(todos),
            status,
            ..
        } if *status != ToolStatus::Failed => Some(todos.as_slice()),
        _ => None,
    })
}

/// How many items are done, and how many there are to do in all.
///
/// Dropped items count for neither.
#[must_use]
pub fn todo_counts(todos: &[Todo]) -> (usize, usize) {
    let done = todos
        .iter()
        .filter(|t| t.status == TodoStatus::Completed)
        .count();
    let dropped = todos
        .iter()
        .filter(|t| t.status == TodoStatus::Cancelled)
        .count();
    (done, todos.len() - dropped)
}

/// How far a todo list is, such as "2 of 5 done".
#[must_use]
pub fn todo_progress(todos: &[Todo]) -> String {
    let (done, total) = todo_counts(todos);
    format!("{done} of {total} done")
}

/// Adds a model step's rows: its text, reasoning and tool calls, in order.
fn step_rows(rows: &mut Vec<Entry>, id: &str, parts: &[Part]) {
    let (mut texts, mut thoughts) = (0, 0);
    for part in parts {
        match part {
            Part::Text(text) => {
                let key = text_key(id, texts);
                texts += 1;
                if !text.trim().is_empty() {
                    rows.push(Entry::Answer {
                        key,
                        text: text.clone(),
                    });
                }
            }
            Part::Reasoning(text) => {
                let key = thought_key(id, thoughts);
                thoughts += 1;
                if !text.trim().is_empty() {
                    rows.push(Entry::Thought {
                        key,
                        text: text.clone(),
                    });
                }
            }
            Part::Tool(call) if is_hidden(&call.name) => {}
            Part::Tool(call) => rows.push(tool(id, call)),
        }
    }
}

/// Claude Code's lookup of a tool's definition before it calls the tool.
const TOOL_SEARCH: &str = "toolsearch";

/// Whether calls of the tool `name` are left out of the timeline: they
/// say how an agent's program works, not what the agent did.
fn is_hidden(name: &str) -> bool {
    name.eq_ignore_ascii_case(TOOL_SEARCH)
}

/// Whether `a` and `b` are the same model, at any reasoning level.
fn same_model(a: &ModelRef, b: &ModelRef) -> bool {
    a.provider_id == b.provider_id && a.id == b.id
}

fn model_key(message: &str) -> String {
    format!("{message}/model")
}

/// Turns a session's messages into timeline rows, oldest first.
///
/// Empty text and reasoning are skipped, as are message kinds the timeline
/// doesn't show (agent switches) and successful run ends. A step by another
/// model than the step before it is marked with a row of its own.
#[must_use]
pub fn entries(messages: &[Message]) -> Vec<Entry> {
    let mut rows = Vec::new();
    // Whether a step answered the latest prompt already.
    let mut answered = true;
    // The model of the step before.
    let mut before: Option<&ModelRef> = None;
    for message in messages {
        match message {
            Message::User {
                id,
                text,
                attachments,
                pictures,
                skills,
            } => {
                answered = false;
                rows.push(Entry::Prompt {
                    key: id.clone(),
                    text: text.clone(),
                    attachments: attachments.clone(),
                    pictures: pictures.clone(),
                    skills: skills.clone(),
                    agent: None,
                    model: None,
                });
            }
            Message::Assistant {
                id,
                agent,
                model,
                parts,
                ..
            } => {
                // The prompt's first step names the agent that answered it.
                if !answered {
                    answered = true;
                    if let Some(Entry::Prompt {
                        agent: by,
                        model: with,
                        ..
                    }) = rows
                        .iter_mut()
                        .rev()
                        .find(|row| matches!(row, Entry::Prompt { .. }))
                    {
                        *by = Some(agent.clone());
                        with.clone_from(model);
                    }
                }
                if let Some(model) = model {
                    if before.is_some_and(|before| !same_model(before, model)) {
                        rows.push(Entry::Model {
                            key: model_key(id),
                            model: model.clone(),
                        });
                    }
                    before = Some(model);
                }
                step_rows(&mut rows, id, parts);
            }
            Message::Idle { id, outcome, error } if outcome != "succeeded" => {
                rows.push(Entry::Stopped {
                    key: id.clone(),
                    outcome: outcome.clone(),
                    error: error.clone().filter(|why| !why.trim().is_empty()),
                });
            }
            Message::Compaction {
                id,
                status,
                summary,
                error,
            } => rows.push(Entry::Compaction {
                key: id.clone(),
                state: match status.as_str() {
                    "completed" => Compaction::Done(summary.clone().unwrap_or_default()),
                    "failed" => Compaction::Failed(error.clone().unwrap_or_default()),
                    _ => Compaction::Running,
                },
            }),
            Message::Skill { id, name } => rows.push(Entry::Note {
                key: id.clone(),
                text: format!("Loaded the {name} skill"),
                warning: false,
                about: About::Other,
            }),
            Message::Report { id, report } => rows.push(Entry::Report {
                key: id.clone(),
                report: report.clone(),
            }),
            Message::Note { id, text, about } => rows.push(Entry::Note {
                key: id.clone(),
                text: text.clone(),
                warning: false,
                about: about.clone(),
            }),
            Message::Shell { run, .. } => rows.push(Entry::Shell {
                key: run.shell_id.clone(),
                run: run.clone(),
            }),
            Message::Idle { .. } | Message::Other { .. } => {}
        }
    }
    rows
}

/// The agent whose step opens `messages`, before any prompt among them:
/// it answered a prompt that came before them.
#[must_use]
pub fn opening_agent(messages: &[Message]) -> Option<&str> {
    messages
        .iter()
        .find_map(|message| match message {
            Message::User { .. } => Some(None),
            Message::Assistant { agent, .. } => Some(Some(agent.as_str())),
            _ => None,
        })
        .flatten()
}

fn text_key(message: &str, ordinal: impl std::fmt::Display) -> String {
    format!("{message}/text/{ordinal}")
}

fn thought_key(message: &str, ordinal: impl std::fmt::Display) -> String {
    format!("{message}/thought/{ordinal}")
}

/// The row key of the tool call `call` in the message `message`.
#[must_use]
pub fn tool_key(message: &str, call: &str) -> String {
    format!("{message}/tool/{call}")
}

/// Whether the row `key` shows part of what the model replied in the step
/// `message`: its text, a thought or a call.
#[must_use]
pub fn is_of_reply(key: &str, message: &str) -> bool {
    key.strip_prefix(message).is_some_and(|rest| {
        ["/text/", "/thought/", "/tool/"]
            .iter()
            .any(|kind| rest.starts_with(kind))
    })
}

fn tool(message: &str, call: &ToolCall) -> Entry {
    if call.name == SUBAGENT {
        return subagent(
            tool_key(message, &call.id),
            &call.input,
            call.child.clone(),
            call.status,
        );
    }
    Entry::Tool {
        key: tool_key(message, &call.id),
        name: call.name.clone(),
        label: tool_label(&call.name),
        detail: shorten(&tool_detail(&call.name, &call.input)),
        status: call.status,
        took: call.took_ms.map(millis),
        files: changes(&call.name, call.status, &call.input, &call.files),
        todos: todo_list(&call.name, &call.input),
        pictures: call.pictures.clone(),
        error: reason(call.error.as_deref()),
        failure: call.failure,
        answers: call.answers.clone(),
        command: command_of(&call.name, &call.input),
        script: script_of(&call.name, &call.input, &call.calls),
    }
}

/// The last model that took a step in `messages`, if any did.
#[must_use]
pub fn last_model(messages: &[Message]) -> Option<&ModelRef> {
    messages.iter().rev().find_map(|message| match message {
        Message::Assistant { model, .. } => model.as_ref(),
        _ => None,
    })
}

/// The Code Mode tool, which runs a script that calls other tools.
pub const SCRIPT: &str = "execute";

/// The tool that opens and works apps on a desktop nobody sees.
const HIDDEN_DESKTOP: &str = "hidden_desktop";

/// A Code Mode call's script, from its arguments and the calls it made;
/// `None` for other tools.
fn script_of(name: &str, input: &Value, calls: &[ScriptCall]) -> Option<Box<Script>> {
    (name == SCRIPT).then(|| {
        Box::new(Script {
            code: input["code"]
                .as_str()
                .map(|code| code.trim_matches('\n').to_owned())
                .unwrap_or_default(),
            calls: calls.to_vec(),
        })
    })
}

/// Past this many characters a command may not fit its row, so the whole of
/// it is kept to show on asking.
const COMMAND_CHARS: usize = 60;

/// A shell call's whole command, when its row may not say all of it.
fn command_of(name: &str, input: &Value) -> Option<String> {
    let command = match small(name).as_str() {
        "bash" | "shell" => input["command"].as_str()?.trim(),
        _ => return None,
    };
    (command.lines().nth(1).is_some() || command.chars().nth(COMMAND_CHARS).is_some())
        .then(|| command.to_owned())
}

/// What a command that is itself a script, written out after an
/// interpreter's name, is called: the interpreters' names, and the words.
const SCRIPTS: [(&[&str], &str); 5] = [
    (&["python", "pypy"], "a Python script"),
    (&["node", "bun", "deno"], "a JavaScript script"),
    (&["bash", "sh", "zsh", "fish"], "a shell script"),
    (&["ruby"], "a Ruby script"),
    (&["perl"], "a Perl script"),
];

/// Whether `detail` is the words for a script rather than a command.
#[must_use]
pub fn names_script(detail: &str) -> bool {
    SCRIPTS.iter().any(|(_, words)| *words == detail)
}

/// The words for a command that hands an interpreter a script written out
/// in it, as `python3 - <<'PY'` and `python3 -c "…` over several lines do:
/// its first line would say nothing of it.
fn inline_script(command: &str) -> Option<&'static str> {
    command.lines().nth(1)?;
    let line = first_line(command);
    let (before, fed) = line
        .split_once("<<")
        .map_or((line, false), |(before, _)| (before, true));
    // The last command of the line is the one the script goes to.
    let mut words = before
        .rsplit(['&', ';', '|'])
        .next()?
        .split_whitespace()
        .skip_while(|word| word.contains('=') || matches!(*word, "env" | "exec" | "time"));
    let program = words.next()?.rsplit('/').next()?;
    let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let given = if fed {
        // (With a file named too, what follows is the file's input.)
        words.all(|word| word.starts_with('-'))
    } else {
        matches!(words.next(), Some("-c" | "-e" | "-lc"))
    };
    SCRIPTS
        .iter()
        .find(|(names, _)| given && names.contains(&program))
        .map(|(_, words)| *words)
}

/// Why a tool call failed, trimmed, or nothing when it didn't say.
fn reason(error: Option<&str>) -> Option<String> {
    error
        .map(str::trim)
        .filter(|why| !why.is_empty())
        .map(str::to_owned)
}

/// A `subagent` call's row, from its arguments and the child it started.
fn subagent(key: String, input: &Value, child: Option<String>, status: ToolStatus) -> Entry {
    let text = |name: &str| input[name].as_str().unwrap_or_default().to_owned();
    Entry::Subagent {
        key,
        agent: text("agent"),
        task: text("description"),
        // A follow-up names the child it goes to.
        child: child.or_else(|| input["sessionID"].as_str().map(str::to_owned)),
        status,
    }
}

/// The files a finished tool call changed.
///
/// An edit reports its patches. A write reports only its input, so the
/// content it wrote is shown as added.
fn changes(name: &str, status: ToolStatus, input: &Value, files: &[FileDiff]) -> Vec<FileDiff> {
    // A script's changes show as it runs, and stay when it fails: they're real.
    if name == SCRIPT {
        return files.to_vec();
    }
    if status != ToolStatus::Completed {
        return Vec::new();
    }
    if !files.is_empty() || !name.eq_ignore_ascii_case("write") {
        return files.to_vec();
    }
    let path = PATH_KEYS.into_iter().find_map(|key| input[key].as_str());
    match (path, input["content"].as_str()) {
        (Some(path), Some(content)) => vec![crate::diff::written(path, content)],
        _ => Vec::new(),
    }
}

fn millis(ms: f64) -> Duration {
    Duration::from_secs_f64(ms.max(0.0) / 1000.0)
}

/// A change to a timeline's rows, from [`Live::apply`].
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a change is applied as soon as it is made, and most put an entry"
)]
pub enum Change {
    /// Replace the row with this key, or add it at the end.
    Put(Entry),
    /// Add streamed text to an answer or thought; a missing row starts with it.
    Extend {
        /// The row's key.
        key: String,
        /// Whether the row is a thought rather than an answer.
        thought: bool,
        /// The new text.
        delta: String,
    },
    /// Remove the temporary row with this key, if still shown.
    Remove(String),
    /// The reply of the step with this ID starts over: remove the rows of
    /// what came of it before ([`is_of_reply`]).
    Restart(String),
    /// The stream and the rows may disagree: reload the history.
    Reload,
}

/// A tool call seen starting, so later events can complete its row.
#[derive(Debug, Clone)]
struct OpenTool {
    key: String,
    name: String,
    started: f64,
    detail: String,
    input: Value,
    /// A running script's calls so far.
    calls: Vec<ScriptCall>,
    /// A running script's changed files so far.
    files: Vec<FileDiff>,
}

/// A prompt waiting in the inbox, shown once it's delivered.
#[derive(Debug, Clone)]
struct Waiting {
    text: String,
    attachments: Vec<String>,
    pictures: Vec<Picture>,
    skills: Vec<String>,
}

/// Turns one session's live events into row changes.
///
/// It remembers just enough to finish rows: tool calls that started, and
/// prompts waiting in the inbox. When it can't place an event, or a run
/// ends, it asks for a reload, which makes the rows match the server again.
#[derive(Debug, Clone, Default)]
pub struct Live {
    tools: HashMap<String, OpenTool>,
    waiting: HashMap<String, Waiting>,
    /// Reports from subagents shown already, waiting to be read by the agent.
    reported: HashSet<String>,
    /// Calls under way that the timeline leaves out.
    hidden: HashSet<String>,
    /// The step whose retry notice is visible, until it replies or ends.
    retry: Option<String>,
    /// The model of the last step seen.
    model: Option<ModelRef>,
}

/// How a tool call ended, for its row.
#[derive(Debug, Default)]
struct Ended<'a> {
    took: Option<Duration>,
    pictures: &'a [Picture],
    error: Option<&'a str>,
    failure: Option<Failure>,
    answers: &'a [String],
}

impl Live {
    /// Creates a reducer with nothing in flight.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Says which model took the last step of the history the rows came
    /// from, so the first live step by another one is marked.
    pub fn answered_by(&mut self, model: Option<ModelRef>) {
        self.model = model;
    }

    /// Returns the changes `kind`, which happened at `time` (ms since the Unix
    /// epoch), makes to the session's rows.
    ///
    /// Events for other sessions are the caller's to filter out.
    pub fn apply(&mut self, kind: &EventKind, time: f64) -> Vec<Change> {
        let mut changes = self.changes(kind, time);
        if let Some(waiting) = &self.retry {
            let clear = match kind {
                EventKind::FirstToken { message_id, .. }
                | EventKind::StepEnded { message_id, .. }
                | EventKind::StepFailed { message_id, .. } => message_id == waiting,
                EventKind::Done { .. } => true,
                _ => false,
            };
            if clear && let Some(session) = kind.session_id() {
                self.retry = None;
                changes.insert(0, Change::Remove(format!("{session}/retry")));
            }
        }
        changes
    }

    #[expect(clippy::too_many_lines, reason = "one short arm per event type")]
    fn changes(&mut self, kind: &EventKind, time: f64) -> Vec<Change> {
        match kind {
            EventKind::InboxAdded { item, .. } => {
                // Only user items can become prompts. On delivery, reload server
                // notes from history where their source and status are available.
                if item.kind == "user"
                    && let Some(text) = &item.text
                {
                    self.waiting.insert(
                        item.id.clone(),
                        Waiting {
                            text: text.clone(),
                            attachments: item.attachments.clone(),
                            pictures: item.pictures.clone(),
                            skills: item.skills.clone(),
                        },
                    );
                }
                Vec::new()
            }
            // A report already shown needs nothing more once the agent reads
            // it, unless it has moved.
            EventKind::InboxRemoved {
                item_id,
                message_id,
                ..
            } if self.reported.remove(item_id) => {
                if message_id.is_some() {
                    vec![Change::Remove(item_id.clone()), Change::Reload]
                } else {
                    Vec::new()
                }
            }
            EventKind::SubagentReported { id, report, .. } => {
                self.reported.insert(id.clone());
                vec![Change::Put(Entry::Report {
                    key: id.clone(),
                    report: report.clone(),
                })]
            }
            EventKind::InboxRemoved {
                item_id,
                delivered,
                message_id,
                ..
            } => {
                let shown = match (self.waiting.remove(item_id), delivered) {
                    (Some(waiting), true) => Change::Put(Entry::Prompt {
                        key: message_id.as_ref().unwrap_or(item_id).clone(),
                        text: waiting.text,
                        attachments: waiting.attachments,
                        pictures: waiting.pictures,
                        skills: waiting.skills,
                        agent: None,
                        model: None,
                    }),
                    (None, true) => Change::Reload,
                    (_, false) => return Vec::new(),
                };
                // Under a new ID, the row shown while it was sent goes.
                let old = message_id
                    .is_some()
                    .then(|| Change::Remove(item_id.clone()));
                old.into_iter().chain([shown]).collect()
            }
            // A reply that broke off is asked for again, on the same step.
            EventKind::FirstToken { message_id, .. } => {
                self.tools
                    .retain(|_, open| !is_of_reply(&open.key, message_id));
                vec![Change::Restart(message_id.clone())]
            }
            EventKind::TextDelta {
                message_id,
                ordinal,
                delta,
                ..
            } => vec![Change::Extend {
                key: text_key(message_id, ordinal),
                thought: false,
                delta: delta.clone(),
            }],
            EventKind::ReasoningDelta {
                message_id,
                ordinal,
                delta,
                ..
            } => vec![Change::Extend {
                key: thought_key(message_id, ordinal),
                thought: true,
                delta: delta.clone(),
            }],
            EventKind::TextEnded {
                message_id,
                ordinal,
                text,
                ..
            } if !text.trim().is_empty() => vec![Change::Put(Entry::Answer {
                key: text_key(message_id, ordinal),
                text: text.clone(),
            })],
            EventKind::ReasoningEnded {
                message_id,
                ordinal,
                text,
                ..
            } if !text.trim().is_empty() => vec![Change::Put(Entry::Thought {
                key: thought_key(message_id, ordinal),
                text: text.clone(),
            })],
            EventKind::StepStarted {
                message_id,
                model: Some(model),
                ..
            } => {
                let changed = self
                    .model
                    .as_ref()
                    .is_some_and(|before| !same_model(before, model));
                self.model = Some(model.clone());
                if changed {
                    vec![Change::Put(Entry::Model {
                        key: model_key(message_id),
                        model: model.clone(),
                    })]
                } else {
                    Vec::new()
                }
            }
            EventKind::ToolStarted { call_id, name, .. } if is_hidden(name) => {
                self.hidden.insert(call_id.clone());
                Vec::new()
            }
            EventKind::ToolCalled { call_id, .. } | EventKind::ToolProgress { call_id, .. }
                if self.hidden.contains(call_id) =>
            {
                Vec::new()
            }
            EventKind::ToolEnded { call_id, .. } if self.hidden.remove(call_id) => Vec::new(),
            EventKind::ToolStarted {
                message_id,
                call_id,
                name,
                ..
            } => {
                let open = OpenTool {
                    key: tool_key(message_id, call_id),
                    name: name.clone(),
                    started: time,
                    detail: String::new(),
                    input: Value::Null,
                    calls: Vec::new(),
                    files: Vec::new(),
                };
                let change = Change::Put(open.entry(ToolStatus::Streaming, &[], &Ended::default()));
                self.tools.insert(call_id.clone(), open);
                vec![change]
            }
            EventKind::ToolCalled { call_id, input, .. } => match self.tools.get_mut(call_id) {
                Some(open) => {
                    open.detail = shorten(&tool_detail(&open.name, input));
                    open.input = input.clone();
                    let files = open.files.clone();
                    vec![Change::Put(open.entry(
                        ToolStatus::Running,
                        &files,
                        &Ended::default(),
                    ))]
                }
                None => vec![Change::Reload],
            },
            EventKind::ToolProgress {
                call_id,
                files,
                calls,
                ..
            } => match self.tools.get_mut(call_id) {
                Some(open) => {
                    open.calls.clone_from(calls);
                    open.files.clone_from(files);
                    vec![Change::Put(open.entry(
                        ToolStatus::Running,
                        files,
                        &Ended::default(),
                    ))]
                }
                // Progress before the call is known: the reload after the run
                // catches up.
                None => Vec::new(),
            },
            EventKind::ToolEnded {
                call_id,
                failed,
                error,
                failure,
                answers,
                files,
                child,
                pictures,
                ..
            } => match self.tools.remove(call_id) {
                Some(open) => {
                    let status = if *failed {
                        ToolStatus::Failed
                    } else {
                        ToolStatus::Completed
                    };
                    if open.name == SUBAGENT {
                        return vec![Change::Put(subagent(
                            open.key,
                            &open.input,
                            child.clone(),
                            status,
                        ))];
                    }
                    let took = millis(time - open.started);
                    let row = Change::Put(open.entry(
                        status,
                        files,
                        &Ended {
                            took: Some(took),
                            pictures,
                            error: error.as_deref(),
                            failure: *failure,
                            answers,
                        },
                    ));
                    // A script's last calls are in its stored result, not
                    // its last progress.
                    if open.name == SCRIPT {
                        return vec![row, Change::Reload];
                    }
                    vec![row]
                }
                None => vec![Change::Reload],
            },
            EventKind::StepFailed {
                message_id, error, ..
            } => vec![Change::Put(Entry::Note {
                key: format!("{message_id}/failed"),
                text: format!("The model failed: {error}"),
                warning: true,
                about: About::Other,
            })],
            EventKind::RetryScheduled {
                session_id,
                message_id,
                attempt,
                max_attempts,
                status,
                error,
                ..
            } => {
                self.retry = Some(message_id.clone());
                let text = if *status == Some(504) {
                    format!(
                        "The model provider timed out. Retrying automatically… (attempt {attempt} of {max_attempts})"
                    )
                } else {
                    format!("Retrying (attempt {attempt}): {error}")
                };
                vec![Change::Put(Entry::Note {
                    key: format!("{session_id}/retry"),
                    text,
                    warning: true,
                    about: About::Other,
                })]
            }
            EventKind::SkillActivated { name, .. } => vec![Change::Put(Entry::Note {
                key: format!("skill/{name}/{time}"),
                text: format!("Loaded the {name} skill"),
                warning: false,
                about: About::Other,
            })],
            EventKind::CompactionStarted { session_id } => {
                vec![Change::Put(Entry::Compaction {
                    key: format!("{session_id}/compaction"),
                    state: Compaction::Running,
                })]
            }
            EventKind::CompactionEnded {
                session_id,
                summary,
            } => vec![Change::Put(Entry::Compaction {
                key: format!("{session_id}/compaction"),
                state: Compaction::Done(summary.clone()),
            })],
            EventKind::CompactionFailed { session_id, error } => {
                vec![Change::Put(Entry::Compaction {
                    key: format!("{session_id}/compaction"),
                    state: Compaction::Failed(error.clone()),
                })]
            }
            EventKind::ShellStarted { run, .. } | EventKind::ShellEnded { run, .. } => {
                vec![Change::Put(Entry::Shell {
                    key: run.shell_id.clone(),
                    run: run.clone(),
                })]
            }
            // A kept undo removed messages.
            EventKind::RevertCommitted { .. } => vec![Change::Reload],
            // A finished run reloads, so the rows match what the server stored.
            EventKind::Done { .. } => {
                self.tools.clear();
                self.hidden.clear();
                vec![Change::Reload]
            }
            _ => Vec::new(),
        }
    }
}

impl OpenTool {
    fn entry(&self, status: ToolStatus, files: &[FileDiff], ended: &Ended<'_>) -> Entry {
        if self.name == SUBAGENT {
            return subagent(self.key.clone(), &self.input, None, status);
        }
        Entry::Tool {
            key: self.key.clone(),
            name: self.name.clone(),
            label: tool_label(&self.name),
            detail: self.detail.clone(),
            status,
            took: ended.took,
            files: changes(&self.name, status, &self.input, files),
            todos: todo_list(&self.name, &self.input),
            pictures: ended.pictures.to_vec(),
            error: reason(ended.error),
            failure: ended.failure,
            answers: ended.answers.to_vec(),
            command: command_of(&self.name, &self.input),
            script: script_of(&self.name, &self.input, &self.calls),
        }
    }
}

/// The argument names a tool's path goes by: Harlo's tools and Claude
/// Code's own spell it differently.
const PATH_KEYS: [&str; 5] = ["filePath", "path", "file", "file_path", "notebook_path"];

/// A tool's name without its capitals: Claude Code's own tools (`Bash`,
/// `WebFetch`) are the same things as the tools named in small letters.
fn small(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// The name people see for a tool: `edit` becomes `Edit`, `todowrite` becomes `Todo`,
/// and the searches say what they look for: `glob` is `Find files`.
#[must_use]
pub fn tool_label(name: &str) -> String {
    match small(name).as_str() {
        "bash" | "shell" => "Bash".to_owned(),
        "glob" => "Find files".to_owned(),
        "grep" => "Search in files".to_owned(),
        "todowrite" | "todoread" | "todo" => "Todo".to_owned(),
        "webfetch" => "Fetch".to_owned(),
        "websearch" => "Search".to_owned(),
        "search_sessions" => "Search sessions".to_owned(),
        "apply_patch" | "patch" => "Patch".to_owned(),
        "multiedit" | "notebookedit" => "Edit".to_owned(),
        "askuserquestion" => "Question".to_owned(),
        "background_shell" => "Background shell".to_owned(),
        HIDDEN_DESKTOP => "Hidden desktop".to_owned(),
        SCRIPT => "Script".to_owned(),
        // A tool from outside (an MCP server's, a plugin's) is offered as
        // `<server>_<tool>`, or by Claude Code as `mcp__<server>__<tool>`:
        // its row says both, apart.
        _ => {
            if let Some((server, tool)) = outside_tool(name) {
                return format!("{server} · {tool}");
            }
            let mut chars = name.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}

/// The server and tool of an outside tool's `name`, if it has both.
fn outside_tool(name: &str) -> Option<(&str, &str)> {
    let (server, tool) = match name.strip_prefix("mcp__") {
        Some(rest) => rest.split_once("__")?,
        None => name.split_once('_')?,
    };
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

/// What a call of the hidden desktop's tool does there, in a few words:
/// `open zenity --info`, `click 12`, `keys ctrl+s`.
fn on_hidden_desktop(input: &Value) -> String {
    let field = |key: &str| input[key].as_str();
    let action = field("action").unwrap_or_default();
    let on = match action {
        "open" => field("command").map(|command| first_line(command.trim()).to_owned()),
        "keys" | "fill" | "scroll" => field("text").map(|text| first_line(text).to_owned()),
        "click" => input["ref"].as_i64().map(|number| number.to_string()),
        "read" => field("app").map(str::to_owned),
        _ => None,
    };
    on.map_or_else(|| action.to_owned(), |on| format!("{action} {on}"))
}

/// The argument that says what a tool call did: its path, command, pattern or URL.
#[must_use]
pub fn tool_detail(name: &str, input: &Value) -> String {
    let field = |key: &str| input.get(key).and_then(Value::as_str);
    let found = match small(name).as_str() {
        "bash" | "shell" => {
            let command = field("command").unwrap_or_default().trim();
            return match (inline_script(command), command.lines().count()) {
                (Some(script), _) => script.to_owned(),
                (None, ..2) => command.to_owned(),
                (None, _) => format!("{} …", first_line(command)),
            };
        }
        "grep" | "glob" => field("pattern"),
        "webfetch" => field("url"),
        "websearch" => field("query"),
        // What it looked for, or the session or message it read.
        "search_sessions" => field("query")
            .or_else(|| field("session"))
            .or_else(|| field("message")),
        "task" => field("description"),
        // The first thing it asks; the answer shows before it.
        "question" | "askuserquestion" => input["questions"][0]["question"].as_str(),
        // The script shows below; its row says what it's for, if it says.
        SCRIPT => return script_summary(field("code").unwrap_or_default()),
        HIDDEN_DESKTOP => return on_hidden_desktop(input),
        _ => None,
    };
    if let Some(found) = found {
        return first_line(found).to_owned();
    }
    if let Some(path) = PATH_KEYS.into_iter().find_map(field) {
        return path.to_owned();
    }
    if let Some(todos) = todo_list(name, input) {
        return if todos.is_empty() {
            "Cleared the list".to_owned()
        } else {
            todo_progress(&todos)
        };
    }
    // Otherwise the first short text argument, if any.
    input
        .as_object()
        .and_then(|o| o.values().find_map(Value::as_str))
        .map(|s| first_line(s).to_owned())
        .unwrap_or_default()
}

/// How many calls a script's row says in words before it names tools
/// instead: a row is one line, and three acts fill it.
const SAID_CALLS: usize = 3;

/// What a script's call did, in words, for the calls that have them: the
/// server's schedule tools. `input` is what the call was given, where the
/// server said.
fn call_said(tool: &str, input: &Value) -> Option<String> {
    let said = match tool {
        "automation.create" => {
            let name = input["name"].as_str().filter(|name| !name.is_empty());
            let trigger = &input["trigger"];
            let when = match trigger["type"].as_str() {
                Some("cron") => trigger["cron"].as_str().map(|cron| {
                    crate::schedules::cron_words(cron)
                        .map_or_else(|| format!("cron {cron}"), |words| lower_first(&words))
                }),
                Some("every") => trigger["every"]
                    .as_str()
                    .map(|every| format!("every {every}")),
                Some("at") => trigger["at"].as_str().map(str::to_owned),
                _ => None,
            };
            match (name, when) {
                (Some(name), Some(when)) => format!("Scheduled “{name}” · {when}"),
                (Some(name), None) => format!("Scheduled “{name}”"),
                (None, Some(when)) => format!("Made a schedule · {when}"),
                (None, None) => "Made a schedule".to_owned(),
            }
        }
        "automation.list" => "Looked at the schedules".to_owned(),
        "automation.pause" => "Paused a schedule".to_owned(),
        "automation.resume" => "Resumed a schedule".to_owned(),
        "automation.delete" => "Deleted a schedule".to_owned(),
        _ => return None,
    };
    Some(said)
}

/// `text` with its first letter small, for words that follow others.
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// What a script's call was given, in one short line: its main text
/// argument, or its arguments as compact JSON. A file's name comes before
/// the address it's fetched from.
#[must_use]
pub fn call_detail(input: &Value) -> String {
    let text = match input {
        Value::Null => return String::new(),
        Value::String(text) => first_line(text).to_owned(),
        Value::Object(fields) => [
            "path", "filePath", "filename", "command", "pattern", "url", "query",
        ]
        .into_iter()
        .find_map(|key| fields.get(key).and_then(Value::as_str))
        .map_or_else(|| input.to_string(), |text| first_line(text).to_owned()),
        other => other.to_string(),
    };
    shorten(&text)
}

/// What a script is for: its first comment, or else its first line.
fn script_summary(code: &str) -> String {
    script_purpose(code)
        .or_else(|| code.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or_default()
        .to_owned()
}

/// What a script says it's for: its first comment, if it has one.
fn script_purpose(code: &str) -> Option<&str> {
    code.lines()
        .find_map(|l| l.trim().strip_prefix("//").map(str::trim))
        .filter(|comment| !comment.is_empty())
}

/// The first line of some reasoning, without Markdown emphasis or heading marks.
#[must_use]
pub fn summarize(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let line = line.trim_start_matches('#').trim();
    // Emphasis and code markers anywhere in the line, as in "**Planning** the look".
    // Single underscores stay: they're usually in names such as `snake_case`.
    let plain = line.replace(['*', '`'], "").replace("__", "");
    shorten(plain.trim())
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default().trim()
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(SUMMARY_CHARS) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}
