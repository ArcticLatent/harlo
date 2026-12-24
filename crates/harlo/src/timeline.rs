//! A session's timeline: what was said, and each turn's work in one place.
//!
//! A turn is a prompt and all that answers it. Its answers show in order;
//! its tool calls and thoughts gather into one [`Work`] after them,
//! which opens to its steps. What the person decided stays where it happened,
//! and what a call made, such as a picture, follows the answer it's for.
//!
//! The window lists [`Timeline::items`] in a virtualized list, so only the
//! rows near the view are built, however long the session.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::{Duration, Instant};

use harlo_core::diff;
use harlo_core::server::View;
use harlo_core::timeline::{Change, Entry, Live, Script, is_of_reply, summarize};
use harlo_core::workspace::{About, EventKind, ToolStatus};

/// The server's name for the tool that runs a command.
const SHELL: &str = "shell";

/// How long a new prompt takes to fade in, rising a little.
pub const APPEAR: Duration = Duration::from_millis(220);

/// Something the timeline reports.
#[derive(Debug, Clone)]
pub enum Event {
    /// A link in an answer was clicked.
    Link(String),
    /// Something was opened or closed, by its key: a turn's steps, a file
    /// it changed, or one step.
    Toggle(String),
    /// Undo was chosen on a prompt: it and everything after it, by its message ID.
    Undo(String),
    /// A subagent's child session was chosen, to open it.
    OpenSession(String),
    /// A file in an edit was clicked, to review it: the tool row's key, and
    /// which of its files.
    Review {
        /// The tool row's key.
        tool: String,
        /// Which of the row's files.
        file: usize,
    },
    /// The reader came near the first row shown: what came before it, if
    /// anything, is wanted.
    NearStart,
}

/// A stretch of a session's history, as its timeline takes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stretch {
    /// Its rows, oldest first.
    pub entries: Vec<Entry>,
    /// Where the history before it starts, when there is any.
    pub earlier: Option<String>,
    /// One label per prompt preceding the newest page.
    pub earlier_prompts: Vec<harlo_core::workspace::PromptPreview>,
    /// The agent whose step opens it, answering a prompt before it.
    pub opened_by: Option<String>,
    /// The model that took its last step, if a model took one.
    pub answered_by: Option<harlo_core::workspace::ModelRef>,
    /// How long each step worked, by its message's ID.
    pub took: HashMap<String, Duration>,
}

impl From<Vec<Entry>> for Stretch {
    /// A whole history: nothing comes before it.
    fn from(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            ..Self::default()
        }
    }
}

/// Where loading a session's history stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load {
    /// The history is on its way.
    Loading,
    /// The rows are the session's history.
    Ready,
    /// Loading failed, with the reason.
    Failed(String),
}

/// What a working session is doing, for the line at its timeline's end.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Activity {
    /// A prompt is on its way to it.
    Sending,
    /// It's thinking, or hasn't answered yet: what about, when it says.
    Thinking(String),
    /// It's writing an answer.
    Writing,
    /// It's waiting for the user to approve an action, such as `shell`.
    Waiting {
        /// What it wants to do, such as `run a command`.
        wants: String,
    },
    /// It's running a tool: its name for people, and its main argument.
    Running {
        /// The tool's own name, such as `shell`.
        name: String,
        /// The tool's name for people, such as `Bash`.
        label: String,
        /// The call's main argument, such as a command, or what a script
        /// does and how it goes.
        detail: String,
        /// The call's ID, when it is a command under way that a person
        /// can send to the background.
        command: Option<String>,
    },
}

/// One row: its entry, and a tool's diffs parsed once.
#[derive(Debug)]
struct Row {
    entry: Entry,
    /// A tool's changed files as diff lines, parsed once.
    diffs: Vec<Vec<diff::Line>>,
    /// Built from live events rather than loaded.
    live: bool,
    /// A prompt Harlo sent that the server's copy hasn't replaced yet; reloads keep it.
    unsaved: bool,
    /// Changes whenever the entry does, so the window rebuilds only changed rows.
    stamp: u64,
    /// When a prompt that wasn't here before arrived, to fade it in.
    appeared: Option<Instant>,
    /// Whether plugins drew pictures or videos under it that an earlier
    /// call of its turn shows already.
    repeats: bool,
    /// For a run that failed, how it stands to the failures before it.
    fails: Fails,
}

