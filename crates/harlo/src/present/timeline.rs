//! The open session's timeline as the window's rows.
//!
//! An answer becomes one row per block, and a tool's diff one row per stretch
//! of lines, so no row grows tall however long the session. Rows are built
//! once per change of their entry (its stamp) and kept; each present replaces
//! only the stretch of the list that differs, so a streaming answer touches
//! its last rows and nothing else.

// Rust guideline compliant 2026-10-09

pub(super) mod work;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use harlo_core::diff::{self, LineKind};
use harlo_core::server::{ShellRun, ShellStatus};
use harlo_core::theme::{Rgba, Tokens};
use harlo_core::timeline::{Compaction, Entry};
use harlo_core::workspace::{About, Failure, Report, ToolStatus};
use lucide_icons::Icon;
use slint::{Model, ModelRc, SharedString, StyledText, VecModel};

use super::glyph;
use super::pictures::Slots;
use crate::file_icons::{self, Flavor};
use crate::markdown::{self, Block, Highlighter};
use crate::model::{ChildState, Crew, gist};
use crate::theme::color;
use crate::timeline::{Activity, Load, RowView, Shown, Timeline, Work};
use crate::ui::{
    Chip, DiffLine, ListEntry, PromptMark, Shape, TableCell, TableLine, Thumb, TimelineRow,
};

/// Space above a row that starts an entry.
const SPACING: f32 = 14.0;

/// Space above and below a prompt, which starts a new turn.
const TURN_SPACING: f32 = 24.0;

/// Space above the first row: a prompt's, so one that is no longer first,
/// once earlier history came, stays where the reader had it.
const PAD: f32 = TURN_SPACING;

/// Script lines shown before "… N more lines".
const SCRIPT_LINES: usize = 10;

/// One shown row and what identifies its content.
#[derive(Clone)]
struct Built {
    /// Changes whenever anything the row shows does.
    id: u64,
    row: TimelineRow,
}

/// One timeline item's rows, as last shown.
struct Item {
    /// The entry's key, or the work's; empty for the closing notice.
    key: String,
    /// Changes whenever anything the item's rows show does.
    look: u64,
    rows: Vec<Built>,
}

/// An answer as last shown.
#[derive(Default)]
struct Answer {
    growing: markdown::Growing,
    blocks: Vec<AnswerBlock>,
}

/// One block of an answer, and its row.
struct AnswerBlock {
    block: Block,
    /// Whether its row ends with the caret.
    caret: bool,
    built: Built,
}

/// The timeline's rows, kept between presents.
pub struct Rows {
    model: Rc<VecModel<TimelineRow>>,
    /// The prompts among the rows, for the rail that jumps to them.
    marks: Rc<VecModel<PromptMark>>,
    /// The items shown, in order, with their rows.
    items: Vec<Item>,
    /// The session the rows are of.
    session: Option<String>,
    /// Answers as last shown, by key, so a growing answer rebuilds only the
    /// blocks that changed.
    answers: HashMap<String, Answer>,
    reading: bool,
    highlighter: Option<Highlighter>,
    /// The theme's tokens the rows were built with.
    tokens: Option<Tokens>,
    /// The thumbnails' list, shared with the rest of the window.
    slots: Rc<RefCell<Slots>>,
    /// The list's fresh start the rows were built in.
    generation: u64,
    /// The timeline's count of stretches put before its rows, as last shown.
    above: u64,
    /// How many rows came before the first one since the window was told.
    came_above: Option<usize>,
}

impl std::fmt::Debug for Rows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rows")
            .field("items", &self.items.len())
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

/// An item the timeline shows now, before its rows are built.
enum Next<'a> {
    Shown(Shown<'a>, f32),
    /// What the agent does now, and its steps so far.
    Live(&'a Activity, Option<Work<'a>>, f32),
    Notice(String, f32),
}

impl<'a> Next<'a> {
    /// What the item is known by from one present to the next.
    fn key(&self) -> &'a str {
        match self {
            Self::Shown(Shown::Row(view) | Shown::Made(view), _) => view.entry.key(),
            Self::Shown(Shown::Work(work), _) => work.key,
            Self::Live(..) => "live",
            Self::Notice(..) => "",
        }
    }
}

/// What's shown of a session: its timeline, its agents, and what it does
/// now, if it works.
#[derive(Debug, Clone, Copy)]
pub struct Session<'a> {
    /// The session's ID.
    pub id: &'a str,
    /// Its rows.
    pub timeline: &'a Timeline,
    /// Its agents and what waits for the user.
    pub crew: &'a Crew,
    /// What it's doing, while it works or a prompt is on its way.
    pub activity: Option<&'a Activity>,
}

impl Rows {
    /// An empty timeline.
    #[must_use]
    pub fn new() -> Self {
        Self {
            model: Rc::new(VecModel::default()),
            marks: Rc::new(VecModel::default()),
            items: Vec::new(),
            session: None,
            answers: HashMap::new(),
            reading: false,
            highlighter: None,
            tokens: None,
            slots: Rc::new(RefCell::new(Slots::default())),
            generation: 0,
            above: 0,
            came_above: None,
        }
    }

    /// How many rows came before the one that was first, when history was
    /// put above the rows since this last asked: the list keeps the
    /// reader's place by it.
    pub fn take_came_above(&mut self) -> Option<usize> {
        self.came_above.take()
    }

    /// The thumbnails' list the rows point into.
    #[must_use]
    pub fn slots(&self) -> Rc<RefCell<Slots>> {
        Rc::clone(&self.slots)
    }

    /// The model the window lists.
    #[must_use]
    pub fn model(&self) -> ModelRc<TimelineRow> {
        ModelRc::from(Rc::clone(&self.model))
    }

    /// About how many rows the history not read yet holds: its prompts,
    /// at as many rows each as the prompts already shown have.
    ///
    /// The scroll bar counts them, so its thumb doesn't shrink each time
    /// an earlier page arrives.
    #[must_use]
    pub fn unread_rows(&self) -> usize {
        let marks = self.marks.iter();
        let (unread, shown) = marks.fold((0_usize, 0_usize), |(unread, shown), mark| {
            if mark.row < 0 {
                (unread + 1, shown)
            } else {
                (unread, shown + 1)
            }
        });
        unread * self.model.row_count() / shown.max(1)
    }

    /// The prompts among the rows, in order.
    #[must_use]
    pub fn marks(&self) -> ModelRc<PromptMark> {
        ModelRc::from(Rc::clone(&self.marks))
    }

    /// The code colourer, loaded the first time it's needed, colouring
    /// with `t`.
    pub fn highlighter(&mut self, t: &Tokens) -> &Highlighter {
        let highlighter = self.highlighter.get_or_insert_with(|| Highlighter::new(t));
        highlighter.use_tokens(t);
        highlighter
    }

