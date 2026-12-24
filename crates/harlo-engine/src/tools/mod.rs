//! The tools a model can call: `read`,
//! `write`, `edit`, `glob`, `grep` and `shell`.
//!
//! A call is first made into a [`Plan`]: its arguments are checked and the
//! file it names is found, links followed. The plan says what permission
//! it needs: its action and resources. For an edit or a write that the
//! rules don't refuse, the file is then opened and its new content and
//! diff are worked out, to show whoever is asked. Then it runs. Errors are
//! written for the model, so it can correct its call.

// Rust guideline compliant 2026-10-09

mod edit_match;
mod file;
mod outline;
mod search;
pub mod shell;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use similar::TextDiff;
use tokio_util::sync::CancellationToken;

pub(crate) use self::file::place;
pub use self::file::{Held, real_path};
use self::file::{Place, within};
use crate::rules::{Effect, Rule};

/// The tools that change no file of the project, whatever they're called
/// with. A tool not named here may: a command, a script, a subagent, a
/// tool from outside.
const LOOKING: &[&str] = &[
    "read",
    "glob",
    "grep",
    "question",
    "todowrite",
    "skill",
    "memory_save",
    "memory_search",
    "memory_get",
    "remember",
    "search_sessions",
    "webfetch",
    "websearch",
];

/// Whether the tool named `tool` leaves the project's files as they are.
pub(crate) fn only_looks(tool: &str) -> bool {
    LOOKING.contains(&tool)
}

/// The tools' definitions, as a model is told about them.
#[must_use]
pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "read",
            "description": "Reads a text file. Each line comes after its number and a tab. Use offset and limit for part of a long file.",
            "parameters": { "type": "object", "properties": {
                "path": { "type": "string", "description": "The file, relative to the project's folder or absolute." },
                "offset": { "type": "integer", "description": "The first line to show, from 1." },
                "limit": { "type": "integer", "description": "How many lines to show." }
            }, "required": ["path"] }
        }),
        json!({
            "name": "write",
            "description": "Writes a whole file, creating it or replacing what it held. To change part of a file, use edit.",
            "parameters": { "type": "object", "properties": {
                "path": { "type": "string" },
                "content": { "type": "string" }
            }, "required": ["path", "content"] }
        }),
        json!({
            "name": "edit",
            "description": "Replaces text in a file. oldString must match exactly one place unless replaceAll is true; include enough surrounding lines to make it unique.",
            "parameters": { "type": "object", "properties": {
                "path": { "type": "string" },
                "oldString": { "type": "string" },
                "newString": { "type": "string" },
                "replaceAll": { "type": "boolean" }
            }, "required": ["path", "oldString", "newString"] }
        }),
        json!({
            "name": "glob",
            "description": "Finds files by name pattern, such as \"*.rs\" or \"src/**/*.ts\", most recently changed first. Ignored files are left out.",
            "parameters": { "type": "object", "properties": {
                "pattern": { "type": "string" },
                "path": { "type": "string", "description": "The folder to search, relative to the project's folder (default: all of it)." }
            }, "required": ["pattern"] }
        }),
        json!({
            "name": "grep",
            "description": "Searches file contents for a regular expression; lists matching lines with their numbers, by file. Ignored files are left out.",
            "parameters": { "type": "object", "properties": {
                "pattern": { "type": "string" },
                "path": { "type": "string", "description": "The folder to search (default: the project's)." },
                "include": { "type": "string", "description": "Only files whose name matches this glob, such as \"*.rs\"." },
                "filesOnly": { "type": "boolean", "description": "List the files with a match and how many lines match, not the lines." }
            }, "required": ["pattern"] }
        }),
        json!({
            "name": "shell",
            "description": "Runs a shell command in the project's folder, without a terminal or input. Long output is cut, and saved whole for you to read.",
            "parameters": { "type": "object", "properties": {
                "command": { "type": "string" },
                "description": { "type": "string", "description": "What the command does, in a few words." },
                "timeout": { "type": "integer", "description": "Milliseconds before it's stopped (default 120000)." },
                "background": { "type": "boolean", "description": "Run it in the background and carry on, for servers and long builds: its output comes to you as a message when it ends." }
            }, "required": ["command"] }
        }),
    ]
}

/// What a call needs permission for, and what to show while asking.
#[derive(Debug, Clone, PartialEq)]
pub struct Permission {
    /// The action: `read`, `edit`, `glob`, `grep`, `shell`, or a tool's
    /// own name.
    pub action: std::borrow::Cow<'static, str>,
    /// What it acts on: paths relative to the project, or the command.
    pub resources: Vec<String>,
    /// What a person sees before answering, such as the diff.
    pub metadata: Map<String, Value>,
}

/// What a call of tool `tool` of catalog `namespace`, called `name`,
/// needs permission for: the tool by its name, on anything.
///
/// What it would do is in its input, shown while asking, and put into
/// words there by the plugin the tool is of, if any.
fn external_permission(name: &str, namespace: &str, tool: &str, input: &Value) -> Permission {
    Permission {
        action: name.to_owned().into(),
        resources: vec!["*".to_owned()],
        metadata: Map::from_iter([
            ("namespace".to_owned(), Value::String(namespace.to_owned())),
            ("tool".to_owned(), Value::String(tool.to_owned())),
            ("input".to_owned(), input.clone()),
        ]),
    }
}

/// What a tool returned.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// What the model reads.
    pub text: String,
    /// What people see, such as the diff or the command's output.
    pub metadata: Map<String, Value>,
    /// Files the call changed, relative to the project.
    pub changed: Vec<String>,
    /// Pictures it returns, such as an image file it read.
    pub pictures: Vec<crate::attachment::File>,
}

/// The text an edit replaces, and with what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    /// The text there now.
    old: String,
    /// The text to put there.
    new: String,
    /// Whether every place that holds it changes, not just one.
    all: bool,
}

/// What an edit makes of its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// What the file held when the call was checked.
    before: String,
    /// What it will hold.
    after: String,
    /// How many places change.
    count: usize,
}

impl Made {
    /// What the file held when the call was checked.
    pub(crate) fn before(&self) -> &str {
        &self.before
    }
}