impl Row {
    /// Whether what plugins drew under it belongs in the chat: pictures and
    /// videos, what the user can press or fill in, and anything while the
    /// call runs. Words alone stay with its step, and so do the controls
    /// of a call that drew again what an earlier one shows.
    fn stands_in_chat(&self) -> bool {
        self.entry.shows_media()
            || (!self.repeats && draws(&self.entry, View::has_controls))
            || (self.entry.is_running_tool() && draws(&self.entry, |view| !view.is_empty()))
    }

    fn new(entry: Entry, live: bool, stamp: u64) -> Self {
        let diffs = match &entry {
            Entry::Tool { files, .. } => files.iter().map(|f| diff::lines(&f.patch)).collect(),
            _ => Vec::new(),
        };
        Self {
            entry,
            diffs,
            live,
            unsaved: false,
            stamp,
            appeared: None,
            repeats: false,
            fails: Fails::default(),
        }
    }
}

/// What the timeline shows, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Row(usize),
    /// What the call in this row made, such as a picture.
    Made(usize),
    /// A turn's work.
    Work {
        /// Names it, for opening and closing its steps.
        key: String,
        /// The rows of its steps.
        steps: Vec<usize>,
        /// How long it took, as far as the server said.
        took: Duration,
        running: bool,
    },
}

/// How a failed run stands to the failures before it. The same one comes
/// again and again, such as while a plan's limit is reached, and saying why
/// each time would bury the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fails {
    /// How many times in a row it failed, with nothing between; 0 for one
    /// the first of them counts.
    pub times: usize,
    /// Whether the failure before it, earlier on, gave the same reason.
    pub again: bool,
}

impl Default for Fails {
    fn default() -> Self {
        Self {
            times: 1,
            again: false,
        }
    }
}

/// A session's rows, and what they show as.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "unrelated facts that don't exclude one another"
)]
pub struct Timeline {
    /// Where loading stands.
    pub load: Load,
    rows: Vec<Row>,
    index: HashMap<String, usize>,
    items: Vec<Item>,
    /// What the user opened, by key.
    opened: HashSet<String>,
    /// How long each step worked, by its message's ID.
    took: HashMap<String, Duration>,
    /// When the run under way was seen to start.
    busy_since: Option<Instant>,
    /// What the run is doing, by its row's key, and when it was seen to
    /// start.
    doing: (String, Option<Instant>),
    live: Live,
    busy: bool,
    /// Counts changes to what's shown, so the window rebuilds the list only
    /// when it changed.
    revision: u64,
    /// The last row stamp handed out; stamps are unique within the timeline.
    stamps: u64,
    /// Whether a fade started since [`Timeline::take_fading`] last asked.
    fading: bool,
    /// Where the history before the first row starts, when there is any.
    earlier: Option<String>,
    /// Only prompts whose rows are still outside the loaded history.
    pub(crate) earlier_prompts: Vec<harlo_core::workspace::PromptPreview>,
    /// Whether that history is on its way.
    fetching: bool,
    /// The agent whose step opens the rows, answering a prompt before them.
    opened_by: Option<String>,
    /// Counts the stretches put before the rows.
    above: u64,
    /// Whether reading the history failed and nothing read it since.
    unread: bool,
}

impl Timeline {
    /// Creates an empty timeline for a session whose history is loading.
    #[must_use]
    pub fn new(_session_id: &str) -> Self {
        Self {
            load: Load::Loading,
            rows: Vec::new(),
            index: HashMap::new(),
            items: Vec::new(),
            opened: HashSet::new(),
            took: HashMap::new(),
            busy_since: None,
            doing: (String::new(), None),
            live: Live::new(),
            busy: false,
            revision: 0,
            stamps: 0,
            fading: false,
            earlier: None,
            earlier_prompts: Vec::new(),
            fetching: false,
            opened_by: None,
            above: 0,
            unread: false,
        }
    }

