//! A session's timeline as the phone shows it: rows of JSON, and the
//! changes that bring a phone's copy up to date.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

use harlo_client::Picture;
use serde_json::{Value, json};

use super::{aside, pictures};
use crate::server::{ShellRun, ShellStatus};
use crate::timeline::{Change, Compaction, Entry, Live, Script, is_of_reply};
use crate::workspace::{About, EventKind, Message, ToolStatus};

/// Rows a phone gets of a session: the latest ones. A long session's whole
/// timeline is far too much for a phone, which refuses WebSocket messages
/// over 1 MB.
pub const PHONE_ROWS: usize = 300;

/// A row's text or HTML on a phone, at most (a huge tool output).
const ROW_BYTES: usize = 64 * 1024;

/// The most lines of a script a row carries as code: the phone folds a
/// card past its first lines, and few scripts are longer than this.
const SCRIPT_LINES: usize = 300;

/// How the server starts what it tells the agent when a person refuses a
/// call; a call that failed with these words was refused, not broken.
const DECLINED: &str = "The person declined";

/// One session's rows, kept current by its live events.
#[derive(Debug, Default)]
pub struct Rows {
    entries: Vec<Entry>,
    index: HashMap<String, usize>,
    live: Live,
    /// Counts what live events brought.
    stamps: u64,
    /// The rows live events brought, by key, each with its latest count.
    /// The server may not have stored them yet.
    brought: HashMap<String, u64>,
}

impl Rows {
    /// Starts from a session's stored messages.
    #[must_use]
    pub fn from_messages(messages: &[Message]) -> Self {
        let mut rows = Self::default();
        rows.reload(messages, 0, false);
        rows
    }

    /// How far the live events have come: what messages asked for now are
    /// asked at, for [`Rows::reload`].
    #[must_use]
    pub fn mark(&self) -> u64 {
        self.stamps
    }

    /// Replaces the rows with a session's stored messages, asked for at
    /// `asked` (a [`Rows::mark`]).
    ///
    /// Rows live events brought since then stay at the end when the messages
    /// don't have them: they were read before those rows were stored. While
    /// the session is `busy`, that goes for all of them: what's in flight is
    /// stored once it's done.
    pub fn reload(&mut self, messages: &[Message], asked: u64, busy: bool) {
        let old = std::mem::replace(&mut self.entries, crate::timeline::entries(messages));
        self.reindex();
        self.brought.retain(|_, stamp| busy || *stamp > asked);
        for entry in old {
            let key = entry.key();
            if self.brought.contains_key(key) && !self.index.contains_key(key) {
                self.push(entry);
            }
        }
    }

    /// Notes that a live event brought the row `key`.
    fn bring(&mut self, key: &str) {
        self.stamps += 1;
        self.brought.insert(key.to_owned(), self.stamps);
    }

