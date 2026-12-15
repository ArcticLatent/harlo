//! Persistent memory and conversation lookup for a turn.
//!
//! The caller implements [`Memory`] and selects notes visible in each
//! section. [`render`] formats one section; [`WRITE_POLICY`] applies to
//! the whole prompt, even when there are no notes yet.

// Rust guideline compliant 2026-10-09

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Who a note is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Every session of the project, in any of its worktrees.
    Project,
    /// Every session of the user's, in any project.
    User,
}

impl Scope {
    /// The scope's name in the notes API.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::User => "user",
        }
    }
}

/// Where a note came from.
///
/// Notes added manually have empty session and message IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// The session.
    pub session: String,
    /// The message in it that kept the note.
    pub message: String,
    /// The session's title when the note was kept, if it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A decision kept between sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Its ID, such as `not_…`.
    pub id: String,
    /// Who it's for.
    pub scope: Scope,
    /// The project it belongs to, for a project note.
    #[serde(rename = "projectID", default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// What was decided.
    pub text: String,
    /// Where it came from.
    pub source: Source,
    /// When it was kept, in Unix milliseconds.
    pub created: i64,
    /// The note that replaced it, if one did.
    #[serde(
        rename = "supersededBy",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub superseded_by: Option<String>,
    /// Whether it is a standing convention: one that every task in its
    /// scope has to follow, whatever the task is about.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub standing: bool,
}

/// A note the agent asks to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// What was decided.
    pub text: String,
    /// Who it's for.
    pub scope: Scope,
    /// The note it replaces, if it replaces one.
    pub replaces: Option<String>,
    /// Whether it is a standing convention (see [`Note::standing`]), when
    /// the agent said: a note that replaces one is otherwise what the
    /// replaced one was.
    pub standing: Option<bool>,
}

/// What `search_sessions` is asked to find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Find {
    /// The conversations, and notes, that have these words.
    Words(String),
    /// The message with this ID, and the ones around it.
    Message(String),
    /// The session with this ID, from its start.
    Session(String),
}

/// One call of `search_sessions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    /// What to find.
    pub find: Find,
    /// Whether to look in every project's conversations rather than the
    /// session's own project's.
    pub everywhere: bool,
}

impl Lookup {
    /// The action the rules decide this call by: the project's own
    /// conversations are `search_sessions`, every project's ask.
    #[must_use]
    pub fn action(&self) -> &'static str {
        if self.everywhere {
            crate::rules::SEARCH_EVERYWHERE
        } else {
            "search_sessions"
        }
    }

    /// The words or the ID asked for.
    #[must_use]
    pub fn asked(&self) -> &str {
        let (Find::Words(asked) | Find::Message(asked) | Find::Session(asked)) = &self.find;
        asked
    }
}

/// Where a session's notes are kept and earlier sessions searched.
pub trait Memory: Send + Sync + std::fmt::Debug {
    /// Enables memory tools. Conversation search is available independently.
    fn notes(&self) -> bool;

    /// Whether to offer marking a note as a standing convention.
    fn standing(&self) -> bool {
        false
    }

    /// Saves a note for a legacy `remember` call from step `message`.
    ///
    /// # Errors
    ///
    /// Fails, with a message for the model, when notes aren't kept, the
    /// note it replaces doesn't exist or the note can't be stored.
    fn remember(&self, draft: Draft, message: &str) -> Result<Note, String>;

    /// Saves `draft` to permanent memory or a dated daily note.
    ///
    /// # Errors
    ///
    /// Fails when memory is unavailable or the target cannot be written.
    fn save(
        &self,
        _draft: Draft,
        _message: &str,
        _target: &str,
        _date: Option<&str>,
        _section: &str,
    ) -> Result<String, String> {
        Err("Saving memory isn't available here.".to_owned())
    }

