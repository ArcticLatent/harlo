//! Notes kept between sessions, and search of earlier sessions.
//!
//! Each turn gets a [`SessionMemory`] for the `search_sessions` tool: it
//! finds the project's earlier conversations by their titles and by what
//! was said in them, reads a message with the ones around it, and reads a
//! session from its start. Asked to look everywhere, it does the same in
//! every project's conversations, which asks the person first.
//!
//! A search lists what has every word asked for, best first, and fills a
//! short list with what has some of them: a decision is seldom put in
//! the words it is later asked for by. Notes are found the same way, by
//! whole words, and only the best few are listed.
//!
//! With `experimental.recall` on, a session's system prompt carries what
//! the person said in the earlier sessions of the project that share
//! enough uncommon words with the prompt that began it
//! ([`Server::recall_prompt`]): a new task reads like an earlier request,
//! and what was settled about it is in what the person said next. A
//! prompt about something else gets nothing. Unless
//! `experimental.rankedNotes` is turned off, the notes a prompt has no
//! room for are chosen by that prompt too, not by age alone. Both are
//! made once for a session and kept as the list below is, and no model
//! is asked.
//!
//! With `experimental.recentSessions` on, a session's system prompt also
//! lists the project's most recent sessions by title, so the agent knows
//! what there is to look for. The list is made once for a session and kept
//! with its notes and date (see `Server::steady_parts`): nothing in it
//! changes while a provider may hold the conversation, and no model is
//! asked for it.
//!
//! Notes are off until the person turns them on (the `memory` setting).
//! When on, the turn also gets the `remember` tool, searches find notes
//! too, and the system prompt lists the notes that hold for the session's
//! project and for the user. People inspect, correct and forget notes
//! through `/harlo/notes`.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::sync::Arc;

use harlo_engine::memory::{Draft, Find, Lookup, Memory, Note, Scope, Source};
use harlo_engine::{Message, ascending_id, now};

use crate::server::{Refusal, Server};
use crate::stats::day;
use crate::store::Asked;

/// The setting that turns notes on.
const SETTING: &str = "memory";
/// The setting that says from which message on notes are on.
const ON_FROM: &str = "memory/from";
/// The setting that counts what looking for notes to propose has used.
const LOOKS: &str = "memory/looks";
/// The most messages a search lists.
const HITS: usize = 20;
/// How long a list of messages those with only some of the words are
/// added to. Measured over 48 questions among 2,772 texts: the answer
/// was in the first five for 45 and seldom further down, and each line
/// is about 25 tokens.
const FILLED: usize = 10;
/// The most sessions a search lists by title: the newest that match.
const TITLES: usize = 10;
/// The most notes a search lists. Measured over the same questions among
/// 240 notes: the best five held the answer as often as every match did,
/// which was 49 notes a question.
const NOTES_FOUND: usize = 5;
/// Words of a message a search shows around what matched.
const PART: u8 = 16;
/// The most earlier sessions the system prompt recalls.
const RECALLED: usize = 2;
/// How many of the best matching messages are looked through for those.
const RECALL_LOOKED: usize = 12;
/// How many things the person said are shown of each: the request that
/// matched and what they said next, where corrections are.
const RECALL_SAID: usize = 3;
/// Characters shown of each: a decision said in a sentence or two,
/// about 60 tokens. Two sessions are then some 400 tokens at most.
const RECALL_CHARS: usize = 240;
/// How many messages after the one that matched are looked through for
/// what the person said next: a few turns, steps and all.
const RECALL_AFTER: usize = 60;
/// The most words of a prompt that earlier sessions and notes are asked
/// for: the first ones that say something. A prompt with a file pasted in
/// would otherwise ask for every word of the file.
const ASKED_WORDS: usize = 24;
/// How many things the person said before a match's request, and how
/// many after it, a session is judged by: what was asked for there and
/// what was settled. A session isn't judged by all it holds, or a long
/// one would share words with every request.
const RECALL_NEAR: usize = 2;
/// What the words a request shares with a session must be worth for the
/// session to be recalled, in rare words: a word that one message has
/// counts 1, a common one next to nothing.
///
/// Measured over 24 tasks a decision applied to and 16 that nothing did,
/// among 34 hand-written sessions (`tools/bench/memory-recall.py`): at
/// two shared words of any kind, 5 of the 16 got a recall and 25 sessions
/// that settled something else came with the 10 right ones; at this, none
/// of the 16 did, and 7 others came with 8 right ones.
const RECALL_WEIGHT: f64 = 1.75;
/// How many messages are looked back through for the prompt that began
/// a turn: it is the newest, or a few notices behind.
const PROMPT_BACK: usize = 30;
/// The most sessions the system prompt lists as recent: a screenful of
/// titles is about 150 tokens, and older ones are found by searching.
const RECENT: usize = 8;
/// Characters of a title the list of recent sessions shows.
const TITLE_CHARS: usize = 80;
/// How many messages are read from each end of a session read whole.
///
/// A session's start says what was asked and its end what came of it; a
/// longer one is read on by message.
const EDGE: usize = 60;
/// Characters of a session read whole that are shown from its start, and
/// from its end: about 6,000 tokens in all, as much as two large files.
const START_CHARS: usize = 8_000;
const END_CHARS: usize = 16_000;
/// What stands for the middle of a session too long to show whole.
const LEFT_OUT: &str =
    "(Messages between are left out. Search for their words, or read one by its ID, for more.)";