    /// Returns how many rows the timeline has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Returns whether the timeline has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Returns the rows' entries, oldest first.
    #[must_use = "the entries are read only as the iterator is"]
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.rows.iter().map(|row| &row.entry)
    }

    /// Replaces the rows with a fresh, whole history.
    ///
    /// Rows whose key and content are unchanged keep their parsed Markdown;
    /// measured heights are kept by key, so a reload doesn't make it jump.
    /// While the session works, streamed rows the history doesn't have yet
    /// stay at the end: The server stores them once they're done.
    pub fn set(&mut self, entries: Vec<Entry>) {
        self.set_end(entries.into());
    }

    /// Replaces the rows with the end of a fresh history.
    ///
    /// Rows read from before the stretch stay when it joins them: when its
    /// first row is one already shown. Otherwise the stretch is all there
    /// is, until what came before it is read again.
    pub fn set_end(&mut self, stretch: Stretch) {
        self.set_end_asked(stretch, self.stamps);
    }

    /// How far the rows have come: what a history asked for now was asked
    /// at, for [`Timeline::set_end_asked`].
    #[must_use]
    pub fn mark(&self) -> u64 {
        self.stamps
    }

    /// Replaces the rows with the end of a history asked for at `asked`
    /// (a [`Timeline::mark`]), as [`Timeline::set_end`] does.
    ///
    /// A row a live event brought after that, which the history doesn't
    /// have, stays at the end: the history may have been read before the
    /// row's message was stored, as when a command run with `!` ends while
    /// the session's history is on its way.
    pub fn set_end_asked(&mut self, stretch: Stretch, asked: u64) {
        let kept = (stretch.entries.first())
            .and_then(|first| self.index.get(first.key()).copied())
            .unwrap_or(0);
        self.earlier_prompts = stretch.earlier_prompts;
        if kept == 0 {
            self.earlier = stretch.earlier;
            self.opened_by = stretch.opened_by;
            self.fetching = false;
        }
        self.live.answered_by(stretch.answered_by);
        self.took.extend(stretch.took);
        self.fill(kept, stretch.entries, asked);
    }

    /// Puts the stretch of history that `from` leads to before the rows.
    ///
    /// A stretch asked for before the rows were replaced leads somewhere
    /// else by now, and is dropped.
    pub fn add_earlier(&mut self, from: &str, mut stretch: Stretch) {
        if self.earlier.as_deref() != Some(from) {
            return;
        }
        self.fetching = false;
        // Its last prompt is answered by the rows already shown, if by
        // nothing of its own.
        if let Some(Entry::Prompt { agent, .. }) =
            (stretch.entries.iter_mut().rev()).find(|entry| matches!(entry, Entry::Prompt { .. }))
            && agent.is_none()
        {
            agent.clone_from(&self.opened_by);
        }
        self.earlier = stretch.earlier;
        self.opened_by = stretch.opened_by;
        self.took.extend(stretch.took);
        let mut fresh = Vec::with_capacity(stretch.entries.len());
        for entry in stretch.entries {
            if !self.index.contains_key(entry.key()) {
                let stamp = self.stamp();
                fresh.push(Row::new(entry, false, stamp));
            }
        }
        if !fresh.is_empty() {
            self.rows.splice(0..0, fresh);
        }
        // Even a page with no visible rows advances a pending rail jump.
        self.above += 1;
        self.reindex();
    }

    /// Whether history from before the first row waits to be read.
    #[must_use]
    pub fn has_earlier(&self) -> bool {
        self.earlier.is_some() && !self.fetching
    }

    /// Starts reading the history before the first row: where it starts,
    /// unless there is none or it's on its way already.
    pub fn fetch_earlier(&mut self) -> Option<String> {
        if self.fetching || self.load != Load::Ready {
            return None;
        }
        let from = self.earlier.clone()?;
        self.fetching = true;
        self.revision += 1;
        Some(from)
    }

    /// Notes that reading the history before the first row failed; coming
    /// near the start again tries again.
    pub fn earlier_failed(&mut self) {
        self.fetching = false;
        self.revision += 1;
    }

    /// Counts the stretches put before the rows.
    #[must_use]
    pub fn above(&self) -> u64 {
        self.above
    }

    /// Replaces the rows from `kept` on with `entries`, a history asked
    /// for at `asked`.
    fn fill(&mut self, kept: usize, entries: Vec<Entry>, asked: u64) {
        let mut old = std::mem::take(&mut self.rows);
        let replaced = old.split_off(kept);
        self.rows = old;
        let old = replaced;
        let mut in_flight = Vec::new();
        let mut by_key: HashMap<String, Row> = HashMap::with_capacity(old.len());
        let loaded: std::collections::HashSet<&str> = entries.iter().map(Entry::key).collect();
        for row in old {
            // (A live row newer than the request may not be in a history
            // read before it was stored.)
            let unsaved = (row.live && (self.busy || row.stamp > asked)) || row.unsaved;
            if unsaved && !loaded.contains(row.entry.key()) {
                in_flight.push(row);
            } else {
                by_key.insert(row.entry.key().to_owned(), row);
            }
        }
        for entry in entries {
            let row = match by_key.remove(entry.key()) {
                Some(row) if row.entry == entry => row,
                _ => Row::new(entry, false, self.stamp()),
            };
            self.rows.push(row);
        }
        self.rows.extend(in_flight);
        self.load = Load::Ready;
        self.unread = false;
        self.reindex();
        // What the history brought began unseen.
        self.follow_doing(None);
    }

    /// Records a failed load; rows already shown stay.
    pub fn fail(&mut self, reason: String) {
        self.load = Load::Failed(reason);
        self.unread = true;
        self.revision += 1;
    }

    /// Whether reading the history failed, also when rows came live since.
    #[must_use]
    pub fn lacks_history(&self) -> bool {
        self.unread
    }

    /// Whether the session is working.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// Says whether the session works, which its last turn then is.
    pub fn set_busy(&mut self, busy: bool) {
        if self.busy != busy {
            self.busy = busy;
            // A run already going when the session opened began unseen.
            let seen = (busy && self.load == Load::Ready).then(Instant::now);
            if let Some(since) = std::mem::replace(&mut self.busy_since, seen) {
                self.note_took(since.elapsed());
            }
            self.doing = (String::new(), seen);
            self.regroup();
        }
    }

    /// Applies a live event for this session; returns whether the history should be reloaded.
    pub fn apply(&mut self, kind: &EventKind, time: f64) -> bool {
        let mut reload = false;
        let mut structure = false;
        for change in self.live.apply(kind, time) {
            match change {
                Change::Put(entry) => {
                    if let Some(&index) = self.index.get(entry.key()) {
                        let old = &self.rows[index].entry;
                        structure |= old.is_running_tool() != entry.is_running_tool()
                            || drawn(old) != drawn(&entry);
                        // The server's copy replaces a prompt Harlo showed while sending it;
                        // a fade under way carries on.
                        let stamp = self.stamp();
                        let appeared = self.rows[index].appeared;
                        self.rows[index] = Row::new(entry, true, stamp);
                        self.rows[index].appeared = appeared;
                    } else {
                        let prompt = matches!(entry, Entry::Prompt { .. });
                        self.push(entry);
                        if prompt {
                            self.fade_in();
                        }
                        structure = true;
                    }
                }
                Change::Extend {
                    key,
                    thought,
                    delta,
                } => match self.index.get(&key).copied() {
                    Some(at)
                        if matches!(
                            self.rows[at].entry,
                            Entry::Answer { .. } | Entry::Thought { .. }
                        ) =>
                    {
                        let stamp = self.stamp();
                        let row = &mut self.rows[at];
                        if let Entry::Answer { text, .. } | Entry::Thought { text, .. } =
                            &mut row.entry
                        {
                            text.push_str(&delta);
                        }
                        row.stamp = stamp;
                    }
                    Some(_) => reload = true,
                    None => {
                        let entry = if thought {
                            Entry::Thought { key, text: delta }
                        } else {
                            Entry::Answer { key, text: delta }
                        };
                        self.push(entry);
                        structure = true;
                    }
                },
                Change::Remove(key) => {
                    if let Some(&at) = self.index.get(&key) {
                        self.rows.remove(at);
                        self.reindex();
                    }
                }
                Change::Restart(message) => {
                    let before = self.rows.len();
                    self.rows
                        .retain(|row| !is_of_reply(row.entry.key(), &message));
                    if self.rows.len() != before {
                        self.reindex();
                        structure = true;
                    }
                }
                Change::Reload => reload = true,
            }
        }
        if structure {
            self.regroup();
        }
        self.follow_doing(Some(Instant::now()));
        self.revision += 1;
        reload
    }

    /// Shows a prompt that's on its way to the server.
    ///
    /// It stays, marked as sending, until the server's copy (with the same key)
    /// replaces it, [`Timeline::sent`] marks it sent, or
    /// [`Timeline::unpend`] takes it away.
    pub fn pend(&mut self, entry: Entry) {
        if self.index.contains_key(entry.key()) {
            // The server's copy is already here.
            return;
        }
        self.index.insert(entry.key().to_owned(), self.rows.len());
        let mut row = Row::new(entry, true, self.stamp());
        row.unsaved = true;
        self.rows.push(row);
        self.fade_in();
        self.load = Load::Ready;
        self.regroup();
    }

    /// Fades in the last row, a prompt that just arrived.
    fn fade_in(&mut self) {
        if let Some(row) = self.rows.last_mut() {
            row.appeared = Some(Instant::now());
            self.fading = true;
        }
    }

    /// Whether a fade started since the last call, so the window shows
    /// the row once more when it ends, without its fade.
    pub fn take_fading(&mut self) -> bool {
        std::mem::take(&mut self.fading)
    }

    /// Marks a pending prompt as with the server.
    ///
    /// It may join the history under another ID, so a history read later
    /// can do without it.
    pub fn sent(&mut self, key: &str) {
        if let Some(&index) = self.index.get(key)
            && self.rows[index].unsaved
        {
            self.rows[index].unsaved = false;
            self.revision += 1;
        }
    }

    /// Takes away a pending prompt that couldn't be sent.
    pub fn unpend(&mut self, key: &str) {
        if let Some(&index) = self.index.get(key)
            && self.rows[index].unsaved
        {
            self.rows.remove(index);
            self.reindex();
        }
    }

    /// Returns the text of the prompt with this key, if it's shown.
    #[must_use]
    pub fn prompt_text(&self, key: &str) -> Option<&str> {
        match &self.rows.get(*self.index.get(key)?)?.entry {
            Entry::Prompt { text, .. } => Some(text),
            _ => None,
        }
    }

    /// Returns the newest stored prompt's key, which is its message ID.
    #[must_use]
    pub fn last_prompt(&self) -> Option<&str> {
        self.rows.iter().rev().find_map(|row| match &row.entry {
            Entry::Prompt { key, .. } if !row.unsaved => Some(key.as_str()),
            _ => None,
        })
    }

    /// Returns what the session is doing in its current run, judged from
    /// its newest rows: a running tool, an answer being written, or
    /// thinking (which covers the wait before anything arrives).
    #[must_use]
    pub fn activity(&self) -> Activity {
        let run = self
            .rows
            .iter()
            .rev()
            .take_while(|row| !matches!(row.entry, Entry::Prompt { .. }));
        let mut last = None;
        for row in run {
            if let Entry::Tool {
                key,
                name,
                label,
                detail,
                script,
                status: status @ (ToolStatus::Streaming | ToolStatus::Running),
                ..
            } = &row.entry
            {
                // (A call still being written isn't running yet.)
                let command = (name == SHELL && *status == ToolStatus::Running)
                    .then(|| key.rsplit('/').next().unwrap_or_default().to_owned());
                return Activity::Running {
                    name: name.clone(),
                    label: label.clone(),
                    detail: (script.as_deref())
                        .map_or_else(|| detail.clone(), |script| script.words(detail, false)),
                    command,
                };
            }
            last.get_or_insert(&row.entry);
        }
        match last {
            Some(Entry::Answer { .. }) => Activity::Writing,
            Some(Entry::Thought { text, .. }) => Activity::Thinking(summarize(text)),
            _ => Activity::Thinking(String::new()),
        }
    }

    /// How long what [`Timeline::activity`] says has gone on, if its start
    /// was seen.
    #[must_use]
    pub fn doing_for(&self) -> Option<Duration> {
        self.doing.1.map(|since| since.elapsed())
    }

    /// Notes when what the run is doing changed: `now`, if that was seen.
    fn follow_doing(&mut self, now: Option<Instant>) {
        let mut run = (self.rows.iter().rev())
            .map(|row| &row.entry)
            .take_while(|entry| self.busy && !matches!(entry, Entry::Prompt { .. }));
        let newest = run.clone().next();
        let entry = run
            .find(|entry| entry.is_running_tool())
            // A finished call is followed by thinking, of no row yet.
            .or(newest.filter(|entry| !matches!(entry, Entry::Tool { .. })));
        let key = entry.map(Entry::key).unwrap_or_default();
        if key != self.doing.0 {
            self.doing = (key.to_owned(), now);
        }
    }

    /// Notes that the run that just ended took `spent`, until the server's
    /// own times come with the history.
    fn note_took(&mut self, spent: Duration) {
        let start = self.parts().last().map_or(0, |part| part.start);
        let messages: Vec<String> = (self.rows[start..].iter())
            .filter(|row| is_step(&row.entry))
            .map(|row| message_of(&row.entry).to_owned())
            .collect();
        if let Some((last, rest)) = messages.split_last() {
            for message in rest {
                self.took.insert(message.clone(), Duration::ZERO);
            }
            self.took.insert(last.clone(), spent);
        }
    }

    fn push(&mut self, entry: Entry) {
        self.index.insert(entry.key().to_owned(), self.rows.len());
        let stamp = self.stamp();
        self.rows.push(Row::new(entry, true, stamp));
    }

    /// A fresh row stamp.
    fn stamp(&mut self) -> u64 {
        self.stamps += 1;
        self.stamps
    }

    fn reindex(&mut self) {
        self.index = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| (row.entry.key().to_owned(), i))
            .collect();
        // Both prepends and overlapping end reloads can turn a preview into a row.
        if self.earlier.is_some() {
            self.earlier_prompts
                .retain(|p| !self.index.contains_key(&p.id));
        } else {
            self.earlier_prompts.clear();
        }
        self.regroup();
    }

    /// Rebuilds the items, turn by turn.
    fn regroup(&mut self) {
        self.prune_repeats();
        self.count_fails();
        let mut items = Vec::with_capacity(self.rows.len());
        for part in self.parts() {
            self.part_items(part, &mut items);
        }
        self.items = items;
        self.revision += 1;
    }

    /// The rows in parts that each gather their own work: a prompt and what
    /// answers it, or a run that went on by itself, after a stop or when
    /// something it left in the background reported back.
    fn parts(&self) -> Vec<Range<usize>> {
        let starts = |at: usize| {
            let before = at.checked_sub(1).map(|before| &self.rows[before].entry);
            match &self.rows[at].entry {
                Entry::Prompt { .. } => true,
                Entry::Report { .. }
                | Entry::Note {
                    about: About::Background { .. },
                    ..
                } => matches!(before, Some(Entry::Answer { .. })),
                _ => matches!(before, Some(Entry::Stopped { .. })),
            }
        };
        let mut parts = Vec::new();
        let mut start = 0;
        for at in 1..=self.rows.len() {
            if at == self.rows.len() || starts(at) {
                parts.push(start..at);
                start = at;
            }
        }
        parts
    }

    /// Adds the items of the rows in `part` to `items`.
    ///
    /// What a call made waits for the answer that follows it, so the words
    /// introduce it. The work comes after the last answer or step: what
    /// happened since, such as a stop, stays below it.
    fn part_items(&self, part: Range<usize>, items: &mut Vec<Item>) {
        let running = self.busy && part.end == self.rows.len();
        let mut steps = Vec::new();
        let mut made = Vec::new();
        let mut messages = HashSet::new();
        let mut after = items.len();
        for at in part {
            let entry = &self.rows[at].entry;
            // One failure in a row stands for all.
            if self.rows[at].fails.times == 0 {
                continue;
            }
            match entry {
                Entry::Answer { .. } => {
                    items.push(Item::Row(at));
                    items.append(&mut made);
                }
                _ if is_step(entry) => {
                    steps.push(at);
                    messages.insert(message_of(entry));
                    if self.rows[at].stands_in_chat() {
                        made.push(Item::Made(at));
                    }
                }
                Entry::Tool { .. } => items.push(Item::Row(at)),
                _ => {
                    items.push(Item::Row(at));
                    continue;
                }
            }
            after = items.len();
        }
        if running {
            after = items.len();
        }
        let took = (messages.iter())
            .filter_map(|message| self.took.get(*message))
            .sum();
        // Named by its last step, which a page of history read before it
        // can't change. Steps opened as they run close once it's done.
        let work = steps.last().map(|last| Item::Work {
            key: if running {
                "work/running".to_owned()
            } else {
                format!("work/{}", self.rows[*last].entry.key())
            },
            steps: steps.clone(),
            took,
            running,
        });
        items.splice(after..after, made.into_iter().chain(work));
    }

    /// Leaves out of each call's view the pictures and videos a call before
    /// it in the same turn already drew, so a result shows once.
    ///
    /// A plugin can draw what one job made under each call that reads it,
    /// such as waiting for the job and then saving what it made. The later
    /// calls stay, with the rest of what they drew; left without media,
    /// they fold away with the other calls.
    fn prune_repeats(&mut self) {
        let mut seen = HashSet::new();
        for at in 0..self.rows.len() {
            let pruned = match &mut self.rows[at].entry {
                Entry::Prompt { .. } => {
                    seen.clear();
                    false
                }
                Entry::Tool {
                    script: Some(script),
                    ..
                } => prune_script(script, &mut seen),
                _ => false,
            };
            if pruned {
                self.rows[at].repeats = true;
                self.rows[at].stamp = self.stamp();
            }
        }
    }

    /// Notes which failures only repeat the one before them.
    fn count_fails(&mut self) {
        let mut last: Option<(Option<String>, usize)> = None;
        let mut noted: Vec<(usize, Fails)> = Vec::new();
        for (at, row) in self.rows.iter().enumerate() {
            let Entry::Stopped { outcome, error, .. } = &row.entry else {
                continue;
            };
            if outcome == "interrupted" {
                continue;
            }
            let again = matches!(&last, Some((why, _)) if why == error);
            let follows = matches!(&last, Some((_, before)) if before + 1 == at);
            if again
                && follows
                && let Some((_, first)) = noted.iter_mut().rev().find(|(_, f)| f.times > 0)
            {
                first.times += 1;
            }
            noted.push((
                at,
                Fails {
                    times: usize::from(!(again && follows)),
                    again,
                },
            ));
            last = Some((error.clone(), at));
        }
        for (at, fails) in noted {
            if self.rows[at].fails != fails {
                self.rows[at].fails = fails;
                self.rows[at].stamp = self.stamp();
            }
        }
    }

    /// Applies a timeline event.
    pub fn update(&mut self, event: &Event) {
        match event {
            Event::Toggle(key) => {
                if !self.opened.remove(key) {
                    self.opened.insert(key.clone());
                }
                self.revision += 1;
            }
            // The app acts on these.
            Event::Link(_)
            | Event::Undo(_)
            | Event::OpenSession(_)
            | Event::Review { .. }
            | Event::NearStart => {}
        }
    }

    /// Counts changes to what's shown.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// What the timeline shows, in order.
    #[must_use]
    pub fn items(&self) -> Vec<Shown<'_>> {
        (self.items.iter())
            .map(|item| match item {
                Item::Row(at) => Shown::Row(self.view(*at)),
                Item::Made(at) => Shown::Made(self.view(*at)),
                Item::Work {
                    key,
                    steps,
                    took,
                    running,
                } => Shown::Work(Work {
                    key,
                    steps: steps.iter().map(|at| self.view(*at)).collect(),
                    took: *took,
                    running: *running,
                    opened: &self.opened,
                }),
            })
            .collect()
    }

    /// The row at `at` as the timeline shows it.
    fn view(&self, at: usize) -> RowView<'_> {
        let row = &self.rows[at];
        RowView {
            entry: &row.entry,
            stamp: row.stamp,
            diffs: &row.diffs,
            whole: self.opened.contains(row.entry.key()),
            in_chat: row.stands_in_chat(),
            fails: row.fails,
            // A run must end first, and a prompt must be stored to be undone.
            undo: !self.busy && !row.unsaved,
            sending: row.unsaved,
            fresh: row.appeared.is_some_and(|at| at.elapsed() < APPEAR),
        }
    }

    /// The row with this key's changed files as diff lines, if it's a tool's.
    #[must_use]
    pub fn diffs(&self, key: &str) -> Option<&[Vec<diff::Line>]> {
        self.rows
            .get(*self.index.get(key)?)
            .map(|row| row.diffs.as_slice())
    }

    /// The entry with this key, if it's shown.
    #[must_use]
    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.rows.get(*self.index.get(key)?).map(|row| &row.entry)
    }
}

