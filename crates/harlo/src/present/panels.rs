//! The tool panels' bodies: Context (how full the context window is, what
//! the session used and cost, its instruction files) and Todos (the agent's
//! list as its last todo call wrote it), Subagents and Side questions.
//!
//! Each is filled only while it's on screen.

// Rust guideline compliant 2026-10-09

use std::path::Path;
use std::rc::Rc;

use harlo_core::instructions::{self, Scope};
use harlo_core::server::Tokens;
use harlo_core::timeline::{Todo, TodoStatus, todo_counts, todo_progress};
use slint::{SharedString, VecModel};

use harlo_core::sessions::{SessionSummary, compact_age};

use super::{offset, sync};
use crate::app::{Answer, App, ContextFacts, Panel, capitalized};
use crate::markdown;
use crate::model::{TODO_SETTING, compact, dollars};
use crate::theme::color;
use crate::ui::{
    AsideRow, ContextCard, ContextStat, ContextStrip, Fact, InstructionFile, State, SubagentRow,
    TodoRow, TodosCard,
};

/// How full the window gets before its bar warns, from 0 to 1.
///
/// At 80% a long answer or a few file reads can fill the rest, so it's time
/// to think about compacting.
const WARN_AT: f32 = 0.8;

/// The lists the panels show, kept for the window's lifetime.
pub struct Lists {
    facts: Rc<VecModel<Fact>>,
    files: Rc<VecModel<InstructionFile>>,
    todos: Rc<VecModel<TodoRow>>,
    subagents: Rc<VecModel<SubagentRow>>,
    asides: Rc<VecModel<AsideRow>>,
    stats: Rc<VecModel<ContextStat>>,
}

impl std::fmt::Debug for Lists {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lists").finish_non_exhaustive()
    }
}

impl Lists {
    /// Gives the window the panels' lists.
    pub fn new(state: &State<'_>) -> Self {
        let lists = Self {
            facts: Rc::new(VecModel::default()),
            files: Rc::new(VecModel::default()),
            todos: Rc::new(VecModel::default()),
            subagents: Rc::new(VecModel::default()),
            asides: Rc::new(VecModel::default()),
            stats: Rc::new(VecModel::default()),
        };
        state.set_context_stats(Rc::clone(&lists.stats).into());
        state.set_aside_rows(Rc::clone(&lists.asides).into());
        state.set_subagent_rows(Rc::clone(&lists.subagents).into());
        state.set_context_facts(Rc::clone(&lists.facts).into());
        state.set_context_files(Rc::clone(&lists.files).into());
        state.set_todo_rows(Rc::clone(&lists.todos).into());
        lists
    }

    /// Fills the panel on screen.
    pub fn show(&self, app: &App, state: &State<'_>) {
        // Beside the context bar, whichever panel is open.
        sync(&self.stats, context_stats(app));
        if app.panel_shown(Panel::Context) {
            self.context(app, state);
        }
        if app.panel_shown(Panel::Todos) {
            self.todos(app, state);
        }
        self.subagents(app, state);
        if app.panel_shown(Panel::Asides) {
            self.asides(app, state);
        }
    }

    /// The Side questions panel: the open session's, oldest first.
    fn asides(&self, app: &App, state: &State<'_>) {
        let asides = app.active.as_deref().map(|id| app.asides(id));
        let note = match asides {
            None => "No session selected.",
            Some([]) => {
                "No side questions yet. Type /btw and a question to ask about this session \
                 without adding to it."
            }
            Some(_) => "",
        };
        state.set_asides_note(note.into());
        sync(
            &self.asides,
            asides
                .unwrap_or_default()
                .iter()
                .map(|aside| aside_row(&app.tokens, &aside.question, &aside.answer))
                .collect(),
        );
    }

    /// Count visible work even with the panel closed. Only running work pulses.
    fn subagents(&self, app: &App, state: &State<'_>) {
        let shown = app.panel_shown(Panel::Subagents);
        let mut rows = Vec::new();
        let mut count = 0;
        let mut working = 0;
        let mut running = false;
        for child in app.panel_subagents() {
            count += 1;
            if child.busy || child.waiting {
                working += 1;
            }
            running |= child.busy && !child.waiting;
            if shown {
                rows.push(subagent_row(app, child));
            }
        }
        state.set_subagents_count(offset(count));
        state.set_subagents_working(offset(working));
        state.set_subagents_running(running);
        if shown {
            let note = if app.active.is_none() {
                "No session selected."
            } else if rows.is_empty()
                && app
                    .subagent_parent()
                    .is_some_and(|p| !p.children.is_empty())
            {
                "Finished subagents cleared. You can still open them from the conversation."
            } else if rows.is_empty() {
                "No subagents in this session. An agent starts one to work on part of a task apart."
            } else {
                ""
            };
            state.set_subagents_note(note.into());
            sync(&self.subagents, rows);
        }
    }