/// How many messages with something said are shown on each side of one
/// read from a search: enough to see what it answered and what came of it.
const AROUND: usize = 2;
/// How many messages are looked through on each side for those: runs' ends
/// and notices between them say nothing.
const NEAR: usize = 12;
/// Characters of the message read that are shown, and of each beside it.
const READ_CHARS: usize = 12_000;
const BESIDE_CHARS: usize = 2_000;

/// Words that say nothing of what a sentence is about: left out of what
/// earlier sessions and notes are asked for when other words remain.
const FILLER: &[&str] = &[
    "a", "about", "after", "all", "also", "an", "and", "any", "are", "as", "at", "be", "been",
    "but", "by", "can", "could", "did", "do", "does", "for", "from", "had", "has", "have", "how",
    "i", "if", "in", "into", "is", "it", "its", "just", "let", "like", "make", "me", "my", "need",
    "no", "not", "now", "of", "on", "one", "or", "our", "out", "please", "s", "should", "so",
    "some", "t", "that", "the", "their", "them", "then", "there", "these", "they", "this", "to",
    "up", "us", "use", "want", "was", "we", "were", "what", "when", "where", "which", "while",
    "who", "why", "will", "with", "would", "you", "your",
];

/// What the background looks for notes to propose have used: the model
/// requests the memory itself makes, beside the sessions'.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Looks {
    /// How many looks asked a model.
    pub count: u64,
    /// Input tokens not read from a cache.
    pub input: u64,
    /// Input tokens read from a cache.
    pub cached: u64,
    /// Output tokens, reasoning included.
    pub output: u64,
}

/// The words of `text`, in lower case, each once, in the order they come.
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let word = word.to_lowercase();
        if !out.contains(&word) {
            out.push(word);
        }
    }
    out
}

/// The ones of `words` that say what a sentence is about; all of them
/// when none does.
fn telling(words: &[String]) -> Vec<String> {
    let kept: Vec<String> = words
        .iter()
        .filter(|w| w.chars().count() > 1 && !FILLER.contains(&w.as_str()))
        .cloned()
        .collect();
    if kept.is_empty() {
        words.to_vec()
    } else {
        kept
    }
}

/// What earlier sessions and notes are asked for on behalf of a prompt:
/// its first words that say something.
fn asked_by(prompt: &str) -> Vec<String> {
    let mut words = telling(&words(prompt));
    words.truncate(ASKED_WORDS);
    words
}

/// A note as a search lists it.
fn found_note(note: &Note) -> String {
    let state = note
        .superseded_by
        .as_deref()
        .map_or_else(String::new, |by| format!(" (replaced by {by})"));
    let from = note
        .source
        .title
        .as_deref()
        .map_or_else(String::new, |t| format!(", kept in \"{t}\""));
    format!(
        "- [{}]{state} {}{from} ({}, message {})",
        note.id, note.text, note.source.session, note.source.message
    )
}

/// `message` as a conversation read back shows it, at most `limit`
/// characters of it; nothing when it says nothing.
fn said(message: &Message, limit: usize) -> Option<String> {
    let text = crate::store::searched(message);
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let who = match message {
        Message::User { .. } => "Person",
        Message::Shell(_) => "Command",
        _ => "Agent",
    };
    let shown: String = text.chars().take(limit).collect();
    let cut = if shown.len() < text.len() {
        "\n(cut here)"
    } else {
        ""
    };
    Some(format!("{who} ({}):\n{shown}{cut}", message.id()))
}