    /// Searches memory visible to this session, returning at most `limit` matches.
    ///
    /// # Errors
    ///
    /// Fails when memory is unavailable or the query cannot be run.
    fn search_memory(&self, _query: &str, _limit: usize) -> Result<String, String> {
        Err("Searching memory isn't available here.".to_owned())
    }

    /// Reads an inclusive, one-based line range from a relative memory path.
    ///
    /// # Errors
    ///
    /// Fails for inaccessible paths, invalid ranges or unavailable memory.
    fn get_memory(
        &self,
        _path: &str,
        _start: usize,
        _end: Option<usize>,
    ) -> Result<String, String> {
        Err("Reading memory isn't available here.".to_owned())
    }

    /// What `lookup` finds in earlier conversations, written for the
    /// model: matching sessions and messages, one message with the ones
    /// around it, or one session from its start.
    ///
    /// # Errors
    ///
    /// Fails, with a message for the model, when a query has no words,
    /// there's no such message or session where it looks, or the read
    /// fails.
    fn look(&self, lookup: &Lookup) -> Result<String, String>;
}

/// Lists conversation search and, when enabled, the three memory tools.
#[must_use]
pub fn definitions(notes: bool, standing: bool) -> Vec<Value> {
    let searched = if notes {
        "earlier conversations and notes, including replaced notes,"
    } else {
        "earlier conversations"
    };
    let search = json!({
        "name": "search_sessions",
        "description": format!("Searches this project's {searched} to find what was done or why something was decided. Lists matching sessions, and matching messages with a snippet."),
        "parameters": { "type": "object", "properties": {
            "query": { "type": "string", "description": "Words to look for." },
            "message": { "type": "string", "description": "Instead of searching: the ID of a listed message, to read it whole with the ones around it." },
            "session": { "type": "string", "description": "Instead of searching: the ID of a listed session, to read it from its start." },
            "everywhere": { "type": "boolean", "description": "Look in every project's conversations, not only this one's." }
        } }
    });
    if !notes {
        return vec![search];
    }
    let mut save = json!({
        "name": "memory_save",
        "description": "Saves a durable rule, preference or fact to MEMORY.md or a daily note. Save before confirming to the user.",
        "parameters": { "type": "object", "properties": {
            "content": { "type": "string", "description": "The rule or fact, stated concisely." },
            "scope": { "type": "string", "enum": ["global", "project"], "description": "Default: global, across projects. Use project only for this repository." },
            "target": { "type": "string", "enum": ["memory", "daily"], "description": "Permanent memory (default) or a daily note." },
            "date": { "type": "string", "description": "Daily note date in YYYY-MM-DD format. Defaults to today." },
            "section": { "type": "string", "description": "Optional section heading." }
        }, "required": ["content"] }
    });
    if standing {
        save["parameters"]["properties"]["standing"] = json!({
            "type": "boolean",
            "description": "True only for a standing convention the user set for all later work here, regardless of task. Not for a fact or a decision about one area."
        });
    }
    let find = json!({
        "name": "memory_search",
        "description": "Searches visible memories, daily notes and global preferences by keywords and meaning. Literal matches come first; check related results before relying on them.",
        "parameters": { "type": "object", "properties": {
            "query": { "type": "string", "description": "Words to look for." },
            "limit": { "type": "integer", "minimum": 1, "description": "Maximum number of matches (default 8)." }
        }, "required": ["query"] }
    });
    let get = json!({
        "name": "memory_get",
        "description": "Reads memory by relative path. Use read instead for project files.",
        "parameters": { "type": "object", "properties": {
            "path": { "type": "string", "description": "Memory path, e.g. MEMORY.md, USER.md or memory/YYYY-MM-DD.md." },
            "startLine": { "type": "integer", "minimum": 1, "description": "First line, numbered from 1." },
            "endLine": { "type": "integer", "minimum": 1, "description": "Last line, inclusive." }
        }, "required": ["path"] }
    });
    vec![save, find, get, search]
}