    /// The Context panel.
    fn context(&self, app: &App, state: &State<'_>) {
        let Some(facts) = app.context_facts() else {
            state.set_context_card(ContextCard {
                note: "No session selected.".into(),
                ..ContextCard::default()
            });
            sync(&self.facts, Vec::new());
            sync(&self.files, Vec::new());
            return;
        };
        let mut card = window(&facts);
        sync(&self.facts, usage(&facts));
        let (files, note) = instruction_files(&facts);
        card.files_note = note.into();
        sync(&self.files, files);
        state.set_context_card(card);
    }

    /// The Todos panel.
    fn todos(&self, app: &App, state: &State<'_>) {
        let note = |words: &str| TodosCard {
            note: words.into(),
            ..TodosCard::default()
        };
        let todos = app.active.as_deref().and_then(|id| app.todos(id));
        let card = match todos {
            _ if app.active.is_none() => note("No session selected."),
            Some([]) => note("The agent cleared its list."),
            Some(todos) => {
                let (done, total) = todo_counts(todos);
                TodosCard {
                    progress: todo_progress(todos).into(),
                    done: count(done),
                    total: count(total),
                    ..TodosCard::default()
                }
            }
            None if app.todo_tool() => {
                note("No list yet. The agent writes one when a task has several steps.")
            }
            None => TodosCard {
                off: true,
                setting: TODO_SETTING.into(),
                ..note("Agents here don't keep a todo list.")
            },
        };
        state.set_todos_card(card);
        sync(
            &self.todos,
            todos.unwrap_or_default().iter().map(todo).collect(),
        );
    }
}

/// A subagent's row: its agent, in the agent's colour, what it works on,
/// and how it stands.
fn subagent_row(app: &App, child: &SessionSummary) -> SubagentRow {
    let t = &app.tokens;
    let agent = child.agent.as_deref().and_then(|id| app.agent(id));
    let name = agent.as_ref().map_or_else(
        || {
            child
                .agent
                .as_deref()
                .map_or_else(|| "Subagent".to_owned(), capitalized)
        },
        |a| a.name.clone(),
    );
    SubagentRow {
        id: child.id.as_str().into(),
        agent: name.into(),
        title: if child.title.is_empty() {
            "Starting…".into()
        } else {
            child.title.as_str().into()
        },
        tone: color(
            agent
                .and_then(|a| a.color)
                .map_or(t.icon_weak_base, |c| t.ink(c)),
        ),
        selected: app.active.as_deref() == Some(child.id.as_str()),
        busy: child.busy,
        waiting: child.waiting,
        asking: child.asking,
        detail: compact_age(child.age).into(),
    }
}

/// The context bar over the composer, for the open session: how full its
/// context is, and where the model's sessions are summarized when a
/// window was chosen for it.
pub(super) fn context_strip(app: &App) -> ContextStrip {
    let Some(facts) = app.context_facts() else {
        return ContextStrip::default();
    };
    if app.current_model_choice().is_none() {
        return ContextStrip::default();
    }
    let used = facts
        .context
        .and_then(|c| c.last_step)
        .map_or(0, Tokens::total);
    // Measured against the model the next prompt uses: its window is the
    // one the menu sets, and where the session is summarized next.
    let limit = app.next_model_context().or(facts.limit).filter(|&l| l > 0);
    let window = app.next_window();
    #[expect(
        clippy::cast_precision_loss,
        reason = "a share of the window needs no more than f32's precision"
    )]
    let share = |n: u64, of: u64| (n as f32 / of as f32).min(1.0);
    let mut strip = ContextStrip {
        shown: true,
        text: compact(used).into(),
        brief: compact(used).into(),
        ..ContextStrip::default()
    };
    let mut label = format!("Context: {}", compact(used));
    if let Some(limit) = limit {
        let percent = used.saturating_mul(100) / limit;
        let brief = format!("{}%", tenths(per_mille(used, limit)));
        strip.fill = share(used, limit);
        strip.text = format!("{brief} of {}", compact(limit)).into();
        strip.brief = brief.into();
        label = format!("{label} of {} ({percent}%)", compact(limit));
    }
    // How near it is to being summarized: to the window chosen, or to the
    // end of the model's own.
    let until = match (window, limit) {
        (Some(w), Some(l)) if w < l => {
            strip.mark = share(w, l);
            Some(w)
        }
        (Some(w), None) => Some(w),
        (_, limit) => limit,
    };
    if let Some(w) = window {
        label = format!("{label}. Summarized at {}", compact(w));
    }
    let way = until.map_or(0.0, |u| share(used, u));
    strip.tone = if way > 0.85 { 2 } else { i32::from(way > 0.6) };
    strip.label = format!("{label}. Choose when it's summarized").into();
    strip
}

