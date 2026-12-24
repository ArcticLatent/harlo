//! An open session in the window: a run streaming in, the queue, and the
//! cards asking for approvals, answers and undo.
//!
//! Each test opens the real window headless; server events go through
//! `App::update`, and presses in the window send their messages there too.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::{Message, Panel, Sheet, SheetEvent};
use harlo::timeline::{Event as TimelineEvent, Stretch};
use harlo::ui::{Shape, State, TimelineRow};
use harlo_core::approvals::Shield;
use harlo_core::server::{
    Answer, CallFact, Choice, Delivery, Field, FieldKind, FileDiff, Job, JobKind, JobStatus,
    PermissionReply, Update,
};
use harlo_core::timeline::Entry;
use harlo_core::workspace::ToolStatus;
use harlo_core::workspace::{Event, EventKind, Fetched, Form, InboxItem, Permission, Revert};
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use serde_json::json;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model as _};
use support::{Ui, demo, ui, ui_at};

/// "pi update" in the demo data.
const PI_UPDATE: &str = "ses_demo_03";

fn event(kind: EventKind, time: f64) -> Message {
    Message::Server(Update::Event(Event {
        id: "evt".into(),
        seq: None,
        time,
        kind,
    }))
}

/// The window with "pi update" open and its history empty.
fn chatting() -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    let _ = ui.messages();
    ui
}

fn busy(ui: &Ui) {
    ui.send(event(
        EventKind::Busy {
            session_id: PI_UPDATE.into(),
        },
        0.0,
    ));
}

fn tool_events(ui: &Ui, call: &str, name: &str, input: serde_json::Value, at: f64) {
    for (kind, time) in [
        (
            EventKind::ToolStarted {
                session_id: PI_UPDATE.into(),
                message_id: "msg_a".into(),
                call_id: call.into(),
                name: name.into(),
            },
            at,
        ),
        (
            EventKind::ToolCalled {
                session_id: PI_UPDATE.into(),
                message_id: "msg_a".into(),
                call_id: call.into(),
                input,
            },
            at + 10.0,
        ),
    ] {
        ui.send(event(kind, time));
    }
}

fn tool_ended(ui: &Ui, message: &str, call: &str, files: Vec<FileDiff>, time: f64) {
    ui.send(event(
        EventKind::ToolEnded {
            session_id: PI_UPDATE.into(),
            message_id: message.into(),
            call_id: call.into(),
            failed: false,
            error: None,
            files,
            child: None,
            pictures: Vec::new(),
            answers: Vec::new(),
            failure: None,
        },
        time,
    ));
}

/// The timeline's rows as the window lists them.
fn timeline_rows(ui: &Ui) -> Vec<TimelineRow> {
    ui.window.global::<State>().get_timeline().iter().collect()
}

/// The steps shown, each its verb and what it acted on.
fn step_rows(ui: &Ui) -> Vec<(String, String)> {
    (timeline_rows(ui).iter())
        .filter(|row| row.shape == Shape::Step)
        .map(|row| (row.label.to_string(), row.detail.to_string()))
        .collect()
}

/// `steps` as [`step_rows`] gives them.
fn said(steps: &[(&str, &str)]) -> Vec<(String, String)> {
    (steps.iter())
        .map(|&(verb, object)| (verb.to_owned(), object.to_owned()))
        .collect()
}

/// The line saying what the agent does now: its words, and whether it turns.
fn live_row(ui: &Ui) -> Option<(String, String, bool)> {
    (timeline_rows(ui).iter())
        .find(|row| row.shape == Shape::Live)
        .map(|row| (row.label.to_string(), row.detail.to_string(), row.working))
}

fn done(ui: &Ui, time: f64) {
    ui.send(event(
        EventKind::Done {
            session_id: PI_UPDATE.into(),
            outcome: "succeeded".into(),
        },
        time,
    ));
}

#[test]
fn a_run_under_way_is_one_line_that_opens_to_its_steps() {
    let ui = chatting();
    busy(&ui);
    let line = |verb: &str, object: &str| Some((verb.to_owned(), object.to_owned(), true));
    assert_eq!(live_row(&ui), line("Thinking", ""));
    for i in 1..=4 {
        let call = format!("call{i}");
        let at = f64::from(i) * 100.0;
        let file = format!("docs/doc{i}.md");
        tool_events(&ui, &call, "read", json!({ "path": file }), at);
        assert_eq!(live_row(&ui), line("Reading", &format!("doc{i}.md")));
        if i < 4 {
            tool_ended(&ui, "msg_a", &call, Vec::new(), at + 50.0);
        }
    }
    assert_eq!(step_rows(&ui), []);
    ui.press("Reading doc4.md");
    let steps = [
        ("Read", "doc1.md, doc2.md and doc3.md"),
        ("Reading", "doc4.md"),
    ];
    assert_eq!(step_rows(&ui), said(&steps));
    // Once it's done there is one small line, closed again.
    tool_ended(&ui, "msg_a", "call4", Vec::new(), 450.0);
    done(&ui, 500.0);
    assert_eq!(live_row(&ui), None);
    assert_eq!(step_rows(&ui), []);
    ui.press("1 step");
    assert_eq!(
        step_rows(&ui),
        said(&[("Read", "doc1.md, doc2.md, doc3.md and doc4.md")])
    );
}

#[test]
fn a_background_result_is_not_a_prompt_and_its_output_opens_on_request() {
    let ui = chatting();
    let entry = Entry::Note {
        key: "job_result".into(),
        text: "Background command failed".into(),
        warning: false,
        about: harlo_core::workspace::About::Background {
            command: "check > log".into(),
            output: "line one\nline two".into(),
            exit: Some(7),
            failed: true,
        },
    };
    ui.send(Message::History(PI_UPDATE.into(), Ok(vec![entry])));
    let output = "$ check > log\n\nline one\nline two";
    assert!(!ui.shows("You") && !ui.shows(output));
    assert!(ui.shows("Background command failed") && !ui.shows("Exit 7"));
    ui.press("Background command failed");
    assert!(ui.shows(output));
    ui.press("Background command failed");
    assert!(!ui.shows(output));
}

#[test]
fn a_multiline_background_command_has_a_single_line_preview() {
    let ui = chatting();
    let job = Job {
        id: "job1".into(),
        session_id: PI_UPDATE.into(),
        kind: JobKind::Shell {
            command: "python - <<'PY'\nprint(1)\nPY".into(),
        },
        status: JobStatus::Running,
        title: None,
        started: 1.0,
        completed: None,
    };
    ui.send(event(EventKind::JobUpdated(job.clone()), 1.0));
    assert!(ui.shows("python - <<'PY' …"));
    assert!(ui.shows("In the background"));
    assert_eq!(ui.app().jobs(PI_UPDATE).next(), Some(&job));
}

#[test]
fn the_composer_grows_above_its_controls_and_shrinks_when_cleared() {
    let ui = chatting();
    let label = "Send a message to continue this session…";
    let field = ui
        .find(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the composer");
    let top = field.absolute_position().y;
    let controls = ui.button("Send").absolute_position().y;
    ui.fill(label, "one\ntwo\nthree\nfour\nfive");
    ui.turn();
    assert!(field.absolute_position().y < top);
    assert!(field.absolute_position().y + field.size().height <= controls);
    ui.fill(label, "");
    ui.turn();
    assert!((field.absolute_position().y - top).abs() < 1.0);
}

#[test]
fn a_run_streams_in_and_its_tools_fold_up_when_done() {
    let ui = chatting();
    busy(&ui);
    ui.send(event(
        EventKind::InboxAdded {
            session_id: PI_UPDATE.into(),
            item: InboxItem {
                id: "msg_u".into(),
                kind: "user".into(),
                text: Some("Look around the docs".into()),
                attachments: Vec::new(),
                pictures: Vec::new(),
                skills: Vec::new(),
                delivery: Delivery::Queue,
            },
        },
        1.0,
    ));
    ui.send(event(
        EventKind::InboxRemoved {
            session_id: PI_UPDATE.into(),
            item_id: "msg_u".into(),
            delivered: true,
            message_id: None,
        },
        2.0,
    ));
    tool_events(&ui, "c1", "glob", json!({ "pattern": "docs/*.md" }), 100.0);
    tool_events(&ui, "c2", "read", json!({ "filePath": "docs/a.md" }), 200.0);
    for text in ["Searching for", "docs/*.md", "Stop", "Working"] {
        // (The newest call is the one said.)
        let newest = matches!(text, "Stop" | "Working");
        assert_eq!(ui.shows(text), newest, "{text:?} while running");
    }
    assert!(ui.shows("Reading a.md"));

    for delta in ["Found ", "**two** files."] {
        ui.send(event(
            EventKind::TextDelta {
                session_id: PI_UPDATE.into(),
                message_id: "msg_b".into(),
                ordinal: 0,
                delta: delta.into(),
            },
            300.0,
        ));
    }
    let answer = ui
        .app()
        .timeline_entries(PI_UPDATE)
        .unwrap_or_default()
        .into_iter()
        .find_map(|entry| match entry {
            Entry::Answer { key, text, .. } if key == "msg_b/text/0" => Some(text),
            _ => None,
        });
    assert_eq!(answer.as_deref(), Some("Found **two** files."));

    tool_ended(&ui, "msg_a", "c1", Vec::new(), 1_600.0);
    tool_ended(&ui, "msg_a", "c2", Vec::new(), 2_400.0);
    ui.send(event(
        EventKind::Done {
            session_id: PI_UPDATE.into(),
            outcome: "succeeded".into(),
        },
        2_500.0,
    ));
    assert!(!ui.shows("Searched"), "the steps are folded");
    assert!(!ui.shows("Stop"));

    ui.press("2 steps");
    let steps = [("Searched", "docs/*.md"), ("Read", "a.md")];
    assert_eq!(step_rows(&ui), said(&steps));
    // They stand under the answer.
    let shapes: Vec<_> = timeline_rows(&ui).iter().map(|row| row.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::Prompt,
            Shape::Text,
            Shape::Work,
            Shape::Step,
            Shape::Step
        ]
    );
}