/// An item the timeline shows.
#[derive(Debug, Clone)]
pub enum Shown<'a> {
    /// A row.
    Row(RowView<'a>),
    /// What a call made or is drawing, such as a picture.
    Made(RowView<'a>),
    /// A turn's work, in one place.
    Work(Work<'a>),
}

/// A turn's tool calls and thoughts, as the timeline shows them.
#[derive(Debug, Clone)]
pub struct Work<'a> {
    /// Names it, for opening and closing its steps.
    pub key: &'a str,
    /// Its steps, in order.
    pub steps: Vec<RowView<'a>>,
    /// How long it took, as far as is known.
    pub took: Duration,
    /// Whether it's still going on.
    pub running: bool,
    /// What the user opened, by key.
    opened: &'a HashSet<String>,
}

impl Work<'_> {
    /// Whether the user opened `key`: the work itself, or a part of it.
    #[must_use]
    pub fn is_open(&self, key: &str) -> bool {
        self.opened.contains(key)
    }
}

/// A row as the timeline shows it.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one row, read by the window"
)]
pub struct RowView<'a> {
    /// What the row is.
    pub entry: &'a Entry,
    /// Changes whenever the entry does.
    pub stamp: u64,
    /// A tool's changed files as diff lines.
    pub diffs: &'a [Vec<diff::Line>],
    /// Whether the user opened it, to see all of it.
    pub whole: bool,
    /// Whether what plugins drew under it shows in the chat itself, not
    /// with its step.
    pub in_chat: bool,
    /// For a run that failed, how it stands to the failures before it.
    pub fails: Fails,
    /// Whether it can be undone, which the window offers under the pointer:
    /// a stored prompt, with no run going.
    pub undo: bool,
    /// Whether it's a prompt still on its way to the server.
    pub sending: bool,
    /// Whether it's a prompt that just arrived, which fades in.
    pub fresh: bool,
}