/// A count of tenths as a number with one decimal, which whole numbers go
/// without: `25` is "2.5", `150` is "15".
fn tenths(n: u64) -> String {
    if n.is_multiple_of(10) {
        (n / 10).to_string()
    } else {
        format!("{}.{}", n / 10, n % 10)
    }
}

/// Returns `n` as thousandths of `of`, rounded to the nearest.
fn per_mille(n: u64, of: u64) -> u64 {
    (n.saturating_mul(1_000) + of / 2) / of
}

/// The open session's totals beside the context bar: tokens read and
/// written, what came from the provider's cache, and how fast the model
/// wrote. Those a provider doesn't count, or that aren't known yet, are
/// left out.
fn context_stats(app: &App) -> Vec<ContextStat> {
    let Some(facts) = app.context_facts() else {
        return Vec::new();
    };
    if app.current_model_choice().is_none() {
        return Vec::new();
    }
    let stat = |kind: i32, value: String, word: &str, label: String| ContextStat {
        kind,
        value: value.into(),
        word: word.into(),
        label: label.into(),
    };
    let Tokens {
        input,
        output,
        cache_read,
        cache_write,
        ..
    } = facts.tokens;
    let mut stats = vec![
        stat(
            0,
            compact(input),
            "in",
            format!(
                "Tokens in: {} read fresh by the model in this session",
                compact(input)
            ),
        ),
        stat(
            1,
            compact(output),
            "out",
            format!(
                "Tokens out: {} written by the model in this session",
                compact(output)
            ),
        ),
    ];
    if cache_read > 0 {
        stats.push(stat(
            2,
            compact(cache_read),
            "cached",
            format!(
                "Cached: {} read from the provider's cache instead of fresh",
                compact(cache_read)
            ),
        ));
        let read = input + cache_read + cache_write;
        let hit = tenths(per_mille(cache_read, read));
        stats.push(stat(
            3,
            format!("{hit}%"),
            "cache hit",
            format!("Cache hit rate: {hit}% of what the model read came from the provider's cache"),
        ));
    }
    if let Some(speed) = facts
        .context
        .and_then(harlo_core::server::SessionContext::speed)
    {
        let speed = if speed >= 100.0 {
            format!("{speed:.0}")
        } else {
            format!("{speed:.1}")
        };
        stats.push(stat(
            4,
            speed.clone(),
            "tok/s",
            format!("Speed: {speed} tokens a second, across the replies since the last summary"),
        ));
    }
    stats
}

/// How full the context window is, when it's known.
fn window(facts: &ContextFacts<'_>) -> ContextCard {
    if let Some(error) = facts.error {
        return ContextCard {
            error: error.into(),
            ..ContextCard::default()
        };
    }
    if facts.loading {
        return ContextCard {
            window_note: "Reading what the model sees…".into(),
            ..ContextCard::default()
        };
    }
    let Some(step) = facts.context.and_then(|c| c.last_step) else {
        return ContextCard {
            window_note: "Nothing in it until the model answers.".into(),
            ..ContextCard::default()
        };
    };
    let used = step.total();
    let mut card = ContextCard {
        used: compact(used).into(),
        of: facts
            .limit
            .map_or_else(
                || "tokens".to_owned(),
                |l| format!("of {} tokens", compact(l)),
            )
            .into(),
        ..ContextCard::default()
    };
    if let Some(limit) = facts.limit.filter(|&l| l > 0) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a share of the window needs no more than f32's precision"
        )]
        let fill = (used as f32 / limit as f32).min(1.0);
        let percent = used.saturating_mul(100) / limit;
        card.bar = true;
        card.fill = fill;
        card.warn = fill >= WARN_AT;
        card.percent = if percent == 0 && used > 0 {
            "Under 1% of what the model can hold".to_owned()
        } else {
            format!("{percent}% of what the model can hold")
        }
        .into();
    }
    if let Some(context) = facts.context {
        let messages = if context.messages == 1 {
            "1 message".to_owned()
        } else {
            format!("{} messages", context.messages)
        };
        card.messages = format!("{messages} since it was last summarized").into();
    }
    card
}