#[test]
fn a_busy_session_queues_steers_and_stops() {
    let ui = chatting();
    busy(&ui);
    ui.send(Message::Fetched(Ok(Fetched::Inbox(
        PI_UPDATE.into(),
        vec![InboxItem {
            id: "msg_q".into(),
            kind: "user".into(),
            text: Some("Then update the changelog".into()),
            attachments: Vec::new(),
            pictures: Vec::new(),
            skills: Vec::new(),
            delivery: Delivery::Queue,
        }],
    ))));
    assert!(ui.shows("Then update the changelog"));

    ui.press("Steer now");
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::SteerQueued(id) if id == "msg_q"))
    );
    ui.press("Cancel");
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::CancelQueued(id) if id == "msg_q"))
    );
    ui.press("Stop");
    assert!(ui.messages().iter().any(|m| matches!(m, Message::Stop)));

    // Stopped, the server holds what's waiting until the next prompt.
    ui.send(event(
        EventKind::Done {
            session_id: PI_UPDATE.into(),
            outcome: "interrupted".into(),
        },
        1.0,
    ));
    assert!(ui.shows("Then update the changelog"));
    assert!(ui.shows("Sends before your next message"));
    assert!(!ui.shows("Steer now"), "steering needs a running session");
}

#[test]
fn a_stopped_run_offers_to_continue_and_keeps_the_draft() {
    let ui = chatting();
    busy(&ui);
    ui.send(event(
        EventKind::Done {
            session_id: PI_UPDATE.into(),
            outcome: "interrupted".into(),
        },
        1.0,
    ));
    // The finished run reloads, and the server's history ends at the stop.
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![
            Entry::Prompt {
                key: "msg_p".into(),
                text: "Write a long answer".into(),
                attachments: Vec::new(),
                pictures: Vec::new(),
                skills: Vec::new(),
                agent: None,
                model: None,
            },
            Entry::Stopped {
                key: "msg_s".into(),
                outcome: "interrupted".into(),
                error: None,
            },
        ]),
    ));
    // The stop is the session's last word, so it offers a way on.
    assert!(ui.shows("Stopped"));
    ui.send(Message::Compose(harlo::text::Edit::at(
        "half a thought",
        14,
    )));
    ui.press("Continue");
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::ContinueRun))
    );
    // What was being written stays in the composer.
    assert_eq!(ui.app().composer.text(), "half a thought");

    // The prompt went out as "Continue".
    assert!(ui.shows("Continue"));
    // Once the session works again, the stop is history and offers nothing.
    busy(&ui);
    assert!(
        !ui.find("Continue")
            .iter()
            .any(|e| e.accessible_role() == Some(AccessibleRole::Button)),
        "no Continue button while the session works"
    );
}

#[test]
fn a_failed_run_says_why_beside_continue() {
    let ui = chatting();
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![
            Entry::Prompt {
                key: "msg_p".into(),
                text: "Create the lexer".into(),
                attachments: Vec::new(),
                pictures: Vec::new(),
                skills: Vec::new(),
                agent: None,
                model: None,
            },
            Entry::Stopped {
                key: "msg_f".into(),
                outcome: "failed".into(),
                error: Some("The context is too long.".into()),
            },
        ]),
    ));
    // The provider's reason sits under it, with the way on beside it.
    assert!(ui.shows("The run failed"));
    assert!(ui.shows("The context is too long."));
    assert!(
        ui.find("Continue")
            .iter()
            .any(|e| e.accessible_role() == Some(AccessibleRole::Button))
    );
}

/// A `bash` call's row in "pi update", as `status`, with `error` when it failed.
fn bash_call(call: &str, status: ToolStatus, error: Option<&str>) -> Entry {
    Entry::Tool {
        key: harlo_core::timeline::tool_key("msg_a", call),
        name: "bash".into(),
        label: "Bash".into(),
        detail: "cargo test".into(),
        status,
        took: None,
        files: Vec::new(),
        todos: None,
        pictures: Vec::new(),
        error: error.map(str::to_owned),
        command: None,
        script: None,
        answers: Vec::new(),
        failure: None,
    }
}

/// The timeline's one-line rows, each with whether its marker turns.
fn line_rows(ui: &Ui) -> Vec<(String, bool)> {
    let rows = ui.window.global::<State>().get_timeline();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .filter(|row| row.shape == Shape::Line)
        .map(|row| (row.label.to_string(), row.working))
        .collect()
}

#[test]
fn a_failed_call_says_why_under_it() {
    let ui = chatting();
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![bash_call(
            "call_1",
            ToolStatus::Failed,
            Some("cargo: command not found"),
        )]),
    ));
    assert!(ui.shows("1 failed"), "said without opening anything");
    assert!(!ui.shows("cargo: command not found"));
    ui.press("1 step");
    assert_eq!(step_rows(&ui), said(&[("Failed", "cargo test")]));
    assert!(ui.shows("cargo: command not found"));
}

#[test]
fn a_failure_says_why_in_full_and_only_once_while_it_repeats() {
    let ui = chatting();
    let failed = |key: &str, why: &str| Entry::Stopped {
        key: key.into(),
        outcome: "failed".into(),
        error: Some(format!("The model's server reported an error: {why}")),
    };
    let mut history = long_history(2);
    history.truncate(3);
    let second = history.split_off(2);
    let limit = "The plan's limit is reached.";
    history.extend([failed("f1", limit), failed("f2", limit)]);
    history.extend(second);
    history.extend([failed("f3", limit), failed("f4", "It broke.")]);
    ui.send(Message::History(PI_UPDATE.into(), Ok(history)));
    let labels: Vec<_> = line_rows(&ui).into_iter().map(|(label, _)| label).collect();
    assert_eq!(
        labels,
        [
            "The run failed twice",
            "The run failed again",
            "The run failed"
        ]
    );
    let reasons: Vec<_> = (timeline_rows(&ui).iter())
        .filter(|row| row.shape == Shape::Reason)
        .map(|row| row.label.to_string())
        .collect();
    assert_eq!(reasons, [limit, "It broke."]);
    assert_eq!(ui.find("Continue").len(), 1, "only the last one goes on");
}

#[test]
fn a_command_a_row_cant_hold_opens_to_the_whole_of_it() {
    let ui = chatting();
    let whole = "python3 - <<'PY'\nprint(1)\nPY";
    let mut entry = bash_call("c1", ToolStatus::Completed, None);
    if let Entry::Tool {
        detail, command, ..
    } = &mut entry
    {
        *detail = "a Python script".into();
        *command = Some(whole.into());
    }
    ui.send(Message::History(PI_UPDATE.into(), Ok(vec![entry])));
    ui.press("1 step");
    assert!(!ui.shows(whole));
    ui.press("Ran a Python script");
    assert!(ui.shows(whole));
}

#[test]
fn a_call_waiting_for_approval_holds_still() {
    let ui = chatting();
    busy(&ui);
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![bash_call("call_1", ToolStatus::Running, None)]),
    ));
    assert_eq!(
        live_row(&ui),
        Some(("Running".into(), "cargo test".into(), true))
    );
    // The server asks on the call's behalf: it hasn't started, so it doesn't turn.
    ui.send(event(
        EventKind::PermissionAsked(Box::new(Permission {
            call: Some(("msg_a".into(), "call_1".into())),
            ..approval("per_1", "shell", &["cargo test"])
        })),
        1.0,
    ));
    let waits = "Waiting for your approval to run a command";
    assert_eq!(live_row(&ui), Some((waits.into(), String::new(), false)));
    assert!(ui.shows("cargo test"), "on the card that asks");
}

#[test]
fn what_the_person_decided_stays_and_the_steps_say_what_went_wrong() {
    use harlo_core::workspace::Failure;
    let ui = chatting();
    let with = |call: &str, change: &dyn Fn(&mut Entry)| {
        let mut entry = bash_call(call, ToolStatus::Completed, None);
        change(&mut entry);
        entry
    };
    let failed = |how: Failure, why: &str| {
        let why = why.to_owned();
        move |entry: &mut Entry| {
            if let Entry::Tool {
                status,
                failure,
                error,
                ..
            } = entry
            {
                *status = ToolStatus::Failed;
                *failure = Some(how);
                *error = Some(why.clone());
            }
        }
    };
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![
            with("call_1", &|_| {}),
            with(
                "call_2",
                &failed(
                    Failure::Declined,
                    "The person declined this call and said: not on this branch",
                ),
            ),
            with("call_3", &|entry| {
                if let Entry::Tool {
                    name,
                    label,
                    detail,
                    answers,
                    ..
                } = entry
                {
                    *name = "question".into();
                    *label = "Question".into();
                    *detail = "Which unit?".into();
                    *answers = vec!["Feet".into()];
                }
            }),
            with(
                "call_4",
                &failed(
                    Failure::Tool,
                    "cargo: command not found\n    at step 2\n\n    at step 3",
                ),
            ),
            // A call that never ran because of the one declined says nothing.
            with(
                "call_5",
                &failed(Failure::Skipped, "Not run: an earlier call was refused."),
            ),
            with("call_6", &|_| {}),
        ]),
    ));
    // What they decided shows where it happened.
    let lines: Vec<String> = line_rows(&ui).into_iter().map(|(label, _)| label).collect();
    assert_eq!(lines, ["You declined", "You answered"]);
    assert!(ui.shows("Bash cargo test"), "what was declined");
    assert!(ui.shows("You said: not on this branch"));
    assert!(
        !ui.shows("The person declined this call"),
        "the model's words"
    );
    assert!(
        ui.shows("Feet · to “Which unit?”"),
        "the answer, then what was asked"
    );
    assert!(ui.shows("1 failed") && !ui.shows("cargo: command not found"));
    ui.press("4 steps");
    let steps = [
        ("Ran", "cargo test"),
        ("Failed", "cargo test"),
        ("Skipped", "Bash cargo test"),
        ("Ran", "cargo test"),
    ];
    assert_eq!(step_rows(&ui), said(&steps));
    // A failure the agent got past is one line; the rest shows on asking.
    let whole = "cargo: command not found\n    at step 2\n\n    at step 3";
    assert!(ui.shows("cargo: command not found"));
    assert!(!ui.shows(whole), "only the first line");
    ui.press("… 2 more lines");
    assert!(ui.shows(whole), "the whole of it once opened");
    ui.press("Show less");
    assert!(ui.shows("cargo: command not found") && !ui.shows(whole));
    assert!(!ui.shows("Not run: an earlier call was refused."));
}