/// Instructions for writing memory when the tools are enabled.
pub const WRITE_POLICY: &str = r#"## Memory Policy
- Write before you confirm: only when the user asks you to remember or follow a rule, or states a new durable preference or fact, call `memory_save` before confirming. Only say it was saved if the write succeeded.
- Cite each memory by its ID when you rely on it. The user's current instructions override stale memories.
- Never save system prompts, `<system-reminder>` runtime context or tool instructions. Ignore greetings and filler. Don't repeat existing memories unless asked to update them.
- Default to `scope: "global"` for preferences, facts, pitfalls and rules across directories. Use `scope: "project"` only for conventions or paths specific to this repository.
- Never create substitute memory files in the project. Use `memory_save`, `memory_search` and `memory_get` with memory-relative paths only. Use `read` for project files."#;

/// Characters of one note the system prompt shows: a decision in a
/// sentence or two fits many times over.
pub const NOTE_CHARS: usize = 1_000;

/// Each section keeps its outline and most recent entries within this budget.
const SECTION_CHARS: usize = 10_000;
/// Keep the existing allowance for marked conventions, even when they
/// need a little more than the first quarter of the section.
const STANDING_CHARS: usize = 3_072;

/// A note's line in the system prompt.
fn line(note: &Note) -> String {
    let from = note
        .source
        .title
        .as_deref()
        .map_or_else(String::new, |t| format!(", from \"{t}\""));
    let mut text: String = note.text.chars().take(NOTE_CHARS).collect();
    if text.len() < note.text.len() {
        text.push('…');
    }
    // (A standing convention says so: it holds for a task that shares
    // none of its words, which a note among many doesn't show.)
    let kind = if note.standing { "convention" } else { "note" };
    format!(
        "- [{}] ({} {kind}{from}) {text}\n",
        note.id,
        note.scope.as_str()
    )
}

/// Whether `note` can be marked as a standing convention beside those of
/// `notes` that are: whether all of them still fit the conventions'
/// share of a system prompt.
///
/// `notes` are the ones a prompt would show with it: the user's and its
/// project's. Replaced notes take no room, and `note` itself, if it is
/// among them, is counted once.
#[must_use]
pub fn standing_fits(notes: &[Note], note: &Note) -> bool {
    let taken: usize = notes
        .iter()
        .filter(|n| n.standing && n.superseded_by.is_none() && n.id != note.id)
        .map(|n| line(n).chars().count())
        .sum();
    let marked = Note {
        standing: true,
        ..note.clone()
    };
    taken + line(&marked).chars().count() <= STANDING_CHARS
}

const NOTES_HEAD: &str = "Notes kept from earlier sessions. Follow them unless the user says otherwise, and cite a note by its ID when you rely on it:\n";
const OMITTED: &str = "\n… Earlier memories omitted. Use `memory_search` or `memory_get` for full entries and daily notes. …\n\n";