/// A checked call, ready to ask permission for and run.
#[derive(Debug, Clone)]
pub enum Plan {
    /// Runs a Code Mode script.
    Execute {
        /// The script: an async function's body.
        code: String,
    },
    /// Fetches a web page or file.
    WebFetch {
        /// Its address.
        url: String,
    },
    /// Searches the web.
    WebSearch {
        /// What to find.
        query: String,
    },
    /// Runs a tool a catalog offers on its own, such as an MCP server's.
    External {
        /// The name the model called.
        name: String,
        /// The catalog's namespace for it.
        namespace: String,
        /// Its name there.
        tool: String,
        /// Its input.
        input: Value,
    },
    /// Reads a file.
    Read {
        /// The file.
        path: PathBuf,
        /// Its name as shown, relative to the project when inside it.
        shown: String,
        /// The name the call used, when that is a link to `shown`.
        link: Option<String>,
        /// The first line, from 1.
        offset: usize,
        /// How many lines.
        limit: usize,
        /// Whether what the file declares is listed instead of its text.
        outline: bool,
        /// Whether the text comes as it is, without line numbers and past
        /// the lines and bytes a model is shown; set by
        /// [`Plan::for_script`].
        plain: bool,
    },
    /// Writes a file whole.
    Write {
        /// The file.
        path: PathBuf,
        /// Its name as shown.
        shown: String,
        /// The name the call used, when that is a link to `shown`.
        link: Option<String>,
        /// What it held when the call was checked; none until
        /// [`Plan::opened`].
        before: Option<Held>,
        /// What it will hold.
        after: String,
    },
    /// Changes part of a file.
    Edit {
        /// The file.
        path: PathBuf,
        /// Its name as shown.
        shown: String,
        /// The name the call used, when that is a link to `shown`.
        link: Option<String>,
        /// What to put in place of what.
        edit: Replacement,
        /// What that makes of the file; none until [`Plan::opened`].
        made: Option<Made>,
    },
    /// Finds files by name.
    Glob {
        /// The pattern.
        pattern: String,
        /// The folder searched.
        base: PathBuf,
        /// What the search leaves out, set by [`Plan::sealing`].
        skip: Vec<PathBuf>,
        /// The most files it lists; [`Plan::for_script`] raises it.
        most: usize,
    },
    /// Searches files' contents.
    Grep {
        /// The regular expression.
        pattern: String,
        /// The folder searched.
        base: PathBuf,
        /// Only files whose name matches this glob.
        include: Option<String>,
        /// Whether it lists the files with a match, not the lines.
        files_only: bool,
        /// What the search leaves out, set by [`Plan::sealing`].
        skip: Vec<PathBuf>,
        /// The rules that say which files it may read, set by
        /// [`Plan::guarded`]; none reads them all.
        rules: Option<Vec<(String, Vec<Rule>)>>,
        /// The most files or lines it lists; [`Plan::for_script`] raises
        /// it.
        most: usize,
    },
    /// Saves permanent memory or a daily note.
    MemorySave {
        /// The note and its approval scope.
        draft: crate::memory::Draft,
        /// Either `memory` or `daily`.
        target: &'static str,
        /// The requested day, or today when absent.
        date: Option<String>,
        /// An optional heading, empty when absent.
        section: String,
    },
    /// Searches the current agent's visible memory.
    MemorySearch {
        /// Words to search for.
        query: String,
        /// Maximum number of matches.
        limit: usize,
    },
    /// Reads a range of lines from a memory file.
    MemoryGet {
        /// A path relative to memory, not the project folder.
        path: String,
        /// First line, numbered from one.
        start: usize,
        /// Last line, inclusive.
        end: Option<usize>,
    },
    /// Keeps a note for a legacy call.
    Remember {
        /// The note.
        draft: crate::memory::Draft,
    },
    /// Asks the person; answered through the turn's gate.
    Question {
        /// The questions.
        questions: Vec<crate::question::Question>,
    },
    /// Hands a task to a subagent; started by the turn.
    Subagent {
        /// The task.
        request: crate::subagent::Request,
    },
    /// Writes the session's todo list.
    TodoWrite {
        /// The whole list.
        todos: Vec<crate::todo::Todo>,
    },
    /// Loads a skill's instructions; run by the turn, which knows them.
    Skill {
        /// The skill's ID.
        id: String,
    },
    /// Searches earlier sessions, or reads a message of one, or one whole.
    SearchSessions {
        /// What to find, and where.
        lookup: crate::memory::Lookup,
    },
    /// Runs a command.
    Shell {
        /// The command.
        command: String,
        /// Milliseconds before it's stopped, when the call names them:
        /// otherwise the usual limit holds, [`SHELL_TIMEOUT_MS`].
        timeout_ms: Option<u64>,
        /// Whether it runs in the background.
        background: bool,
        /// Whether it asked to run outside the sandbox.
        outside: bool,
    },
    /// Opens or uses an app on the session's hidden desktop.
    HiddenDesktop {
        /// What it asks for.
        call: crate::hidden_desktop::Call,
    },
}

/// A `glob` or `grep` call's plan, for `pattern`.
fn search_call(name: &str, pattern: String, input: &Map<String, Value>, cwd: &Path) -> Plan {
    let base = input
        .get("path")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .map_or_else(|| real_path(cwd), |p| place(p, cwd).path);
    if name == "glob" {
        return Plan::Glob {
            pattern,
            base,
            skip: Vec::new(),
            most: search::MAX_FILES,
        };
    }
    Plan::Grep {
        pattern,
        base,
        skip: Vec::new(),
        rules: None,
        most: search::MAX_FILES,
        include: input
            .get("include")
            .and_then(Value::as_str)
            .filter(|i| !i.is_empty())
            .map(str::to_owned),
        files_only: input
            .get("filesOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

/// A `shell` call's plan.
fn shell_call(input: &Map<String, Value>) -> Result<Plan, String> {
    let command = input
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "shell needs `command`, as text.".to_owned())?;
    let flag = |name: &str| input.get(name).and_then(Value::as_bool).unwrap_or(false);
    Ok(Plan::Shell {
        command: command.to_owned(),
        timeout_ms: input
            .get("timeout")
            .and_then(Value::as_u64)
            .filter(|t| *t > 0),
        background: flag("background"),
        outside: flag(crate::rules::OUTSIDE_SANDBOX),
    })
}

/// Reads `path` (shown as `shown`): a picture whole, text as numbered
/// lines from `offset`, at most `limit` of them.
async fn read(path: &Path, shown: &str, offset: usize, limit: usize) -> Result<Output, String> {
    // (A file larger than this is a log or data: not to be loaded to show
    // a page.)
    let bytes = loaded(path, shown, READ_FILE_BYTES).await?;
    if let Some(mime) = picture_type(path) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let picture = crate::attachment::File::new(
            &bytes,
            mime,
            json!({ "type": "uri", "uri": format!("file://{}", path.display()) }),
            name,
        );
        return Ok(Output {
            text: format!("Read the picture {shown}; it follows."),
            metadata: Map::new(),
            changed: Vec::new(),
            pictures: vec![picture],
        });
    }
    let content = as_text(bytes, shown)?;
    Ok(Output {
        text: numbered(&content, offset, limit),
        metadata: Map::new(),
        changed: Vec::new(),
        pictures: Vec::new(),
    })
}

/// The bytes of the file at `path`, read off the async threads: see
/// [`file::contents`].
async fn loaded(path: &Path, shown: &str, most: u64) -> Result<Vec<u8>, String> {
    let (path, shown) = (path.to_path_buf(), shown.to_owned());
    tokio::task::spawn_blocking(move || file::contents(&path, &shown, most))
        .await
        .map_err(|e| format!("The read stopped: {e}"))?
}

/// `bytes`, what the file shown as `shown` holds, as text.
fn as_text(bytes: Vec<u8>, shown: &str) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_bytes| format!("Couldn't read {shown}: it isn't text."))
}

/// The text of the file at `path` as it is, for a script: `limit` lines
/// from line `offset`.
async fn read_plain(
    path: &Path,
    shown: &str,
    offset: usize,
    limit: usize,
) -> Result<Output, String> {
    let content = as_text(loaded(path, shown, SCRIPT_READ_BYTES).await?, shown)?;
    let text = if offset <= 1 && limit == usize::MAX {
        content
    } else {
        let lines: Vec<&str> = content.lines().skip(offset - 1).take(limit).collect();
        lines.join("\n")
    };
    Ok(Output {
        text,
        metadata: Map::new(),
        changed: Vec::new(),
        pictures: Vec::new(),
    })
}