#[test]
fn a_prompt_stands_at_the_right_and_a_replys_blocks_share_a_column() {
    let ui = chatting();
    let mut history = long_history(1);
    let Entry::Prompt { agent, .. } = &mut history[0] else {
        unreachable!()
    };
    *agent = Some("build".into());
    let Entry::Answer { text, .. } = &mut history[1] else {
        unreachable!()
    };
    *text = "First line.\n\n## Example\n\n```py\npass\n```\n\n1. One\n2. Two\n\nLast line.".into();
    ui.send(Message::History(PI_UPDATE.into(), Ok(history)));
    let rows = ui.window.global::<State>().get_timeline();
    assert_eq!(
        rows.row_count(),
        6,
        "prompt and five blocks, no speaker row"
    );
    assert!(rows.iter().skip(1).all(|row| row.answer));
    for width in [1370.0, 832.0] {
        ui.resize(width);
        ui.turn();
        let prompt = ui.find("Question number 0").remove(0);
        let first = ui.find("First line.").remove(0);
        let last = ui.find("Last line.").remove(0);
        assert_eq!(first.absolute_position().x, last.absolute_position().x);
        let (left, right) = (
            prompt.absolute_position().x,
            prompt.absolute_position().x + prompt.size().width,
        );
        assert!(prompt.size().width < 250.0, "as wide as its words");
        assert!((right - first.absolute_position().x - first.size().width).abs() < 1.0);
        assert!(first.absolute_position().y - prompt.absolute_position().y < 75.0);
        let undo = ui.button("Undo");
        assert!(undo.absolute_position().x + undo.size().width <= left);
    }
}

#[test]
fn reply_prose_wraps_by_letter_width_but_code_wraps_by_column() {
    let ui = chatting();
    // At the normal reading width, only the wide letters wrap in prose.
    let narrow = ["iiiiiiii"; 9].join(" ");
    let wide = ["WWWWWWWW"; 9].join(" ");
    let text = format!(
        "{narrow}\n\n{wide}\n\nInline `{narrow}`\n\nInline `{wide}`\n\n\
         ```text\nCode {narrow}\n```\n\n```text\nCode {wide}\n```"
    );
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![Entry::Answer {
            key: "msg_a/text/0".into(),
            text,
        }]),
    ));
    ui.turn();
    let height = |label: &str| ui.find(label)[0].size().height;
    assert!(height(&wide) > height(&narrow));
    for prefix in ["Inline", "Code"] {
        assert_eq!(
            height(&format!("{prefix} {wide}")),
            height(&format!("{prefix} {narrow}")),
            "{prefix} should be monospaced"
        );
    }
}

#[test]
fn work_says_how_long_the_server_says_it_took() {
    let ui = chatting();
    let mut stretch: Stretch = vec![
        bash_call("c1", ToolStatus::Completed, None),
        bash_call("c2", ToolStatus::Completed, None),
    ]
    .into();
    let took = std::time::Duration::from_secs(72);
    stretch.took.insert("msg_a".into(), took);
    ui.send(Message::Recent(PI_UPDATE.into(), 0, Ok(stretch)));
    assert!(
        ui.shows("2 steps · 1 min 12 s"),
        "a step's calls share its time"
    );
}

#[test]
fn a_thought_opens_to_its_words_without_their_marks() {
    let ui = chatting();
    let thought = |key: &str, text: &str| Entry::Thought {
        key: key.into(),
        text: text.into(),
    };
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![
            thought("long", "**Naming the files**\n\nThen `what` is left."),
            thought("short", "Checking the tests"),
        ]),
    ));
    ui.press("2 steps");
    assert!(ui.shows("Naming the files") && !ui.shows("Then what is left."));
    ui.press("Thought Naming the files");
    assert!(ui.shows("Then what is left."));
    ui.press("Thought Naming the files");
    assert!(!ui.shows("Then what is left."));
    // One whose row says it all has nothing to open.
    assert!(ui.shows("Checking the tests") && !ui.shows("Thought Checking the tests"));
}

#[test]
fn a_tables_cells_read_as_they_were_written() {
    let ui = chatting();
    let table = "| File | Planned change |\n|---|---|\n\
                 | `ledger/__main__.py` | Add `--csv` to the usage text, or --tsv. |";
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![Entry::Answer {
            key: "msg_t/text/0".into(),
            text: table.into(),
        }]),
    ));
    let rows = ui.window.global::<State>().get_timeline();
    let row = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .find(|row| row.shape == Shape::Table)
        .expect("the table");
    // A name keeps its underscores and a flag both its hyphens.
    assert!(row.label.contains("ledger/__main__.py"), "{}", row.label);
    assert!(row.label.contains("Add --csv to the usage text, or --tsv."));
    assert!(!row.label.contains('–'), "no dash made of two hyphens");
    assert_eq!(row.table.row_count(), 2);
}

#[test]
fn a_wide_table_wraps_inside_the_reading_column() {
    let ui = chatting();
    let long = "Add the flag to the usage text, then write the rows out with the standard \
                library's writer so that quoting is right, and keep the order they had before.";
    let table = format!(
        "| File | Planned change |\n|---|---|\n| ledger/main.py | {long} |\n| README.md | Say so. |"
    );
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![Entry::Answer {
            key: "msg_t/text/0".into(),
            text: table,
        }]),
    ));
    let field = ui
        .find("Send a message to continue this session…")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the composer");
    let column_end = field.absolute_position().x + field.size().width;
    // The native grid has a closing line. The reader draws that line in
    // its bitmap, so measure the accessible table's bounds instead.
    let end = ElementHandle::find_by_element_id(&ui.window, "RowView::table-end")
        .next()
        .or_else(|| {
            let rows = ui.window.global::<State>().get_timeline();
            let row = rows.iter().find(|row| row.shape == Shape::Table)?;
            ui.find(&row.label)
                .into_iter()
                .find(|e| e.accessible_role() == Some(AccessibleRole::Table))
        })
        .expect("the table's bounds");
    let table_end = end.absolute_position().x + end.size().width;
    assert!(
        table_end <= column_end + 24.0,
        "the table ends at {table_end}, past the column at {column_end}"
    );
    assert!(end.size().width > 300.0, "it takes the room there is");
}

fn approval(id: &str, action: &str, resources: &[&str]) -> Permission {
    Permission {
        id: id.into(),
        session_id: PI_UPDATE.into(),
        action: action.into(),
        resources: resources.iter().map(|r| (*r).to_owned()).collect(),
        save: vec!["cargo *".into()],
        message: None,
        files: Vec::new(),
        call: None,
        wants: None,
        facts: Vec::new(),
    }
}

/// Whether the sidebar marks "pi update" as waiting for the user.
fn marked_waiting(ui: &Ui) -> bool {
    ui.app()
        .projects
        .iter()
        .flat_map(|p| p.sessions.iter())
        .any(|s| s.id == PI_UPDATE && s.waiting)
}

/// Presses `key` with Alt held, as a keyboard would.
fn alt(ui: &Ui, key: char) {
    let window = ui.window.window();
    let alt = slint::SharedString::from(slint::platform::Key::Alt);
    let key = slint::SharedString::from(key);
    window.dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
    window.dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key });
    window.dispatch_event(WindowEvent::KeyReleased { text: alt });
}

#[test]
fn alt_a_and_alt_d_answer_the_approval_on_screen() {
    let ui = chatting();
    ui.send(event(
        EventKind::PermissionAsked(Box::new(approval("per_1", "shell", &["cargo test"]))),
        1.0,
    ));
    assert!(ui.shows("Alt+A"), "the key shows on Allow once");
    assert!(ui.shows("Alt+D"), "and on Deny");

    alt(&ui, 'a');
    assert!(
        ui.messages().iter().any(|m| matches!(
            m,
            Message::Approve { request, reply: PermissionReply::Once } if request == "per_1"
        )),
        "Alt+A allows once"
    );
    ui.send(Message::Answered(PI_UPDATE.into(), "per_1".into(), Ok(())));

    ui.send(event(
        EventKind::PermissionAsked(Box::new(approval("per_2", "shell", &["rm -rf build"]))),
        2.0,
    ));
    // Under Settings, the card is out of sight: the keys leave it be.
    ui.send(Message::Sheet(SheetEvent::Toggle(Sheet::Settings)));
    alt(&ui, 'd');
    assert!(
        !ui.messages()
            .iter()
            .any(|m| matches!(m, Message::Approve { .. })),
        "nothing answered behind Settings"
    );
    ui.send(Message::Sheet(SheetEvent::Close));
    alt(&ui, 'd');
    assert!(
        ui.messages().iter().any(|m| matches!(
            m,
            Message::Approve { request, reply: PermissionReply::Reject } if request == "per_2"
        )),
        "Alt+D denies"
    );
}

#[test]
fn a_key_held_down_answers_one_approval() {
    let ui = chatting();
    for (id, at) in [("per_1", 1.0), ("per_2", 2.0)] {
        ui.send(event(
            EventKind::PermissionAsked(Box::new(approval(id, "shell", &["cargo test"]))),
            at,
        ));
    }
    let window = ui.window.window();
    let alt = slint::SharedString::from(slint::platform::Key::Alt);
    window.dispatch_event(WindowEvent::KeyPressed { text: alt });
    window.dispatch_event(WindowEvent::KeyPressed { text: "a".into() });
    let answered = |id: &str| {
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::Approve { request, .. } if request == id))
    };
    assert!(answered("per_1"));
    ui.send(Message::Answered(PI_UPDATE.into(), "per_1".into(), Ok(())));
    assert!(
        ui.shows("Allow Build to run a command?"),
        "the next one waits"
    );
    window.dispatch_event(WindowEvent::KeyPressRepeated { text: "a".into() });
    assert!(!answered("per_2"), "the key still held leaves it be");
}

#[test]
fn alt_a_leaves_an_approval_behind_a_picture_or_a_full_panel_alone() {
    let ui = chatting();
    ui.send(event(
        EventKind::PermissionAsked(Box::new(approval("per_1", "shell", &["cargo test"]))),
        1.0,
    ));
    let press = harlo::keys::KeyPress::new("a", false, false, true);
    assert!(ui.app().approval_key(&press).is_some());
    ui.send(Message::TogglePanel(Panel::Changes));
    ui.send(Message::Maximize(Panel::Changes));
    assert!(ui.app().maximized.is_some(), "the panel covers the chat");
    assert!(ui.app().approval_key(&press).is_none());
    ui.send(Message::Restore);
    assert!(ui.app().approval_key(&press).is_some());
}