/// The model, agent, and what the session used and cost.
fn usage(facts: &ContextFacts<'_>) -> Vec<Fact> {
    let fact = |label: &str, value: String| Fact {
        label: label.into(),
        value: value.into(),
        kind: 1,
        full: SharedString::new(),
    };
    let mut rows = Vec::new();
    if let Some(model) = &facts.model {
        // With another model picked since, both say which they are.
        let label = if facts.next_model.is_some() {
            "Last reply by"
        } else {
            "Model"
        };
        rows.push(Fact {
            kind: 0,
            ..fact(label, model.clone())
        });
    }
    if let Some(next) = &facts.next_model {
        rows.push(Fact {
            kind: 0,
            ..fact("Next prompt goes to", next.clone())
        });
    }
    if let Some(agent) = &facts.agent {
        rows.push(Fact {
            kind: 2,
            ..fact("Agent", agent.clone())
        });
    }
    let Tokens {
        input,
        output,
        reasoning,
        cache_read,
        cache_write,
    } = facts.tokens;
    rows.push(fact("Input", compact(input)));
    rows.push(fact("Output", compact(output)));
    // Only some providers count these; nothing to say where they don't.
    for (label, n) in [
        ("Reasoning", reasoning),
        ("Cache read", cache_read),
        ("Cache write", cache_write),
    ] {
        if n > 0 {
            rows.push(fact(label, compact(n)));
        }
    }
    rows.push(fact("Cost", dollars(facts.cost)));
    rows
}

/// The instruction files given from the start, then those picked up on the
/// way, and what the section says besides.
fn instruction_files(facts: &ContextFacts<'_>) -> (Vec<InstructionFile>, &'static str) {
    let row = |path: &Path, aside: &str| InstructionFile {
        path: instructions::display_in(path, facts.root, facts.home).into(),
        aside: aside.into(),
    };
    let loaded = facts
        .context
        .map(|c| c.loaded.as_slice())
        .unwrap_or_default();
    let mut rows = Vec::new();
    let note = match facts.files {
        Some([]) if loaded.is_empty() => "No AGENTS.md or CLAUDE.md applies to this session.",
        Some(files) => {
            for file in files {
                let scope = match file.scope {
                    Scope::Global => "everywhere",
                    Scope::Project => "project",
                };
                rows.push(row(&file.path, scope));
            }
            ""
        }
        None if facts.loading => "",
        None => "The files given from the start can only be listed for folders on this computer.",
    };
    for path in loaded {
        rows.push(row(Path::new(path), "picked up"));
    }
    (rows, note)
}

/// A todo's row.
fn todo(todo: &Todo) -> TodoRow {
    TodoRow {
        text: todo.content.as_str().into(),
        status: match todo.status {
            TodoStatus::Pending => 0,
            TodoStatus::InProgress => 1,
            TodoStatus::Completed => 2,
            TodoStatus::Cancelled => 3,
        },
    }
}

/// A count as the UI's `int`.
fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// A side question's row: the question, then its answer or where that stands.
fn aside_row(t: &harlo_core::theme::Tokens, question: &str, answer: &Answer) -> AsideRow {
    let mut row = AsideRow {
        question: question.into(),
        ..AsideRow::default()
    };
    match answer {
        Answer::Waiting => row.waiting = true,
        Answer::Given(text) => {
            // Markup the window can't draw reads as its plain words.
            row.answer = slint::StyledText::from_markdown(&markdown::painted(t, text))
                .unwrap_or_else(|_| slint::StyledText::from_plain_text(&markdown::plain(text)));
        }
        Answer::Failed(why) => row.failed = why.as_str().into(),
    }
    row
}