/// What the file at `path` declares, for a `read` asked for its outline;
/// for a file that has none, how long it is and why not.
async fn outlined(path: PathBuf, shown: String) -> Result<Output, String> {
    let size = tokio::fs::metadata(&path)
        .await
        .map_err(|e| format!("Couldn't read {shown}: {e}"))?
        .len();
    let text = if !outline::reads(&path) {
        format!(
            "{shown} has no outline: only {} files have one. Read it, or search it with grep.",
            outline::LANGUAGES
        )
    } else if size > outline::MAX_BYTES {
        format!("{shown} is too large to outline. Search it with grep.")
    } else {
        let content = as_text(loaded(&path, &shown, outline::MAX_BYTES).await?, &shown)?;
        // (Off the async threads: a large file takes a moment to read.)
        tokio::task::spawn_blocking(move || {
            let lines = content.lines().count();
            outline::of(&path, &content).map_or_else(
                || format!("{shown}: {lines} lines. It declares no functions or types.\n"),
                |listed| {
                    format!(
                        "{shown}: {lines} lines. What it declares, after the lines each \
                         spans:\n{listed}"
                    )
                },
            )
        })
        .await
        .map_err(|e| format!("The outline stopped: {e}"))?
    };
    Ok(Output {
        text,
        metadata: Map::new(),
        changed: Vec::new(),
        pictures: Vec::new(),
    })
}

/// Adds the `outline` argument to the `read` tool among `definitions`.
pub(crate) fn offer_outline(definitions: &mut [Value]) {
    let Some(read) = definitions.iter_mut().find(|d| d["name"] == "read") else {
        return;
    };
    if let Some(description) = read["description"].as_str() {
        read["description"] = json!(format!(
            "{description} With outline, lists what a source file declares and the lines \
             each function and type spans, instead of its text: do that first for a long \
             file, then read only the part you need."
        ));
    }
    read["parameters"]["properties"]["outline"] = json!({
        "type": "boolean",
        "description": "List the file's functions and types with their lines, not its text."
    });
}

/// Adds the `outside_sandbox` argument to the `shell` tool among
/// `definitions`, for where commands run in a sandbox.
pub(crate) fn offer_leaving(definitions: &mut [Value]) {
    let Some(shell) = definitions.iter_mut().find(|d| d["name"] == "shell") else {
        return;
    };
    shell["parameters"]["properties"][crate::rules::OUTSIDE_SANDBOX] = json!({
        "type": "boolean",
        "description": "Run it outside the sandbox: only after it failed because of the sandbox. The user is asked first."
    });
}

/// The picture type of the file at `path`, judged by its extension, when
/// it's a picture the model can see.
fn picture_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    })
}