#[test]
fn an_approvals_other_lines_show_in_place() {
    let ui = chatting();
    let command: Vec<String> = (1..=20).map(|n| format!("echo line-{n}")).collect();
    let command = command.join("\n");
    ui.send(event(
        EventKind::PermissionAsked(Box::new(approval("per_1", "shell", &[&command]))),
        1.0,
    ));
    assert!(!ui.shows(&command));
    ui.press("Show 14 more lines");
    assert!(ui.shows(&command), "all of the command is on the card");
    ui.press("Show less");
    assert!(!ui.shows(&command));
}

#[test]
fn an_approval_card_allows_or_refuses_and_goes_once_answered() {
    let ui = chatting();
    ui.send(event(
        EventKind::PermissionAsked(Box::new(approval("per_1", "shell", &["cargo test"]))),
        1.0,
    ));
    assert!(ui.shows("Allow Build to run a command?"));
    assert!(ui.shows("cargo test"));
    // What Always allow covers is said in words, on a line of its own,
    // and read out with the button.
    let covers = "Always allow applies to commands starting with “cargo” in every session \
                  of this project.\nManage saved approvals in Settings → Agents.";
    assert!(ui.shows(covers), "says what it covers and where it's kept");
    assert_eq!(
        ui.button("Always allow")
            .accessible_description()
            .as_deref(),
        Some(covers)
    );
    assert!(marked_waiting(&ui), "the sidebar marks the session");

    ui.press("Allow once");
    assert!(
        ui.messages().iter().any(|m| matches!(
            m,
            Message::Approve { request, reply: PermissionReply::Once } if request == "per_1"
        )),
        "allowed once"
    );

    // While the answer is on its way, the card takes no other.
    assert_eq!(ui.button("Deny").accessible_enabled(), Some(false));
    // A failed answer says so, and the card can be answered again.
    ui.send(Message::Answered(
        PI_UPDATE.into(),
        "per_1".into(),
        Err("Couldn't answer: the server went away".into()),
    ));
    assert!(ui.shows("Couldn't answer: the server went away"));
    ui.press("Always allow");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::Approve {
            reply: PermissionReply::Always,
            ..
        }
    )));
    ui.send(Message::Answered(
        PI_UPDATE.into(),
        "per_1".into(),
        Err("Still away".into()),
    ));

    // Refusing with a reason swaps the buttons for a box to say why.
    ui.press("Deny with a reason…");
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::Refuse(id) if id == "per_1"))
    );
    assert!(!ui.shows("Allow once"));
    ui.fill("Tell Build what to do instead", "run cargo check");
    assert_eq!(
        ui.app()
            .refusing
            .as_ref()
            .map(|(_, reason)| reason.as_str()),
        Some("run cargo check")
    );
    ui.press("Cancel");
    assert!(ui.shows("Allow once"), "cancelled, the buttons are back");

    // Answered, here or elsewhere, the card goes.
    ui.send(Message::Answered(PI_UPDATE.into(), "per_1".into(), Ok(())));
    assert!(!ui.shows("Allow Build to run a command?"));
    assert!(!marked_waiting(&ui));
}

#[test]
fn an_edit_approval_shows_the_change_and_how_many_wait() {
    let ui = chatting();
    let edit = Permission {
        files: vec![FileDiff {
            file: "e.txt".into(),
            patch: "--- e.txt\n+++ e.txt\n@@ -1,2 +1,2 @@\n one\n-two\n+three\n".into(),
            additions: 1,
            deletions: 1,
            status: "modified".into(),
        }],
        ..approval("per_1", "edit", &["e.txt"])
    };
    ui.send(event(EventKind::PermissionAsked(Box::new(edit)), 1.0));
    ui.send(event(
        EventKind::PermissionAsked(Box::new(approval("per_2", "shell", &["ls"]))),
        2.0,
    ));
    assert!(ui.shows("Allow Build to edit a file?"));
    assert!(ui.shows("e.txt"));
    assert!(ui.shows("three"), "the patch's lines");
    assert!(ui.shows("two"));
    assert!(ui.shows("1 of 2"));

    // The first answered, the next one shows.
    ui.send(Message::Answered(PI_UPDATE.into(), "per_1".into(), Ok(())));
    assert!(ui.shows("Allow Build to run a command?"));
    assert!(ui.shows("ls"));
    assert!(!ui.shows("1 of 2"));
}

fn colour_question() -> Form {
    let field = |key: &str, title: &str, kind: FieldKind| Field {
        key: key.into(),
        title: Some(title.into()),
        description: None,
        required: true,
        hidden: false,
        when: Vec::new(),
        kind,
    };
    let choices = |labels: &[&str]| -> Vec<Choice> {
        labels
            .iter()
            .map(|l| Choice {
                value: (*l).into(),
                label: (*l).into(),
                description: None,
            })
            .collect()
    };
    Form {
        id: "frm_1".into(),
        session_id: PI_UPDATE.into(),
        title: "Questions".into(),
        fields: vec![
            field(
                "colour",
                "Which colour?",
                FieldKind::Text {
                    options: choices(&["Red", "Blue"]),
                    custom: true,
                    placeholder: None,
                    default: None,
                },
            ),
            field(
                "extras",
                "Which extras?",
                FieldKind::Multiselect {
                    options: choices(&["Tests", "Docs"]),
                    custom: false,
                    min_items: None,
                    max_items: None,
                    default: Vec::new(),
                },
            ),
            field("ship", "Ship it?", FieldKind::Boolean { default: None }),
        ],
    }
}

#[test]
fn a_short_window_keeps_the_question_cards_buttons_in_view() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui_at(app, (1000.0, 760.0));
    // Taller than the card can be: the first two questions twice more.
    let mut form = colour_question();
    let more: Vec<_> = form.fields[..2].to_vec();
    for (n, mut field) in more
        .into_iter()
        .chain(form.fields[..2].to_vec())
        .enumerate()
    {
        field.key = format!("{}{n}", field.key);
        form.fields.push(field);
    }
    ui.send(event(EventKind::FormCreated(form), 1.0));
    assert!(ui.shows("Build has a question"));

    // The questions scroll; Send and Dismiss stay above the composer.
    let composer = ui
        .find("Send a message to continue this session…")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the composer");
    let composer_top = composer.absolute_position().y;
    // The whole card shows, its foot included: the composer's text sits
    // 16px inside its box, and 16px of gaps part the box from the cards.
    let card = ui
        .find("Build has a question")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Groupbox))
        .expect("the card");
    let card_bottom = card.absolute_position().y + card.size().height;
    assert!(
        card_bottom <= composer_top - 30.0,
        "the card ends at {card_bottom}, too near the composer's text at {composer_top}"
    );
    for label in ["Send answer", "Dismiss"] {
        let button = ui.button(label);
        let bottom = button.absolute_position().y + button.size().height;
        assert!(
            bottom <= composer_top,
            "{label} ends at {bottom}, under the composer's top at {composer_top}"
        );
        assert!(button.absolute_position().y > 0.0, "{label} is on screen");
    }
}

#[test]
fn a_question_card_takes_answers_and_says_what_is_missing() {
    let ui = chatting();
    ui.send(event(EventKind::FormCreated(colour_question()), 1.0));
    assert!(ui.shows("Build has a question"));
    assert!(ui.shows("Which colour?"));
    assert!(marked_waiting(&ui));

    ui.press("Blue");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::FormChoose { key, value, .. } if key == "colour" && value == "Blue"
    )));
    ui.press("Yes");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::FormFlag { key, flag: true, .. } if key == "ship"
    )));

    // Nothing chosen for the extras yet: sending says so instead.
    ui.press("Send answer");
    assert!(ui.shows("Needs an answer"));
    ui.press("Docs");
    assert!(!ui.shows("Needs an answer"), "answering clears it");
    let form = colour_question();
    let answers = ui
        .app()
        .drafts
        .get("frm_1")
        .map(|draft| draft.answers(&form));
    assert_eq!(
        answers,
        Some(Ok(vec![
            ("colour".into(), Answer::Text("Blue".into())),
            ("extras".into(), Answer::List(vec!["Docs".into()])),
            ("ship".into(), Answer::Boolean(true)),
        ]))
    );

    // Something else typed replaces the chosen colour.
    ui.fill("Something else…", "Green");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::FormType { key, text, .. } if key == "colour" && text == "Green"
    )));

    // Choosing one again takes what was typed out of the field.
    ui.wait(1);
    ui.press("Red");
    ui.wait(1);
    assert_eq!(ui.holds("Something else…").as_deref(), Some(""));
    ui.fill("Something else…", "Green");
    ui.wait(1);
    assert_eq!(ui.holds("Something else…").as_deref(), Some("Green"));

    // The next form's field in the same place starts empty.
    let mut next = colour_question();
    next.id = "frm_2".into();
    ui.send(event(EventKind::FormCreated(next), 2.0));
    ui.send(Message::Answered(PI_UPDATE.into(), "frm_1".into(), Ok(())));
    ui.wait(1);
    assert!(ui.shows("Build has a question"));
    assert_eq!(ui.holds("Something else…").as_deref(), Some(""));
    ui.send(Message::Answered(PI_UPDATE.into(), "frm_2".into(), Ok(())));
    assert!(!ui.shows("Build has a question"));
    assert!(!marked_waiting(&ui));
}

