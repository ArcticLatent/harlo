//! The Context and Todos panels: how full the context window is, the
//! session's usage, cost and instruction files, and the agent's todo list.
//!
//! Loads are fed in as their results; the endpoints are tested in
//! `harlo-client` and the instruction rule in `harlo-core`.

// Rust guideline compliant 2026-10-09

mod support;

use std::path::PathBuf;
use std::time::Duration;

use harlo::app::{CompactionEvent, ContextEvent, ContextLoaded, Message};
use harlo::model::Picker;
use harlo::model::TODO_SETTING;
use harlo_core::instructions::{File, Scope};
use harlo_core::server::{Catalog, CompactionWindow, Model, SessionContext, Tokens, Update};
use harlo_core::timeline::{Entry, Todo, TodoStatus};
use harlo_core::workspace::{Event, EventKind, ModelRef, ToolStatus};
use i_slint_backend_testing::AccessibleRole;
use serde_json::json;
use support::{Ui, demo, ui};

/// "pi update" in the demo data.
const PI_UPDATE: &str = "ses_demo_03";

fn folder() -> String {
    demo::snapshot()
        .sessions
        .into_iter()
        .find(|s| s.id == PI_UPDATE)
        .map(|s| s.directory)
        .expect("a demo session")
}

fn event(kind: EventKind) -> Message {
    Message::Server(Update::Event(Event {
        id: "evt".into(),
        seq: None,
        time: 1.0,
        kind,
    }))
}

fn tokens(input: u64, output: u64) -> Tokens {
    Tokens {
        input,
        output,
        ..Tokens::default()
    }
}

/// The window with "pi update" open, its history `rows`, and the folder's
/// catalog.
fn open(rows: Vec<Entry>, catalog: Catalog) -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(rows)));
    let _ = app.update(Message::Catalog(folder(), Ok(Box::new(catalog))));
    ui(app)
}

// The Context panel.

/// A model with a 200k window.
fn deep() -> Catalog {
    Catalog {
        models: vec![Model {
            provider_id: "fake".into(),
            id: "deep".into(),
            name: "Deep Model".into(),
            variants: Vec::new(),
            images: false,
            context: Some(200_000),
            family: None,
            released: None,
            free: false,
            retired: false,
        }],
        ..Catalog::default()
    }
}

/// The latest step filled 30k tokens, on the catalog's model.
fn seen() -> SessionContext {
    SessionContext {
        messages: 12,
        last_step: Some(tokens(29_000, 1_000)),
        model: Some(ModelRef {
            provider_id: "fake".into(),
            id: "deep".into(),
            variant: None,
        }),
        agent: Some("plan".into()),
        loaded: vec![format!("{}/sub/AGENTS.md", folder())],
        memory: None,
        written: 0,
        writing: std::time::Duration::ZERO,
    }
}

fn loaded(context: SessionContext, files: Option<Vec<File>>) -> ContextLoaded {
    ContextLoaded {
        context: Ok(context),
        files,
        home: Some(PathBuf::from("/home/demo")),
        root: Some(PathBuf::from(folder())),
    }
}

/// The Context panel from the rail, showing what its first load `found`.
fn context(found: ContextLoaded) -> Ui {
    let ui = open(Vec::new(), deep());
    ui.open("Context");
    ui.send(Message::Context(ContextEvent::Loaded(1, Box::new(found))));
    ui
}

/// The context bar over the composer, with the session's context loaded
/// as `found` and the server keeping `kept` windows.
fn bar(found: SessionContext, kept: Vec<CompactionWindow>) -> Ui {
    let ui = open(Vec::new(), deep());
    // The next prompt goes to the model the step ran on.
    ui.send(event(EventKind::ModelSelected {
        session_id: PI_UPDATE.into(),
        model: ModelRef {
            provider_id: "fake".into(),
            id: "deep".into(),
            variant: None,
        },
    }));
    ui.send(Message::Context(ContextEvent::Loaded(
        1,
        Box::new(loaded(found, Some(Vec::new()))),
    )));
    ui.send(Message::Compaction(CompactionEvent::Loaded(Ok(kept))));
    ui
}

fn strip(ui: &Ui) -> harlo::ui::ContextStrip {
    use slint::ComponentHandle as _;
    ui.window.global::<harlo::ui::State>().get_context_strip()
}