    /// Shows `session`'s timeline, or nothing.
    ///
    /// Only the items that changed since the last call are built again, and
    /// only the rows that differ change in the model.
    pub fn show(&mut self, t: &Tokens, session: Option<Session<'_>>) {
        let Some(Session {
            id,
            timeline,
            crew,
            activity,
        }) = session
        else {
            self.clear();
            return;
        };
        // Another theme colours every row anew.
        if self.tokens.as_ref() != Some(t) {
            self.tokens = Some(*t);
            if let Some(highlighter) = &mut self.highlighter {
                highlighter.use_tokens(t);
            }
            self.clear();
        }
        // A fresh thumbnails' list leaves the rows pointing at nothing.
        let generation = {
            let mut slots = self.slots.borrow_mut();
            slots.trim();
            slots.generation()
        };
        if self.session.as_deref() != Some(id) || self.generation != generation {
            self.clear();
            self.session = Some(id.to_owned());
            self.generation = generation;
            self.above = timeline.above();
        }
        let was_first = self.first_if_grown(timeline);
        let next = next_items(timeline, activity);
        let live = live_end(timeline, &next);
        let looks: Vec<u64> = next
            .iter()
            .enumerate()
            .map(|(at, item)| item_look(item, live == Some(at), crew))
            .collect();

        // The items alike at both ends stay; the stretch between is rebuilt.
        let prefix = self
            .items
            .iter()
            .zip(&looks)
            .take_while(|(old, look)| old.look == **look)
            .count();
        let room = self.items.len().min(looks.len()) - prefix;
        let suffix = self
            .items
            .iter()
            .rev()
            .zip(looks.iter().rev())
            .take(room)
            .take_while(|(old, look)| old.look == **look)
            .count();
        let row_start: usize = self.items[..prefix].iter().map(|i| i.rows.len()).sum();
        let old: Vec<Item> = self
            .items
            .drain(prefix..self.items.len() - suffix)
            .collect();
        let old_ids: Vec<u64> = old
            .iter()
            .flat_map(|i| i.rows.iter().map(|b| b.id))
            .collect();
        let mut reusable: HashMap<String, Item> =
            old.into_iter().map(|i| (i.key.clone(), i)).collect();

        let mut fresh = Vec::with_capacity(looks.len() - prefix - suffix);
        let end = looks.len() - suffix;
        for (at, (item, &look)) in next
            .into_iter()
            .zip(&looks)
            .enumerate()
            .take(end)
            .skip(prefix)
        {
            let caret = live == Some(at);
            let key = item.key();
            let rows = match reusable.remove(key) {
                Some(old) if old.look == look => old.rows,
                _ => self.item_rows(t, item, caret, crew),
            };
            fresh.push(Item {
                key: key.to_owned(),
                look,
                rows,
            });
        }
        // Answers no longer shown let their blocks go.
        for gone in reusable.keys() {
            if !fresh.iter().any(|i| &i.key == gone) {
                self.answers.remove(gone);
            }
        }
        let new_rows: Vec<Built> = fresh.iter().flat_map(|i| i.rows.iter().cloned()).collect();
        self.splice(row_start, &old_ids, new_rows);
        let tail = self.items.split_off(prefix);
        self.items.extend(fresh);
        self.items.extend(tail);
        if let Some(key) = was_first {
            // An item can merge across the page boundary, losing its former
            // key. Still notify the rail that its next page arrived.
            self.came_above = Some(self.rows_before(&key).unwrap_or_default());
        }
        self.mark_prompts(timeline);
    }

    /// The first item shown, when history was put above `timeline`'s rows
    /// since they were last shown: the item to find again after.
    fn first_if_grown(&mut self, timeline: &Timeline) -> Option<String> {
        let grown = self.above != timeline.above();
        self.above = timeline.above();
        self.items
            .first()
            .filter(|_| grown)
            .map(|item| item.key.clone())
    }

    /// How many rows come before the item `key`, if it's shown.
    fn rows_before(&self, key: &str) -> Option<usize> {
        let at = self.items.iter().position(|item| item.key == key)?;
        Some(self.items[..at].iter().map(|item| item.rows.len()).sum())
    }

    pub(super) fn set_reading(&mut self, enabled: bool) {
        if self.reading != enabled {
            self.reading = enabled;
            self.clear();
        }
    }

    fn clear(&mut self) {
        self.session = None;
        self.items.clear();
        self.answers.clear();
        self.model.set_vec(Vec::new());
        self.marks.set_vec(Vec::new());
    }

    /// Lists the prompts among the rows, when they differ from the list
    /// shown: a streaming answer moves no prompt, and leaves the rail alone.
    fn mark_prompts(&self, timeline: &Timeline) {
        let mut marks: Vec<_> = timeline
            .earlier_prompts
            .iter()
            .map(|prompt| PromptMark {
                key: prompt.id.as_str().into(),
                row: -1,
                text: prompt.text.as_str().into(),
            })
            .collect();
        let mut at = 0_usize;
        for item in &self.items {
            if let Some(first) = item.rows.first()
                && first.row.shape == Shape::Prompt
            {
                marks.push(PromptMark {
                    key: item.key.as_str().into(),
                    row: i32::try_from(at).unwrap_or(i32::MAX),
                    text: first_line(&first.row.label),
                });
            }
            at += item.rows.len();
        }
        super::sync(&self.marks, marks);
    }

    /// The rows of one item.
    fn item_rows(&mut self, t: &Tokens, item: Next<'_>, caret: bool, crew: &Crew) -> Vec<Built> {
        match item {
            Next::Notice(text, gap) => {
                let mut row = blank(Shape::Notice, "", gap);
                row.label = text.into();
                vec![built(row)]
            }
            Next::Shown(Shown::Work(work), gap) => {
                let highlighter = self.highlighter.get_or_insert_with(|| Highlighter::new(t));
                let mut slots = self.slots.borrow_mut();
                let rows = work::done_rows(t, &work, gap, &mut slots, highlighter);
                rows.into_iter().map(built).collect()
            }
            Next::Live(activity, work, gap) => {
                let highlighter = self.highlighter.get_or_insert_with(|| Highlighter::new(t));
                let mut slots = self.slots.borrow_mut();
                let rows =
                    work::live_rows(t, activity, work.as_ref(), gap, &mut slots, highlighter);
                rows.into_iter().map(built).collect()
            }
            Next::Shown(Shown::Made(view), gap) => {
                made_rows(&view, gap).into_iter().map(built).collect()
            }
            Next::Shown(Shown::Row(view), gap) => {
                let key = view.entry.key();
                let highlighter = self.highlighter.get_or_insert_with(|| Highlighter::new(t));
                if let Entry::Answer { text, .. } = view.entry {
                    let answer = self.answers.entry(key.to_owned()).or_default();
                    let place = Place { key, gap, caret };
                    return answer.rows(&place, text, highlighter, self.reading);
                }
                let mut slots = self.slots.borrow_mut();
                let mut rows = entry_rows(t, &view, gap, crew, &mut slots, highlighter);
                // The session's last stop offers to go on.
                if caret
                    && matches!(view.entry, Entry::Stopped { .. })
                    && let Some(row) = rows.first_mut()
                {
                    row.action = "Continue".into();
                }
                rows.into_iter().map(built).collect()
            }
        }
    }