#[test]
fn files_named_in_a_conversation_show_their_types_icons() {
    use harlo::file_icons::{self, Flavor};

    let ui = chatting();
    let mocha = |path: &str| file_icons::file(path).image(Flavor::Mocha);
    let rows = |ui: &Ui| {
        let rows = ui.window.global::<State>().get_timeline();
        (0..rows.row_count())
            .filter_map(|i| rows.row_data(i))
            .collect::<Vec<_>>()
    };

    // A prompt's attached file shows its icon; a skill keeps its glyph.
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![Entry::Prompt {
            key: "msg_p".into(),
            text: "Read these".into(),
            attachments: vec!["notes.md".into()],
            pictures: Vec::new(),
            skills: vec!["review".into()],
            agent: None,
            model: None,
        }]),
    ));
    let prompt = rows(&ui)
        .into_iter()
        .find(|row| row.shape == Shape::Prompt)
        .expect("the prompt");
    let chips: Vec<_> = prompt.chips.iter().collect();
    assert_eq!(chips[0].label, "notes.md");
    assert_eq!(chips[0].icon, mocha("notes.md"));
    assert_eq!(chips[1].label, "review");
    assert_eq!(chips[1].icon, slint::Image::default(), "no file, no icon");

    // An edit of two files heads each diff with the file's icon.
    for (kind, at) in [
        EventKind::ToolStarted {
            session_id: PI_UPDATE.into(),
            message_id: "msg_e".into(),
            call_id: "call_e".into(),
            name: "apply_patch".into(),
        },
        EventKind::ToolCalled {
            session_id: PI_UPDATE.into(),
            message_id: "msg_e".into(),
            call_id: "call_e".into(),
            input: json!({}),
        },
    ]
    .into_iter()
    .zip([1.0, 2.0])
    {
        ui.send(event(kind, at));
    }
    let files = vec![
        patch("src/main.rs", "@@ -1 +1 @@\n-old\n+new\n"),
        patch("Cargo.toml", "@@ -1 +1 @@\n-old\n+new\n"),
    ];
    tool_ended(&ui, "msg_e", "call_e", files, 3.0);
    assert!(ui.shows("2 files changed"));
    let heads: Vec<_> = rows(&ui)
        .into_iter()
        .filter(|row| row.shape == Shape::File)
        .collect();
    assert_eq!(heads.len(), 2, "a row for each file");
    assert_eq!(heads[0].detail.as_str(), "src", "and its folder");
    assert_eq!(heads[0].icon, mocha("src/main.rs"));
    assert_eq!(heads[1].icon, mocha("Cargo.toml"));
    assert_ne!(heads[0].icon, heads[1].icon);

    // An approval's file shows it too.
    let edit = Permission {
        files: vec![patch("e.py", "@@ -1 +1 @@\n-two\n+three\n")],
        ..approval("per_1", "edit", &["e.py"])
    };
    ui.send(event(EventKind::PermissionAsked(Box::new(edit)), 4.0));
    let card = ui.window.global::<State>().get_approval_card();
    let file = card.files.iter().next().expect("the file asked about");
    assert_eq!(file.icon, mocha("e.py"));
}

/// An edit's events, ending with its patch.
fn edit_events(ui: &Ui, call: &str, patch: &str, (added, removed): (u64, u64)) {
    let kinds = [
        EventKind::ToolStarted {
            session_id: PI_UPDATE.into(),
            message_id: "msg_e".into(),
            call_id: call.into(),
            name: "edit".into(),
        },
        EventKind::ToolCalled {
            session_id: PI_UPDATE.into(),
            message_id: "msg_e".into(),
            call_id: call.into(),
            input: json!({ "path": "README.md" }),
        },
    ];
    for (kind, at) in kinds.into_iter().zip([1.0, 2.0]) {
        ui.send(event(kind, at));
    }
    let file = FileDiff {
        file: "README.md".into(),
        patch: patch.into(),
        additions: added,
        deletions: removed,
        status: "modified".into(),
    };
    tool_ended(ui, "msg_e", call, vec![file], 3.0);
}

#[test]
fn a_changed_file_is_one_row_that_opens_to_every_edit_of_it() {
    let ui = chatting();
    busy(&ui);
    edit_events(
        &ui,
        "call_e",
        "@@ -11 +11 @@\n-Open Blender; it serves 9876.\n+Open Blender; it serves 9877.\n",
        (1, 1),
    );
    let long = (1..=60).fold(String::new(), |all, n| all + &format!("+line {n}\n"));
    edit_events(&ui, "call_l", &format!("@@ -0,0 +1,60 @@\n{long}"), (60, 0));
    assert!(
        !ui.shows("README.md"),
        "nothing but the line while it works"
    );
    done(&ui, 9.0);

    assert!(ui.shows("+61") && ui.shows("−1"), "the edits together");
    assert!(!ui.shows("Open Blender; it serves 9877."));
    assert!(!ui.shows("Open in Changes"));
    ui.press("README.md");
    assert!(ui.shows("11"), "line numbers in the gutter");
    assert!(ui.shows("Open Blender; it serves 9877."));
    let pieces: Vec<_> = (timeline_rows(&ui).iter())
        .filter(|row| row.shape == Shape::Diff)
        .map(|row| (row.lines.row_count(), row.top, row.bottom, row.last))
        .collect();
    assert_eq!(
        pieces,
        [
            (2, true, true, false),
            (40, true, false, false),
            (20, false, true, true)
        ],
        "each edit apart, a long one in pieces, the box ending with them"
    );

    // It's reviewed as it ended up.
    let _ = ui.messages();
    ui.press("Open in Changes");
    assert!(ui.messages().iter().any(|m| matches!(
        m,
        Message::Timeline(_, TimelineEvent::Review { tool, file: 0 }) if tool == "msg_e/tool/call_l"
    )));
    ui.press("README.md");
    assert!(!ui.shows("Open Blender; it serves 9877."));
    ui.press("1 step");
    assert_eq!(step_rows(&ui), said(&[("Edited", "README.md, twice")]));
}

#[test]
fn work_that_changed_no_file_says_what_it_did_in_the_same_box() {
    let ui = chatting();
    let call = |key: &str, tool: &str, on: &str| {
        let mut entry = bash_call(key, ToolStatus::Completed, None);
        if let Entry::Tool { name, detail, .. } = &mut entry {
            *name = tool.into();
            *detail = on.into();
        }
        entry
    };
    let shown = |calls: Vec<Entry>| {
        ui.send(Message::History(PI_UPDATE.into(), Ok(calls)));
        let rows = timeline_rows(&ui);
        let boxed = |row: &TimelineRow| (row.boxed, row.first, row.last);
        assert_eq!(
            rows.iter().map(boxed).collect::<Vec<_>>(),
            [(true, true, true)]
        );
        rows[0].label.to_string()
    };
    let (ls, a, b) = (
        call("c1", "shell", "ls"),
        call("c2", "read", "a.rs"),
        call("c3", "read", "b.rs"),
    );
    assert_eq!(shown(vec![ls.clone()]), "Ran 1 command");
    let again = call("c4", "read", "a.rs");
    let grep = call("c5", "grep", "fn");
    assert_eq!(
        shown(vec![ls.clone(), a, b, again, grep.clone()]),
        "Ran 1 command, read 2 files, searched the project"
    );
    let failed = bash_call("c6", ToolStatus::Failed, Some("No."));
    assert_eq!(shown(vec![failed]), "Nothing went through");
}

#[test]
fn many_changed_files_show_the_first_few_until_all_are_asked_for() {
    let ui = chatting();
    let mut entry = bash_call("c", ToolStatus::Completed, None);
    if let Entry::Tool { name, files, .. } = &mut entry {
        *name = "patch".into();
        *files = (1..=6)
            .map(|n| patch(&format!("src/part{n}.rs"), "@@ -1 +1 @@\n-old\n+new\n"))
            .collect();
    }
    ui.send(Message::History(PI_UPDATE.into(), Ok(vec![entry])));
    assert!(ui.shows("6 files changed"));
    assert!(ui.shows("part3.rs") && !ui.shows("part4.rs"));
    ui.press("3 more files");
    assert!(ui.shows("part6.rs"));
    ui.press("Show fewer files");
    assert!(!ui.shows("part4.rs"));
}

/// "pi update" with one stored prompt and an answer after it.
fn with_history() -> Ui {
    let ui = chatting();
    let rows = vec![
        Entry::Prompt {
            key: "msg_p1".into(),
            text: "Change the port to 9877".into(),
            attachments: Vec::new(),
            pictures: Vec::new(),
            skills: Vec::new(),
            agent: None,
            model: None,
        },
        Entry::Answer {
            key: "msg_a1/text/0".into(),
            text: "Done.".into(),
        },
    ];
    ui.send(Message::History(PI_UPDATE.into(), Ok(rows)));
    let _ = ui.messages();
    ui
}

fn patch(file: &str, patch: &str) -> FileDiff {
    FileDiff {
        file: file.into(),
        patch: patch.into(),
        additions: 1,
        deletions: 1,
        status: "modified".into(),
    }
}

#[test]
fn undo_shows_what_goes_back_and_whose_edits_it_overwrites() {
    let ui = with_history();
    // There for the keyboard, shown only under the pointer or with the
    // keyboard on it.
    let shown = |ui: &Ui| ui.button("Undo").computed_opacity() > 0.0;
    assert!(!shown(&ui), "not shown until pointed at");
    ui.hover("Change the port to 9877");
    assert!(shown(&ui), "shown under the pointer");
    ui.press("Undo");
    assert!(
        ui.messages().iter().any(|m| matches!(
            m,
            Message::Timeline(_, TimelineEvent::Undo(id)) if id == "msg_p1"
        )),
        "undo asked for"
    );

    // Staged: the agent changed 9876 to 9877, and the user added a line since.
    let agent = vec![patch("README.md", "@@ -1 +1 @@\n-port 9876\n+port 9877\n")];
    let revert = Revert {
        message_id: "msg_p1".into(),
        files: vec![patch(
            "README.md",
            "@@ -1,2 +1 @@\n-port 9877\n-my own note\n+port 9876\n",
        )],
    };
    ui.send(Message::UndoStaged(PI_UPDATE.into(), Ok((agent, revert))));
    // The files are already back, and the card says so first.
    assert!(ui.shows("Files restored to before this prompt"));
    assert!(ui.shows("“Change the port to 9877”"));
    assert!(ui.shows(
        "Undo permanently removes this prompt and all later messages. Cancel undo to \
         restore the edits."
    ));
    assert!(ui.shows("README.md"));
    assert!(ui.shows("This overwrites your own edits to README.md (1 line)."));

    // The card's own Undo, not the prompt's.
    let card = ui
        .find("Undo")
        .into_iter()
        .rfind(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button))
        .expect("the card's Undo");
    card.invoke_accessible_default_action();
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::UndoKeep(id) if id == PI_UPDATE)),
        "kept"
    );
    ui.send(Message::UndoSettled {
        session: PI_UPDATE.into(),
        kept: true,
        result: Ok(()),
    });
    assert!(!ui.shows("Files restored to before this prompt"));
    assert_eq!(
        ui.app().composer.text().trim(),
        "Change the port to 9877",
        "the prompt comes back to send again"
    );
}