/// Lines a read shows when no limit is given.
const READ_LINES: usize = 2000;
/// Bytes one read shows at most, whatever its line limit: about 25,000
/// tokens. A file of ordinary lines reaches the line limit first.
const READ_BYTES: usize = 100 * 1024;
/// The largest file a read loads, in bytes.
const READ_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Bytes of a result from a tool outside the engine (an MCP server's) the
/// model is shown; the whole of a longer one is saved for it to read.
const RESULT_BYTES: usize = 32 * 1024;
/// The default command timeout.
pub(crate) const SHELL_TIMEOUT_MS: u64 = 120_000;

/// The most files or lines a search lists for a script.
///
/// A script filters what it finds and returns little of it, so it may see
/// far more than the hundred a model reads at once; this still keeps a
/// search of everything from filling the script's memory.
const SCRIPT_MOST: usize = 5_000;
/// The largest file a script reads, in bytes: well inside the memory a
/// script may use, and past any source file.
const SCRIPT_READ_BYTES: u64 = 4 * 1024 * 1024;

impl Plan {
    /// Checks a call to tool `name` with `input`, in project folder `cwd`.
    ///
    /// # Errors
    ///
    /// Fails, with a message for the model, when the tool doesn't exist or
    /// an argument is missing or wrong.
    pub fn new(name: &str, input: &Map<String, Value>, cwd: &Path) -> Result<Self, String> {
        let text = |key: &str| -> Result<String, String> {
            input
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("{name} needs `{key}`, as text."))
        };
        let number = |key: &str| input.get(key).and_then(Value::as_u64);
        match name {
            "read" => {
                let Place { path, shown, link } = place(&text("path")?, cwd);
                let offset = number("offset")
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(1)
                    .max(1);
                let limit = number("limit")
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(READ_LINES);
                Ok(Self::Read {
                    path,
                    shown,
                    link,
                    offset,
                    limit,
                    outline: input
                        .get("outline")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    plain: false,
                })
            }
            "write" => {
                let Place { path, shown, link } = place(&text("path")?, cwd);
                Ok(Self::Write {
                    path,
                    shown,
                    link,
                    before: None,
                    after: text("content")?,
                })
            }
            "edit" => {
                let Place { path, shown, link } = place(&text("path")?, cwd);
                let edit = Replacement {
                    old: text("oldString")?,
                    new: text("newString")?,
                    all: input
                        .get("replaceAll")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                };
                Ok(Self::Edit {
                    path,
                    shown,
                    link,
                    edit,
                    made: None,
                })
            }
            "glob" | "grep" => Ok(search_call(name, text("pattern")?, input, cwd)),
            "memory_save" | "memory_search" | "memory_get" => memory_call(name, input),
            "search_sessions" => session_call(input),
            "remember" => remember(input),
            "question" => Ok(Self::Question {
                questions: crate::question::parse(input)?,
            }),
            "skill" => Ok(Self::Skill { id: text("id")? }),
            "subagent" => Ok(Self::Subagent {
                request: crate::subagent::parse(input)?,
            }),
            "todowrite" => Ok(Self::TodoWrite {
                todos: crate::todo::parse(input)?,
            }),
            "shell" => shell_call(input),
            "webfetch" => text("url").map(|url| Self::WebFetch { url }),
            "websearch" => text("query").map(|query| Self::WebSearch { query }),
            "execute" => Ok(Self::Execute {
                code: text("code")?,
            }),
            crate::hidden_desktop::TOOL => {
                crate::hidden_desktop::parse(input).map(|call| Self::HiddenDesktop { call })
            }
            other => Err(format!(
                "There is no tool called `{other}`. The tools are read, write, edit, glob, grep and shell."
            )),
        }
    }

    /// The call with the file it changes opened and the change worked out;
    /// any other call, or one opened already, unchanged.
    ///
    /// An edit whose text isn't there is told what is close to it only
    /// when `shows`, that is, when the file may be read without asking.
    ///
    /// # Errors
    ///
    /// Fails, with a message for the model, when the file can't be read or
    /// the edit can't be placed.
    pub async fn opened(self, shows: bool) -> Result<Self, String> {
        let unopened = matches!(
            self,
            Self::Write { before: None, .. } | Self::Edit { made: None, .. }
        );
        if !unopened {
            return Ok(self);
        }
        tokio::task::spawn_blocking(move || self.open(shows))
            .await
            .map_err(|e| format!("The read stopped: {e}"))?
    }

    /// [`Self::opened`], on this thread.
    fn open(mut self, shows: bool) -> Result<Self, String> {
        match &mut self {
            Self::Write {
                path,
                shown,
                before,
                ..
            } => *before = Some(Held::now(path, shown, READ_FILE_BYTES)?),
            Self::Edit {
                path,
                shown,
                edit,
                made,
                ..
            } => {
                let before = match Held::now(path, shown, READ_FILE_BYTES)? {
                    Held::Text(text) => text,
                    Held::Nothing => {
                        return Err(format!(
                            "There is no file {shown}. To create a file, use write."
                        ));
                    }
                    Held::Other(_) => {
                        return Err(format!("Couldn't read {shown}: it isn't text."));
                    }
                };
                let (after, count) = edited(&before, edit).map_err(|why| {
                    if shows {
                        why
                    } else {
                        format!(
                            "The edit doesn't fit {shown}. Read the file and copy the text to \
                             replace exactly."
                        )
                    }
                })?;
                *made = Some(Made {
                    before,
                    after,
                    count,
                });
            }
            _ => {}
        }
        Ok(self)
    }

    /// The names the file it reads or changes goes by in the rules: where
    /// it is, and the link it was named by, if any.
    fn named(shown: &str, link: Option<&String>) -> Vec<String> {
        std::iter::once(shown.to_owned())
            .chain(link.cloned())
            .collect()
    }

    /// Whether the call only looks, so it can run beside others that do.
    ///
    /// A read, a search of files or of the web, and a fetch: none changes
    /// what another finds, whichever ends first.
    #[must_use]
    pub(crate) fn together(&self) -> bool {
        matches!(
            self,
            Self::Read { .. }
                | Self::Glob { .. }
                | Self::Grep { .. }
                | Self::WebFetch { .. }
                | Self::WebSearch { .. }
                | Self::MemorySearch { .. }
                | Self::MemoryGet { .. }
        )
    }

    /// What the call needs permission for.
    #[must_use]
    pub fn permission(&self) -> Permission {
        let single = |action: &'static str, resource: &str| Permission {
            action: action.into(),
            resources: vec![resource.to_owned()],
            metadata: Map::new(),
        };
        match self {
            Self::Read { shown, link, .. } => Permission {
                action: "read".into(),
                resources: Self::named(shown, link.as_ref()),
                metadata: Map::new(),
            },
            Self::Write {
                shown,
                link,
                before,
                after,
                ..
            } => Permission {
                action: "edit".into(),
                resources: Self::named(shown, link.as_ref()),
                metadata: before
                    .as_ref()
                    .map_or_else(Map::new, |before| files_metadata(shown, before, after)),
            },
            Self::Edit {
                shown, link, made, ..
            } => Permission {
                action: "edit".into(),
                resources: Self::named(shown, link.as_ref()),
                metadata: made.as_ref().map_or_else(Map::new, |made| {
                    files_metadata(shown, &Held::Text(made.before.clone()), &made.after)
                }),
            },
            Self::Glob { pattern, .. } => single("glob", pattern),
            Self::Grep { pattern, .. } => single("grep", pattern),
            Self::MemorySearch { query, .. } => single("memory_search", query),
            Self::MemoryGet { path, .. } => single("memory_get", path),
            Self::Remember { draft } | Self::MemorySave { draft, .. } => {
                let action = match draft.scope {
                    crate::memory::Scope::Project => "remember",
                    crate::memory::Scope::User => crate::rules::REMEMBER_USER,
                };
                single(action, &draft.text)
            }
            Self::Question { questions } => Permission {
                action: "question".into(),
                resources: questions.iter().map(|q| q.question.clone()).collect(),
                metadata: Map::new(),
            },
            Self::Subagent { request } => Permission {
                action: "subagent".into(),
                resources: vec![request.agent.clone()],
                metadata: Map::new(),
            },
            Self::TodoWrite { .. } => Permission {
                action: "todowrite".into(),
                resources: vec!["*".to_owned()],
                metadata: Map::new(),
            },
            Self::Skill { id } => Permission {
                action: "skill".into(),
                resources: vec![id.clone()],
                metadata: Map::new(),
            },
            Self::SearchSessions { lookup } => single(lookup.action(), lookup.asked()),
            Self::Shell { command, .. } => Permission {
                action: "shell".into(),
                resources: vec![command.clone()],
                metadata: Map::new(),
            },
            // (What opens an app is a command like any other.)
            Self::HiddenDesktop { call } => match &call.act {
                crate::hidden_desktop::Act::Open { command } => single("shell", command),
                act => single(crate::hidden_desktop::TOOL, act.name()),
            },
            Self::Execute { .. } => Permission {
                action: "execute".into(),
                resources: vec!["*".to_owned()],
                metadata: Map::new(),
            },
            Self::WebFetch { url } => single("webfetch", url),
            Self::WebSearch { query } => single("websearch", query),
            Self::External {
                name,
                namespace,
                tool,
                input,
            } => external_permission(name, namespace, tool, input),
        }
    }

    /// The call, kept away from the files in `sealed`: Harlo's own, such as
    /// where its server keeps its password, given with their links followed.
    ///
    /// No rule opens them. A search elsewhere leaves them out. A command is
    /// refused when it names one, which stops the plain case and no more:
    /// a command can spell a path in ways this doesn't see.
    ///
    /// # Errors
    ///
    /// Fails, with a message for the model, when the call reads, changes
    /// or names one of them.
    pub fn sealing(mut self, sealed: &[PathBuf]) -> Result<Self, String> {
        if sealed.is_empty() {
            return Ok(self);
        }
        let under = |path: &Path| {
            let real = real_path(path);
            sealed.iter().any(|s| real.starts_with(s))
        };
        let refused = match &mut self {
            Self::Read { path, .. } | Self::Write { path, .. } | Self::Edit { path, .. } => {
                under(path)
            }
            Self::Glob { base, skip, .. } | Self::Grep { base, skip, .. } => {
                *skip = sealed.to_vec();
                under(base)
            }
            Self::Shell { command, .. }
            | Self::HiddenDesktop {
                call:
                    crate::hidden_desktop::Call {
                        act: crate::hidden_desktop::Act::Open { command },
                        ..
                    },
            } => sealed.iter().any(|s| names(command, s)),
            _ => false,
        };
        if refused {
            Err(
                "Refused: that is one of Harlo's own files, which tools don't read or change."
                    .to_owned(),
            )
        } else {
            Ok(self)
        }
    }

    /// What the call needs permission for besides its own action, because
    /// it reaches outside project folder `cwd`; none when it stays inside.
    ///
    /// Symbolic links and `..` are followed first, so a link in the project
    /// to a file elsewhere counts as outside. A call that only reads may
    /// read in the `readable` folders without it.
    #[must_use]
    pub fn outside(&self, cwd: &Path, readable: &[&Path]) -> Option<Permission> {
        let (path, reads) = match self {
            Self::Read { path, .. } => (path, true),
            Self::Glob { base, .. } | Self::Grep { base, .. } => (base, true),
            Self::Write { path, .. } | Self::Edit { path, .. } => (path, false),
            _ => return None,
        };
        let real = real_path(path);
        if real.starts_with(real_path(cwd)) {
            return None;
        }
        if reads
            && readable
                .iter()
                .any(|open| real.starts_with(real_path(open)))
        {
            return None;
        }
        let searched = matches!(self, Self::Glob { .. } | Self::Grep { .. }) && real.is_dir();
        let resource = if searched {
            format!("{}/*", real.display())
        } else {
            real.display().to_string()
        };
        Some(Permission {
            action: crate::rules::OUTSIDE.into(),
            resources: vec![resource],
            // The preview of what would change, for the person asked.
            metadata: self.permission().metadata,
        })
    }

    /// The call as a script makes it, with `input`: a search lists as much
    /// as a script may see, and a read gives the file's text as it is, all
    /// of it unless the script picked lines. Any other call, unchanged.
    ///
    /// A script parses and filters what it gets and returns little of it,
    /// so it isn't held to what a model reads at once.
    #[must_use]
    pub fn for_script(mut self, input: &Map<String, Value>) -> Self {
        match &mut self {
            Self::Glob { most, .. } | Self::Grep { most, .. } => *most = SCRIPT_MOST,
            Self::Read {
                plain,
                limit,
                outline: false,
                ..
            } => {
                *plain = true;
                if !input.contains_key("limit") {
                    *limit = usize::MAX;
                }
            }
            _ => {}
        }
        self
    }

    /// A content search that reads only the files `rules` let be read
    /// without asking; any other call, unchanged.
    ///
    /// A search can't stop to ask about each file it passes, so the files
    /// that reading would ask about, or is refused for, are left out of it.
    #[must_use]
    pub fn guarded(mut self, rules: &[(String, Vec<Rule>)]) -> Self {
        if let Self::Grep { rules: guard, .. } = &mut self {
            *guard = Some(rules.to_vec());
        }
        self
    }

    /// The reading a content search of one file amounts to, in project
    /// folder `cwd`: it is decided as reading that file is.
    #[must_use]
    pub fn reads(&self, cwd: &Path) -> Option<Permission> {
        let Self::Grep { base, .. } = self else {
            return None;
        };
        if !base.is_file() {
            return None;
        }
        Some(Permission {
            action: "read".into(),
            resources: vec![within(base, cwd)],
            metadata: Map::new(),
        })
    }

    /// Runs the call in project folder `cwd`.
    ///
    /// # Errors
    ///
    /// Fails, with a message for the model, when the file can't be read or
    /// written, the file to change changed since the call was checked, or
    /// the command can't start.
    pub async fn run(self, cwd: &Path, stop: &CancellationToken) -> Result<Output, String> {
        match self.opened(true).await? {
            Self::Read {
                path,
                shown,
                offset,
                limit,
                outline,
                plain,
                ..
            } => match (outline, plain) {
                (true, _) => outlined(path, shown).await,
                (false, true) => read_plain(&path, &shown, offset, limit).await,
                (false, false) => read(&path, &shown, offset, limit).await,
            },
            Self::Write {
                path,
                shown,
                before,
                after,
                ..
            } => {
                let before = before.unwrap_or(Held::Nothing);
                let verb = if before == Held::Nothing {
                    "Created"
                } else {
                    "Wrote"
                };
                Ok(Output {
                    text: format!("{verb} {shown}"),
                    metadata: files_metadata(&shown, &before, &after),
                    changed: vec![changed(path, shown, before, after).await?],
                    pictures: Vec::new(),
                })
            }
            Self::Edit {
                path,
                shown,
                made: Some(made),
                ..
            } => {
                let places = if made.count == 1 {
                    "1 replacement".to_owned()
                } else {
                    format!("{} replacements", made.count)
                };
                let before = Held::Text(made.before);
                Ok(Output {
                    text: format!("Edited {shown} ({places})"),
                    metadata: files_metadata(&shown, &before, &made.after),
                    changed: vec![changed(path, shown, before, made.after).await?],
                    pictures: Vec::new(),
                })
            }
            Self::Edit { made: None, .. } => Err("The edit wasn't worked out.".to_owned()),
            search @ (Self::Glob { .. } | Self::Grep { .. }) => search.search(cwd).await,
            Self::Remember { .. }
            | Self::MemorySave { .. }
            | Self::MemorySearch { .. }
            | Self::MemoryGet { .. } => Err("Notes aren't kept on this server.".to_owned()),
            Self::SearchSessions { .. } => {
                Err("Earlier sessions can't be searched here.".to_owned())
            }
            Self::Question { .. } => Err("There's no one to ask here.".to_owned()),
            Self::Execute { .. } => Err("Code Mode isn't available here.".to_owned()),
            Self::External { name, .. } => Err(format!("There is no tool called `{name}` here.")),
            Self::WebFetch { url } => crate::web::fetch(&url, &crate::web::saved_pages()).await,
            Self::WebSearch { .. } => Err("No web search service is set up.".to_owned()),
            Self::Skill { id } => Err(format!("There's no skill {id}.")),
            Self::Subagent { .. } => Err("Subagents can't start here.".to_owned()),
            Self::HiddenDesktop { .. } => Err("There's no hidden desktop here.".to_owned()),
            Self::TodoWrite { todos } => Ok(Output {
                text: crate::todo::summary(&todos),
                metadata: json!({ "todos": todos, "truncated": false })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
                changed: Vec::new(),
                pictures: Vec::new(),
            }),
            // (Where there is a sandbox, the turn runs commands itself.)
            Self::Shell {
                command,
                timeout_ms,
                ..
            } => {
                let limit = timeout_ms.unwrap_or(SHELL_TIMEOUT_MS);
                Ok(shell::run(&command, cwd, None, limit, stop).await)
            }
        }
    }
}