    fn reindex(&mut self) {
        self.index = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.key().to_owned(), i))
            .collect();
    }

    fn push(&mut self, entry: Entry) {
        self.index
            .insert(entry.key().to_owned(), self.entries.len());
        self.entries.push(entry);
    }

    /// Applies one of the session's live events; returns whether the
    /// history should be reloaded.
    pub fn apply(&mut self, kind: &EventKind, time: f64) -> bool {
        let mut reload = false;
        for change in self.live.apply(kind, time) {
            match &change {
                Change::Put(entry) => self.bring(entry.key()),
                Change::Extend { key, .. } => self.bring(key),
                Change::Remove(key) => {
                    self.brought.remove(key);
                }
                Change::Restart(message) => {
                    self.brought.retain(|key, _| !is_of_reply(key, message));
                }
                Change::Reload => {}
            }
            match change {
                Change::Put(entry) => match self.index.get(entry.key()) {
                    Some(&at) => self.entries[at] = entry,
                    None => self.push(entry),
                },
                Change::Extend {
                    key,
                    thought,
                    delta,
                } => match self.index.get(&key).copied() {
                    Some(at) => match &mut self.entries[at] {
                        Entry::Answer { text, .. } | Entry::Thought { text, .. } => {
                            text.push_str(&delta);
                        }
                        _ => reload = true,
                    },
                    None if thought => self.push(Entry::Thought { key, text: delta }),
                    None => self.push(Entry::Answer { key, text: delta }),
                },
                Change::Remove(key) => {
                    if let Some(&at) = self.index.get(&key) {
                        self.entries.remove(at);
                        self.reindex();
                    }
                }
                Change::Restart(message) => {
                    let before = self.entries.len();
                    self.entries.retain(|e| !is_of_reply(e.key(), &message));
                    if self.entries.len() != before {
                        self.reindex();
                    }
                }
                Change::Reload => reload = true,
            }
        }
        reload
    }

    /// Returns the session's timeline.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Returns the picture a row named `name`, if a row still shows it.
    #[must_use]
    pub fn picture(&self, name: &str) -> Option<&Picture> {
        let key = pictures::key(name)?;
        self.entries
            .iter()
            .flat_map(|entry| match entry {
                Entry::Prompt { pictures, .. } | Entry::Tool { pictures, .. } => pictures.iter(),
                _ => [].iter(),
            })
            .find(|picture| picture.key == key)
    }

    /// Returns the latest [`PHONE_ROWS`] rows as the phone reads them, and
    /// how many earlier ones it doesn't get.
    #[must_use]
    pub fn for_phone(&self) -> (Vec<Value>, usize) {
        let earlier = self.entries.len().saturating_sub(PHONE_ROWS);
        let mut rows: Vec<Value> = self.entries[earlier..].iter().map(row).collect();
        group_runs(&mut rows);
        (rows, earlier)
    }
}

/// Cuts text to [`ROW_BYTES`], on a character boundary.
fn clip(text: &str) -> String {
    if text.len() <= ROW_BYTES {
        return text.to_owned();
    }
    let mut end = ROW_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n… (the rest is in Harlo on your computer)",
        &text[..end]
    )
}

/// Returns Markdown as HTML, as the phone renders answers.
///
/// Tags in the text itself are shown as they're written, except line
/// breaks: `Vec<T>` isn't a `Vec` with something the phone doesn't know in
/// it, and an answer loads nothing on its own.
#[must_use]
pub fn markdown_html(text: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let events = Parser::new_ext(text, options).map(|event| match event {
        Event::InlineHtml(tag) if is_break(&tag) => Event::HardBreak,
        Event::InlineHtml(tag) | Event::Html(tag) => Event::Text(tag),
        Event::Start(Tag::HtmlBlock) => Event::Start(Tag::Paragraph),
        Event::End(TagEnd::HtmlBlock) => Event::End(TagEnd::Paragraph),
        event => event,
    });
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
}

/// Whether an HTML tag is only a line break, such as `<br>` or `<br/>`.
fn is_break(tag: &str) -> bool {
    let name = tag
        .trim_start_matches('<')
        .trim_end_matches(['>', '/', ' ']);
    name.eq_ignore_ascii_case("br")
}

fn state(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Streaming | ToolStatus::Running => "running",
        ToolStatus::Completed => "done",
        ToolStatus::Failed => "error",
    }
}

/// A notice row: `level` is `info` or `warning`.
fn notice(key: &str, level: &str, text: &str) -> Value {
    json!({ "key": key, "kind": "notice", "title": level, "text": text, "label": text })
}

/// A shell command the user ran, as the phone shows a tool: the command,
/// how it ended, and what it printed.
fn shell_row(key: &str, run: &ShellRun) -> Value {
    let (state, result) = match (run.status, run.exit) {
        (ShellStatus::Running, _) => ("running", String::new()),
        (ShellStatus::Exited, Some(0) | None) => ("done", String::new()),
        (ShellStatus::Exited, Some(code)) => ("error", format!("Exit {code}")),
        (ShellStatus::Timeout, _) => ("error", "Timed out".to_owned()),
        (ShellStatus::Killed, _) => ("error", "Stopped".to_owned()),
    };
    json!({
        "key": key, "kind": "tool", "tool": "shell", "title": "shell",
        "subtitle": run.command, "command": run.command,
        "state": state, "result": result, "text": clip(&run.output),
    })
}