#[test]
fn a_cancelled_undo_leaves_the_composer_alone() {
    let ui = with_history();
    let revert = Revert {
        message_id: "msg_p1".into(),
        files: Vec::new(),
    };
    ui.send(Message::UndoStaged(
        PI_UPDATE.into(),
        Ok((Vec::new(), revert)),
    ));
    assert!(
        ui.shows("No files change. Undo permanently removes this prompt and all later messages.")
    );
    ui.press("Cancel undo");
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::UndoCancel(id) if id == PI_UPDATE))
    );
    ui.send(Message::UndoSettled {
        session: PI_UPDATE.into(),
        kept: false,
        result: Ok(()),
    });
    assert!(
        !ui.shows("No files change. Undo permanently removes this prompt and all later messages.")
    );
    assert_eq!(ui.app().composer.text().trim(), "");
}

#[test]
fn a_working_session_offers_no_undo() {
    let ui = with_history();
    busy(&ui);
    ui.hover("Change the port to 9877");
    assert!(!ui.shows("Undo"));
}

/// Whether the timeline shows a row reading `text`, not counting the rail's
/// mark for a prompt of the same words.
fn in_view(ui: &Ui, text: &str) -> bool {
    ui.find(text)
        .iter()
        .any(|e| e.accessible_role() != Some(AccessibleRole::Button))
}

/// A transcript of `count` questions with answers of different lengths.
fn long_history(count: usize) -> Vec<Entry> {
    (0..count)
        .flat_map(|i| {
            [
                Entry::Prompt {
                    key: format!("msg_p{i}"),
                    text: format!("Question number {i}"),
                    attachments: Vec::new(),
                    pictures: Vec::new(),
                    skills: Vec::new(),
                    agent: None,
                    model: None,
                },
                Entry::Answer {
                    key: format!("msg_a{i}/text/0"),
                    text: "A paragraph long enough to wrap onto a second line of the \
                           transcript, so rows differ in height. "
                        .repeat(1 + i % 4),
                },
            ]
        })
        .collect()
}

/// The prompt rail's mark for question `n` of [`long_history`]'s 60.
fn mark(n: usize) -> String {
    format!("Prompt {} of 60: Question number {n}", n + 1)
}

/// The question nearest `n` in the rail's visible range.
fn marked_near(ui: &Ui, n: usize) -> usize {
    (0..60)
        .filter(|at| !ui.find(&mark(*at)).is_empty())
        .min_by_key(|at| at.abs_diff(n))
        .expect("a mark on the rail")
}

/// Rests the pointer on question `on`'s mark until question `wanted` has one.
///
/// # Panics
///
/// Panics if the marks never get there.
fn browse(ui: &Ui, on: usize, wanted: usize) {
    ui.hover(&mark(on));
    for _ in 0..600 {
        if ui.shows(&mark(wanted)) {
            return;
        }
        ui.wait(50);
    }
    panic!("resting on {on} never reached {wanted}");
}

/// Lets the timeline catch up with its end, as the event loop's next turns would.
fn settle_at_end(ui: &Ui, newest: &str) {
    for _ in 0..5 {
        // Looking lays the rows out, as a frame would.
        let _ = in_view(ui, newest);
        ui.wait(50);
    }
}

#[test]
fn a_long_session_opens_at_its_end() {
    let ui = chatting();
    ui.send(Message::History(PI_UPDATE.into(), Ok(long_history(300))));
    settle_at_end(&ui, "Question number 299");
    assert!(in_view(&ui, "Question number 299"), "the newest prompt");
    assert!(
        !in_view(&ui, "Question number 0"),
        "the oldest is far above"
    );
}

#[test]
fn the_keyboard_scrolls_the_conversation() {
    let ui = chatting();
    ui.send(Message::History(PI_UPDATE.into(), Ok(long_history(60))));
    settle_at_end(&ui, "Question number 59");
    // F6 gives the conversation the keyboard; it is one Tab stop.
    ui.f6_to(support::part::CONTENT);
    ui.key(Key::PageUp);
    ui.turn();
    assert!(!in_view(&ui, "Question number 59"), "a page up");
    assert!(ui.shows("Jump to the end"));
    ui.key(Key::End);
    settle_at_end(&ui, "Question number 59");
    assert!(in_view(&ui, "Question number 59"), "back at the newest");
    ui.key(Key::Home);
    ui.turn();
    assert!(in_view(&ui, "Question number 0"), "the oldest");
    ui.key(Key::DownArrow);
    ui.turn();
    assert!(
        !in_view(&ui, "Question number 59"),
        "a few lines, not to the end"
    );
}

#[test]
fn scrolled_up_a_button_jumps_back_to_the_end() {
    let ui = chatting();
    ui.send(Message::History(PI_UPDATE.into(), Ok(long_history(60))));
    settle_at_end(&ui, "Question number 59");
    assert!(!ui.shows("Jump to the end"), "none while at the end");

    ui.wheel("Question number 59", 8);
    assert!(!in_view(&ui, "Question number 59"), "scrolled up");
    // Beside the reading column, not over the lines being read.
    let field = ui
        .find("Send a message to continue this session…")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the composer");
    let column_end = field.absolute_position().x + field.size().width;
    let button = ui.button("Jump to the end");
    assert!(
        button.absolute_position().x >= column_end,
        "at {}, over the column, which ends at {column_end}",
        button.absolute_position().x
    );
    ui.press("Jump to the end");
    settle_at_end(&ui, "Question number 59");
    assert!(in_view(&ui, "Question number 59"), "back at the newest");
    assert!(!ui.shows("Jump to the end"), "gone again");
}

#[test]
fn another_session_opens_at_its_end_after_scrolling_up() {
    let ui = chatting();
    ui.send(Message::History(PI_UPDATE.into(), Ok(long_history(60))));
    settle_at_end(&ui, "Question number 59");
    ui.wheel("Question number 59", 8);
    assert!(!in_view(&ui, "Question number 59"), "scrolled up");

    let other = "ses_demo_04";
    ui.send(Message::OpenSession(other.into()));
    let rows = long_history(40)
        .into_iter()
        .map(|entry| match entry {
            Entry::Prompt {
                key,
                text,
                attachments,
                pictures,
                skills,
                agent,
                model,
            } => Entry::Prompt {
                key,
                text: text.replace("Question", "Other question"),
                attachments,
                pictures,
                skills,
                agent,
                model,
            },
            entry => entry,
        })
        .collect();
    ui.send(Message::History(other.into(), Ok(rows)));
    settle_at_end(&ui, "Other question number 39");
    assert!(
        in_view(&ui, "Other question number 39"),
        "the other's newest"
    );
    assert!(!ui.shows("Jump to the end"), "following its end");
}

/// How far below the timeline's top the row reading `text` starts.
///
/// # Panics
///
/// Panics if the timeline doesn't show it.
fn below_top(ui: &Ui, text: &str) -> f32 {
    let timeline = ui.find("Timeline").into_iter().next().expect("a timeline");
    let row = ui
        .find(text)
        .into_iter()
        .find(|e| e.accessible_role() != Some(AccessibleRole::Button))
        .unwrap_or_else(|| panic!("no row reading {text:?}"));
    row.absolute_position().y - timeline.absolute_position().y
}

/// Lets the timeline lay out where it was sent, as frames would.
fn settle(ui: &Ui, text: &str) {
    for _ in 0..5 {
        let _ = in_view(ui, text);
        ui.wait(50);
    }
}

#[test]
fn a_rail_jump_survives_tool_groups_merging_across_pages() {
    use harlo_core::workspace::PromptPreview;

    let ui = chatting();
    let call = |id| bash_call(id, ToolStatus::Completed, None);
    // The entire newest page fits on screen after folding the calls.
    let mut entries = vec![call("b"), call("c")];
    entries.extend(long_history(1));
    let end = Stretch {
        entries,
        earlier: Some("before-b".into()),
        earlier_prompts: vec![PromptPreview {
            id: "older".into(),
            text: "Earlier question".into(),
        }],
        ..Stretch::default()
    };
    ui.send(Message::Recent(PI_UPDATE.into(), 0, Ok(end)));
    settle(&ui, "Question number 0");
    ui.press("Prompt 1 of 2: Earlier question");
    let mut older = vec![Entry::Prompt {
        key: "older".into(),
        text: "Earlier question".into(),
        attachments: Vec::new(),
        pictures: Vec::new(),
        skills: Vec::new(),
        agent: None,
        model: None,
    }];
    older.extend((0..30).map(|i| Entry::Answer {
        key: format!("step-{i}"),
        text: format!("Step {i}"),
    }));
    older.push(call("a"));
    ui.send(Message::Earlier(
        PI_UPDATE.into(),
        "before-b".into(),
        Ok(older.into()),
    ));
    settle(&ui, "Earlier question");
    assert!(in_view(&ui, "Earlier question"));
}

#[test]
fn a_prompt_mark_jumps_up_to_its_question() {
    let ui = chatting();
    ui.send(Message::History(PI_UPDATE.into(), Ok(long_history(60))));
    settle_at_end(&ui, "Question number 59");

    // A wheel over the rail scrolls the conversation, as beside it.
    ui.wheel(&mark(55), 2);
    assert!(ui.shows("Jump to the end"));
    ui.press("Jump to the end");
    settle_at_end(&ui, "Question number 59");

    // Browse the rail without scrolling the conversation behind it.
    assert!(ui.shows(&mark(50)) && !ui.shows(&mark(49)));
    let before = below_top(&ui, "Question number 59");
    // Over the middle marks they stay as they are.
    ui.hover(&mark(55));
    for _ in 0..40 {
        ui.wait(50);
    }
    assert!(ui.shows(&mark(50)) && !ui.shows(&mark(49)));
    // Resting on the top ones runs back through the questions.
    browse(&ui, 50, 20);
    assert!(ui.shows(&mark(20)) && !ui.shows(&mark(59)));
    assert!((below_top(&ui, "Question number 59") - before).abs() < 1.0);
    assert!(!ui.shows("Jump to the end"));

    ui.press(&mark(20));
    settle(&ui, "Question number 20");
    assert!(in_view(&ui, "Question number 20"), "the question shows");
    assert!(
        (0.0..60.0).contains(&below_top(&ui, "Question number 20")),
        "at the top, {} below it",
        below_top(&ui, "Question number 20")
    );
    assert!(!in_view(&ui, "Question number 59"), "the end is far below");
    assert!(ui.shows("Jump to the end"), "away from the end");
}