    /// Replaces the model's rows from `at` that `old` names with `rows`,
    /// changing only those that differ.
    fn splice(&self, at: usize, old: &[u64], rows: Vec<Built>) {
        if old.is_empty() && at == 0 && self.model.row_count() == 0 {
            self.model
                .set_vec(rows.into_iter().map(|b| b.row).collect::<Vec<_>>());
            return;
        }
        let ids: Vec<u64> = rows.iter().map(|b| b.id).collect();
        let prefix = old.iter().zip(&ids).take_while(|(a, b)| a == b).count();
        let room = old.len().min(ids.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(ids.iter().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        let gone = old.len() - prefix - suffix;
        let came = ids.len() - prefix - suffix;
        let start = at + prefix;
        let mut fresh = rows.into_iter().skip(prefix).take(came).map(|b| b.row);
        // Rows in both change in place; the rest come or go.
        let both = gone.min(came);
        for row in start..start + both {
            if let Some(data) = fresh.next() {
                self.model.set_row_data(row, data);
            }
        }
        for (offset, data) in fresh.enumerate() {
            self.model.insert(start + both + offset, data);
        }
        for _ in both..gone {
            self.model.remove(start + both);
        }
    }
}

/// The first line of `text` with words on it, for a one-line label.
fn first_line(text: &str) -> SharedString {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .into()
}

/// What the timeline shows now, each item with the space above it: what was
/// said and done, then what the agent does now (which an answer being
/// written says by itself), or a note on how loading went.
fn next_items<'a>(timeline: &'a Timeline, activity: Option<&'a Activity>) -> Vec<Next<'a>> {
    let mut after_prompt = false;
    let mut next: Vec<Next<'a>> = Vec::new();
    let mut running = None;
    for item in timeline.items() {
        let item = match item {
            Shown::Work(work) if work.running => {
                running = Some(work);
                continue;
            }
            item => item,
        };
        let prompt =
            matches!(&item, Shown::Row(view) if matches!(view.entry, Entry::Prompt { .. }));
        let gap = if next.is_empty() {
            PAD
        } else if prompt || after_prompt {
            TURN_SPACING
        } else {
            SPACING
        };
        after_prompt = prompt;
        next.push(Next::Shown(item, gap));
    }
    if let Some(activity) = activity.filter(|doing| **doing != Activity::Writing) {
        let gap = if after_prompt { TURN_SPACING } else { SPACING };
        next.push(Next::Live(activity, running, gap));
    }
    match &timeline.load {
        Load::Loading if next.is_empty() => {
            next.push(Next::Notice("Loading the session…".into(), 40.0));
        }
        Load::Failed(reason) => {
            let gap = if next.is_empty() { 40.0 } else { SPACING };
            next.push(Next::Notice(
                format!("Couldn't load the session: {reason}"),
                gap,
            ));
        }
        _ => {}
    }
    next
}

/// Which item is the session's live end, if any: an answer still being
/// written, which ends with a caret, or a run that stopped or failed, which
/// offers to go on.
fn live_end(timeline: &Timeline, next: &[Next<'_>]) -> Option<usize> {
    let last = next.len().checked_sub(1)?;
    let Next::Shown(Shown::Row(view), _) = &next[last] else {
        return None;
    };
    match view.entry {
        Entry::Answer { .. } => timeline.busy(),
        Entry::Stopped { .. } => !timeline.busy(),
        _ => false,
    }
    .then_some(last)
}

fn item_look(item: &Next<'_>, caret: bool, crew: &Crew) -> u64 {
    let mut hasher = DefaultHasher::new();
    caret.hash(&mut hasher);
    match item {
        Next::Shown(Shown::Row(view), gap) => {
            0_u8.hash(&mut hasher);
            view.entry.key().hash(&mut hasher);
            look(view, *gap, crew).hash(&mut hasher);
        }
        Next::Shown(Shown::Made(view), gap) => {
            1_u8.hash(&mut hasher);
            (view.entry.key(), view.stamp, gap.to_bits()).hash(&mut hasher);
        }
        Next::Shown(Shown::Work(work), gap) => {
            3_u8.hash(&mut hasher);
            work::hash_work(work, &mut hasher);
            gap.to_bits().hash(&mut hasher);
        }
        Next::Live(activity, work, gap) => {
            4_u8.hash(&mut hasher);
            activity.hash(&mut hasher);
            if let Some(work) = work {
                work::hash_work(work, &mut hasher);
            }
            gap.to_bits().hash(&mut hasher);
        }
        Next::Notice(text, gap) => {
            2_u8.hash(&mut hasher);
            text.hash(&mut hasher);
            gap.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

impl Default for Rows {
    fn default() -> Self {
        Self::new()
    }
}

/// A row with its content ID.
fn built(row: TimelineRow) -> Built {
    let mut hasher = DefaultHasher::new();
    // What a row shows: its kind, key, words and state. Its text is covered
    // by the stamp its key's entry got, folded into `label`/`detail` or the
    // block index below.
    (row.shape as i32).hash(&mut hasher);
    row.key.as_str().hash(&mut hasher);
    row.label.as_str().hash(&mut hasher);
    row.detail.as_str().hash(&mut hasher);
    row.note.as_str().hash(&mut hasher);
    row.more.as_str().hash(&mut hasher);
    row.gap.to_bits().hash(&mut hasher);
    row.glyph.as_str().hash(&mut hasher);
    row.action.as_str().hash(&mut hasher);
    (
        row.answer,
        row.html,
        row.folds,
        row.mono,
        row.counts,
        row.open,
        row.working,
        row.undo,
        row.sending,
        row.fresh,
    )
        .hash(&mut hasher);
    (
        row.boxed,
        row.first,
        row.last,
        row.divided,
        row.under,
        row.child.as_str(),
        row.opens.as_str(),
    )
        .hash(&mut hasher);
    (
        row.steps.words.as_str(),
        row.steps.failed.as_str(),
        row.steps.open,
    )
        .hash(&mut hasher);
    (row.added, row.removed, row.file, row.level).hash(&mut hasher);
    raw(&row.text).hash(&mut hasher);
    // List and table styling can change without changing the visible words.
    if matches!(row.shape, Shape::List | Shape::Table) {
        for cell in row.reading.iter() {
            cell.text.as_str().hash(&mut hasher);
            for span in cell.spans.iter() {
                (span.start, span.end, span.face as i32).hash(&mut hasher);
            }
        }
        for item in row.items.iter() {
            item.depth.hash(&mut hasher);
        }
    }
    row.lines.row_count().hash(&mut hasher);
    for thumb in row.pictures.iter() {
        (thumb.key.as_str(), thumb.slot).hash(&mut hasher);
    }
    Built {
        id: hasher.finish(),
        row,
    }
}

/// Styled text's characters, for telling rows apart.
fn raw(text: &StyledText) -> String {
    format!("{text:?}")
}

/// What an entry's rows depend on besides the entry: its stamp, how it's
/// shown, and for a subagent how its child stands.
fn look(view: &RowView<'_>, gap: f32, crew: &Crew) -> u64 {
    let mut hasher = DefaultHasher::new();
    view.stamp.hash(&mut hasher);
    (view.whole, view.undo, view.sending, view.fresh).hash(&mut hasher);
    gap.to_bits().hash(&mut hasher);
    if let Entry::Prompt { .. } = view.entry {
        crew.asked_by.hash(&mut hasher);
    }
    if let Entry::Subagent {
        child: Some(child), ..
    } = view.entry
    {
        crew.children
            .get(child)
            .copied()
            .map(state_number)
            .hash(&mut hasher);
    }
    hasher.finish()
}

fn state_number(state: ChildState) -> u8 {
    match state {
        ChildState::Working => 0,
        ChildState::Waiting => 1,
        ChildState::Idle => 2,
    }
}

/// `pictures` as thumbnails, sent by the user or not.
fn thumbs(
    slots: &mut Slots,
    pictures: &[harlo_core::server::Picture],
    mine: bool,
) -> ModelRc<Thumb> {
    let thumbs: Vec<Thumb> = pictures
        .iter()
        .map(|p| slots.thumb(p, mine, crate::app::Preview::Timeline))
        .collect();
    ModelRc::new(VecModel::from(thumbs))
}

/// A row of `shape` for the entry `key`, with nothing else set.
fn blank(shape: Shape, key: &str, gap: f32) -> TimelineRow {
    TimelineRow {
        shape,
        key: key.into(),
        gap,
        ..TimelineRow::default()
    }
}

/// Parses Markdown the window draws, or shows it as plain text if it can't.
fn styled(markup: &str) -> StyledText {
    StyledText::from_markdown(markup).unwrap_or_else(|_| StyledText::from_plain_text(markup))
}

/// An entry's rows.
fn entry_rows(
    t: &Tokens,
    view: &RowView<'_>,
    gap: f32,
    crew: &Crew,
    slots: &mut Slots,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let key = view.entry.key();
    match view.entry {
        Entry::Prompt {
            text,
            attachments,
            pictures,
            skills,
            ..
        } => {
            let mut row = blank(Shape::Prompt, key, gap);
            let (text, from) = prompt_from(text, crew);
            if let Some(agent) = from {
                row.detail = agent.into();
            }
            row.label = text.into();
            // As typed, but for what they set in backticks, which reads as code.
            row.text = styled(&markdown::transcript(t, &markdown::escaped_with_code(text)));
            row.undo = view.undo;
            row.sending = view.sending;
            row.fresh = view.fresh;
            row.pictures = thumbs(slots, pictures, true);
            let chips = prompt_chips(t, attachments, pictures, skills);
            row.chips = ModelRc::new(VecModel::from(chips));
            vec![row]
        }
        // The caller builds answers, block by block, and gathers thoughts
        // and calls into the work, but for what the person decided.
        Entry::Answer { .. } | Entry::Thought { .. } => Vec::new(),
        Entry::Tool { .. } => in_box(decision_rows(t, view, gap, highlighter)),
        Entry::Stopped { outcome, error, .. } => stop_rows(t, view, gap, outcome, error.as_deref()),
        Entry::Note {
            text,
            warning,
            about,
            ..
        } => {
            let head = note_row(t, key, gap, text, *warning, about);
            let rows = note_rows(head, about, view.whole, highlighter);
            // (A small note, such as a skill loaded, is only said.)
            if *warning || matches!(about, About::Background { .. }) {
                in_box(rows)
            } else {
                rows
            }
        }
        Entry::Compaction { state, .. } => {
            let rows = vec![compaction_row(t, key, gap, state)];
            if matches!(state, Compaction::Failed(_)) {
                in_box(rows)
            } else {
                rows
            }
        }
        Entry::Shell { run, .. } => in_box(shell_rows(t, key, gap, run, view.whole, highlighter)),
        Entry::Subagent {
            agent,
            task,
            child,
            status,
            ..
        } => {
            let mut row = blank(Shape::Subagent, key, gap);
            row.label = crew.name(agent).into();
            row.detail = task.as_str().into();
            row.glyph_color = color(
                crew.color(agent)
                    .map_or(t.text_interactive_base, |c| t.ink(c)),
            );
            row.child = child.as_deref().unwrap_or_default().into();
            let state = child.as_ref().and_then(|id| crew.children.get(id)).copied();
            let (note, note_color, working) = standing(t, *status, state);
            row.note = note.into();
            row.note_color = color(note_color);
            row.working = working;
            vec![row]
        }
        Entry::Report { report, .. } => vec![report_row(t, key, gap, crew, report)],
        Entry::Model { model, .. } => vec![model_row(t, key, gap, &crew.model_name(model))],
    }
}

/// A prompt's chips: the files sent with it, then the skills loaded.
///
/// Pictures show as themselves, so only other files get a chip, each with
/// its type's icon.
fn prompt_chips(
    t: &Tokens,
    attachments: &[String],
    pictures: &[harlo_core::server::Picture],
    skills: &[String],
) -> Vec<Chip> {
    let flavor = Flavor::of(t);
    let files = attachments
        .iter()
        .filter(|name| !pictures.iter().any(|p| &p.name == *name))
        .map(|name| (Icon::Paperclip, name, file_icons::file(name).image(flavor)));
    let skills = skills
        .iter()
        .map(|name| (Icon::Sparkles, name, slint::Image::default()));
    files
        .chain(skills)
        .map(|(glyph_icon, name, icon)| Chip {
            glyph: glyph(glyph_icon),
            glyph_color: color(t.icon_base),
            icon,
            label: name.as_str().into(),
            ..Chip::default()
        })
        .collect()
}

/// A shell command the user ran: the command and how it ended, then
/// what it printed, its last lines unless shown whole.
fn shell_rows(
    t: &Tokens,
    key: &str,
    gap: f32,
    run: &ShellRun,
    whole: bool,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let failed = match run.status {
        ShellStatus::Running => None,
        ShellStatus::Exited => run
            .exit
            .filter(|code| *code != 0)
            .map(|_| "Failed".to_owned()),
        ShellStatus::Timeout => Some("Timed out".to_owned()),
        ShellStatus::Killed => Some("Stopped".to_owned()),
    };
    let mut head = match (run.status, &failed) {
        (ShellStatus::Running, _) => line(t, key, gap, Icon::LoaderCircle, t.text_interactive_base),
        (_, Some(_)) => line(t, key, gap, Icon::Terminal, t.icon_critical_base),
        (_, None) => line(t, key, gap, Icon::Terminal, t.icon_weak_base),
    };
    // The person's own command, not a call of the agent's.
    head.label = "You ran".into();
    head.detail = run.command.as_str().into();
    head.mono = true;
    head.working = run.status == ShellStatus::Running;
    head.note = failed.as_deref().unwrap_or_default().into();
    if failed.is_some() || run.status == ShellStatus::Running {
        head.note_color = color(if head.working {
            t.text_interactive_base
        } else {
            t.icon_critical_base
        });
    }
    let printed = plain(&run.output);
    let printed = printed.trim_end();
    if printed.is_empty() {
        return vec![head];
    }
    // The end of the output says the most: what failed, or the result.
    let lines: Vec<&str> = printed.lines().collect();
    let shown = if whole {
        lines.len()
    } else {
        lines.len().min(SCRIPT_LINES)
    };
    let hidden = lines.len() - shown;
    let mut text = lines[hidden..].join("\n");
    if run.truncated && whole {
        text.insert_str(0, "…\n");
    }
    let mut output = blank(Shape::Code, key, 2.0 * work::BOX_GAP);
    output.divided = true;
    output.text = styled(&highlighter.markup("text", &text));
    output.label = printed.into();
    output.file = -1;
    output.more = if hidden > 0 {
        format!("… {hidden} earlier lines").into()
    } else if whole && lines.len() > SCRIPT_LINES {
        "Show less".into()
    } else {
        SharedString::new()
    };
    vec![head, output]
}

/// `output` without terminal colour and cursor codes.
fn plain(output: &str) -> String {
    let mut out = String::with_capacity(output.len());
    let mut chars = output.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if c != '\r' {
                out.push(c);
            }
            continue;
        }
        // CSI: ESC [ parameters, then one final letter.
        if chars.next_if_eq(&'[').is_some() {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() || c == '~' {
                    break;
                }
            }
        }
    }
    out
}

/// The row for summarizing the conversation.
fn compaction_row(t: &Tokens, key: &str, gap: f32, state: &Compaction) -> TimelineRow {
    match state {
        Compaction::Running => {
            let mut row = line(t, key, gap, Icon::LoaderCircle, t.text_interactive_base);
            row.label = "Summarizing the conversation…".into();
            row.working = true;
            row
        }
        Compaction::Failed(error) => {
            let mut row = line(t, key, gap, Icon::CircleAlert, t.icon_warning_base);
            row.label = "Couldn't summarize the conversation".into();
            row.detail = error.as_str().into();
            row
        }
        Compaction::Done(_) => {
            let mut row = line(t, key, gap, Icon::Archive, t.icon_base);
            row.label = "Summarized the conversation to free up context".into();
            row
        }
    }
}

/// A one-line row with its marker.
fn line(t: &Tokens, key: &str, gap: f32, icon: Icon, tone: Rgba) -> TimelineRow {
    let mut row = blank(Shape::Line, key, gap);
    row.glyph = glyph(icon);
    row.glyph_color = color(tone);
    row.note_color = color(t.text_weaker);
    row
}

/// Where an answer is in the timeline.
struct Place<'a> {
    key: &'a str,
    /// The space above its first row.
    gap: f32,
    /// Whether it's being written, and takes the caret.
    caret: bool,
}

impl Answer {
    /// The answer's rows, one per block, now that it says `text`.
    ///
    /// A block that hasn't changed keeps its row, so a growing answer parses
    /// and colours only its newest blocks.
    fn rows(
        &mut self,
        place: &Place<'_>,
        text: &str,
        highlighter: &Highlighter,
        reading: bool,
    ) -> Vec<Built> {
        let (kept, fresh) = self.growing.follow(text);
        let before = self.blocks.split_off(kept);
        let last = (kept + fresh.len()).saturating_sub(1);
        let mut before = before.into_iter();
        for (index, block) in (kept..).zip(fresh) {
            // Only a paragraph being written takes the caret, after its words.
            let caret = place.caret && index == last && matches!(block, Block::Text(_));
            let same = before
                .next()
                .filter(|old| old.block == block && old.caret == caret);
            let above = self.blocks.last().map(|shown| shown.block.clone());
            self.blocks.push(same.unwrap_or_else(|| {
                let gap = block_gap(place, above.as_ref(), &block);
                let mut row = block_row(place.key, index, &block, gap, highlighter, reading);
                if caret && let Block::Text(source) = &block {
                    let t = highlighter.tokens();
                    let mark = format!(
                        "{} {}",
                        markdown::transcript(t, source),
                        markdown::colored(t, t.text_interactive_base, "|")
                    );
                    row.text = styled(&mark);
                    row.working = reading;
                }
                AnswerBlock {
                    built: Built {
                        id: block_id(place, index, &block, caret, gap),
                        row,
                    },
                    block,
                    caret,
                }
            }));
        }
        // The answer's place may have changed around blocks that didn't.
        let mut above = None;
        for (index, shown) in self.blocks.iter_mut().enumerate() {
            let gap = block_gap(place, above, &shown.block);
            above = Some(&shown.block);
            let row = &mut shown.built.row;
            if row.gap.to_bits() != gap.to_bits() {
                row.gap = gap;
                shown.built.id = block_id(place, index, &shown.block, shown.caret, gap);
            }
        }
        (self.blocks.iter())
            .map(|shown| shown.built.clone())
            .collect()
    }
}

/// The space a block keeps above and below itself inside an answer.
///
/// A heading keeps twice as much above as below, so it belongs to what
/// follows it; a larger one keeps more.
fn margins(block: &Block) -> (f32, f32) {
    match block {
        Block::Text(_) | Block::List(_) | Block::Code { .. } | Block::Quote(_) => (12.0, 12.0),
        Block::Heading { level: 1, .. } => (24.0, 12.0),
        Block::Heading { level: 2, .. } => (20.0, 10.0),
        Block::Heading { level: 3, .. } => (16.0, 8.0),
        Block::Heading { .. } => (16.0, 6.0),
        Block::Table(_) => (16.0, 16.0),
        Block::Rule => (20.0, 20.0),
    }
}

/// The space above a block of the answer at `place`: the larger of what it
/// and the block `above` it keep, or the answer's own above its first.
fn block_gap(place: &Place<'_>, above: Option<&Block>, block: &Block) -> f32 {
    above.map_or(place.gap, |above| margins(above).1.max(margins(block).0))
}

/// Changes whenever anything a block's row shows does: the row follows from
/// the block, its place, and the theme, which clears all rows.
fn block_id(place: &Place<'_>, index: usize, block: &Block, caret: bool, gap: f32) -> u64 {
    let mut hasher = DefaultHasher::new();
    (place.key, index, block, caret).hash(&mut hasher);
    gap.to_bits().hash(&mut hasher);
    hasher.finish()
}

/// The row for block `index` of an answer.
fn block_row(
    key: &str,
    index: usize,
    block: &Block,
    gap: f32,
    highlighter: &Highlighter,
    reading: bool,
) -> TimelineRow {
    let t = highlighter.tokens();
    let mut row = match block {
        Block::Text(source) => {
            let mut row = blank(Shape::Text, key, gap);
            row.text = styled(&markdown::transcript(t, source));
            row
        }
        Block::Heading { level, text } => {
            let mut row = blank(Shape::Heading, key, gap);
            row.text = styled(&markdown::transcript(
                t,
                &format!("**{}**", text.trim_matches('*')),
            ));
            row.level = i32::from(*level);
            row
        }
        Block::List(items) => {
            let mut row = blank(Shape::List, key, gap);
            let entries: Vec<ListEntry> = (items.iter())
                .map(|item| ListEntry {
                    depth: i32::from(item.depth),
                    marker: item.marker.as_str().into(),
                    text: styled(&markdown::transcript(t, &item.text)),
                })
                .collect();
            row.items = ModelRc::new(VecModel::from(entries));
            row
        }
        Block::Code { language, text } => {
            let mut row = blank(Shape::Code, key, gap);
            let markup = if reading && text.len() <= super::reading::MAX_BYTES {
                super::reading::code(&mut row, highlighter, language, text)
            } else {
                highlighter.markup(language, text)
            };
            row.text = styled(&markup);
            row.note = language_name(language).into();
            row
        }
        Block::Table(rows) => {
            let mut row = blank(Shape::Table, key, gap);
            row.table = ModelRc::new(VecModel::from(table_lines(t, rows)));
            row
        }
        Block::Quote(source) => {
            let mut row = blank(Shape::Quote, key, gap);
            row.text = styled(&markdown::transcript(t, source));
            row
        }
        Block::Rule => blank(Shape::Rule, key, gap),
    };
    // What assistive technology reads out, as the text reads on screen.
    row.label = match block {
        Block::Text(source) | Block::Quote(source) => markdown::plain(source).trim().into(),
        Block::List(items) => (items.iter())
            .map(|item| format!("{} {}", item.marker, markdown::plain(&item.text).trim()))
            .collect::<Vec<_>>()
            .join("\n")
            .into(),
        Block::Heading { text, .. } => markdown::plain_line(text).trim().into(),
        Block::Code { text, .. } => text.as_str().into(),
        Block::Table(rows) => markdown::aligned(rows).into(),
        Block::Rule => "".into(),
    };
    row.html = match block {
        Block::Text(source) | Block::Quote(source) | Block::Heading { text: source, .. } => {
            markdown::holds_html(source)
        }
        Block::List(items) => items.iter().any(|item| markdown::holds_html(&item.text)),
        Block::Table(rows) => rows.iter().flatten().any(|cell| markdown::holds_html(cell)),
        Block::Code { .. } | Block::Rule => false,
    };
    if reading && !row.html && row.label.len() <= super::reading::MAX_BYTES {
        super::reading::prepare(&mut row, block, t);
    }
    row.answer = true;
    // Blocks of one answer differ by their place.
    row.file = i32::try_from(index).unwrap_or(i32::MAX);
    row
}

/// The line that says another model, called `name`, answers from here on.
fn model_row(t: &Tokens, key: &str, gap: f32, name: &str) -> TimelineRow {
    let mut row = line(t, key, gap, Icon::Sparkles, t.icon_weak_base);
    row.label = format!("Switched to {name}").into();
    row
}

/// Adds the full command and its output only when the result is open.
fn note_rows(
    mut head: TimelineRow,
    about: &About,
    whole: bool,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let About::Background {
        command, output, ..
    } = about
    else {
        return vec![head];
    };
    head.folds = true;
    head.opens = head.key.clone();
    head.open = whole;
    if !whole {
        return vec![head];
    }
    let body = format!("$ {command}\n\n{}", plain(output));
    let mut code = blank(Shape::Code, &head.key, 2.0 * work::BOX_GAP);
    code.divided = true;
    code.text = styled(&highlighter.markup("text", body.trim_end()));
    code.label = body.trim_end().into();
    code.file = -1;
    vec![head, code]
}

/// A note's line, marked by what it's about.
fn note_row(
    t: &Tokens,
    key: &str,
    gap: f32,
    text: &str,
    warning: bool,
    about: &About,
) -> TimelineRow {
    let quiet = t.icon_weak_base;
    let mut row = match about {
        _ if warning => line(t, key, gap, Icon::CircleAlert, t.icon_warning_base),
        About::Background {
            command,
            exit,
            failed,
            ..
        } => {
            let (icon, tone) = if *failed {
                (Icon::CircleAlert, t.icon_critical_base)
            } else if *exit == Some(0) {
                (Icon::CircleCheck, t.icon_weak_base)
            } else {
                (Icon::Terminal, quiet)
            };
            let mut row = line(t, key, gap, icon, tone);
            row.detail = first_line(command);
            row.mono = true;
            // The heading and the mark already say how it ended.
            row
        }
        About::Command(command) => {
            let mut row = line(t, key, gap, Icon::Terminal, quiet);
            row.detail = command.as_str().into();
            row.mono = true;
            row
        }
        About::Undo => line(t, key, gap, Icon::Undo2, quiet),
        About::Other => line(t, key, gap, Icon::Sparkles, t.icon_base),
    };
    row.label = text.into();
    row
}

/// What the person decided about a call, or a rule of theirs did: what they
/// answered, declined or don't allow, then their own words about it.
fn decision_rows(
    t: &Tokens,
    view: &RowView<'_>,
    gap: f32,
    highlighter: &Highlighter,
) -> Vec<TimelineRow> {
    let Entry::Tool {
        key,
        label,
        detail,
        status,
        error,
        failure,
        answers,
        script,
        ..
    } = view.entry
    else {
        return Vec::new();
    };
    // A script's row says what it did, not its first line of code.
    let title = (script.as_deref()).map_or_else(
        || detail.clone(),
        |script| script.title(detail, *status == ToolStatus::Failed),
    );
    let what = || match title.as_str() {
        "" => label.clone(),
        title => format!("{label} {title}"),
    };
    let mut head;
    match failure {
        // The person's own "no" isn't an error. A script's says which of
        // its calls, and what it was given.
        Some(Failure::Declined) => {
            head = line(t, key, gap, Icon::Ban, t.icon_warning_base);
            head.label = "You declined".into();
            head.detail = (script.as_deref())
                .and_then(harlo_core::timeline::Script::declined_call)
                .unwrap_or_else(what)
                .into();
            head.mono = true;
        }
        Some(Failure::Denied) => {
            head = line(t, key, gap, Icon::ShieldX, t.icon_critical_base);
            head.label = "Not allowed".into();
            head.detail = what().into();
            head.mono = true;
        }
        // The answer first: a long question gives way to it.
        _ => {
            head = line(t, key, gap, Icon::CircleQuestionMark, t.icon_weak_base);
            head.label = "You answered".into();
            head.detail = match (answers.as_slice(), title.as_str()) {
                ([answer], asked) if !asked.is_empty() => format!("{answer} · to “{asked}”"),
                (answers, _) => answers.join(" · "),
            }
            .into();
        }
    }
    let mut rows = vec![head];
    if let Some(script) = script {
        rows[0].more = if view.whole {
            "Hide the script"
        } else {
            "Show the script"
        }
        .into();
        if view.whole {
            rows.extend(work::script_rows(t, key, script, true, highlighter));
        }
    }
    rows.extend(reason_row(key, *failure, error.as_deref(), view.whole));
    rows
}

/// What the engine puts before the words of a model's server, which the
/// row above them says already.
const SERVER_SAID: &str = "The model's server reported an error: ";

/// Lines of a failed run's reason shown before "… N more lines".
const WHY_LINES: usize = 4;

/// A run that ended early, in a box: that it did, and under it why, in
/// full. The same reason again isn't told again.
fn stop_rows(
    t: &Tokens,
    view: &RowView<'_>,
    gap: f32,
    outcome: &str,
    error: Option<&str>,
) -> Vec<TimelineRow> {
    in_box(stop_words(t, view, gap, outcome, error))
}

/// `rows` in one box.
fn in_box(mut rows: Vec<TimelineRow>) -> Vec<TimelineRow> {
    work::boxed(&mut rows);
    rows
}

/// What [`stop_rows`] puts in its box.
fn stop_words(
    t: &Tokens,
    view: &RowView<'_>,
    gap: f32,
    outcome: &str,
    error: Option<&str>,
) -> Vec<TimelineRow> {
    let key = view.entry.key();
    let stopped = outcome == "interrupted";
    let icon = if stopped {
        Icon::CircleStop
    } else {
        Icon::CircleAlert
    };
    let mut head = line(t, key, gap, icon, t.icon_warning_base);
    if stopped {
        head.label = "Stopped".into();
        head.detail = error.unwrap_or_default().into();
        return vec![head];
    }
    head.label = match (view.fails.times, view.fails.again) {
        (..=1, false) => "The run failed".into(),
        (..=1, true) => "The run failed again".into(),
        (2, false) => "The run failed twice".into(),
        (2, true) => "The run failed twice more".into(),
        (times, false) => format!("The run failed {times} times").into(),
        (times, true) => format!("The run failed {times} more times").into(),
    };
    let Some(why) = error else {
        return vec![head];
    };
    if view.fails.again {
        head.detail = "for the same reason".into();
        return vec![head];
    }
    let why = why.strip_prefix(SERVER_SAID).unwrap_or(why);
    let mut row = blank(Shape::Reason, key, 0.0);
    let lines = why.lines().count();
    row.label = if view.whole || lines <= WHY_LINES {
        why.into()
    } else {
        let start: Vec<&str> = why.lines().take(WHY_LINES).collect();
        start.join("\n").into()
    };
    if lines > WHY_LINES {
        row.more = if view.whole {
            "Show less".into()
        } else {
            format!("… {} more lines", lines - WHY_LINES).into()
        };
    }
    vec![head, row]
}

/// Why a call failed, under it: one line, and the rest on asking.
fn reason_row(
    key: &str,
    failure: Option<Failure>,
    error: Option<&str>,
    whole: bool,
) -> Option<TimelineRow> {
    let why = reason_shown(failure, error)?;
    let mut row = blank(Shape::Reason, key, 2.0);
    let (first, rest) = reason_line(&why);
    // A call that failed by itself is the agent's to sort out.
    let short = failure == Some(Failure::Tool) && !whole;
    if failure == Some(Failure::Tool) && rest > 0 {
        row.more = match (short, rest) {
            (false, _) => "Show less".into(),
            (true, 1) => "… 1 more line".into(),
            (true, rest) => format!("… {rest} more lines").into(),
        };
    }
    row.label = if short {
        first.into()
    } else {
        why.as_str().into()
    };
    Some(row)
}

/// The words under a failed call's line: the tool's own, or what the
/// person said as they declined it. The rest of a declined call's words
/// are for the model.
fn reason_shown(failure: Option<Failure>, error: Option<&str>) -> Option<String> {
    match failure {
        Some(Failure::Declined) => error.and_then(said).map(|said| format!("You said: {said}")),
        _ => error.map(str::to_owned),
    }
}

/// The line of a failure's report that says why, and how many more lines
/// that say something it has.
///
/// A command's report carries its exit code on a line of its own, before
/// or after what the command printed, and the reason is the last thing it
/// printed. Any other report opens with its reason.
fn reason_line(text: &str) -> (&str, usize) {
    let lines: Vec<&str> = (text.lines().map(str::trim))
        .filter(|line| !line.is_empty())
        .collect();
    let mut said = lines.iter().copied().filter(|line| !is_exit_code(line));
    let shown = if lines.iter().any(|line| is_exit_code(line)) {
        said.next_back()
    } else {
        said.next()
    };
    let shown = shown.or_else(|| lines.first().copied());
    (shown.unwrap_or_default(), lines.len().saturating_sub(1))
}

/// Whether `line` only gives a command's exit code, as `Exit code 1` and
/// `(exit code 3)` do.
fn is_exit_code(line: &str) -> bool {
    let line = line.trim_matches(['(', ')']).to_ascii_lowercase();
    line.strip_prefix("exit code").is_some_and(|code| {
        let code = code.trim_start_matches(':').trim();
        !code.is_empty() && code.chars().all(|c| c.is_ascii_digit() || c == '-')
    })
}

/// What plugins drew of a call's answers, such as a picture it made: a row
/// each, the first `gap` below what's above.
fn made_rows(view: &RowView<'_>, gap: f32) -> Vec<TimelineRow> {
    let Entry::Tool {
        key,
        script: Some(script),
        ..
    } = view.entry
    else {
        return Vec::new();
    };
    let mut rows: Vec<TimelineRow> = (script.calls.iter().enumerate())
        .filter_map(|(index, call)| view_row(key, index, call, 6.0))
        .collect();
    if let Some(first) = rows.first_mut() {
        first.gap = gap;
    }
    rows
}

/// The row of what a plugin drew of call `index`'s answer, `gap` below
/// what's above it; none when nothing was drawn.
fn view_row(
    key: &str,
    index: usize,
    call: &harlo_core::server::ScriptCall,
    gap: f32,
) -> Option<TimelineRow> {
    call.view.as_ref().filter(|v| !v.view.is_empty())?;
    let mut row = blank(Shape::View, key, gap);
    row.file = i32::try_from(index).unwrap_or(i32::MAX);
    row.label = call.tool.as_str().into();
    Some(row)
}

/// A code block's language as people name it, from its fence's word, such
/// as `Rust` for `rust`; empty for none.
fn language_name(fence: &str) -> String {
    let known = match fence.to_ascii_lowercase().as_str() {
        "rs" | "rust" => "Rust",
        "py" | "python" => "Python",
        "js" | "javascript" => "JavaScript",
        "ts" | "typescript" => "TypeScript",
        "tsx" => "TSX",
        "jsx" => "JSX",
        "sh" | "bash" | "shell" | "zsh" | "console" => "Shell",
        "json" => "JSON",
        "toml" => "TOML",
        "yml" | "yaml" => "YAML",
        "html" => "HTML",
        "css" => "CSS",
        "sql" => "SQL",
        "md" | "markdown" => "Markdown",
        "c" => "C",
        "cpp" | "c++" | "cc" => "C++",
        "cs" | "csharp" => "C#",
        "go" => "Go",
        "swift" => "Swift",
        "kt" | "kotlin" => "Kotlin",
        "diff" | "patch" => "Diff",
        _ => "",
    };
    if !known.is_empty() || fence.is_empty() {
        return known.to_owned();
    }
    let mut chars = fence.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Words a table's cell may hold alone to say something went well or
/// didn't, which colour it.
const GOOD: [&str; 5] = ["done", "passed", "ok", "success", "succeeded"];

/// See [`GOOD`].
const BAD: [&str; 3] = ["failed", "error", "broken"];

/// The most characters a column's longest cell has for the column to
/// keep its width: a name, a path or a count, not a sentence.
const SHORT_CELL: usize = 28;

/// The most characters the columns that keep their width have between
/// them, so they fit the narrowest reading column with room for a
/// sentence beside them.
const SHORT_CELLS: usize = 40;

/// Which of a table's columns keep their width, given each one's longest
/// cell in characters: the shortest first, while they fit together.
fn short_columns(longest: &[usize]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..longest.len()).collect();
    order.sort_by_key(|&c| longest[c]);
    let mut short = vec![false; longest.len()];
    let mut taken = 0;
    for c in order {
        if longest[c] > SHORT_CELL || taken + longest[c] > SHORT_CELLS {
            break;
        }
        taken += longest[c];
        short[c] = true;
    }
    short
}

/// A table's lines of cells, the heading first; a cell saying only that
/// something went well or didn't, such as `Done` or `3 failed`, takes the
/// success or error colour.
///
/// Each cell is the inline Markdown the answer gave it, drawn as an answer's
/// text is, so code in a cell looks like code and reads as it was written.
fn table_lines(t: &Tokens, rows: &[Vec<String>]) -> Vec<TableLine> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let texts: Vec<Vec<String>> = (rows.iter())
        .map(|row| {
            (0..columns)
                .map(|c| {
                    markdown::plain_line(row.get(c).map_or("", String::as_str))
                        .trim()
                        .to_owned()
                })
                .collect()
        })
        .collect();
    let longest: Vec<usize> = (0..columns)
        .map(|c| {
            (texts.iter())
                .map(|row| row[c].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let short = short_columns(&longest);
    (texts.iter().enumerate())
        .map(|(r, row)| {
            let cells: Vec<TableCell> = (row.iter().enumerate())
                .map(|(c, text)| {
                    let last = text.rsplit(' ').next().unwrap_or("").to_lowercase();
                    let tone = if r == 0 {
                        t.text_strong
                    } else if GOOD.contains(&last.as_str()) {
                        t.icon_success_base
                    } else if BAD.contains(&last.as_str()) {
                        t.icon_critical_base
                    } else {
                        t.text_base
                    };
                    let source = rows[r].get(c).map_or("", String::as_str);
                    TableCell {
                        text: if r == 0 && !source.is_empty() {
                            styled(&markdown::transcript(
                                t,
                                &format!("**{}**", source.trim_matches('*')),
                            ))
                        } else {
                            styled(&markdown::transcript(t, source))
                        },
                        tone: color(tone),
                        short: short[c],
                    }
                })
                .collect();
            TableLine {
                cells: ModelRc::new(VecModel::from(cells)),
            }
        })
        .collect()
}

/// What the person said as they declined a call, from the sentence the
/// server tells the model ("The person declined this call and said: …").
fn said(error: &str) -> Option<&str> {
    error
        .split_once(" said: ")
        .map(|(_, said)| said.trim())
        .filter(|said| !said.is_empty())
}

/// Whether `name` is a tool that asks the person: Harlo's, or Claude
/// Code's own.
fn is_question(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "question" | "askuserquestion"
    )
}

/// The digits of the largest number in `lines`, which a diff's number
/// column fits; at least 1.
pub(super) fn digits(lines: &[diff::Line]) -> i32 {
    let largest = lines
        .iter()
        .filter_map(|line| line.number)
        .max()
        .unwrap_or(0);
    i32::try_from(largest.to_string().len()).unwrap_or(1)
}

/// A diff line for the UI, in a diff whose numbers have `digits` digits.
pub(super) fn diff_line(line: &diff::Line, digits: i32) -> DiffLine {
    let (mark, kind) = match line.kind {
        LineKind::Added => ("+", 1),
        LineKind::Removed => ("−", 2),
        LineKind::Context => ("", 0),
        LineKind::Gap => ("", 3),
    };
    DiffLine {
        number: line
            .number
            .map(|n| n.to_string())
            .unwrap_or_default()
            .into(),
        mark: mark.into(),
        text: line.text().replace('\t', "    ").into(),
        kind,
        digits,
    }
}

/// A count as the UI's `int`.
fn count(n: u64) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// What a subagent's card says about where it is, its colour, and whether
/// it breathes.
fn standing(
    t: &Tokens,
    status: ToolStatus,
    state: Option<ChildState>,
) -> (&'static str, Rgba, bool) {
    match (status, state) {
        (ToolStatus::Failed, _) => ("Couldn't start", t.icon_critical_base, false),
        (ToolStatus::Streaming | ToolStatus::Running, _) => {
            ("Starting…", t.text_interactive_base, true)
        }
        (ToolStatus::Completed, Some(ChildState::Working)) => {
            ("Working", t.text_interactive_base, true)
        }
        (ToolStatus::Completed, Some(ChildState::Waiting)) => {
            ("Needs you", t.icon_warning_base, false)
        }
        (ToolStatus::Completed, Some(ChildState::Idle)) => ("Done", t.text_weak, false),
        (ToolStatus::Completed, None) => ("", t.text_weak, false),
    }
}

/// The line the server puts before the work it hands a subagent.
const SUBAGENT_PREAMBLE: &str = "You are a subagent spawned by another session.";

/// A prompt's words and who it's from when that isn't the user: the work a
/// parent's agent handed a subagent, without the line the server puts before
/// it.
fn prompt_from<'a>(text: &'a str, crew: &'a Crew) -> (&'a str, Option<&'a str>) {
    match text
        .strip_prefix(SUBAGENT_PREAMBLE)
        .zip(crew.asked_by.as_deref())
    {
        Some((task, agent)) => (task.trim_start(), Some(agent)),
        None => (text, None),
    }
}

/// The row for a subagent's report, with its first lines below.
fn report_row(t: &Tokens, key: &str, gap: f32, crew: &Crew, report: &Report) -> TimelineRow {
    let agent = crew.name(&report.agent);
    let mut row = blank(Shape::Report, key, gap);
    if report.state == "completed" {
        row.glyph = glyph(Icon::CornerDownLeft);
        row.glyph_color = color(t.icon_base);
        row.label = format!("{agent} reported back").into();
    } else {
        row.glyph = glyph(Icon::CircleAlert);
        row.glyph_color = color(t.icon_warning_base);
        row.label = format!("{agent} stopped: {}", report.state).into();
    }
    row.detail = report.task.as_str().into();
    row.child = report.child.as_str().into();
    // The words of its first lines, without Markdown's marks.
    let words: Vec<String> = report
        .text
        .lines()
        .filter(|line| !is_table_rule(line))
        .map(|line| table_cells(markdown::plain(line).trim()))
        .collect();
    let gist = gist(&words.join("\n"));
    if !gist.is_empty() {
        row.text = styled(&markdown::escaped(&gist));
        row.note = gist.into();
    }
    row
}

/// Whether `line` is the rule under a Markdown table's heading, such as
/// `|---|:--|`: marks alone.
fn is_table_rule(line: &str) -> bool {
    let line = line.trim();
    line.starts_with('|')
        && line.contains('-')
        && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// A Markdown table row's cells in a line, with dots between them; any
/// other line as it is.
fn table_cells(line: &str) -> String {
    let Some(row) = line.strip_prefix('|') else {
        return line.to_owned();
    };
    row.trim_end_matches('|')
        .split('|')
        .map(str::trim)
        .filter(|cell| !cell.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_of(rows: &Rows) -> Vec<TimelineRow> {
        (0..rows.model.row_count())
            .filter_map(|i| rows.model.row_data(i))
            .collect()
    }

    fn row(label: &str) -> Built {
        let mut row = blank(Shape::Line, label, 0.0);
        row.label = label.into();
        built(row)
    }

    #[test]
    fn an_open_scripts_views_hang_under_the_calls_that_drew_them() {
        use harlo_core::server::{CallView, ScriptCall, View, ViewPart};
        let t = harlo_core::theme::harlo(harlo_core::theme::Mode::Dark).tokens();
        let highlighter = Highlighter::new(&t);
        let call = |tool: &str, drawn: bool| ScriptCall {
            tool: tool.into(),
            status: ToolStatus::Completed,
            input: serde_json::Value::Null,
            progress: None,
            view: drawn.then(|| CallView {
                plugin: "comfyui".into(),
                view: View {
                    parts: vec![ViewPart::Badge {
                        text: "Downloading".into(),
                        tone: harlo_core::server::Tone::Accent,
                    }],
                },
            }),
        };
        let script = harlo_core::timeline::Script {
            code: "return 1".into(),
            calls: vec![
                call("a.first", true),
                call("a.second", false),
                call("a.third", true),
            ],
        };
        let shown = |drawn| -> Vec<(Shape, i32)> {
            work::script_rows(&t, "k", &script, drawn, &highlighter)
                .iter()
                .map(|r| (r.shape, r.file))
                .collect()
        };
        assert_eq!(
            shown(true),
            [
                (Shape::Code, -1),
                (Shape::Step, -2),
                (Shape::View, 0),
                (Shape::Step, -3),
                (Shape::Step, -4),
                (Shape::View, 2),
            ]
        );
        // What shows in the chat already isn't drawn again.
        assert!(shown(false).iter().all(|(shape, _)| *shape != Shape::View));
    }

    #[test]
    fn short_columns_keep_their_width_and_sentences_wrap() {
        // A file name beside a sentence: the name's column stays.
        assert_eq!(short_columns(&[22, 140]), [true, false]);
        // All short: the table is as wide as it needs.
        assert_eq!(short_columns(&[5, 8, 4]), [true, true, true]);
        // Several middling columns: the shortest stay while they fit.
        assert_eq!(short_columns(&[26, 12, 20]), [false, true, true]);
        assert_eq!(short_columns(&[]), [] as [bool; 0]);
    }

    #[test]
    fn a_failures_gist_is_the_line_that_says_why() {
        assert_eq!(reason_line("\n  boom  \n\n at a\n at b\n"), ("boom", 2));
        assert_eq!(reason_line("one line"), ("one line", 0));
        assert_eq!(reason_line(""), ("", 0));
        // A command's reason is the last thing it printed, whichever side
        // its exit code is on.
        assert_eq!(
            reason_line("Exit code 1\nTraceback\n  File a\nValueError: no rows\n"),
            ("ValueError: no rows", 3)
        );
        assert_eq!(
            reason_line("F..\nFAILED (failures=1)\n(exit code 1)"),
            ("FAILED (failures=1)", 2)
        );
        assert_eq!(
            reason_line("error: no such file\n\nExit code: 2"),
            ("error: no such file", 1)
        );
        // With nothing printed, the exit code is all there is to say.
        assert_eq!(reason_line("Exit code 137"), ("Exit code 137", 0));
        assert!(!is_exit_code("Exit code was odd"));
    }

    #[test]
    fn a_subagents_task_is_from_the_agent_that_asked_without_the_servers_line() {
        let crew = Crew {
            asked_by: Some("Build".to_owned()),
            ..Crew::default()
        };
        let task = format!("{SUBAGENT_PREAMBLE}\nFind the tests.");
        assert_eq!(
            prompt_from(&task, &crew),
            ("Find the tests.", Some("Build"))
        );
        assert_eq!(
            prompt_from("Find the tests.", &crew),
            ("Find the tests.", None),
            "what the user types stays theirs"
        );
        assert_eq!(
            prompt_from(&task, &Crew::default()).1,
            None,
            "outside a subagent's session"
        );
    }

    #[test]
    fn a_reports_preview_shows_a_tables_words_without_its_marks() {
        let report = Report {
            child: "ses_child".into(),
            agent: "explore".into(),
            task: "Map the tests".into(),
            state: "completed".into(),
            text: "Three of four are tested.\n| Function | What the tests verify |\n|---|---|\n| `next` | the next tide |".into(),
        };
        let t = harlo_core::theme::harlo(harlo_core::theme::Mode::Dark).tokens();
        let row = report_row(&t, "msg_r", 0.0, &Crew::default(), &report);
        assert_eq!(
            row.note.as_str(),
            "Three of four are tested.\nFunction · What the tests verify\nnext · the next tide"
        );
    }

    #[test]
    fn a_declined_calls_reason_is_what_the_person_said() {
        assert_eq!(
            said("The person declined this call and said: not on this branch"),
            Some("not on this branch")
        );
        assert_eq!(said("The person declined this call."), None);
    }

    #[test]
    fn a_reports_preview_drops_markdowns_marks() {
        let t = harlo_core::theme::harlo(harlo_core::theme::Mode::Dark).tokens();
        let report = Report {
            child: "child".to_owned(),
            agent: "explore".to_owned(),
            task: "Find the tests".to_owned(),
            state: "completed".to_owned(),
            text: "## Found\n**a.txt** is covered, `b.txt` too.\n- nothing else".to_owned(),
        };
        let row = report_row(&t, "k", 0.0, &Crew::default(), &report);
        assert_eq!(
            row.note.as_str(),
            "Found\na.txt is covered, b.txt too.\nnothing else"
        );
    }

    #[test]
    fn splice_changes_only_the_stretch_that_differs() {
        let rows = Rows::new();
        let ids = |list: &[Built]| list.iter().map(|b| b.id).collect::<Vec<_>>();
        let first = ["a", "b", "c", "d"].map(row).to_vec();
        rows.splice(0, &[], first.clone());
        let second = ["a", "x", "y", "c", "d"].map(row).to_vec();
        rows.splice(0, &ids(&first), second.clone());
        let labels: Vec<String> = rows_of(&rows).iter().map(|r| r.label.to_string()).collect();
        assert_eq!(labels, ["a", "x", "y", "c", "d"]);
        // A stretch inside: rows 1.. are replaced, row 0 stays.
        let third = ["d"].map(row).to_vec();
        rows.splice(1, &ids(&second[1..]), third.clone());
        let labels: Vec<String> = rows_of(&rows).iter().map(|r| r.label.to_string()).collect();
        assert_eq!(labels, ["a", "d"]);
        rows.splice(1, &ids(&third), ["d", "e"].map(row).to_vec());
        let labels: Vec<String> = rows_of(&rows).iter().map(|r| r.label.to_string()).collect();
        assert_eq!(labels, ["a", "d", "e"]);
    }
}