/// The names a row's pictures are asked for by.
fn images(pictures: &[Picture]) -> Vec<String> {
    pictures.iter().map(pictures::name).collect()
}

/// Returns one row as the phone reads it (the phone's `Row`).
#[must_use]
pub fn row(entry: &Entry) -> Value {
    match entry {
        Entry::Prompt {
            key,
            text,
            attachments,
            pictures,
            ..
        } => {
            // A picture shows under the prompt; anything else is named.
            let named: Vec<&str> = attachments
                .iter()
                .map(String::as_str)
                .filter(|name| !pictures.iter().any(|p| p.name == *name))
                .collect();
            let text = if named.is_empty() {
                text.clone()
            } else {
                format!("{text}\n\n{}", named.join(", "))
            };
            json!({ "key": key, "kind": "user", "text": clip(&text), "state": "done",
                    "images": images(pictures) })
        }
        Entry::Answer { key, text } => json!({
            "key": key, "kind": "markdown", "text": clip(text), "html": clip(&markdown_html(text)),
            "state": "done",
        }),
        Entry::Thought { key, text } => {
            json!({ "key": key, "kind": "thinking", "text": clip(text), "state": "done" })
        }
        Entry::Tool { .. } => tool_row(entry),
        // (`child` is the subagent's own session, which the phone opens
        // from the card.)
        Entry::Subagent {
            key,
            agent,
            task,
            child,
            status,
        } => json!({
            "key": key, "kind": "tool", "title": format!("Subagent: {agent}"), "subtitle": task,
            "state": state(*status), "child": child.clone().unwrap_or_default(),
        }),
        Entry::Report { key, report } => {
            let text = format!(
                "**{}** reported: {}\n\n{}",
                report.agent, report.task, report.text
            );
            json!({ "key": key, "kind": "markdown", "text": clip(&text), "html": clip(&markdown_html(&text)), "state": "done" })
        }
        Entry::Stopped {
            key,
            outcome,
            error,
        } => {
            let text = match (outcome.as_str(), error) {
                ("interrupted", _) => "Stopped.".to_owned(),
                (_, Some(why)) => format!("The run failed: {why}"),
                (_, None) => "The run failed.".to_owned(),
            };
            notice(key, "warning", &text)
        }
        Entry::Compaction { key, state } => match state {
            Compaction::Running => notice(key, "info", "Summarizing the conversation…"),
            Compaction::Done(_) => notice(key, "info", "Summarized the conversation."),
            Compaction::Failed(why) => notice(
                key,
                "warning",
                &format!("Couldn't summarize the conversation: {why}"),
            ),
        },
        Entry::Note {
            key,
            text,
            warning,
            about,
        } => {
            let level = if *warning { "warning" } else { "info" };
            match about {
                About::Command(command) | About::Background { command, .. } => {
                    notice(key, level, &format!("{text}: {command}"))
                }
                About::Other | About::Undo => notice(key, level, text),
            }
        }
        Entry::Shell { key, run } => shell_row(key, run),
        // (The phone names models by their IDs.)
        Entry::Model { key, model } => notice(key, "info", &format!("Switched to {}", model.id)),
    }
}