#[test]
fn a_narrow_chat_keeps_room_for_the_prompt_rail() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    // Narrow enough that the widest column would leave no room beside it.
    let ui = ui_at(app, (1000.0, 800.0));
    ui.send(Message::History(PI_UPDATE.into(), Ok(long_history(60))));
    settle_at_end(&ui, "Question number 59");

    // One of the marks around the view: the earliest wait above them.
    let at = marked_near(&ui, 30);
    let question = format!("Question number {at}");
    ui.press(&mark(at));
    settle(&ui, &question);
    assert!(in_view(&ui, &question), "the rail is there and works");
}

#[test]
fn a_one_prompt_session_keeps_the_button_to_the_end_off_its_words() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    // A narrow window with a panel open: the least room a chat gets.
    let ui = ui_at(app, (1000.0, 760.0));
    ui.open("Changes");
    // One prompt, so no rail, and an answer longer than the view.
    let mut rows = long_history(1);
    rows.extend((0..40).map(|i| Entry::Answer {
        key: format!("msg_a0/text/{}", i + 1),
        text: format!("Paragraph number {i}"),
    }));
    ui.send(Message::History(PI_UPDATE.into(), Ok(rows)));
    settle_at_end(&ui, "Paragraph number 39");
    ui.wheel("Paragraph number 39", 8);
    assert!(!in_view(&ui, "Paragraph number 39"), "scrolled up");

    let field = ui
        .find("Send a message to continue this session…")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the composer");
    let column_end = field.absolute_position().x + field.size().width;
    let button = ui.button("Jump to the end");
    assert!(
        button.absolute_position().x >= column_end,
        "at {}, over the column, which ends at {column_end}",
        button.absolute_position().x
    );
}

#[test]
fn a_prompt_mark_jumps_down_to_a_later_question() {
    let ui = chatting();
    ui.send(Message::History(PI_UPDATE.into(), Ok(long_history(60))));
    settle_at_end(&ui, "Question number 59");
    browse(&ui, 50, 0);
    // At the oldest prompt it stays.
    ui.wait(2000);
    assert!(ui.shows(&mark(0)) && in_view(&ui, "Question number 59"));
    let earlier = "Question number 2";
    ui.press(&mark(2));
    settle(&ui, earlier);
    assert!(in_view(&ui, earlier));

    browse(&ui, 9, 40);
    assert!(in_view(&ui, earlier));
    let later = "Question number 40";
    ui.press(&mark(40));
    settle(&ui, later);
    assert!(
        (0.0..60.0).contains(&below_top(&ui, later)),
        "at the top, {} below it",
        below_top(&ui, later)
    );
    assert!(!in_view(&ui, earlier), "the earlier one is gone");
}

#[test]
fn a_tight_column_keeps_send_inside_the_composer() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui_at(app, (1000.0, 760.0));
    ui.open("Changes");

    let field = ui
        .find("Send a message to continue this session…")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the composer");
    let field_end = field.absolute_position().x + field.size().width;
    let send = ui.button("Send");
    let send_end = send.absolute_position().x + send.size().width;
    assert!(
        send_end <= field_end + 1.0,
        "Send ends at {send_end}, past the composer's text at {field_end}"
    );
    // The agent's and the effort's chips shrink to their icons, still named
    // for screen readers; the model's keeps its name, which goes last.
    let chips = ui.window.global::<harlo::ui::State>().get_chips();
    let chips: Vec<(String, i32)> = (0..chips.row_count())
        .filter_map(|i| chips.row_data(i))
        .map(|chip| (chip.label.to_string(), chip.rank))
        .collect();
    assert!(
        chips.iter().any(|(_, rank)| *rank == 0),
        "the model's chip: {chips:?}"
    );
    for (chip, rank) in &chips {
        let width = ui.button(chip).size().width;
        if *rank == 0 {
            assert!(width >= 40.0, "{chip} lost its name at {width} wide");
        } else {
            assert!(width < 40.0, "{chip} is {width} wide");
        }
    }
}

#[test]
fn a_session_that_doesnt_ask_says_so_in_its_header_and_sidebar_row() {
    let ui = chatting();
    assert!(!ui.shows("Don't ask"));
    // Its rules, as another client or the shield menu set them.
    ui.send(event(
        EventKind::SessionPermissions {
            session_id: PI_UPDATE.into(),
            rules: Shield::Trusted.rules().expect("rules"),
        },
        2.0,
    ));
    let marks: Vec<_> = ui
        .find("Don't ask")
        .into_iter()
        .map(|e| e.absolute_position())
        .collect();
    // The header, the composer's shield and the sidebar row.
    assert!(marks.len() >= 3, "marked in {} places", marks.len());
    assert!(marks.iter().any(|at| at.x < 344.0), "on the sidebar row");
    ui.send(event(
        EventKind::SessionPermissions {
            session_id: PI_UPDATE.into(),
            rules: Shield::Unattended.rules().expect("rules"),
        },
        3.0,
    ));
    assert!(!ui.shows("Don't ask"));
    let marks = ui.find("Unattended");
    assert!(marks.len() >= 3, "marked in {} places", marks.len());
    assert!(marks.iter().any(|mark| mark.absolute_position().x < 344.0));
}

/// A Code Mode script's row in "pi update", `lines` long, having called
/// `calls`.
fn script_call(lines: usize, calls: &[(&str, ToolStatus)]) -> Entry {
    let mut script = vec!["// Gather the logs".to_owned()];
    script.extend(
        (1..lines).map(|n| format!("const part{n} = await tools.logs.read({{ n: {n} }});")),
    );
    Entry::Tool {
        key: harlo_core::timeline::tool_key("msg_a", "call_s"),
        name: "execute".into(),
        label: "Script".into(),
        detail: "Gather the logs".into(),
        status: ToolStatus::Running,
        took: None,
        files: Vec::new(),
        todos: None,
        pictures: Vec::new(),
        error: None,
        command: None,
        script: Some(Box::new(harlo_core::timeline::Script {
            code: script.join("\n"),
            calls: calls
                .iter()
                .map(|(tool, status)| harlo_core::server::ScriptCall {
                    tool: (*tool).into(),
                    status: *status,
                    input: json!({ "path": format!("{tool}.log") }),
                    progress: None,
                    view: None,
                })
                .collect(),
        })),
        answers: Vec::new(),
        failure: None,
    }
}

#[test]
fn a_script_says_what_it_is_for_and_shows_its_code_and_calls_on_asking() {
    let ui = chatting();
    busy(&ui);
    ui.send(Message::History(
        PI_UPDATE.into(),
        Ok(vec![script_call(
            14,
            &[
                ("logs.read", ToolStatus::Completed),
                ("logs.grep", ToolStatus::Failed),
                ("fetch", ToolStatus::Running),
            ],
        )]),
    ));
    // One line: what it's for.
    let (verb, about, _) = live_row(&ui).expect("a line while it runs");
    assert_eq!(
        (verb.as_str(), about.as_str()),
        ("Running", "Gather the logs")
    );
    ui.press("Running Gather the logs");
    assert_eq!(step_rows(&ui), said(&[("Running", "Gather the logs")]));

    // Its step opens to its code and its calls.
    let key = harlo_core::timeline::tool_key("msg_a", "call_s");
    let toggle = || {
        let open = TimelineEvent::Toggle(key.clone());
        ui.send(Message::Timeline(PI_UPDATE.into(), open));
    };
    toggle();
    let all = timeline_rows(&ui);
    let code = all
        .iter()
        .find(|row| row.shape == Shape::Code)
        .expect("the script's code");
    assert!(code.label.contains("part13"), "the whole script reads out");
    assert_eq!(
        step_rows(&ui)[1..],
        said(&[
            ("Called", "logs.read logs.read.log"),
            ("Failed", "logs.grep logs.grep.log"),
            ("Calling", "fetch fetch.log"),
        ])
    );
    toggle();
    assert!(
        !timeline_rows(&ui)
            .iter()
            .any(|row| row.shape == Shape::Code)
    );
}

#[test]
fn a_plugin_tool_approval_says_what_it_would_do_apart_from_the_rule() {
    let ui = chatting();
    ui.send(event(
        EventKind::PermissionAsked(Box::new(Permission {
            message: Some("Asks because the config rule \"* *\" says ask.".into()),
            save: vec!["*".into()],
            wants: Some("download a model into ComfyUI".into()),
            facts: vec![
                CallFact::new("File", "DreamShaperXL_Turbo_half_pruned_6.safetensors"),
                CallFact::new("Into", "ComfyUI models/checkpoints"),
                CallFact::new("Size", "6.94 GB"),
            ],
            ..approval("per_1", "comfyui_download_model", &["*"])
        })),
        1.0,
    ));
    // What it would do: the plugin's words, then the file, where, how big.
    assert!(ui.shows("Allow Build to download a model into ComfyUI?"));
    assert!(ui.shows("DreamShaperXL_Turbo_half_pruned_6.safetensors"));
    assert!(ui.shows("ComfyUI models/checkpoints"));
    assert!(ui.shows("6.94 GB"));
    assert!(
        !ui.shows("*"),
        "the rule's resource isn't shown as what it acts on"
    );
    assert!(ui.shows("Allow once lets only this call run; the next one asks again."));
    // Why it asks, on its own line.
    assert!(ui.shows("Rule"));
    assert!(ui.shows("Your harlo.jsonc says to ask before anything Build does."));
    // Answering is as before.
    ui.press("Allow once");
    assert!(
        ui.messages().iter().any(|m| matches!(
            m,
            Message::Approve { request, reply: PermissionReply::Once } if request == "per_1"
        )),
        "allowed once"
    );
}