#[test]
fn the_context_bar_shows_how_full_the_session_is_with_the_panel_closed() {
    let ui = bar(seen(), Vec::new());
    assert!(!ui.app().panel_shown(harlo::app::Panel::Context));
    let shown = strip(&ui);
    assert!(shown.shown);
    assert_eq!(
        shown.text, "15% of 200k",
        "the latest step, of the model's 200k"
    );
    assert_eq!(shown.brief, "15%", "for a narrow composer");
    assert!((shown.fill - 0.15).abs() < 0.001);
    assert!(shown.mark.abs() < f32::EPSILON, "no window chosen: no mark");
    assert_eq!(shown.tone, 0);
    ui.button("Context: 30k of 200k (15%). Choose when it's summarized");
}

#[test]
fn the_context_row_shows_the_sessions_totals_beside_the_bar() {
    use slint::ComponentHandle as _;
    use slint::Model as _;
    let mut found = seen();
    found.written = 1_542;
    found.writing = std::time::Duration::from_secs(20);
    let ui = bar(found, Vec::new());
    let stats = |ui: &Ui| -> Vec<(i32, String)> {
        ui.window
            .global::<harlo::ui::State>()
            .get_context_stats()
            .iter()
            .map(|s| (s.kind, s.value.to_string()))
            .collect()
    };
    assert_eq!(
        stats(&ui),
        [
            (0, "0".to_owned()),
            (1, "0".to_owned()),
            (4, "77.1".to_owned())
        ],
        "nothing from the cache yet, so neither cache number"
    );
    ui.send(event(EventKind::UsageUpdated {
        session_id: PI_UPDATE.into(),
        cost: 0.0,
        tokens: Tokens {
            input: 10_000,
            output: 5_400,
            reasoning: 0,
            cache_read: 650_000,
            cache_write: 0,
        },
    }));
    assert_eq!(
        stats(&ui),
        [
            (0, "10k".to_owned()),
            (1, "5.4k".to_owned()),
            (2, "650k".to_owned()),
            (3, "98.5%".to_owned()),
            (4, "77.1".to_owned()),
        ]
    );
    assert!(
        ui.shows("Cache hit rate: 98.5% of what the model read came from the provider's cache")
    );
    assert!(ui.shows("Speed: 77.1 tokens a second, across the replies since the last summary"));
}

#[test]
fn the_context_bar_offers_the_models_windows_and_keeps_the_one_chosen() {
    let ui = bar(seen(), Vec::new());
    ui.press("Context: 30k of 200k (15%). Choose when it's summarized");
    assert_eq!(ui.app().picker, Some(Picker::Context));
    assert!(ui.shows("Auto"));
    assert!(ui.shows("200k"), "up to the model's own window");
    assert!(!ui.shows("300k"));
    assert!(ui.shows(
        "Summarize Deep Model's sessions as their context nears this size. \
         Kept on the server, for every session and app on it."
    ));

    drop(ui.driver.take_tasks());
    ui.press("100k");
    assert_eq!(ui.app().picker, None, "the menu closes");
    assert_eq!(ui.app().next_window(), Some(100_000), "shown at once");
    assert_eq!(ui.driver.take_tasks().len(), 1, "and sent to the server");
    let marked = strip(&ui);
    assert!((marked.mark - 0.5).abs() < 0.001, "marked at 100k of 200k");
    assert!(
        marked.label.contains("Summarized at 100k"),
        "{}",
        marked.label
    );
}

#[test]
fn the_context_bar_turns_amber_then_red_as_it_nears_the_window() {
    let tone = |used: u64, kept: Vec<CompactionWindow>| {
        let mut found = seen();
        found.last_step = Some(tokens(used, 0));
        strip(&bar(found, kept)).tone
    };
    let at = |window: u64| {
        vec![CompactionWindow {
            provider_id: "fake".into(),
            model_id: "deep".into(),
            window,
        }]
    };
    assert_eq!(tone(100_000, Vec::new()), 0, "half the model's window");
    assert_eq!(tone(140_000, Vec::new()), 1);
    assert_eq!(tone(180_000, Vec::new()), 2);
    assert_eq!(tone(90_000, at(100_000)), 2, "nearly at the window chosen");
}

#[test]
fn a_server_that_cant_keep_windows_says_so_in_the_bars_menu() {
    let ui = open(Vec::new(), deep());
    ui.send(Message::Compaction(CompactionEvent::Loaded(Err(
        "404".into()
    ))));
    ui.send(Message::TogglePicker(Picker::Context));
    assert!(ui.shows("This server can't keep windows. Update it to choose one."));
    assert!(!ui.shows("100k"));
}