/// A tool call's row: what it did, its diff and how long it took.
///
/// A call that failed says so in a word (`result`), which fits the card's
/// corner, and carries the whole reason as `error` for the opened card.
fn tool_row(entry: &Entry) -> Value {
    let Entry::Tool {
        key,
        name,
        detail,
        status,
        took,
        files,
        error,
        pictures,
        script,
        ..
    } = entry
    else {
        return Value::Null;
    };
    let diff: String = files
        .iter()
        .map(|f| f.patch.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let (added, removed) = files
        .iter()
        .fold((0, 0), |(a, r), f| (a + f.additions, r + f.deletions));
    let result = if let Some(why) = error {
        failure(why).to_owned()
    } else if files.is_empty() {
        String::new()
    } else {
        format!("+{added} −{removed}")
    };
    let command = if is_command(name) {
        detail.as_str()
    } else {
        ""
    };
    let mut row = json!({
        "key": key, "kind": "tool", "tool": name, "title": name, "subtitle": detail,
        "command": command, "state": state(*status), "diff": clip(&diff), "result": result,
        "runMs": took.map_or(0, |t| u64::try_from(t.as_millis()).unwrap_or(u64::MAX)),
        "callId": aside::call_of(key), "images": images(pictures),
    });
    if let Some(why) = error {
        row["error"] = Value::String(clip(why));
    }
    if let Some(script) = script {
        row["text"] = Value::String(clip(&script.code));
        row["code"] = script_code(script);
        if let Some(said) = script.progress() {
            row["result"] = Value::String(clip(&said));
        } else if error.is_none() && !script.calls.is_empty() {
            let calls = script.calls.len();
            row["result"] = Value::String(format!(
                "{calls} {}",
                if calls == 1 { "call" } else { "calls" }
            ));
        }
        let views = call_views(script);
        if !views.is_empty() {
            row["views"] = Value::Array(views);
        }
    }
    row
}

/// The views plugins drew for a script's calls, in the format plugins give
/// them, while they fit in [`ROW_BYTES`] together: a row carries little.
fn call_views(script: &Script) -> Vec<Value> {
    let mut room = ROW_BYTES;
    script
        .calls
        .iter()
        .filter_map(|call| call.view.as_ref())
        .map(|shown| json!({ "plugin": shown.plugin, "view": Value::from(&shown.view) }))
        .take_while(|view| {
            let size = view.to_string().len();
            room = room.saturating_sub(size);
            room > 0
        })
        .collect()
}

/// How a failed call ended, in a word: refused by a person, or failed.
fn failure(why: &str) -> &'static str {
    if why.starts_with(DECLINED) {
        "Declined"
    } else {
        "Failed"
    }
}

/// A script as the phone shows code: the tools it called on a line of
/// their own, then its numbered lines.
fn script_code(script: &Script) -> Value {
    let mut lines: Vec<Value> = Vec::new();
    // Each tool once, in the order first called, with how often.
    let mut called: Vec<(&str, usize)> = Vec::new();
    for call in &script.calls {
        match called.iter_mut().find(|(tool, _)| *tool == call.tool) {
            Some((_, times)) => *times += 1,
            None => called.push((&call.tool, 1)),
        }
    }
    if !called.is_empty() {
        let names: Vec<String> = called
            .iter()
            .map(|(tool, times)| match times {
                1 => (*tool).to_owned(),
                _ => format!("{tool} ×{times}"),
            })
            .collect();
        lines.push(json!({ "f": format!("Called {}", names.join(", ")) }));
    }
    let total = script.code.lines().count();
    lines.extend(
        script
            .code
            .lines()
            .take(SCRIPT_LINES)
            .enumerate()
            .map(|(i, line)| json!({ "n": (i + 1).to_string(), "h": escaped(line) })),
    );
    json!({ "path": "", "lines": lines, "total": total, "more": total > SCRIPT_LINES })
}

/// Text as HTML shows it as is.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Whether tool `name` runs a command.
fn is_command(name: &str) -> bool {
    matches!(name, "bash" | "shell")
}

/// Folds each run of two or more tool calls in a row (with the model's
/// thoughts between them) under one group, as the phone shows it: the
/// group is its first row's key, which carries the run's summary ("Read 1
/// file, ran 2 commands") and, once it's done, how long it took; the run
/// stays open while a call in it runs.
fn group_runs(rows: &mut [Value]) {
    let mut i = 0;
    while i < rows.len() {
        if rows[i]["kind"] != "tool" {
            i += 1;
            continue;
        }
        // The run: tools, and thoughts followed by another tool.
        let mut end = i + 1;
        let mut last_tool = i;
        while end < rows.len() {
            match rows[end]["kind"].as_str() {
                Some("tool") => last_tool = end,
                Some("thinking") => {}
                _ => break,
            }
            end += 1;
        }
        let run = &mut rows[i..=last_tool];
        let tools = run.iter().filter(|r| r["kind"] == "tool").count();
        if tools >= 2 {
            let group = run[0]["key"].clone();
            let open = run.iter().any(|r| r["state"] == "running");
            let took: u64 = run.iter().filter_map(|r| r["runMs"].as_u64()).sum();
            for r in run.iter_mut() {
                r["group"] = group.clone();
                r["groupOpen"] = Value::Bool(open);
            }
            run[0]["summary"] = Value::String(summary(run));
            if !open {
                run[0]["runMs"] = Value::from(took);
            }
        }
        i = last_tool + 1;
    }
}