impl Server {
    /// Whether notes are on.
    pub(crate) fn memory_on(&self) -> bool {
        self.store.setting(SETTING).ok().flatten().as_deref() == Some("on")
    }

    /// Turns notes on or off.
    ///
    /// Turned on, it is noted from which message on notes are on (see
    /// [`Self::memory_from`]). A change is counted, so work begun before
    /// it can tell (see [`Self::memory_changes`]).
    pub(crate) fn set_memory(&self, on: bool) -> Result<(), Refusal> {
        {
            // (Held while it changes: what reads the switch with the count
            // under this lock sees both or neither.)
            let mut live = crate::server::lock(&self.live);
            let was = self.memory_on();
            if on && !was {
                self.store
                    .put_setting(ON_FROM, &harlo_engine::from_now("msg"))?;
            }
            self.store
                .put_setting(SETTING, if on { "on" } else { "off" })?;
            if on != was {
                live.memory_changes += 1;
            }
        }
        self.refresh_prompts();
        Ok(())
    }

    /// The mark that sorts before the ID of every message written since
    /// notes were last turned on; none when they never were turned on
    /// here.
    ///
    /// What was said before it was said with notes off, or before a time
    /// they were off, and is never read for notes to propose. The mark is
    /// good to the millisecond: a message written in the very one notes
    /// were turned on in counts as written after.
    pub(crate) fn memory_from(&self) -> Option<String> {
        self.store.setting(ON_FROM).ok().flatten()
    }