#[test]
fn the_window_shows_how_full_it_is_against_the_models_size() {
    let ui = context(loaded(seen(), Some(Vec::new())));
    assert!(ui.shows("Context window"));
    assert!(
        ui.shows("15% of what the model can hold"),
        "in words, as its headline"
    );
    assert!(ui.shows("30k of 200k tokens"), "the latest step's tokens");
    assert!(ui.shows("12 messages since it was last summarized"));
    assert!(ui.shows("Deep Model"), "the step's model, by name");
    assert!(ui.shows("plan"), "and its agent");
}

#[test]
fn context_leaves_notes_to_the_memory_panel() {
    let mut found = seen();
    let notes = "- [not_1] (project note) Use whole cents.";
    found.memory = Some(notes.into());
    let ui = context(loaded(found, None));
    assert!(ui.shows("Deep Model"));
    assert!(!ui.shows(notes));
}

#[test]
fn usage_follows_the_sessions_events() {
    let ui = context(loaded(seen(), Some(Vec::new())));
    assert!(ui.shows("$0.00"));
    ui.send(event(EventKind::UsageUpdated {
        session_id: PI_UPDATE.into(),
        cost: 0.4213,
        tokens: Tokens {
            input: 12_340,
            output: 950,
            reasoning: 0,
            cache_read: 1_500_000,
            cache_write: 0,
        },
    }));
    assert!(ui.shows("$0.42"));
    assert!(ui.shows("12.3k"));
    assert!(ui.shows("950"));
    assert!(ui.shows("Cache read"), "counted, so shown");
    assert!(ui.shows("1.5M"));
    assert!(!ui.shows("Reasoning"), "not counted, so left out");
    assert!(!ui.shows("Cache write"));
}

#[test]
fn instruction_files_show_where_they_apply() {
    let files = vec![
        File {
            path: "/home/demo/.config/harlo/AGENTS.md".into(),
            scope: Scope::Global,
        },
        File {
            path: format!("{}/AGENTS.md", folder()).into(),
            scope: Scope::Project,
        },
    ];
    let ui = context(loaded(seen(), Some(files)));
    assert!(ui.shows("~/.config/harlo/AGENTS.md"));
    assert!(ui.shows("everywhere"));
    assert!(ui.shows("AGENTS.md"), "from the project's root");
    assert!(ui.shows("project"));
    assert!(ui.shows("sub/AGENTS.md"));
    assert!(ui.shows("picked up"));
}

#[test]
fn elsewhere_only_files_picked_up_are_known() {
    let ui = context(loaded(seen(), None));
    assert!(
        ui.shows("The files given from the start can only be listed for folders on this computer.")
    );
    assert!(ui.shows("sub/AGENTS.md"));

    let ui = context(loaded(SessionContext::default(), Some(Vec::new())));
    assert!(ui.shows("No AGENTS.md or CLAUDE.md applies to this session."));
    assert!(ui.shows("Nothing in it until the model answers."));
}

#[test]
fn a_step_reloads_it_and_a_late_answer_is_ignored() {
    let ui = context(loaded(SessionContext::default(), Some(Vec::new())));
    ui.send(event(EventKind::StepEnded {
        session_id: PI_UPDATE.into(),
        message_id: "msg_a".into(),
        tokens: tokens(29_000, 1_000),
    }));
    // The first load's answer, arriving again late, changes nothing.
    ui.send(Message::Context(ContextEvent::Loaded(
        1,
        Box::new(loaded(seen(), Some(Vec::new()))),
    )));
    assert!(ui.shows("Nothing in it until the model answers."));
    ui.send(Message::Context(ContextEvent::Loaded(
        2,
        Box::new(loaded(seen(), Some(Vec::new()))),
    )));
    assert!(ui.shows("30k of 200k tokens"));
}

#[test]
fn a_failed_load_says_why() {
    let ui = context(ContextLoaded {
        context: Err("server went away".into()),
        files: None,
        home: None,
        root: None,
    });
    assert!(ui.shows("Couldn't load it: server went away"));
}

#[test]
fn counts_near_a_million_round_to_millions() {
    let ui = context(loaded(seen(), Some(Vec::new())));
    ui.send(event(EventKind::UsageUpdated {
        session_id: PI_UPDATE.into(),
        cost: 0.004,
        tokens: tokens(999_600, 999_400),
    }));
    assert!(ui.shows("1M"), "not 1000k");
    assert!(ui.shows("999k"), "no decimal from 100k up");
    assert!(ui.shows("<$0.01"), "a little, not nothing");
}

#[test]
fn without_a_session_it_says_so() {
    let ui = ui(demo::app());
    ui.open("Context");
    assert!(ui.shows("No session selected."));
    ui.open("Todos");
    assert!(ui.shows("No session selected."));
}

// The Todos panel.

fn todo(content: &str, status: TodoStatus) -> Todo {
    Todo {
        content: content.into(),
        status,
    }
}