/// Whether `entry` is a step of the work: a call or a thought, but for a
/// call the person decided on, which stays where it happened.
fn is_step(entry: &Entry) -> bool {
    matches!(entry, Entry::Tool { .. } | Entry::Thought { .. }) && !entry.is_decision()
}

/// The ID of the message `entry` is part of, which its key starts with.
fn message_of(entry: &Entry) -> &str {
    let key = entry.key();
    key.split_once('/').map_or(key, |(message, _)| message)
}

/// Whether `test` holds for what a plugin drew under a call of `entry`'s
/// script.
fn draws(entry: &Entry, test: impl Fn(&View) -> bool) -> bool {
    drawn(entry).iter().flatten().any(|call| test(&call.view))
}

/// What plugins drew under a tool entry's script calls, call by call.
fn drawn(entry: &Entry) -> Vec<Option<&harlo_core::server::CallView>> {
    match entry {
        Entry::Tool {
            script: Some(script),
            ..
        } => script.calls.iter().map(|call| call.view.as_ref()).collect(),
        _ => Vec::new(),
    }
}

/// Leaves out of `script`'s call views the media `seen` holds, by plugin
/// and place, and adds what's left to it; whether anything was left out.
fn prune_script(script: &mut Script, seen: &mut HashSet<(String, String)>) -> bool {
    let mut pruned = false;
    for call in &mut script.calls {
        let Some(drawn) = call.view.as_mut() else {
            continue;
        };
        let plugin = drawn.plugin.clone();
        let shown: Vec<String> = drawn.view.media().into_iter().map(str::to_owned).collect();
        let was_seen = |src: &str| seen.contains(&(plugin.clone(), src.to_owned()));
        if shown.iter().any(|src| was_seen(src)) {
            drawn.view = drawn.view.without_media(was_seen);
            pruned = true;
        }
        seen.extend(shown.into_iter().map(|src| (plugin.clone(), src)));
    }
    pruned
}