    /// What looking for notes to propose has used so far, on this
    /// server: how many looks, and their tokens.
    pub(crate) fn looks(&self) -> Looks {
        let kept = self.store.setting(LOOKS).ok().flatten();
        kept.and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Counts one look that used `tokens`.
    pub(crate) fn count_look(&self, tokens: &harlo_engine::Tokens) {
        // (Looks at two sessions can end together.)
        let _live = crate::server::lock(&self.live);
        let mut looks = self.looks();
        looks.count += 1;
        looks.input += tokens.input;
        looks.cached += tokens.cache.read;
        looks.output += tokens.output;
        if let Ok(text) = serde_json::to_string(&looks) {
            let _ = self.store.put_setting(LOOKS, &text);
        }
    }

    /// The user's notes and `project`'s, replaced ones included.
    pub(crate) fn notes(&self, project: Option<&str>) -> Result<Vec<Note>, Refusal> {
        Ok(self.store.notes(project)?)
    }

    /// Corrects note `id`: its `text`, or whether it is a `standing`
    /// convention, or both.
    pub(crate) fn correct_note(
        &self,
        id: &str,
        text: Option<&str>,
        standing: Option<bool>,
    ) -> Result<Note, Refusal> {
        let mut note = self
            .store
            .note(id)?
            .ok_or_else(|| Refusal::NotFound(format!("No note {id}.")))?;
        match text.map(str::trim) {
            Some("") => return Err(Refusal::Bad("A note needs text.".to_owned())),
            Some(text) => text.clone_into(&mut note.text),
            None if standing.is_none() => {
                return Err(Refusal::Bad("Say what to change.".to_owned()));
            }
            None => {}
        }
        if let Some(standing) = standing {
            if standing && !note.standing && !self.standing_fits(&note) {
                return Err(Refusal::Bad(
                    "The standing conventions already take all the room every session has for \
                     them. Unmark one first."
                        .to_owned(),
                ));
            }
            note.standing = standing;
        }
        self.store.put_note(&note)?;
        self.refresh_prompts();
        Ok(note)
    }

    /// Whether `note` can be marked as a standing convention: whether
    /// the marked notes a session is shown with it leave it room (see
    /// [`harlo_engine::memory::standing_fits`]). Those are the user's
    /// and its project's; for a user note, the user's.
    pub(crate) fn standing_fits(&self, note: &Note) -> bool {
        let beside = self.store.notes(note.project.as_deref());
        beside.is_ok_and(|beside| harlo_engine::memory::standing_fits(&beside, note))
    }

    /// Forgets note `id`. Notes it replaced stay replaced.
    pub(crate) fn forget_note(&self, id: &str) -> Result<(), Refusal> {
        if self.store.delete_note(id)? {
            self.refresh_prompts();
            Ok(())
        } else {
            Err(Refusal::NotFound(format!("No note {id}.")))
        }
    }

    /// The memory for a turn of `session`: search of earlier sessions,
    /// and notes when they're on. With `standing`, a note it keeps can be
    /// marked as a standing convention.
    pub(crate) fn memory_for(
        self: &Arc<Self>,
        session: &crate::store::Session,
        standing: bool,
    ) -> Arc<dyn Memory> {
        Arc::new(SessionMemory {
            server: Arc::clone(self),
            session: session.id.clone(),
            project: session.project_id.clone(),
            title: session.title.clone(),
            notes: self.memory_on(),
            standing,
        })
    }

    /// What the person last asked of session `id`: the prompt its turn
    /// began with. Empty when there is none to read.
    pub(crate) fn asked_of(&self, id: &str) -> String {
        let newest = self.store.message_page(id, true, None, PROMPT_BACK);
        newest
            .map(|(page, _)| page)
            .unwrap_or_default()
            .into_iter()
            .find_map(|m| match m {
                Message::User { text, .. } => Some(text),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// What the person said in session `session` around message
    /// `matched`: the request that message belongs to, what they said
    /// before it (newest first) and what they said after it.
    fn said_near(&self, session: &str, matched: &str) -> Near {
        let page = |newest_first: bool, limit: usize| {
            self.store
                .message_page(session, newest_first, Some(matched), limit)
                .map(|(page, _)| page)
                .unwrap_or_default()
        };
        let person = |message: Message| match message {
            Message::User { text, .. } if !text.trim().is_empty() => Some(text),
            _ => None,
        };
        // The request: the message itself, or the one it answers.
        let own = self.store.message(matched).ok().flatten();
        let own = own.and_then(|(_, message)| person(message));
        let mut before = page(true, NEAR).into_iter().filter_map(person);
        let request = own.or_else(|| before.next());
        Near {
            request,
            before: before.take(RECALL_NEAR).collect(),
            after: page(false, RECALL_AFTER)
                .into_iter()
                .filter_map(person)
                .take(RECALL_SAID.max(RECALL_NEAR))
                .collect(),
        }
    }

    /// How much each of `words` says when a session shares it with a
    /// request, in rare words: 1 for a word that one message has, less
    /// the more messages have it (bm25's inverse document frequency).
    fn rare_weights(&self, words: &[String]) -> Vec<f64> {
        let Ok((all, each)) = self.store.word_counts(words) else {
            return vec![0.0; words.len()];
        };
        let count = |n: u64| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
        let weight = |said: u64| {
            let said = count(said.min(all));
            ((count(all) - said + 0.5) / (said + 0.5) + 1.0).ln()
        };
        let rare = weight(1).max(f64::EPSILON);
        each.into_iter().map(|said| weight(said) / rare).collect()
    }

    /// The system prompt's section of what the person said in the earlier
    /// sessions of `asking`'s project that bear on `prompt`, the prompt
    /// its turn began with: nothing when none does, or for a subagent,
    /// whose work was handed to it whole.
    ///
    /// The project's messages are asked for the prompt's first words that
    /// say something, any of them. A session of the best matches is
    /// recalled when the words it shares with the prompt, in what the
    /// person said around the match, are worth [`RECALL_WEIGHT`]: common
    /// words alone don't make it, so a request that nothing earlier
    /// bears on gets no section. Of each session recalled, what the
    /// person said from the match on is shown: a task reads like an
    /// earlier request, and what was settled is what they said next.
    /// Never the asking session's own, nor another project's.
    pub(crate) fn recall_prompt(&self, asking: &crate::store::Session, prompt: &str) -> String {
        if asking.parent_id.is_some() {
            return String::new();
        }
        let some = asked_by(prompt);
        if some.is_empty() {
            return String::new();
        }
        let asked = Asked {
            every: &[],
            some: &some,
            limit: RECALL_LOOKED,
            fill: RECALL_LOOKED,
            part: PART,
        };
        let hits = self
            .store
            .search(Some(&asking.project_id), Some(&asking.id), &asked)
            .unwrap_or_default();
        let weights = self.rare_weights(&some);
        let mut seen: Vec<&str> = Vec::new();
        let mut out = String::new();
        let mut recalled = 0;
        for hit in &hits {
            if recalled == RECALLED {
                break;
            }
            if seen.contains(&hit.session.as_str()) {
                continue;
            }
            seen.push(&hit.session);
            let near = self.said_near(&hit.session, &hit.message);
            if near.shared(&some, &weights) < RECALL_WEIGHT {
                continue;
            }
            let said = near.shown();
            if said.is_empty() {
                continue;
            }
            recalled += 1;
            let _ = writeln!(
                out,
                "Session \"{}\" ({}):",
                hit.title.as_deref().unwrap_or("untitled"),
                hit.session
            );
            for text in said {
                let _ = writeln!(out, "- {text}");
            }
        }
        if out.is_empty() {
            return out;
        }
        format!(
            "What the person said in this project's earlier sessions that share the most words \
             with their request now. It may not bear on the task; where it does, follow what \
             was settled. search_sessions reads a session whole by its `session`:\n{out}"
        )
    }

    /// The system prompt's list of the recent sessions of `asking`'s
    /// project, newest first: nothing when there are none, or for a
    /// subagent, whose work was handed to it whole.
    ///
    /// Listed are the project's own sessions that have a title and aren't
    /// archived, never `asking` itself nor a subagent's: each with its ID,
    /// which `search_sessions` reads it by, and the day it was last active.
    ///
    /// The words above the list ask for a session to be read only when
    /// the person points at earlier work. Asking for every session whose
    /// title bears on the task was measured too: decisions the prompt
    /// didn't mention were then followed, and a small task that needed
    /// none of them took twice the prompt tokens.
    pub(crate) fn recent_prompt(&self, asking: &crate::store::Session) -> String {
        if asking.parent_id.is_some() {
            return String::new();
        }
        let sessions = self.store.sessions().unwrap_or_default();
        let lines: Vec<String> = sessions
            .iter()
            .filter(|s| {
                s.id != asking.id
                    && s.project_id == asking.project_id
                    && s.parent_id.is_none()
                    && s.time.archived.is_none()
            })
            .filter_map(|s| {
                let title = s
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())?;
                let mut shown: String = title.chars().take(TITLE_CHARS).collect();
                if shown.len() < title.len() {
                    shown.push('…');
                }
                Some(format!(
                    "- \"{shown}\" ({}), {}\n",
                    s.id,
                    day(s.time.updated)
                ))
            })
            .take(RECENT)
            .collect();
        if lines.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "This project's recent sessions, newest first, with the day each was last active. \
             They aren't part of this conversation. When the person refers to earlier work or \
             the task goes on from one of them, read it with search_sessions (its `session`), \
             or search for older ones; otherwise leave them unread:\n",
        );
        out.extend(lines);
        out
    }

    /// The system prompt's notes section for `project`, when notes are on.
    ///
    /// With a `prompt` to choose by, the notes the section has no room
    /// for are chosen for it (see [`harlo_engine::memory::render_chosen`]);
    /// with none, the newest are shown.
    pub(crate) fn notes_prompt(&self, project: &str, prompt: Option<&str>) -> String {
        if !self.memory_on() {
            return String::new();
        }
        let Ok(notes) = self.store.notes(Some(project)) else {
            return String::new();
        };
        let Some(prompt) = prompt else {
            return harlo_engine::memory::render(&notes);
        };
        let matching: Vec<String> = self
            .store
            .find_notes(Some(project), &[], &asked_by(prompt), notes.len())
            .unwrap_or_default()
            .into_iter()
            .map(|note| note.id)
            .collect();
        harlo_engine::memory::render_chosen(&notes, &matching)
    }
}

/// What the person said around a message of an earlier session.
#[derive(Debug, Default)]
struct Near {
    /// The request the message belongs to: itself, or the one it answers.
    request: Option<String>,
    /// What they said before that, newest first.
    before: Vec<String>,
    /// What they said after the message, oldest first.
    after: Vec<String>,
}

impl Near {
    /// What recall shows: the request, then what they said next, each
    /// cut short.
    fn shown(&self) -> Vec<String> {
        self.request
            .iter()
            .chain(&self.after)
            .take(RECALL_SAID)
            .map(|text| {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut shown: String = text.chars().take(RECALL_CHARS).collect();
                if shown.len() < text.len() {
                    shown.push('…');
                }
                shown
            })
            .collect()
    }

    /// What the words it shares with `asked` are worth, each by its
    /// place in `weights`: those in the request, in [`RECALL_NEAR`]
    /// things said before it and as many after.
    fn shared(&self, asked: &[String], weights: &[f64]) -> f64 {
        let said: std::collections::HashSet<String> = self
            .request
            .iter()
            .chain(self.before.iter().take(RECALL_NEAR))
            .chain(self.after.iter().take(RECALL_NEAR))
            .flat_map(|text| words(text))
            .collect();
        asked
            .iter()
            .zip(weights)
            .filter(|(word, _)| said.contains(*word))
            .map(|(_, weight)| weight)
            .sum()
    }
}

/// One session's memory: notes it keeps name it as their source.
#[derive(Debug)]
pub(crate) struct SessionMemory {
    server: Arc<Server>,
    session: String,
    project: String,
    title: Option<String>,
    /// Whether notes are on.
    notes: bool,
    /// Whether a note kept can be marked as a standing convention.
    standing: bool,
}

impl Memory for SessionMemory {
    fn notes(&self) -> bool {
        self.notes
    }

    fn standing(&self) -> bool {
        self.standing
    }

    fn look(&self, lookup: &Lookup) -> Result<String, String> {
        match &lookup.find {
            Find::Words(query) => self.search(query, lookup.everywhere),
            Find::Message(id) => self.read(id, lookup.everywhere),
            Find::Session(id) => self.session(id, lookup.everywhere),
        }
    }

    fn remember(&self, draft: Draft, message: &str) -> Result<Note, String> {
        if !self.notes {
            return Err("Notes are off.".to_owned());
        }
        let store = &self.server.store;
        let replaced = match &draft.replaces {
            Some(id) => {
                let old = store
                    .note(id)
                    .map_err(|e| e.to_string())?
                    .filter(|n| n.project.is_none() || n.project.as_deref() == Some(&self.project))
                    .ok_or_else(|| format!("There is no note {id} to replace."))?;
                Some(old)
            }
            None => None,
        };
        let mut note = Note {
            id: ascending_id("not"),
            scope: draft.scope,
            project: (draft.scope == Scope::Project).then(|| self.project.clone()),
            text: draft.text.trim().to_owned(),
            source: Source {
                session: self.session.clone(),
                message: message.to_owned(),
                title: self.title.clone(),
            },
            created: now(),
            superseded_by: None,
            // (A convention that changes is still one, unless the agent
            // says the new note isn't.)
            standing: draft
                .standing
                .unwrap_or_else(|| replaced.as_ref().is_some_and(|old| old.standing)),
        };
        // A mark past the conventions' share isn't made: every marked
        // note is shown to every session, and that holds only within it.
        // (The note it replaces gives its room up.)
        if note.standing {
            let mut beside = store
                .notes(note.project.as_deref())
                .map_err(|e| e.to_string())?;
            beside.retain(|n| replaced.as_ref().is_none_or(|old| old.id != n.id));
            note.standing = harlo_engine::memory::standing_fits(&beside, &note);
        }
        store.put_note(&note).map_err(|e| e.to_string())?;
        if let Some(mut old) = replaced {
            old.superseded_by = Some(note.id.clone());
            store.put_note(&old).map_err(|e| e.to_string())?;
        }
        Ok(note)
    }
}

impl SessionMemory {
    /// The session `id` when this memory may read it: one of the project,
    /// or any with `everywhere`.
    ///
    /// # Errors
    ///
    /// Fails, with a message for the model, when there's none, or it is
    /// another project's and `everywhere` wasn't asked.
    fn readable(&self, id: &str, everywhere: bool) -> Result<crate::store::Session, String> {
        let found = self.server.store.session(id).map_err(|e| e.to_string())?;
        match found {
            Some(session) if everywhere || session.project_id == self.project => Ok(session),
            Some(_) => Err(format!(
                "Session {id} is another project's. Ask again with `everywhere` set to read it."
            )),
            None => Err(format!("There is no session {id}.")),
        }
    }

    /// The sessions found by their titles, as lines: those whose title
    /// has every word of `every`, newest first, then those whose title
    /// has a word that begins with one of `some`, the ones with the most
    /// of them first; this project's, or every project's; never the
    /// asking one, nor a subagent's.
    ///
    /// Returns the lines and how many of them have every word.
    fn titled(
        &self,
        every: &[String],
        some: &[String],
        everywhere: bool,
    ) -> Result<(Vec<String>, usize), String> {
        let mut sessions = self.server.store.sessions().map_err(|e| e.to_string())?;
        sessions.retain(|s| {
            s.id != self.session
                && s.parent_id.is_none()
                && (everywhere || s.project_id == self.project)
                && s.title.as_deref().is_some_and(|t| !t.trim().is_empty())
        });
        sessions.sort_by_key(|s| std::cmp::Reverse(s.time.updated));
        let title =
            |s: &crate::store::Session| s.title.as_deref().unwrap_or_default().to_lowercase();
        let (whole, rest): (Vec<_>, Vec<_>) = sessions.iter().partition(|s| {
            let title = title(s);
            every.iter().all(|w| title.contains(w.as_str()))
        });
        // Of the rest, how many of the words begin a word of the title.
        let mut partly: Vec<(usize, &crate::store::Session)> = rest
            .into_iter()
            .map(|s| {
                let named = words(&title(s));
                let shared = some
                    .iter()
                    .filter(|w| named.iter().any(|n| n.starts_with(w.as_str())))
                    .count();
                (shared, s)
            })
            .filter(|(shared, _)| *shared > 0)
            .collect();
        // (A stable sort: the newest first among those with as many.)
        partly.sort_by_key(|(shared, _)| std::cmp::Reverse(*shared));
        let exact = whole.len().min(TITLES);
        Ok((
            whole
                .into_iter()
                .chain(partly.into_iter().map(|(_, s)| s))
                .take(TITLES)
                .map(|s| {
                    let folder = if everywhere {
                        format!(", folder {}", s.location.directory)
                    } else {
                        String::new()
                    };
                    format!(
                        "- \"{}\" ({}){folder}, last active {}",
                        s.title.as_deref().unwrap_or("untitled"),
                        s.id,
                        day(s.time.updated)
                    )
                })
                .collect(),
            exact,
        ))
    }

    /// The notes a search for `every` word lists, or for `some` of them:
    /// the best few, those that still hold before replaced ones.
    fn noted(&self, every: &[String], some: &[String]) -> Result<String, String> {
        if !self.notes {
            return Ok(String::new());
        }
        // (One more than is listed, to say when there are more.)
        let mut found = self
            .server
            .store
            .find_notes(Some(&self.project), every, some, NOTES_FOUND + 1)
            .map_err(|e| e.to_string())?;
        if found.is_empty() {
            return Ok(String::new());
        }
        let more = found.len() > NOTES_FOUND;
        found.truncate(NOTES_FOUND);
        // (A stable sort: the best first among those that hold.)
        found.sort_by_key(|n| n.superseded_by.is_some());
        let mut out = String::from("Notes:\n");
        for note in &found {
            let _ = writeln!(out, "{}", found_note(note));
        }
        if more {
            out.push_str("(More notes match less well. Other words find them.)\n");
        }
        Ok(out)
    }

    /// The messages a search found, as lines under their sessions, in
    /// the order sessions first match.
    fn conversations(hits: &[&crate::store::Hit], everywhere: bool) -> String {
        let mut sessions: Vec<(&crate::store::Hit, Vec<String>)> = Vec::new();
        for hit in hits {
            let line = format!("  {}: {}", hit.message, hit.snippet.replace('\n', " "));
            match sessions
                .iter_mut()
                .find(|(first, _)| first.session == hit.session)
            {
                Some((_, lines)) => lines.push(line),
                None => sessions.push((hit, vec![line])),
            }
        }
        let mut out = String::new();
        for (first, lines) in sessions {
            let folder = match (&first.directory, everywhere) {
                (Some(directory), true) => format!(", folder {directory}"),
                _ => String::new(),
            };
            let _ = writeln!(
                out,
                "Session \"{}\" ({}){folder}:",
                first.title.as_deref().unwrap_or("untitled"),
                first.session
            );
            for line in lines {
                let _ = writeln!(out, "{line}");
            }
        }
        out
    }

    fn search(&self, query: &str, everywhere: bool) -> Result<String, String> {
        let every = words(query);
        if every.is_empty() {
            return Err("search_sessions needs words to look for.".to_owned());
        }
        let some = telling(&every);
        let store = &self.server.store;
        let mut sections: Vec<String> = Vec::new();
        sections.push(self.noted(&every, &some)?);
        let (titled, exact) = self.titled(&every, &some, everywhere)?;
        for (head, lines) in [
            ("Sessions by title:", &titled[..exact]),
            (
                "Sessions with some of the words in their title:",
                &titled[exact..],
            ),
        ] {
            if !lines.is_empty() {
                sections.push(format!("{head}\n{}\n", lines.join("\n")));
            }
        }
        let project = (!everywhere).then_some(self.project.as_str());
        let asked = Asked {
            every: &every,
            some: &some,
            limit: HITS,
            fill: FILLED,
            part: PART,
        };
        // (Not the asking session's own messages: the question just
        // asked has the very words, and the model has it already.)
        let hits = store
            .search(project, Some(&self.session), &asked)
            .map_err(|e| e.to_string())?;
        let (whole, partly): (Vec<_>, Vec<_>) = hits.iter().partition(|hit| hit.every);
        for (head, hits) in [
            ("Conversations:", whole),
            ("Conversations with some of the words:", partly),
        ] {
            if !hits.is_empty() {
                sections.push(format!(
                    "{head}\n{}",
                    Self::conversations(&hits, everywhere)
                ));
            }
        }
        sections.retain(|section| !section.is_empty());
        if sections.is_empty() {
            return Ok("Nothing found.".to_owned());
        }
        Ok(sections.join("\n").trim_end().to_owned())
    }

    fn read(&self, message: &str, everywhere: bool) -> Result<String, String> {
        let store = &self.server.store;
        let (session, asked) = store
            .message(message)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("There is no message {message}."))?;
        let owner = self.readable(&session, everywhere)?;
        let beside = |newest_first: bool| -> Result<Vec<String>, String> {
            let (page, _) = store
                .message_page(&session, newest_first, Some(message), NEAR)
                .map_err(|e| e.to_string())?;
            Ok(page
                .iter()
                .filter_map(|m| said(m, BESIDE_CHARS))
                .take(AROUND)
                .collect())
        };
        let mut parts = beside(true)?;
        parts.reverse();
        parts
            .push(said(&asked, READ_CHARS).unwrap_or_else(|| format!("({message} says nothing.)")));
        parts.extend(beside(false)?);
        Ok(format!(
            "Session \"{}\" ({session}):\n\n{}",
            owner.title.as_deref().unwrap_or("untitled"),
            parts.join("\n\n")
        ))
    }

    /// Session `id` from its start: what was said at its start and at its
    /// end, with what lies between left out when it is long.
    fn session(&self, id: &str, everywhere: bool) -> Result<String, String> {
        let store = &self.server.store;
        let owner = self.readable(id, everywhere)?;
        let (first, more) = store
            .message_page(id, false, None, EDGE)
            .map_err(|e| e.to_string())?;
        let mut last = if more {
            store
                .message_page(id, true, None, EDGE)
                .map_err(|e| e.to_string())?
                .0
        } else {
            Vec::new()
        };
        last.reverse();
        // (A session of fewer than two pages: its end overlaps its start.)
        last.retain(|m| !first.iter().any(|f| f.id() == m.id()));
        let start: Vec<String> = first.iter().filter_map(|m| said(m, BESIDE_CHARS)).collect();
        let end: Vec<String> = last.iter().filter_map(|m| said(m, BESIDE_CHARS)).collect();
        // The start: the first messages that fit.
        let mut room = START_CHARS + if more { 0 } else { END_CHARS };
        let mut shown = 0;
        for part in &start {
            if part.len() > room && shown > 0 {
                break;
            }
            room = room.saturating_sub(part.len());
            shown += 1;
        }
        // The end: the last messages that fit, of those not yet shown.
        let rest: Vec<&String> = start[shown..].iter().chain(&end).collect();
        let mut room = END_CHARS;
        let mut from = rest.len();
        while from > 0 && rest[from - 1].len() <= room {
            room -= rest[from - 1].len();
            from -= 1;
        }
        // (Two full pages that share no message may have more between.)
        let left_out = from > 0 || (more && last.len() == EDGE);
        let mut parts: Vec<&str> = start[..shown].iter().map(String::as_str).collect();
        if left_out {
            parts.push(LEFT_OUT);
        }
        parts.extend(rest[from..].iter().map(|p| p.as_str()));
        Ok(format!(
            "Session \"{}\" ({id}), folder {}, last active {}:\n\n{}",
            owner.title.as_deref().unwrap_or("untitled"),
            owner.location.directory,
            day(owner.time.updated),
            parts.join("\n\n")
        ))
    }
}