/// A finished todo call that wrote `todos`.
fn written(key: &str, todos: Vec<Todo>) -> Entry {
    Entry::Tool {
        key: key.into(),
        name: "todowrite".into(),
        label: "Todo".into(),
        detail: String::new(),
        status: ToolStatus::Completed,
        took: Some(Duration::from_millis(9)),
        files: Vec::new(),
        todos: Some(todos),
        pictures: Vec::new(),
        error: None,
        command: None,
        script: None,
        answers: Vec::new(),
        failure: None,
    }
}

/// The folder's catalog, with the todo tool on or off.
fn todo_tool(on: bool) -> Catalog {
    Catalog {
        todo_tool: on,
        ..Catalog::default()
    }
}

fn halfway() -> Vec<Todo> {
    vec![
        todo("Read the spec", TodoStatus::Completed),
        todo("Write the parser", TodoStatus::InProgress),
        todo("Add tests", TodoStatus::Pending),
        todo("Try the old flag", TodoStatus::Cancelled),
    ]
}

#[test]
fn the_panel_lists_the_last_list_written() {
    let first = vec![todo("Read the spec", TodoStatus::InProgress)];
    let ui = open(
        vec![written("a", first), written("b", halfway())],
        todo_tool(true),
    );
    ui.open("Todos");
    assert!(ui.shows("1 of 3 done"), "dropped items don't count");
    for item in ["Read the spec", "Write the parser", "Add tests"] {
        assert!(ui.shows(item), "{item}");
    }
    assert!(ui.shows("Dropped"));
}

#[test]
fn the_open_panel_follows_the_next_list() {
    let ui = open(vec![written("a", halfway())], todo_tool(true));
    ui.open("Todos");
    ui.send(event(EventKind::ToolStarted {
        session_id: PI_UPDATE.into(),
        message_id: "msg_b".into(),
        call_id: "call_t".into(),
        name: "todowrite".into(),
    }));
    ui.send(event(EventKind::ToolCalled {
        session_id: PI_UPDATE.into(),
        message_id: "msg_b".into(),
        call_id: "call_t".into(),
        input: json!({ "todos": [
            { "content": "Read the spec", "status": "completed" },
            { "content": "Write the parser", "status": "completed" },
        ] }),
    }));
    assert!(ui.shows("2 of 2 done"));
    assert!(!ui.shows("Add tests"), "the old list's items went");
}

#[test]
fn the_strip_leads_to_the_list_only_while_it_is_closed() {
    let buttons = |ui: &Ui| {
        ui.find("Todos")
            .iter()
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .count()
    };
    let ui = open(
        vec![written(
            "a",
            vec![
                todo("Read the spec", TodoStatus::Completed),
                todo("Write the parser", TodoStatus::Pending),
            ],
        )],
        todo_tool(true),
    );
    // The rail's button and the strip's link.
    assert_eq!(buttons(&ui), 2);
    ui.open("Todos");
    assert!(ui.shows("1 of 2 done"));
    assert_eq!(buttons(&ui), 1, "the list is already beside the strip");
}

#[test]
fn the_strip_goes_once_the_run_was_stopped() {
    let ui = open(
        vec![
            written("a", halfway()),
            Entry::Stopped {
                key: "msg_s".into(),
                outcome: "interrupted".into(),
                error: None,
            },
            // A later turn that leaves the list alone doesn't bring it back.
            Entry::Answer {
                key: "msg_later/text/0".into(),
                text: "Stopped and ready.".into(),
            },
        ],
        todo_tool(true),
    );
    // Only the rail's button: the list is where the agent left off, not
    // what it's doing.
    let buttons = ui
        .find("Todos")
        .iter()
        .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .count();
    assert_eq!(buttons, 1);
    assert!(!ui.shows("Write the parser"));
    // The panel keeps it.
    ui.open("Todos");
    assert!(ui.shows("1 of 3 done"));
    assert!(ui.shows("Write the parser"));
}

#[test]
fn without_a_list_the_panel_says_why() {
    let ui = open(Vec::new(), todo_tool(true));
    ui.open("Todos");
    assert!(
        ui.shows("No list yet. The agent writes one when a task has several steps."),
        "the tool is on"
    );

    let ui = open(Vec::new(), todo_tool(false));
    ui.open("Todos");
    assert!(ui.shows("Agents here don't keep a todo list."));
    assert!(ui.shows(TODO_SETTING), "how to turn it on");

    let ui = open(vec![written("a", Vec::new())], todo_tool(true));
    ui.open("Todos");
    assert!(ui.shows("The agent cleared its list."));
}