/// A run's tool calls in words: "Read 2 files, edited 1 file, ran 1 command".
fn summary(run: &[Value]) -> String {
    let (mut read, mut edited, mut ran, mut searched, mut other) = (0, 0, 0, 0, 0);
    for r in run.iter().filter(|r| r["kind"] == "tool") {
        match r["tool"].as_str().unwrap_or_default() {
            "read" => read += 1,
            "edit" | "write" | "apply_patch" | "multiedit" => edited += 1,
            name if is_command(name) => ran += 1,
            "grep" | "glob" | "list" | "codesearch" => searched += 1,
            _ => other += 1,
        }
    }
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let parts: Vec<String> = [
        (read, "read", ("file", "files")),
        (edited, "edited", ("file", "files")),
        (ran, "ran", ("command", "commands")),
        (searched, "searched", ("time", "times")),
        (other, "used", ("other tool", "other tools")),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, verb, (one, many))| format!("{verb} {}", count(n, one, many)))
    .collect();
    let mut text = parts.join(", ");
    if let Some(first) = text.get(..1) {
        text.replace_range(..1, &first.to_uppercase());
    }
    text
}

/// Returns the changes that turn the phone's rows `sent` into `now`
/// (`{ op: update | remove | insert, at, … }`), as few as it takes when only
/// the end changed.
#[must_use]
pub fn changes(sent: &[Value], now: &[Value]) -> Vec<Value> {
    let same = sent.iter().zip(now).take_while(|(a, b)| a == b).count();
    let mut out = Vec::new();
    let mut at = same;
    // Rows that stayed in place, changed.
    while at < sent.len() && at < now.len() && sent[at]["key"] == now[at]["key"] {
        if sent[at] != now[at] {
            out.push(json!({ "op": "update", "at": at, "row": now[at] }));
        }
        at += 1;
    }
    if at < sent.len() {
        out.push(json!({ "op": "remove", "at": at, "count": sent.len() - at }));
    }
    if at < now.len() {
        out.push(json!({ "op": "insert", "at": at, "rows": now[at..] }));
    }
    out
}

#[cfg(test)]
mod tests {
    use harlo_client::{Part, ScriptCall, ToolStatus};
    use serde_json::{Value, json};

    use crate::timeline::{Entry, Script};
    use crate::workspace::{EventKind, Message};