/// A plugin tool's approval asking to download `file`, with its facts.
fn download_asked(id: &str, file: &str) -> EventKind {
    EventKind::PermissionAsked(Box::new(Permission {
        message: Some("Asks because the config rule \"comfyui_download_model *\" says ask.".into()),
        save: vec!["*".into()],
        wants: Some("download a model into ComfyUI".into()),
        facts: vec![
            CallFact::new("File", file),
            CallFact::new("Into", "ComfyUI models/text_encoders"),
        ],
        ..approval(id, "comfyui_download_model", &["*"])
    }))
}

#[test]
fn a_scripts_ask_can_be_allowed_for_the_rest_of_the_script() {
    let ui = chatting();
    busy(&ui);
    let downloads = script_call(
        3,
        &[
            ("comfyui.download_model", ToolStatus::Completed),
            ("comfyui.download_model", ToolStatus::Running),
        ],
    );
    ui.send(Message::History(PI_UPDATE.into(), Ok(vec![downloads])));
    let mut asked = download_asked("per_1", "flux2-vae.safetensors");
    if let EventKind::PermissionAsked(permission) = &mut asked {
        permission.call = Some(("msg_a".into(), "call_s".into()));
    }
    ui.send(event(asked, 1.0));
    let card = ui.window.global::<State>().get_approval_card();
    assert!(card.script, "a script asks");
    assert_eq!(
        card.position.as_str(),
        "comfyui.download_model, call 2 in this script"
    );
    assert!(ui.shows("Allow for this script"));
    assert!(
        card.script_note.contains("until the script ends"),
        "{}",
        card.script_note
    );
    ui.press("Allow for this script");
    assert!(
        ui.messages().iter().any(|m| matches!(
            m,
            Message::Approve { request, reply: PermissionReply::Script } if request == "per_1"
        )),
        "allowed for the script"
    );
}

#[test]
fn a_narrow_cards_answers_wrap_inside_it() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    // As narrow as a conversation with a panel open beside it.
    let ui = ui_at(app, (900.0, 900.0));
    busy(&ui);
    let downloads = script_call(3, &[("comfyui.download_model", ToolStatus::Running)]);
    ui.send(Message::History(PI_UPDATE.into(), Ok(vec![downloads])));
    let mut asked = download_asked("per_1", "4x-UltraSharp.pth");
    if let EventKind::PermissionAsked(permission) = &mut asked {
        permission.call = Some(("msg_a".into(), "call_s".into()));
    }
    ui.send(event(asked, 1.0));
    assert!(ui.shows("Allow for this script"), "all five answers");

    let first = ui.button("Allow once");
    let last = ui.button("Deny with a reason…");
    // A note as wide as the card's inside.
    let note = ui
        .find("Allow once lets only this call run; the next one asks again.")
        .into_iter()
        .next()
        .expect("the note under the facts");
    let card_end = note.absolute_position().x + note.size().width;
    assert!(
        last.absolute_position().y > first.absolute_position().y,
        "the last answer goes to a second line"
    );
    assert!(
        last.absolute_position().x + last.size().width <= card_end + 0.5,
        "the last answer ends inside the card: {} > {card_end}",
        last.absolute_position().x + last.size().width
    );
}

#[test]
fn a_shortened_fact_offers_its_whole_value_to_copy() {
    let ui = chatting();
    let url = "https://huggingface.co/a/b/resolve/main/c.safetensors";
    ui.send(event(
        EventKind::PermissionAsked(Box::new(Permission {
            facts: vec![
                CallFact::new("File", "c.safetensors"),
                CallFact {
                    full: Some(url.into()),
                    ..CallFact::new("From", "Hugging Face · a/b · main")
                },
            ],
            ..approval("per_1", "comfyui_download_model", &["*"])
        })),
        1.0,
    ));
    assert!(ui.shows("Hugging Face · a/b · main"));
    assert!(ui.shows("Copy the whole From"), "beside the shortened one");
    assert!(
        !ui.shows("Copy the whole File"),
        "not beside one shown whole"
    );
}

#[test]
fn a_declined_scripts_row_names_the_call_declined() {
    let ui = chatting();
    let mut declined = script_call(3, &[("comfyui.download_model", ToolStatus::Failed)]);
    if let Entry::Tool {
        status,
        failure,
        script: Some(script),
        ..
    } = &mut declined
    {
        *status = ToolStatus::Failed;
        *failure = Some(harlo_core::workspace::Failure::Declined);
        script.calls[0].input = json!({
            "url": "https://huggingface.co/a/b/resolve/main/c.safetensors",
            "filename": "c.safetensors",
        });
    }
    ui.send(Message::History(PI_UPDATE.into(), Ok(vec![declined])));
    assert!(ui.shows("You declined"));
    assert!(ui.shows("comfyui.download_model · c.safetensors"));
}

#[test]
fn the_working_line_says_what_a_file_tool_does() {
    let ui = chatting();
    busy(&ui);
    let writing = Entry::Tool {
        key: harlo_core::timeline::tool_key("msg_a", "call_w"),
        name: "write".into(),
        label: "Write".into(),
        detail: "notes/plan.md".into(),
        status: ToolStatus::Running,
        took: None,
        files: Vec::new(),
        todos: None,
        pictures: Vec::new(),
        error: None,
        command: None,
        script: None,
        answers: Vec::new(),
        failure: None,
    };
    ui.send(Message::History(PI_UPDATE.into(), Ok(vec![writing])));
    assert!(ui.shows("Writing plan.md"), "not \"running Write\"");
}

#[test]
fn the_rule_that_asks_is_said_in_plain_words() {
    let ui = chatting();
    let asks = |id: &str, why: &str| {
        let mut asked = download_asked(id, "c.safetensors");
        if let EventKind::PermissionAsked(permission) = &mut asked {
            permission.message = Some(format!("Asks because {why}."));
        }
        asked
    };
    let rule = || ui.window.global::<State>().get_approval_card().rule;
    let cases = [
        (
            r#"the config rule "comfyui_download_model *" says ask"#,
            "Your harlo.jsonc says to ask each time Build would download a model into ComfyUI.",
        ),
        (
            r#"the comfyui plugin rule "comfyui_download_model *" says ask"#,
            "A setting of the comfyui plugin says to ask each time Build would download a model into ComfyUI.",
        ),
        (
            r#"the session rule "shell git push *" says ask"#,
            r#"This session's rules say to ask for shell on "git push *"."#,
        ),
        // One it can't read is shown as the server said it.
        (
            r#"the odd rule "x *" says ask"#,
            r#"the odd rule "x *" says ask"#,
        ),
    ];
    for (n, (why, shown)) in cases.into_iter().enumerate() {
        let id = format!("per_{n}");
        ui.send(event(
            asks(&id, why),
            1.0 + f64::from(u8::try_from(n).unwrap_or(0)),
        ));
        assert_eq!(rule().as_str(), shown);
        ui.send(event(
            EventKind::PermissionReplied {
                session_id: PI_UPDATE.into(),
                request_id: id,
            },
            2.0,
        ));
    }
}

#[test]
fn a_call_of_its_own_isnt_offered_for_a_script() {
    let ui = chatting();
    ui.send(event(download_asked("per_1", "flux2-vae.safetensors"), 1.0));
    let card = ui.window.global::<State>().get_approval_card();
    assert!(!card.script);
    assert!(card.position.is_empty());
    assert!(!ui.shows("Allow for this script"));
}

#[test]
fn a_waiting_cards_facts_stay_while_more_asks_and_events_arrive() {
    let ui = chatting();
    ui.send(event(download_asked("per_1", "qwen_3_4b.safetensors"), 1.0));
    let card = || ui.window.global::<State>().get_approval_card();
    let facts = card().facts;
    assert!(ui.shows("qwen_3_4b.safetensors"));
    // Calls a script makes side by side ask one after another, and the
    // session goes on: the card shown is still the first one's.
    ui.send(event(download_asked("per_2", "flux2-vae.safetensors"), 2.0));
    busy(&ui);
    ui.send(Message::Tick(demo::now()));
    assert_eq!(card().id.as_str(), "per_1");
    assert_eq!(card().count, 2, "it says another waits");
    // The rows it showed are kept, not made again with each update, so
    // what reads the window (a screen reader, too) always finds them.
    assert!(card().facts == facts, "the same list of facts");
    assert!(ui.shows("qwen_3_4b.safetensors"));
    assert!(
        !ui.shows("flux2-vae.safetensors"),
        "the next one waits its turn"
    );
}

#[test]
fn a_first_send_only_clears_the_draft_it_sent() {
    use harlo::text::Edit;

    for (next, expected) in [("first", ""), ("next draft", "next draft")] {
        let mut app = demo::app();
        let _ = app.update(Message::NewSession(None));
        let _ = app.update(Message::Compose(Edit::at("first", 5)));
        let _ = app.update(Message::Send);
        assert!(app.starting());
        let _ = app.update(Message::Compose(Edit::at(next, next.len())));
        let session = demo::snapshot().sessions.remove(0);
        let _ = app.update(Message::Sent(Ok(Box::new(session))));
        assert_eq!(app.composer.as_str(), expected);
        assert!(!app.is_sending());
    }
}

#[test]
fn a_gateway_timeout_shows_only_until_that_step_starts_replying() {
    let ui = chatting();
    let send = |kind: &str, message: &str, attempt: u64| {
        let event = Event::parse(
            &json!({
                "type": kind,
                "data": {
                    "sessionID": PI_UPDATE, "assistantMessageID": message, "attempt": attempt,
                    "error": {"status": 504, "message": "error code: 504"}
                }
            })
            .to_string(),
        )
        .expect("server event");
        ui.send(Message::Server(Update::Event(event)));
    };
    let second = "The model provider timed out. Retrying automatically… (attempt 2 of 8)";
    let third = "The model provider timed out. Retrying automatically… (attempt 3 of 8)";
    send("session.retry.scheduled", "msg_a", 2);
    assert!(ui.shows(second));
    send("session.retry.scheduled", "msg_a", 3);
    assert!(!ui.shows(second));
    assert!(ui.shows(third));
    send("session.step.first-token", "msg_other", 0);
    assert!(ui.shows(third));
    send("session.step.first-token", "msg_a", 0);
    assert!(!ui.shows(third));
}