impl Plan {
    /// Runs a `glob` or `grep` off the async threads.
    async fn search(self, cwd: &Path) -> Result<Output, String> {
        // (Where a search starts has its links followed.)
        let cwd = real_path(cwd);
        let text = tokio::task::spawn_blocking(move || match self {
            Self::Glob {
                pattern,
                base,
                skip,
                most,
            } => search::glob(&pattern, &base, &cwd, &skip, most),
            Self::Grep {
                pattern,
                base,
                include,
                files_only,
                skip,
                rules,
                most,
            } => {
                let layers: Option<Vec<(&str, &[Rule])>> = rules.as_ref().map(|rules| {
                    rules
                        .iter()
                        .map(|(name, rules)| (name.as_str(), rules.as_slice()))
                        .collect()
                });
                let allowed = |shown: &str| {
                    layers.as_ref().is_none_or(|layers| {
                        crate::rules::decide(layers, "read", shown).effect == Effect::Allow
                    })
                };
                let guard: Option<&dyn Fn(&str) -> bool> = layers
                    .is_some()
                    .then_some(&allowed as &dyn Fn(&str) -> bool);
                let wanted = search::Wanted {
                    pattern: &pattern,
                    include: include.as_deref(),
                    files_only,
                    most,
                };
                search::grep(wanted, &base, &cwd, &skip, guard)
            }
            _ => Err("not a search".to_owned()),
        })
        .await
        .map_err(|e| format!("The search stopped: {e}"))??;
        Ok(Output {
            text,
            metadata: Map::new(),
            changed: Vec::new(),
            pictures: Vec::new(),
        })
    }
}

/// Looks up a conversation by message, session or query.
fn session_call(input: &Map<String, Value>) -> Result<Plan, String> {
    use crate::memory::{Find, Lookup};

    let given = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    };
    let find = match (given("message"), given("session")) {
        (Some(message), _) => Find::Message(message.to_owned()),
        (None, Some(session)) => Find::Session(session.to_owned()),
        (None, None) => Find::Words(
            input
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| "search_sessions needs `query`, as text.".to_owned())?
                .to_owned(),
        ),
    };
    let everywhere = input.get("everywhere").and_then(Value::as_bool) == Some(true);
    Ok(Plan::SearchSessions {
        lookup: Lookup { find, everywhere },
    })
}