    /// What an answer's rows read, one after the other.
    fn texts(rows: &super::Rows) -> Vec<&str> {
        rows.entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Answer { text, .. } | Entry::Prompt { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tags_in_an_answer_show_as_written() {
        assert_eq!(
            super::markdown_html("A Vec<T> of `Box<T>`<br>and <img src=x> more"),
            "<p>A Vec&lt;T&gt; of <code>Box&lt;T&gt;</code><br />\nand &lt;img src=x&gt; more</p>\n"
        );
        assert_eq!(
            super::markdown_html("<div>\nHello\n</div>\n\n**Bye**"),
            "<p>&lt;div&gt;\nHello\n&lt;/div&gt;\n</p>\n<p><strong>Bye</strong></p>\n"
        );
    }

    #[test]
    fn a_reload_keeps_what_came_live_since_it_was_asked_for() {
        let message = |id: &str, text: &str| Message::Assistant {
            id: id.into(),
            agent: "build".into(),
            parts: vec![Part::Text(text.into())],
            files: Vec::new(),
            model: None,
        };
        let says = |id: &str, delta: &str| EventKind::TextDelta {
            session_id: "ses".into(),
            message_id: id.into(),
            ordinal: 0,
            delta: delta.into(),
        };
        let mut rows = super::Rows::from_messages(&[message("msg_1", "One.")]);
        assert!(!rows.apply(&says("msg_2", "Tw"), 1.0));

        // The answer being written isn't stored yet: it stays, and goes on.
        let asked = rows.mark();
        rows.reload(&[message("msg_1", "One.")], asked, true);
        assert!(!rows.apply(&says("msg_2", "o."), 2.0));
        assert_eq!(texts(&rows), ["One.", "Two."]);

        // Read just before it was stored, as the run ended.
        let asked = rows.mark();
        assert!(!rows.apply(&says("msg_3", "Three."), 3.0));
        rows.reload(
            &[message("msg_1", "One."), message("msg_2", "Two.")],
            asked,
            false,
        );
        assert_eq!(texts(&rows), ["One.", "Two.", "Three."]);

        // At rest, the stored messages are all there is, as after an undo.
        let asked = rows.mark();
        rows.reload(&[message("msg_1", "One.")], asked, false);
        assert_eq!(texts(&rows), ["One."]);
    }

    #[test]
    fn a_reply_that_starts_over_replaces_what_came_of_it_before() {
        let says = |ordinal: i64, delta: &str| EventKind::TextDelta {
            session_id: "ses".into(),
            message_id: "msg_2".into(),
            ordinal,
            delta: delta.into(),
        };
        let mut rows = super::Rows::from_messages(&[Message::Assistant {
            id: "msg_1".into(),
            agent: "build".into(),
            parts: vec![Part::Text("Before.".into())],
            files: Vec::new(),
            model: None,
        }]);
        for event in [
            says(0, "Half a"),
            says(1, "And mo"),
            EventKind::FirstToken {
                session_id: "ses".into(),
                message_id: "msg_2".into(),
            },
            says(0, "All of it."),
        ] {
            assert!(!rows.apply(&event, 1.0));
        }
        assert_eq!(texts(&rows), ["Before.", "All of it."]);
    }

    #[test]
    fn a_failed_call_says_how_it_ended_in_a_word_and_keeps_the_reason() {
        let failed = |why: &str| Entry::Tool {
            key: "msg_1/tool/call_3".to_owned(),
            name: "edit".to_owned(),
            label: String::new(),
            detail: "src/sidebar.rs".to_owned(),
            status: ToolStatus::Failed,
            took: None,
            files: Vec::new(),
            todos: None,
            pictures: Vec::new(),
            error: Some(why.to_owned()),
            command: None,
            script: None,
            answers: Vec::new(),
            failure: None,
        };
        let refused = "The person declined this call and said: Keep the name";
        let row = super::row(&failed(refused));
        assert_eq!(row["state"], "error");
        assert_eq!(row["result"], "Declined");
        assert_eq!(row["error"], refused);
        let broken = super::row(&failed("No such file: src/sidebar.rs"));
        assert_eq!(broken["result"], "Failed");
        assert_eq!(broken["error"], "No such file: src/sidebar.rs");
    }

    #[test]
    fn a_script_row_carries_its_code_and_what_it_called() {
        let call = |tool: &str| ScriptCall {
            tool: tool.to_owned(),
            status: ToolStatus::Completed,
            input: Value::Null,
            progress: None,
            view: None,
        };
        let entry = Entry::Tool {
            key: "msg_1/tool/call_9".to_owned(),
            name: "execute".to_owned(),
            label: "Script".to_owned(),
            detail: "Count the tests".to_owned(),
            status: ToolStatus::Completed,
            took: None,
            files: Vec::new(),
            todos: None,
            pictures: Vec::new(),
            error: None,
            command: None,
            script: Some(Box::new(Script {
                code: "// Count the tests\nconst a = x < 2 && y;".to_owned(),
                calls: vec![
                    call("project.grep"),
                    call("project.read"),
                    call("project.grep"),
                ],
            })),
            answers: Vec::new(),
            failure: None,
        };
        let row = super::row(&entry);
        assert_eq!(row["callId"], "call_9");
        assert_eq!(row["result"], "3 calls");
        assert_eq!(row["text"], "// Count the tests\nconst a = x < 2 && y;");
        assert_eq!(
            row["code"]["lines"],
            json!([
                { "f": "Called project.grep ×2, project.read" },
                { "n": "1", "h": "// Count the tests" },
                { "n": "2", "h": "const a = x &lt; 2 &amp;&amp; y;" },
            ])
        );
        assert_eq!(row["code"]["total"], 2);
        assert_eq!(row["code"]["more"], false);
    }

    #[test]
    fn a_script_row_carries_the_views_plugins_drew_while_they_fit() {
        let drawn = |text: &str| ScriptCall {
            tool: "studio.render".to_owned(),
            status: ToolStatus::Completed,
            input: Value::Null,
            progress: None,
            view: harlo_client::CallView::from_json(&json!({
                "plugin": "studio",
                "view": [{ "type": "video", "src": "out/clip.mp4", "caption": text, "autoplay": true }],
            })),
        };
        let entry = |calls: Vec<ScriptCall>| Entry::Tool {
            key: "msg_1/tool/call_9".to_owned(),
            name: "execute".to_owned(),
            label: "Script".to_owned(),
            detail: String::new(),
            status: ToolStatus::Completed,
            took: None,
            files: Vec::new(),
            todos: None,
            pictures: Vec::new(),
            error: None,
            command: None,
            script: Some(Box::new(Script {
                code: String::new(),
                calls,
            })),
            answers: Vec::new(),
            failure: None,
        };
        let row = super::row(&entry(vec![drawn("A fox")]));
        assert_eq!(row["views"][0]["plugin"], "studio");
        assert_eq!(row["views"][0]["view"][0]["type"], "video");
        assert_eq!(row["views"][0]["view"][0]["caption"], "A fox");
        assert_eq!(row["views"][0]["view"][0]["muted"], true);
        // Views past the row's room stay on the computer.
        let long = "x".repeat(20 * 1024);
        let row = super::row(&entry(vec![
            drawn(&long),
            drawn(&long),
            drawn(&long),
            drawn(&long),
        ]));
        assert_eq!(row["views"].as_array().map(Vec::len), Some(3));
        let row = super::row(&entry(Vec::new()));
        assert!(row.get("views").is_none());
    }

    fn tool(key: &str, name: &str, state: &str, ms: u64) -> Value {
        json!({ "key": key, "kind": "tool", "tool": name, "state": state, "runMs": ms })
    }

    #[test]
    fn runs_of_tool_calls_fold_under_their_summary() {
        let mut rows = vec![
            json!({ "key": "u", "kind": "user" }),
            json!({ "key": "t0", "kind": "thinking" }),
            tool("a", "read", "done", 10),
            json!({ "key": "t1", "kind": "thinking" }),
            tool("b", "grep", "done", 5),
            tool("c", "edit", "done", 1),
            tool("d", "shell", "done", 100),
            tool("e", "shell", "done", 20),
            json!({ "key": "m", "kind": "markdown" }),
            tool("f", "read", "done", 3),
            json!({ "key": "n", "kind": "markdown" }),
            tool("g", "read", "done", 1),
            tool("h", "write", "running", 0),
        ];
        super::group_runs(&mut rows);
        let groups: Vec<&str> = rows
            .iter()
            .map(|r| r["group"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(
            groups,
            ["", "", "a", "a", "a", "a", "a", "a", "", "", "", "g", "g"]
        );
        assert_eq!(
            rows[2]["summary"],
            "Read 1 file, edited 1 file, ran 2 commands, searched 1 time"
        );
        assert_eq!(rows[2]["runMs"], 136);
        assert_eq!(rows[2]["groupOpen"], false);
        // A lone call stays on its own; a run still working stays open.
        assert!(rows[9].get("summary").is_none());
        assert_eq!(rows[11]["groupOpen"], true);
        assert_eq!(rows[11]["summary"], "Read 1 file, edited 1 file");
    }
}