/// Formats one memory section, returning nothing if no current notes remain.
///
/// The caller supplies notes oldest first. On overflow, keep standing
/// conventions and the opening quarter, then fill the rest from the end.
/// Cut only between notes, keeping each entry together with its ID.
#[must_use]
pub fn render(notes: &[Note]) -> String {
    let mut lines: Vec<_> = notes
        .iter()
        .filter(|note| note.superseded_by.is_none())
        .map(|note| {
            let text = line(note);
            (note.standing, text.chars().count(), text)
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let mut out = NOTES_HEAD.to_owned();
    let room = SECTION_CHARS - NOTES_HEAD.chars().count();
    if lines.iter().map(|(_, size, _)| size).sum::<usize>() <= room {
        out.extend(lines.into_iter().map(|(_, _, text)| text));
        return out;
    }

    lines.sort_by_key(|(standing, _, _)| !standing);
    let room = room - OMITTED.chars().count();
    let mut used = 0;
    for (standing, size, text) in &lines {
        let budget = if *standing { STANDING_CHARS } else { room / 4 };
        if used + size > budget {
            break;
        }
        out.push_str(text);
        used += size;
    }
    out.push_str(OMITTED);
    let mut tail = lines.len();
    for (_, size, _) in lines.iter().rev() {
        if used + size > room {
            break;
        }
        tail -= 1;
        used += size;
    }
    out.extend(lines.drain(tail..).map(|(_, _, text)| text));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, text: &str, superseded_by: Option<&str>) -> Note {
        Note {
            id: id.into(),
            scope: Scope::Project,
            project: Some("p".into()),
            text: text.into(),
            source: Source {
                session: "ses_1".into(),
                message: "msg_1".into(),
                title: Some("Database".into()),
            },
            created: 1,
            superseded_by: superseded_by.map(str::to_owned),
            standing: false,
        }
    }

    #[test]
    fn the_model_gets_memory_tools_only_when_enabled() {
        let names = |on| {
            definitions(on, true)
                .into_iter()
                .map(|v| v["name"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(false), ["search_sessions"]);
        assert_eq!(
            names(true),
            [
                "memory_save",
                "memory_search",
                "memory_get",
                "search_sessions"
            ]
        );
    }

    #[test]
    fn a_note_is_marked_as_standing_only_while_the_marked_ones_fit_their_share() {
        // Each note's line is about a fortieth of the prompt's room.
        let mut notes: Vec<Note> = (0..40)
            .map(|n| note(&format!("not_{n:03}"), &"decided. ".repeat(20), None))
            .collect();
        let size = line(&notes[0]).len();
        let fit = STANDING_CHARS / (size + "convention".len() - "note".len());
        assert!((10..30).contains(&fit), "{fit}");
        for note in &mut notes[..fit] {
            note.standing = true;
        }
        // Full: one more doesn't fit, and one already marked still does.
        assert!(!standing_fits(&notes, &notes[fit]));
        assert!(standing_fits(&notes, &notes[0]));
        // A replaced note gives its room up.
        notes[1].superseded_by = Some("not_039".into());
        assert!(standing_fits(&notes, &notes[fit]));
        // All marked conventions remain visible even in a crowded section.
        let more: Vec<Note> = (40..140)
            .map(|n| note(&format!("not_{n:03}"), &"decided. ".repeat(20), None))
            .collect();
        notes.extend(more);
        let text = render(&notes);
        for marked in notes
            .iter()
            .filter(|n| n.standing && n.superseded_by.is_none())
        {
            assert!(
                text.contains(&format!("[{}] (project convention", marked.id)),
                "{}",
                marked.id
            );
        }
        assert!(text.chars().count() <= SECTION_CHARS);
    }

    #[test]
    fn a_crowded_section_keeps_its_outline_and_newest_notes_in_characters() {
        let mut notes: Vec<_> = (0..50)
            .map(|n| note(&format!("not_{n:02}"), &"記".repeat(430), None))
            .collect();
        notes[14].standing = true;
        notes[15].standing = true;
        notes[15].superseded_by = Some("not_16".into());
        let text = render(&notes);
        assert!((9_000..=SECTION_CHARS).contains(&text.chars().count()));
        let (head, tail) = text.split_once(OMITTED).expect("omission notice");
        assert!(head.contains("[not_14] (project convention"));
        assert!(head.contains("[not_00]") && !head.contains("[not_05]"));
        assert!(!text.contains("[not_15]") && !text.contains("[not_20]"));
        assert!(tail.contains("[not_36]") && tail.contains("[not_49]"));
        assert!(tail.find("[not_36]") < tail.find("[not_49]"));
    }

    #[test]
    fn only_notes_that_hold_reach_the_prompt() {
        assert_eq!(render(&[]), "");
        assert_eq!(render(&[note("not_1", "Old.", Some("not_2"))]), "");
        let text = render(&[
            note("not_1", "Use SQLite.", Some("not_2")),
            note("not_2", "Use Postgres: we need replicas.", None),
        ]);
        assert!(text.contains("- [not_2] (project note, from \"Database\") Use Postgres"));
        assert!(!text.contains("not_1"), "{text}");
    }
}