/// Checks memory arguments without resolving paths against the working directory.
fn memory_call(name: &str, input: &Map<String, Value>) -> Result<Plan, String> {
    use crate::memory::{Draft, Scope};

    let optional = |key: &str| {
        input
            .get(key)
            .map(|v| {
                v.as_str()
                    .map(str::trim)
                    .ok_or_else(|| format!("{name} needs `{key}` as text."))
            })
            .transpose()
    };
    let required = |key: &str| {
        optional(key)?
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{name} needs nonempty `{key}`."))
    };
    let number = |key: &str| {
        input
            .get(key)
            .map(|v| {
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{name} needs `{key}` as a positive integer."))
            })
            .transpose()
    };
    match name {
        "memory_search" => Ok(Plan::MemorySearch {
            query: required("query")?,
            limit: number("limit")?.unwrap_or(8),
        }),
        "memory_get" => {
            let path = required("path")?;
            if path.contains(['\\', ':', '\0'])
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                return Err(
                    "memory_get needs a path relative to memory. Use read for project files."
                        .to_owned(),
                );
            }
            let start = number("startLine")?.unwrap_or(1);
            let end = number("endLine")?;
            if end.is_some_and(|last| last < start) {
                return Err("memory_get's endLine must not precede startLine.".to_owned());
            }
            Ok(Plan::MemoryGet { path, start, end })
        }
        "memory_save" => {
            let scope = match optional("scope")? {
                None | Some("global") => Scope::User,
                Some("project") => Scope::Project,
                Some(_) => return Err("memory_save's scope must be global or project.".to_owned()),
            };
            let target = match optional("target")? {
                None | Some("memory") => "memory",
                Some("daily") => "daily",
                Some(_) => return Err("memory_save's target must be memory or daily.".to_owned()),
            };
            let section = optional("section")?.unwrap_or_default();
            if section.contains(['\r', '\n']) {
                return Err("memory_save's section must be a single heading.".to_owned());
            }
            Ok(Plan::MemorySave {
                draft: Draft {
                    text: required("content")?,
                    scope,
                    replaces: None,
                    standing: input.get("standing").and_then(Value::as_bool),
                },
                target,
                date: optional("date")?.map(str::to_owned),
                section: section.to_owned(),
            })
        }
        _ => Err(format!("Unknown memory tool `{name}`.")),
    }
}

/// Checks a `remember` call.
fn remember(input: &Map<String, Value>) -> Result<Plan, String> {
    let text = input
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "remember needs `text`, as text.".to_owned())?;
    let scope = match input.get("scope").and_then(Value::as_str) {
        None | Some("project") => crate::memory::Scope::Project,
        Some("user") => crate::memory::Scope::User,
        Some(other) => {
            return Err(format!(
                "remember's scope is project or user, not `{other}`."
            ));
        }
    };
    Ok(Plan::Remember {
        draft: crate::memory::Draft {
            text,
            scope,
            replaces: input
                .get("replaces")
                .and_then(Value::as_str)
                .filter(|r| !r.is_empty())
                .map(str::to_owned),
            standing: input.get("standing").and_then(Value::as_bool),
        },
    })
}

/// Whether `command` names `path`, in full or from the home folder (`~/…`).
///
/// On macOS a path under `/private` is also named without it: `/tmp`,
/// `/var` and `/etc` there are links to `/private/tmp` and the others.
fn names(command: &str, path: &Path) -> bool {
    let full = path.display().to_string();
    if command.contains(&full) {
        return true;
    }
    if cfg!(target_os = "macos")
        && let Some(short) = full.strip_prefix("/private")
        && command.contains(short)
    {
        return true;
    }
    std::env::var_os("HOME")
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        .is_some_and(|rest| {
            let rest = rest.display().to_string();
            ["~/", "$HOME/", "${HOME}/"]
                .iter()
                .any(|home| command.contains(&format!("{home}{rest}")))
        })
}

/// Writes `after` to the file at `path`, shown as `shown`, if it still
/// holds `before`; returns its name.
///
/// Someone may have changed it since the call was checked, above all while
/// a person was asked: what they wrote isn't lost.
///
/// # Errors
///
/// Fails, with a message for the model, when it changed or can't be
/// written.
async fn changed(
    path: PathBuf,
    shown: String,
    before: Held,
    after: String,
) -> Result<String, String> {
    let write = move || {
        if Held::now(&path, &shown, READ_FILE_BYTES)? != before {
            return Err(format!(
                "{shown} changed since this was checked. Read it again and redo the change."
            ));
        }
        file::replace(&path, after.as_bytes())
            .map(|()| shown.clone())
            .map_err(|e| format!("Couldn't write {shown}: {e}"))
    };
    tokio::task::spawn_blocking(write)
        .await
        .map_err(|e| format!("The write stopped: {e}"))?
}

/// `before` with `edit` made: in one place (matched with care), or in every
/// exact place when it says all; and in how many.
fn edited(before: &str, edit: &Replacement) -> Result<(String, usize), String> {
    let Replacement { old, new, all } = edit;
    if *all {
        let count = before.matches(old).count();
        if old.is_empty() || count == 0 {
            return Err(
                "The old text isn't in the file. Read it and copy the text to replace exactly."
                    .to_owned(),
            );
        }
        return Ok((before.replace(old, new), count));
    }
    let edit = edit_match::Edit {
        old: old.clone(),
        new: new.clone(),
    };
    edit_match::apply(before, &[edit]).map(|(after, _)| (after, 1))
}

/// The diff of one file, as a tool reports it in `metadata.files`.
fn files_metadata(shown: &str, before: &Held, after: &str) -> Map<String, Value> {
    let old = before.text().unwrap_or_default();
    let diff = TextDiff::from_lines(old, after);
    let (mut additions, mut deletions) = (0, 0);
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => additions += 1,
            similar::ChangeTag::Delete => deletions += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    let patch = diff.unified_diff().header(shown, shown).to_string();
    let status = if *before == Held::Nothing {
        "added"
    } else {
        "modified"
    };
    let mut metadata = Map::new();
    metadata.insert(
        "files".to_owned(),
        json!([{ "file": shown, "patch": patch, "status": status, "additions": additions, "deletions": deletions }]),
    );
    metadata
}

/// Lines `offset`.. of `content`, at most `limit`, each with its number.
///
/// A very long line is cut short, and the lines stop at [`READ_BYTES`]
/// if that comes before `limit`; what follows says where to read on.
fn numbered(content: &str, offset: usize, limit: usize) -> String {
    let total = content.lines().count();
    let mut out = String::new();
    let mut shown_to = offset - 1;
    for (i, line) in content.lines().enumerate().skip(offset - 1).take(limit) {
        let line = shell::short_line(line);
        // (The first line asked for is always shown.)
        if !out.is_empty() && out.len() + line.len() > READ_BYTES {
            break;
        }
        // A number and a tab, as `cat -n` writes them and no wider:
        // padding and a colon cost three more tokens on every line.
        let _ = writeln!(out, "{}\t{line}", i + 1);
        shown_to = i + 1;
    }
    if shown_to < total && !out.is_empty() {
        let _ = writeln!(
            out,
            "({} more lines; read on with offset {})",
            total - shown_to,
            shown_to + 1
        );
    }
    if out.is_empty() {
        out.push_str(if total == 0 {
            "(The file is empty.)\n"
        } else {
            "(No lines there: the file is shorter.)\n"
        });
    }
    out
}

/// A result from a tool outside the engine, as the model is shown it.
///
/// One longer than [`RESULT_BYTES`] is saved whole under `spill`, and the
/// model gets its start and where the rest is.
pub(crate) fn outside_result(value: &Value, spill: &Path) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        // (Without the spaces and line breaks: they cost tokens.)
        other => other.to_string(),
    };
    if text.len() <= RESULT_BYTES {
        return text;
    }
    let mut end = RESULT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    // Saved in lines, so it can be read in parts and searched.
    let whole = match value {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_else(|_| text.clone()),
    };
    let saved = crate::web::private_folder(spill).ok().and_then(|()| {
        let path = spill.join(format!("{}.txt", crate::id::ascending_id("result")));
        std::fs::write(&path, &whole).ok().map(|()| path)
    });
    let rest = match saved {
        Some(path) => format!(
            "the whole result is saved in {}: read it in parts or search it with grep",
            path.display()
        ),
        None => "the rest couldn't be saved: ask the tool for less at a time".to_owned(),
    };
    format!(
        "{}\n… ({} of {} bytes shown; {rest})",
        &text[..end],
        end,
        text.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    #[test]
    fn memory_writes_share_the_legacy_approvals_but_default_to_global() {
        let plan = |name, args| Plan::new(name, &input(args), Path::new(".")).expect("valid call");
        let global = plan("memory_save", json!({"content": "Use tabs."}));
        let user = plan("remember", json!({"text": "Use tabs.", "scope": "user"}));
        assert_eq!(global.permission(), user.permission());
        assert_eq!(global.permission().action, crate::rules::REMEMBER_USER);
        assert!(!global.together());
        assert!(matches!(
            global,
            Plan::MemorySave {
                target: "memory",
                date: None,
                ..
            }
        ));

        let daily = plan(
            "memory_save",
            json!({
                "content": "Use tabs.", "target": "daily", "scope": "project",
                "date": "2026-12-02", "section": "Style"
            }),
        );
        let project = plan("remember", json!({"text": "Use tabs."}));
        assert_eq!(daily.permission(), project.permission());
        assert_eq!(daily.permission().action, "remember");
        assert!(
            matches!(daily, Plan::MemorySave { target: "daily", date: Some(date), section, .. }
            if date == "2026-12-02" && section == "Style")
        );
    }

    #[test]
    fn memory_reads_use_relative_paths_and_one_based_ranges() {
        let plan = |name, args| Plan::new(name, &input(args), Path::new("."));
        let search = plan("memory_search", json!({"query": "tabs"})).expect("query");
        assert!(search.together());
        assert!(matches!(search, Plan::MemorySearch { limit: 8, .. }));
        let get = plan(
            "memory_get",
            json!({"path": "global/USER.md", "endLine": 4}),
        )
        .expect("range");
        assert!(get.together());
        assert!(matches!(
            get,
            Plan::MemoryGet {
                start: 1,
                end: Some(4),
                ..
            }
        ));
        for (name, args) in [
            ("memory_get", json!({"path": "../USER.md"})),
            ("memory_get", json!({"path": "/MEMORY.md"})),
            ("memory_get", json!({"path": "MEMORY.md", "startLine": 0})),
            (
                "memory_get",
                json!({"path": "MEMORY.md", "startLine": 3, "endLine": 2}),
            ),
            ("memory_search", json!({"query": "   "})),
            ("memory_search", json!({"query": "tabs", "limit": -1})),
            ("memory_save", json!({"content": "rule", "scope": false})),
            ("memory_save", json!({"content": "rule", "scope": "folder"})),
            ("memory_save", json!({"content": "rule", "target": "other"})),
        ] {
            assert!(plan(name, args).is_err(), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_read_is_bounded_in_bytes_as_well_as_lines() {
        // A minified file: one line far past any limit.
        let minified = format!("{}\nlast\n", "x".repeat(300_000));
        let shown = numbered(&minified, 1, READ_LINES);
        assert!(shown.len() < 3_000, "{}", shown.len());
        assert!(shown.contains("more characters on this line)"));
        assert!(shown.ends_with("2\tlast\n"));

        // Many long lines: it stops at the size limit and says where to go on.
        let wide = format!("{}\n", "y".repeat(1_000)).repeat(150);
        let shown = numbered(&wide, 1, READ_LINES);
        assert!(shown.len() <= READ_BYTES + 100, "{}", shown.len());
        let lines = shown.lines().filter(|l| l.contains("\ty")).count();
        assert!((90..150).contains(&lines), "{lines}");
        assert!(
            shown.ends_with(&format!(
                "({} more lines; read on with offset {})\n",
                150 - lines,
                lines + 1
            )),
            "{}",
            &shown[shown.len() - 80..]
        );
        // Reading on from there reaches the end.
        let rest = numbered(&wide, lines + 1, READ_LINES);
        assert!(rest.contains("\n150\ty") && !rest.contains("more lines"));
        assert_eq!(
            numbered("a\n", 5, 10),
            "(No lines there: the file is shorter.)\n"
        );
    }

    #[test]
    fn a_long_result_from_outside_is_cut_and_saved_whole() {
        let dir = tempfile::tempdir().expect("scratch");
        assert_eq!(outside_result(&json!("hi"), dir.path()), "hi");
        assert_eq!(
            outside_result(&json!({ "a": [1, 2] }), dir.path()),
            r#"{"a":[1,2]}"#
        );
        assert_eq!(std::fs::read_dir(dir.path()).expect("list").count(), 0);

        let rows: Vec<Value> = (0..5_000).map(|n| json!({ "row": n })).collect();
        let shown = outside_result(&json!({ "rows": rows }), dir.path());
        assert!(shown.len() < RESULT_BYTES + 300, "{}", shown.len());
        assert!(shown.starts_with(r#"{"rows":[{"row":0}"#));
        let saved = std::fs::read_dir(dir.path())
            .expect("list")
            .next()
            .expect("a file")
            .expect("entry")
            .path();
        assert!(shown.contains(&saved.display().to_string()), "{shown}");
        let whole = std::fs::read_to_string(saved).expect("saved");
        assert!(whole.contains("\"row\": 4999"));
        assert!(whole.lines().count() > 5_000, "in lines, to read in parts");
    }

    #[test]
    fn links_and_parent_folders_dont_hide_a_file_outside_the_project() {
        let dir = tempfile::tempdir().expect("dir");
        let project = dir.path().join("project");
        let secrets = dir.path().join("secrets");
        std::fs::create_dir_all(project.join("src")).expect("project");
        std::fs::create_dir_all(&secrets).expect("secrets");
        std::fs::write(secrets.join("key"), "k\n").expect("key");
        std::fs::write(project.join("src/a.rs"), "a\n").expect("a.rs");
        std::os::unix::fs::symlink(&secrets, project.join("link")).expect("link");
        let real = secrets.canonicalize().expect("real");
        let outside = |name: &str, args: Value| {
            Plan::new(name, &input(args), &project)
                .expect("plan")
                .outside(&project, &[])
                .map(|p| (p.action.to_string(), p.resources))
        };
        let asks = |resource: String| Some((crate::rules::OUTSIDE.to_owned(), vec![resource]));

        assert_eq!(outside("read", json!({ "path": "src/a.rs" })), None);
        assert_eq!(outside("read", json!({ "path": "src/../src/a.rs" })), None);
        assert_eq!(
            outside("write", json!({ "path": "new/b.rs", "content": "b" })),
            None
        );
        let key = real.join("key").display().to_string();
        assert_eq!(
            outside("read", json!({ "path": "link/key" })),
            asks(key.clone())
        );
        assert_eq!(
            outside("read", json!({ "path": "../secrets/key" })),
            asks(key.clone())
        );
        assert_eq!(
            outside("read", json!({ "path": secrets.join("key") })),
            asks(key)
        );
        // Through folders that don't exist yet, then a link.
        assert_eq!(
            outside(
                "write",
                json!({ "path": "new/../link/made", "content": "x" })
            ),
            asks(real.join("made").display().to_string())
        );
        assert_eq!(
            outside("grep", json!({ "pattern": "k", "path": "link" })),
            asks(format!("{}/*", real.display()))
        );

        // A call that only reads may read where it's told it may.
        let reading =
            Plan::new("read", &input(json!({ "path": "link/key" })), &project).expect("plan");
        assert_eq!(reading.outside(&project, &[secrets.as_path()]), None);
        let writing = Plan::new(
            "write",
            &input(json!({ "path": "link/key", "content": "x" })),
            &project,
        )
        .expect("plan");
        assert!(writing.outside(&project, &[secrets.as_path()]).is_some());
    }

    #[test]
    fn no_call_reads_changes_or_names_a_sealed_file() {
        let dir = tempfile::tempdir().expect("dir");
        let project = dir.path().join("project");
        let own = dir.path().join("own");
        std::fs::create_dir_all(&project).expect("project");
        std::fs::create_dir_all(&own).expect("own");
        std::fs::write(own.join("service.json"), "password\n").expect("secret");
        std::fs::write(own.join("server.log"), "started\n").expect("log");
        let sealed = [real_path(&own.join("service.json"))];
        let plan = |name: &str, args: Value| {
            Plan::new(name, &input(args), &project)
                .expect("plan")
                .sealing(&sealed)
        };
        let secret = own.join("service.json");

        plan("read", json!({ "path": secret })).expect_err("sealed");
        plan("write", json!({ "path": secret, "content": "x" })).expect_err("sealed");
        plan("read", json!({ "path": "../own/service.json" })).expect_err("sealed");
        plan("read", json!({ "path": own.join("server.log") })).expect("not sealed");
        let cat = format!("cat {}", secret.display());
        plan("shell", json!({ "command": cat })).expect_err("names it");
        plan("shell", json!({ "command": "ls" })).expect("names nothing");

        // A search around it leaves it out.
        let found = |name: &str, pattern: &str| {
            let plan = plan(name, json!({ "pattern": pattern, "path": own })).expect("allowed");
            match &plan {
                Plan::Glob {
                    pattern,
                    base,
                    skip,
                    most,
                } => search::glob(pattern, base, &project, skip, *most),
                Plan::Grep {
                    pattern,
                    base,
                    skip,
                    ..
                } => {
                    let wanted = search::Wanted {
                        pattern,
                        include: None,
                        files_only: false,
                        most: search::MAX_FILES,
                    };
                    search::grep(wanted, base, &project, skip, None)
                }
                other => panic!("{other:?} isn't a search"),
            }
            .expect("search")
        };
        let files = found("glob", "*");
        assert!(
            files.contains("server.log") && !files.contains("service.json"),
            "{files}"
        );
        assert_eq!(found("grep", "password"), "No matches.");
    }

    #[tokio::test]
    async fn an_edit_shows_its_diff_before_it_runs_and_refuses_a_changed_file() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join("a.txt"), "alpha\n").expect("write");
        let plan = Plan::new(
            "edit",
            &input(json!({ "path": "a.txt", "oldString": "alpha", "newString": "omega" })),
            dir.path(),
        )
        .expect("plan")
        .opened(true)
        .await
        .expect("opened");
        let ask = plan.permission();
        assert_eq!(
            (ask.action, ask.resources.as_slice()),
            ("edit".into(), ["a.txt".to_owned()].as_slice())
        );
        let file = &ask.metadata["files"][0];
        assert_eq!(
            (file["additions"].as_u64(), file["deletions"].as_u64()),
            (Some(1), Some(1))
        );
        assert!(
            file["patch"]
                .as_str()
                .is_some_and(|p| p.contains("-alpha\n+omega")),
            "{file}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).expect("read"),
            "alpha\n",
            "nothing written yet"
        );

        let stop = CancellationToken::new();
        let out = plan.clone().run(dir.path(), &stop).await.expect("ran");
        assert_eq!(out.text, "Edited a.txt (1 replacement)");
        assert_eq!(out.changed, ["a.txt"]);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).expect("read"),
            "omega\n"
        );
        // Run again: the file isn't what was checked any more.
        assert!(
            plan.run(dir.path(), &stop)
                .await
                .is_err_and(|e| e.contains("changed since"))
        );
    }

    #[tokio::test]
    async fn a_write_keeps_what_was_written_while_it_waited() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("a.txt");
        let write = |content: &str| {
            let args = input(json!({ "path": "a.txt", "content": content }));
            Plan::new("write", &args, dir.path()).expect("plan")
        };
        let stop = CancellationToken::new();
        let created = write("one\n").run(dir.path(), &stop).await.expect("ran");
        assert_eq!(created.text, "Created a.txt");
        for theirs in [&b"theirs\n"[..], b"\xff\xfe"] {
            let waiting = write("mine\n").opened(true).await.expect("opened");
            std::fs::write(&file, theirs).expect("someone writes");
            let why = waiting.run(dir.path(), &stop).await.expect_err("changed");
            assert!(why.contains("changed since"), "{why}");
            assert_eq!(std::fs::read(&file).expect("read"), theirs);
        }
        let written = write("mine\n").run(dir.path(), &stop).await.expect("ran");
        assert_eq!(written.text, "Wrote a.txt");
        assert_eq!(std::fs::read(&file).expect("read"), b"mine\n");
    }

    #[test]
    fn an_edit_that_doesnt_fit_shows_the_file_only_when_it_may_be_read() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join(".env"), "KEY=hunter2\nPORT=1\n").expect("write");
        let args = json!({ "path": ".env", "oldString": "KEY=x\nPORT=1", "newString": "" });
        let plan = Plan::new("edit", &input(args), dir.path()).expect("plan");
        let why = plan.clone().open(true).expect_err("it isn't there");
        assert!(why.contains("hunter2"), "{why}");
        let why = plan.open(false).expect_err("it isn't there");
        assert!(!why.contains("hunter2") && !why.contains("KEY"), "{why}");
    }

    #[test]
    fn bad_calls_say_what_to_fix() {
        let dir = tempfile::tempdir().expect("dir");
        assert!(
            Plan::new(
                "edit",
                &input(json!({ "path": "nope.txt", "oldString": "a", "newString": "b" })),
                dir.path()
            )
            .and_then(|plan| plan.open(true))
            .is_err_and(|e| e.contains("To create a file, use write"))
        );
        assert!(
            Plan::new("read", &input(json!({})), dir.path())
                .is_err_and(|e| e.contains("needs `path`"))
        );
        assert!(
            Plan::new("bash", &input(json!({})), dir.path())
                .is_err_and(|e| e.contains("no tool called `bash`"))
        );
    }

    #[test]
    fn reads_are_numbered_and_say_what_is_left() {
        assert_eq!(
            numbered("a\nb\nc\n", 2, 1),
            "2\tb\n(1 more lines; read on with offset 3)\n"
        );
    }
}
