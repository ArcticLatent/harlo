//! Timeline rows built from a session's messages and its live events.

// Rust guideline compliant 2026-10-09

use std::time::Duration;

use harlo_core::server::Delivery;
use harlo_core::server::FileDiff;
use harlo_core::timeline::{
    Change, Compaction, Entry, Live, Todo, TodoStatus, current_todos, entries, summarize,
    tool_detail, tool_label,
};
use harlo_core::workspace::{
    EventKind, Failure, InboxItem, Message, ModelRef, Part, Report, ToolCall, ToolStatus,
};
use serde_json::json;

fn call(name: &str, input: serde_json::Value, took_ms: Option<f64>) -> Part {
    Part::Tool(ToolCall {
        id: format!("call_{name}"),
        name: name.into(),
        status: ToolStatus::Completed,
        input,
        took_ms,
        files: Vec::new(),
        child: None,
        pictures: Vec::new(),
        error: None,
        calls: Vec::new(),
        answers: Vec::new(),
        failure: None,
    })
}

#[test]
fn a_failed_call_keeps_why() {
    let Part::Tool(read) = call("read", json!({"filePath": "src/lexer.rs"}), Some(3.0)) else {
        unreachable!("a tool call")
    };
    let failed = ToolCall {
        status: ToolStatus::Failed,
        error: Some("  File not found: src/lexer.rs\n".into()),
        ..read
    };
    let rows = entries(&[Message::Assistant {
        id: "msg_a".into(),
        agent: "build".into(),
        parts: vec![
            Part::Tool(failed.clone()),
            Part::Tool(ToolCall {
                id: "call_quiet".into(),
                error: Some(" ".into()),
                ..failed
            }),
        ],
        files: Vec::new(),
        model: None,
    }]);
    assert!(matches!(&rows[0], Entry::Tool { error: Some(why), .. }
            if why == "File not found: src/lexer.rs"));
    // A blank reason says nothing, rather than an empty line.
    assert!(matches!(&rows[1], Entry::Tool { error: None, .. }));
}

/// A session with every kind of message, some of which show no row.
fn every_kind() -> Vec<Message> {
    vec![
        Message::User {
            id: "msg_1".into(),
            text: "Fix the port".into(),
            attachments: vec!["a.txt".into()],
            pictures: Vec::new(),
            skills: vec!["browser".into()],
        },
        Message::Assistant {
            id: "msg_2".into(),
            agent: "build".into(),
            parts: vec![
                Part::Reasoning("**Updating README connectivity notes**\n\nThen the rest.".into()),
                call(
                    "edit",
                    json!({ "filePath": "SPEC.md", "oldString": "a", "newString": "b" }),
                    Some(15_000.0),
                ),
                Part::Text("   ".into()),
                call(
                    "bash",
                    json!({ "command": "python3 - <<'PY'\nimport io" }),
                    None,
                ),
                Part::Text("Changed the **port**.".into()),
            ],
            files: Vec::new(),
            model: None,
        },
        Message::Idle {
            id: "msg_3".into(),
            outcome: "succeeded".into(),
            error: None,
        },
        Message::Other {
            id: "msg_4".into(),
            kind: "shell".into(),
        },
        Message::Compaction {
            id: "msg_5".into(),
            status: "completed".into(),
            summary: Some("## Objective".into()),
            error: None,
        },
        Message::Skill {
            id: "msg_6".into(),
            name: "Browser".into(),
        },
        Message::Idle {
            id: "msg_7".into(),
            outcome: "interrupted".into(),
            error: None,
        },
    ]
}

#[test]
fn messages_become_rows_in_order() {
    let rows = entries(&every_kind());
    let keys: Vec<&str> = rows.iter().map(Entry::key).collect();
    assert_eq!(
        keys,
        [
            "msg_1",
            "msg_2/thought/0",
            "msg_2/tool/call_edit",
            "msg_2/tool/call_bash",
            "msg_2/text/1",
            "msg_5",
            "msg_6",
            "msg_7"
        ],
        "blank text, successful ends and unknown kinds are skipped; text counts per kind"
    );
    assert!(matches!(&rows[0], Entry::Prompt { attachments, skills, .. }
            if attachments == &["a.txt"] && skills == &["browser"]));
    assert_eq!(
        rows[2],
        Entry::Tool {
            key: "msg_2/tool/call_edit".into(),
            name: "edit".into(),
            label: "Edit".into(),
            detail: "SPEC.md".into(),
            status: ToolStatus::Completed,
            took: Some(Duration::from_secs(15)),
            files: Vec::new(),
            todos: None,
            pictures: Vec::new(),
            error: None,
            command: None,
            script: None,
            answers: Vec::new(),
            failure: None,
        }
    );
    assert!(
        matches!(&rows[3], Entry::Tool { label, detail, command: Some(whole), took: None, .. }
            if label == "Bash" && detail == "a Python script" && whole.ends_with("import io")),
        "{:?}",
        rows[3]
    );
    assert!(
        matches!(&rows[5], Entry::Compaction { state: Compaction::Done(s), .. } if s == "## Objective")
    );
    assert!(
        matches!(&rows[6], Entry::Note { text, warning: false, .. } if text == "Loaded the Browser skill")
    );
    assert!(matches!(&rows[7], Entry::Stopped { outcome, .. } if outcome == "interrupted"));
}

#[test]
fn thoughts_show_their_first_line() {
    assert_eq!(
        summarize("**Updating README connectivity notes**\n\nThen the rest."),
        "Updating README connectivity notes"
    );
    assert_eq!(summarize("\n\n## Plan\nsteps"), "Plan");
    assert_eq!(summarize("**Planning** the `look`"), "Planning the look");
    assert_eq!(
        summarize("*Checking* snake_case names"),
        "Checking snake_case names"
    );
    assert_eq!(summarize(""), "");
}

#[test]
fn tools_have_readable_labels_and_details() {
    assert_eq!(tool_label("read"), "Read");
    assert_eq!(tool_label("todowrite"), "Todo");
    assert_eq!(tool_label("shell"), "Bash");
    assert_eq!(tool_label("search_sessions"), "Search sessions");
    assert_eq!(tool_label("background_shell"), "Background shell");
    assert_eq!(tool_label("hidden_desktop"), "Hidden desktop");
    // An outside tool says its server and its tool, apart.
    assert_eq!(tool_label("rates_convert"), "rates · convert");
    assert_eq!(
        tool_label("mcp__git_hub__list_issues"),
        "git_hub · list_issues"
    );
    assert_eq!(tool_label("_odd"), "_odd");
    assert_eq!(tool_label(""), "");

    // A search of earlier sessions says its words, or what it read.
    assert_eq!(
        tool_detail(
            "search_sessions",
            &json!({ "query": "cache", "everywhere": true })
        ),
        "cache"
    );
    assert_eq!(
        tool_detail("search_sessions", &json!({ "session": "ses_1" })),
        "ses_1"
    );

    for (call, detail) in [
        (
            json!({ "action": "open", "command": "./app --new\n" }),
            "open ./app --new",
        ),
        (json!({ "action": "click", "ref": 12 }), "click 12"),
        (json!({ "action": "click", "x": 4, "y": 5 }), "click"),
        (json!({ "action": "keys", "text": "ctrl+s" }), "keys ctrl+s"),
        (json!({ "action": "scroll", "text": "up" }), "scroll up"),
        (json!({ "action": "picture" }), "picture"),
    ] {
        assert_eq!(tool_detail("hidden_desktop", &call), detail);
    }
    assert_eq!(
        tool_detail("grep", &json!({ "pattern": "fn main" })),
        "fn main"
    );
    assert_eq!(
        tool_detail("read", &json!({ "filePath": "/a/b.rs" })),
        "/a/b.rs"
    );
    assert_eq!(
        tool_detail(
            "todowrite",
            &json!({ "todos": [
                { "content": "a", "status": "completed" },
                { "content": "b", "status": "in_progress" },
                { "content": "c", "status": "pending" },
                { "content": "d", "status": "cancelled" },
            ] })
        ),
        "1 of 3 done",
        "a dropped item counts for neither"
    );
    assert_eq!(
        tool_detail("todowrite", &json!({ "todos": [] })),
        "Cleared the list"
    );
    assert_eq!(
        tool_detail("mystery", &json!({ "n": 1, "what": "this" })),
        "this"
    );
    assert_eq!(tool_detail("mystery", &json!({})), "");
}

#[test]
fn long_details_are_shortened() {
    let long = "x".repeat(300);
    let rows = entries(&[Message::Assistant {
        id: "m".into(),
        agent: "build".into(),
        parts: vec![call("bash", json!({ "command": long }), None)],
        files: Vec::new(),
        model: None,
    }]);
    let Entry::Tool { detail, .. } = &rows[0] else {
        panic!("a tool row: {rows:?}");
    };
    assert_eq!(detail.chars().count(), 121);
    assert!(detail.ends_with('…'));
}

#[test]
fn a_script_written_out_in_a_command_is_named_for_what_it_is() {
    let said = |command: &str| tool_detail("shell", &json!({ "command": command }));
    for (command, words) in [
        ("python3 - <<'PY'\nprint(1)\nPY", "a Python script"),
        (
            "cd app && PYTHONPATH=. python3.15 <<EOF\n1\nEOF",
            "a Python script",
        ),
        ("node -e '\nlet a = 1\n'", "a JavaScript script"),
        ("bash -lc '\nls\n'", "a shell script"),
        // What follows is a file's words, or a script's input.
        ("cat > a.py <<'PY'\n1\nPY", "cat > a.py <<'PY' …"),
        ("python3 run.py <<EOF\n1\nEOF", "python3 run.py <<EOF …"),
        ("python3 -c 'print(1)'", "python3 -c 'print(1)'"),
        ("ls\npwd", "ls …"),
    ] {
        assert_eq!(said(command), words, "{command}");
    }
}

fn session(kind: impl FnOnce(String) -> EventKind) -> EventKind {
    kind("ses_1".into())
}

/// The streamed Glob call's row, as it stands at each step.
fn glob(status: ToolStatus, detail: &str, took_ms: Option<u64>) -> Change {
    Change::Put(Entry::Tool {
        key: "msg_a/tool/call_1".into(),
        name: "glob".into(),
        label: "Find files".into(),
        detail: detail.into(),
        status,
        took: took_ms.map(Duration::from_millis),
        files: Vec::new(),
        todos: None,
        pictures: Vec::new(),
        error: None,
        command: None,
        script: None,
        answers: Vec::new(),
        failure: None,
    })
}

/// A run's events, as they arrive: a delivered prompt, a thought, a tool call and an answer.
fn stream() -> Vec<(EventKind, f64)> {
    let mut events = Vec::new();
    let mut at = |kind: EventKind, time: f64| events.push((kind, time));
    at(
        session(|session_id| EventKind::InboxAdded {
            session_id,
            item: InboxItem {
                id: "msg_u".into(),
                kind: "user".into(),
                text: Some("Look around".into()),
                attachments: vec!["shot.png".into()],
                pictures: Vec::new(),
                skills: Vec::new(),
                delivery: Delivery::Queue,
            },
        }),
        0.0,
    );
    at(
        session(|session_id| EventKind::InboxRemoved {
            session_id,
            item_id: "msg_u".into(),
            delivered: true,
            message_id: None,
        }),
        1.0,
    );
    for (delta, ordinal) in [("Check", 0), ("ing", 0)] {
        at(
            session(|session_id| EventKind::ReasoningDelta {
                session_id,
                message_id: "msg_a".into(),
                ordinal,
                delta: delta.into(),
            }),
            2.0,
        );
    }
    at(
        session(|session_id| EventKind::ToolStarted {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            name: "glob".into(),
        }),
        1_000.0,
    );
    at(
        session(|session_id| EventKind::ToolCalled {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            input: json!({ "pattern": "*.txt" }),
        }),
        1_100.0,
    );
    at(
        session(|session_id| EventKind::ToolEnded {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            failed: false,
            error: None,
            files: Vec::new(),
            child: None,
            pictures: Vec::new(),
            answers: Vec::new(),
            failure: None,
        }),
        3_500.0,
    );
    at(
        session(|session_id| EventKind::TextDelta {
            session_id,
            message_id: "msg_b".into(),
            ordinal: 0,
            delta: "Found it.".into(),
        }),
        3_600.0,
    );
    at(
        session(|session_id| EventKind::Done {
            session_id,
            outcome: "succeeded".into(),
        }),
        3_700.0,
    );

    events
}

#[test]
fn live_events_build_the_same_rows_as_the_history() {
    let mut live = Live::new();
    let changes: Vec<Change> = stream()
        .iter()
        .flat_map(|(kind, time)| live.apply(kind, *time))
        .collect();
    assert_eq!(
        changes,
        [
            Change::Put(Entry::Prompt {
                key: "msg_u".into(),
                text: "Look around".into(),
                attachments: vec!["shot.png".into()],
                pictures: Vec::new(),
                skills: Vec::new(),
                agent: None,
                model: None,
            }),
            Change::Extend {
                key: "msg_a/thought/0".into(),
                thought: true,
                delta: "Check".into(),
            },
            Change::Extend {
                key: "msg_a/thought/0".into(),
                thought: true,
                delta: "ing".into(),
            },
            glob(ToolStatus::Streaming, "", None),
            glob(ToolStatus::Running, "*.txt", None),
            glob(ToolStatus::Completed, "*.txt", Some(2_500)),
            Change::Extend {
                key: "msg_b/text/0".into(),
                thought: false,
                delta: "Found it.".into(),
            },
            Change::Reload,
        ]
    );
}

#[test]
fn a_delivered_server_note_never_becomes_a_user_prompt() {
    let mut live = Live::new();
    let item = InboxItem {
        id: "job_result".into(),
        kind: "synthetic".into(),
        text: Some("<background-result kind=\"shell\">log</background-result>".into()),
        attachments: Vec::new(),
        pictures: Vec::new(),
        skills: Vec::new(),
        delivery: Delivery::Steer,
    };
    let added = session(|session_id| EventKind::InboxAdded { session_id, item });
    assert_eq!(live.apply(&added, 0.0), Vec::<Change>::new());
    let delivered = session(|session_id| EventKind::InboxRemoved {
        session_id,
        item_id: "job_result".into(),
        delivered: true,
        message_id: None,
    });
    assert_eq!(live.apply(&delivered, 1.0), [Change::Reload]);
}

#[test]
fn a_delivered_prompt_is_kept_under_its_new_id() {
    let mut live = Live::new();
    let item = InboxItem {
        id: "msg_was".into(),
        kind: "user".into(),
        text: Some("And the docs".into()),
        attachments: Vec::new(),
        pictures: Vec::new(),
        skills: Vec::new(),
        delivery: Delivery::Queue,
    };
    live.apply(
        &session(|session_id| EventKind::InboxAdded { session_id, item }),
        0.0,
    );
    let changes = live.apply(
        &session(|session_id| EventKind::InboxRemoved {
            session_id,
            item_id: "msg_was".into(),
            delivered: true,
            message_id: Some("msg_now".into()),
        }),
        1.0,
    );
    let [Change::Remove(gone), Change::Put(prompt)] = changes.as_slice() else {
        panic!("the row as sent goes, the delivered one comes: {changes:?}");
    };
    assert_eq!(gone, "msg_was");
    assert_eq!(prompt.key(), "msg_now");
}

#[test]
fn events_it_cannot_place_ask_for_a_reload() {
    let mut live = Live::new();
    // A prompt delivered before this reducer saw it queued.
    let changes = live.apply(
        &session(|session_id| EventKind::InboxRemoved {
            session_id,
            item_id: "msg_old".into(),
            delivered: true,
            message_id: None,
        }),
        0.0,
    );
    assert_eq!(changes, [Change::Reload]);
    // A tool that ended without being seen to start.
    let changes = live.apply(
        &session(|session_id| EventKind::ToolEnded {
            session_id,
            message_id: "m".into(),
            call_id: "c".into(),
            failed: true,
            error: Some("boom".into()),
            files: Vec::new(),
            child: None,
            pictures: Vec::new(),
            answers: Vec::new(),
            failure: None,
        }),
        0.0,
    );
    assert_eq!(changes, [Change::Reload]);
    // A cancelled prompt changes nothing.
    let changes = live.apply(
        &session(|session_id| EventKind::InboxRemoved {
            session_id,
            item_id: "msg_x".into(),
            delivered: false,
            message_id: None,
        }),
        0.0,
    );
    assert_eq!(changes, [] as [harlo_core::timeline::Change; 0]);
}

#[test]
fn compaction_and_retries_show_as_rows() {
    let mut live = Live::new();
    let started = live.apply(
        &session(|session_id| EventKind::CompactionStarted { session_id }),
        0.0,
    );
    let ended = live.apply(
        &session(|session_id| EventKind::CompactionEnded {
            session_id,
            summary: "## Objective".into(),
        }),
        0.0,
    );
    assert!(
        matches!(&*started, [Change::Put(Entry::Compaction { state: Compaction::Running, key })] if key == "ses_1/compaction")
    );
    assert!(
        matches!(&*ended, [Change::Put(Entry::Compaction { state: Compaction::Done(s), .. })] if s == "## Objective")
    );

    let retry = live.apply(
        &session(|session_id| EventKind::RetryScheduled {
            session_id,
            message_id: "msg_1".into(),
            status: Some(429),
            max_attempts: 8,
            attempt: 2,
            at: 0.0,
            error: "rate limited".into(),
        }),
        0.0,
    );
    assert!(
        matches!(&*retry, [Change::Put(Entry::Note { text, warning: true, .. })]
        if text == "Retrying (attempt 2): rate limited")
    );
}

fn files_of(entry: &Entry) -> Vec<(String, u64, u64)> {
    match entry {
        Entry::Tool { files, .. } => files
            .iter()
            .map(|f| (f.file.clone(), f.additions, f.deletions))
            .collect(),
        other => panic!("not a tool row: {other:?}"),
    }
}

#[test]
fn edits_and_writes_carry_their_changes() {
    let edit = FileDiff {
        file: "a.txt".into(),
        patch: "@@ -1 +1 @@\n-alpha\n+ALPHA\n".into(),
        additions: 1,
        deletions: 1,
        status: "modified".into(),
    };
    let stored = Part::Tool(ToolCall {
        files: vec![edit.clone()],
        child: None,
        ..match call("edit", json!({ "path": "a.txt" }), Some(5.0)) {
            Part::Tool(call) => call,
            _ => unreachable!("a tool call"),
        }
    });
    let messages = vec![Message::Assistant {
        id: "msg_1".into(),
        agent: "build".into(),
        parts: vec![
            stored,
            call(
                "write",
                json!({ "path": "new.txt", "content": "one\ntwo\n" }),
                Some(5.0),
            ),
        ],
        files: Vec::new(),
        model: None,
    }];
    let rows = entries(&messages);
    assert_eq!(files_of(&rows[0]), [("a.txt".to_owned(), 1, 1)]);
    assert_eq!(files_of(&rows[1]), [("new.txt".to_owned(), 2, 0)]);

    // Live, the edit's patch comes with the success; a write's from its input.
    let mut live = Live::new();
    for (call_id, name, input, files) in [
        ("c1", "edit", json!({ "path": "a.txt" }), vec![edit]),
        (
            "c2",
            "write",
            json!({ "path": "new.txt", "content": "x\n" }),
            Vec::new(),
        ),
    ] {
        let _ = live.apply(
            &session(|session_id| EventKind::ToolStarted {
                session_id,
                message_id: "m".into(),
                call_id: call_id.into(),
                name: name.into(),
            }),
            0.0,
        );
        let called = live.apply(
            &session(|session_id| EventKind::ToolCalled {
                session_id,
                message_id: "m".into(),
                call_id: call_id.into(),
                input,
            }),
            1.0,
        );
        let [Change::Put(running)] = called.as_slice() else {
            panic!("{called:?}");
        };
        assert!(files_of(running).is_empty(), "nothing shown while it runs");
        let ended = live.apply(
            &session(|session_id| EventKind::ToolEnded {
                session_id,
                message_id: "m".into(),
                call_id: call_id.into(),
                failed: false,
                error: None,
                files,
                child: None,
                pictures: Vec::new(),
                answers: Vec::new(),
                failure: None,
            }),
            2.0,
        );
        let [Change::Put(done)] = ended.as_slice() else {
            panic!("{ended:?}");
        };
        assert_eq!(files_of(done).len(), 1, "{done:?}");
    }
}

fn report(child: &str) -> Report {
    Report {
        child: child.into(),
        agent: "Explore".into(),
        task: "Find the docs".into(),
        state: "completed".into(),
        text: "Found them.".into(),
    }
}

#[test]
fn handing_work_to_a_subagent_is_a_card_and_its_report_a_row() {
    let input = json!({ "agent": "explore", "description": "Find the docs", "prompt": "Look." });
    let rows = entries(&[
        Message::Assistant {
            id: "msg_a".into(),
            agent: "build".into(),
            parts: vec![Part::Tool(ToolCall {
                child: Some("ses_child".into()),
                ..match call("subagent", input.clone(), Some(5.0)) {
                    Part::Tool(call) => call,
                    _ => unreachable!("a tool call"),
                }
            })],
            files: Vec::new(),
            model: None,
        },
        Message::Report {
            id: "msg_r".into(),
            report: report("ses_child"),
        },
    ]);
    assert_eq!(
        rows,
        [
            Entry::Subagent {
                key: "msg_a/tool/call_subagent".into(),
                agent: "explore".into(),
                task: "Find the docs".into(),
                child: Some("ses_child".into()),
                status: ToolStatus::Completed,
            },
            Entry::Report {
                key: "msg_r".into(),
                report: report("ses_child"),
            },
        ]
    );
}

#[test]
fn a_follow_up_names_the_child_it_goes_to() {
    let input = json!({
        "agent": "explore",
        "description": "Look again",
        "prompt": "And the tests?",
        "sessionID": "ses_child",
    });
    let rows = entries(&[Message::Assistant {
        id: "msg_a".into(),
        agent: "build".into(),
        parts: vec![call("subagent", input, None)],
        files: Vec::new(),
        model: None,
    }]);
    assert!(
        matches!(rows.as_slice(), [Entry::Subagent { child: Some(c), .. }] if c == "ses_child"),
        "{rows:?}"
    );
}

#[test]
fn a_live_subagent_call_and_report_need_no_reload() {
    let mut live = Live::new();
    let _ = live.apply(
        &session(|session_id| EventKind::ToolStarted {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            name: "subagent".into(),
        }),
        1.0,
    );
    let _ = live.apply(
        &session(|session_id| EventKind::ToolCalled {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            input: json!({ "agent": "explore", "description": "Find the docs", "prompt": "Look." }),
        }),
        2.0,
    );
    let ended = live.apply(
        &session(|session_id| EventKind::ToolEnded {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            failed: false,
            error: None,
            files: Vec::new(),
            child: Some("ses_child".into()),
            pictures: Vec::new(),
            answers: Vec::new(),
            failure: None,
        }),
        3.0,
    );
    assert_eq!(
        ended,
        [Change::Put(Entry::Subagent {
            key: "msg_a/tool/call_1".into(),
            agent: "explore".into(),
            task: "Find the docs".into(),
            child: Some("ses_child".into()),
            status: ToolStatus::Completed,
        })]
    );
    let reported = live.apply(
        &session(|session_id| EventKind::SubagentReported {
            session_id,
            id: "msg_r".into(),
            report: report("ses_child"),
        }),
        4.0,
    );
    assert_eq!(
        reported,
        [Change::Put(Entry::Report {
            key: "msg_r".into(),
            report: report("ses_child"),
        })]
    );
    // The agent reading it later changes nothing on screen.
    let read = live.apply(
        &session(|session_id| EventKind::InboxRemoved {
            session_id,
            item_id: "msg_r".into(),
            delivered: true,
            message_id: None,
        }),
        5.0,
    );
    assert!(read.is_empty(), "{read:?}");
}

#[test]
fn a_report_that_waited_is_shown_once_under_its_new_id() {
    let mut live = Live::new();
    live.apply(
        &session(|session_id| EventKind::SubagentReported {
            session_id,
            id: "msg_was".into(),
            report: report("ses_child"),
        }),
        0.0,
    );
    let changes = live.apply(
        &session(|session_id| EventKind::InboxRemoved {
            session_id,
            item_id: "msg_was".into(),
            delivered: true,
            message_id: Some("msg_now".into()),
        }),
        1.0,
    );
    assert_eq!(changes, [Change::Remove("msg_was".into()), Change::Reload]);
}

fn todos(items: &[(&str, &str)]) -> serde_json::Value {
    let items: Vec<_> = items
        .iter()
        .map(|(content, status)| json!({ "content": content, "status": status }))
        .collect();
    json!({ "todos": items })
}

#[test]
fn the_todo_list_is_the_last_one_written() {
    let first = call(
        "todowrite",
        todos(&[("Read the spec", "in_progress"), ("Write it", "pending")]),
        Some(1.0),
    );
    let Part::Tool(second) = call(
        "todowrite",
        todos(&[
            ("Read the spec", "completed"),
            ("Write it", "in_progress"),
            ("Ship it", "someday"),
        ]),
        Some(1.0),
    ) else {
        unreachable!("a tool call")
    };
    let failed = ToolCall {
        id: "call_failed".into(),
        status: ToolStatus::Failed,
        input: todos(&[]),
        ..second.clone()
    };
    let rows = entries(&[Message::Assistant {
        id: "msg_a".into(),
        agent: "build".into(),
        parts: vec![
            first,
            Part::Tool(ToolCall {
                id: "call_second".into(),
                ..second
            }),
            Part::Tool(failed),
        ],
        files: Vec::new(),
        model: None,
    }]);
    assert_eq!(
        current_todos(&rows),
        Some(
            [
                Todo {
                    content: "Read the spec".into(),
                    status: TodoStatus::Completed,
                },
                Todo {
                    content: "Write it".into(),
                    status: TodoStatus::InProgress,
                },
            ]
            .as_slice()
        ),
        "a failed call doesn't count, nor does an unknown status"
    );
    assert_eq!(current_todos(&rows[..0]), None, "none written yet");
}

#[test]
fn a_live_todo_call_shows_its_list_once_its_arguments_arrive() {
    let mut live = Live::new();
    let started = live.apply(
        &session(|session_id| EventKind::ToolStarted {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            name: "todowrite".into(),
        }),
        1.0,
    );
    let rows: Vec<Entry> = started
        .into_iter()
        .filter_map(|c| match c {
            Change::Put(entry) => Some(entry),
            _ => None,
        })
        .collect();
    assert_eq!(current_todos(&rows), None, "still streaming");
    let called = live.apply(
        &session(|session_id| EventKind::ToolCalled {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            input: todos(&[("Plan", "in_progress")]),
        }),
        2.0,
    );
    let [Change::Put(entry)] = called.as_slice() else {
        panic!("one row: {called:?}")
    };
    assert_eq!(
        current_todos([entry]).map(<[Todo]>::len),
        Some(1),
        "shown while it runs"
    );
}

/// A prompt is answered by the agent of the first step after it.
#[test]
fn a_prompt_names_the_agent_that_answered_it() {
    let user = |id: &str| Message::User {
        id: id.into(),
        text: "Go".into(),
        attachments: Vec::new(),
        pictures: Vec::new(),
        skills: Vec::new(),
    };
    let step = |id: &str, agent: &str| Message::Assistant {
        id: id.into(),
        agent: agent.into(),
        parts: vec![Part::Text("Done".into())],
        files: Vec::new(),
        model: None,
    };
    let rows = entries(&[
        user("msg_1"),
        step("msg_2", "plan"),
        step("msg_3", "build"),
        user("msg_4"),
    ]);
    let agents: Vec<Option<&str>> = rows
        .iter()
        .filter_map(|row| match row {
            Entry::Prompt { agent, .. } => Some(agent.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(agents, [Some("plan"), None]);
}

fn script_call(tool: &str, status: ToolStatus) -> harlo_core::server::ScriptCall {
    harlo_core::server::ScriptCall {
        tool: tool.into(),
        status,
        input: json!({ "path": "src/main.rs" }),
        progress: None,
        view: None,
    }
}

#[test]
fn a_scripts_row_says_what_it_is_for_or_what_it_called() {
    use harlo_core::timeline::Script;
    let script = |code: &str, tools: &[&str]| Script {
        code: code.to_owned(),
        calls: tools
            .iter()
            .map(|tool| script_call(tool, ToolStatus::Completed))
            .collect(),
    };
    // Its own comment says it best.
    let told = script("// Gather the logs\nreturn 1;", &["read"]);
    assert_eq!(told.title("Gather the logs", false), "Gather the logs");
    // Without one, the tools it called, counted, in the order it met them.
    let bare = script("return await all();", &["read", "grep", "read", "read"]);
    assert_eq!(bare.title("return await all();", false), "read ×3, grep");
    // One that called nothing keeps its line, unless it failed: the reason
    // under the row says more than code does.
    let alone = script("return 6 * 7;", &[]);
    assert_eq!(alone.title("return 6 * 7;", false), "return 6 * 7;");
    assert_eq!(alone.title("return 6 * 7;", true), "");
    // A schedule made says its name and when, from what the call was given.
    let mut made = script(
        "return await tools.automation.create(a);",
        &["automation.create"],
    );
    made.calls[0].input = json!({
        "name": "Morning tests",
        "trigger": { "type": "cron", "cron": "0 9 * * 1-5" },
    });
    assert_eq!(
        made.title("return await…", false),
        "Scheduled “Morning tests” · weekdays at 09:00"
    );
    made.calls[0].input =
        json!({ "name": "Tidy", "trigger": { "type": "every", "every": "2 hours" } });
    assert_eq!(made.title("", false), "Scheduled “Tidy” · every 2 hours");
    // An earlier server didn't say what the call was given.
    made.calls[0].input = serde_json::Value::Null;
    assert_eq!(made.title("", false), "Made a schedule");
    let both = script("…", &["automation.list", "automation.delete"]);
    assert_eq!(
        both.title("", false),
        "Looked at the schedules · Deleted a schedule"
    );
    // Words only when every call has them.
    let mixed = script("…", &["automation.list", "read"]);
    assert_eq!(mixed.title("", false), "automation.list, read");
}

#[test]
fn a_script_shows_its_code_its_calls_and_what_it_changed() {
    let code = "\n// Read both files at once\nconst [a, b] = await Promise.all([\n  tools.fs.read({ path: \"a\" }),\n  tools.fs.read({ path: \"b\" }),\n]);\nreturn a + b;\n";
    let Part::Tool(base) = call("execute", json!({ "code": code }), Some(40.0)) else {
        unreachable!("a tool call")
    };
    let failed = ToolCall {
        status: ToolStatus::Failed,
        error: Some("b: not found".into()),
        files: vec![FileDiff {
            file: "a".into(),
            patch: "@@ -1 +1 @@\n-x\n+y\n".into(),
            additions: 1,
            deletions: 1,
            status: "modified".into(),
        }],
        calls: vec![
            script_call("fs.read", ToolStatus::Completed),
            script_call("fs.read", ToolStatus::Failed),
        ],
        ..base
    };
    let rows = entries(&[Message::Assistant {
        id: "msg_a".into(),
        agent: "build".into(),
        parts: vec![Part::Tool(failed)],
        files: Vec::new(),
        model: None,
    }]);
    let Entry::Tool {
        label,
        detail,
        script: Some(script),
        files,
        ..
    } = &rows[0]
    else {
        panic!("a script row: {rows:?}")
    };
    assert_eq!(label, "Script");
    // Its first comment says what it's for.
    assert_eq!(detail, "Read both files at once");
    assert!(script.code.starts_with("// Read both"), "{script:?}");
    assert!(
        script.code.ends_with("return a + b;"),
        "trimmed: {script:?}"
    );
    assert_eq!(script.calls.len(), 2);
    assert_eq!(script.calls[1].status, ToolStatus::Failed);
    // A failed script's changes still happened, so they show.
    assert_eq!(files.len(), 1);

    // Without a comment, its first line.
    assert_eq!(
        tool_detail("execute", &json!({ "code": "\n  return 1;" })),
        "return 1;"
    );
    assert_eq!(
        harlo_core::timeline::call_detail(&json!({ "path": "src/main.rs", "x": 1 })),
        "src/main.rs"
    );
    assert_eq!(
        harlo_core::timeline::call_detail(&json!({ "n": 1 })),
        "{\"n\":1}"
    );
    // A download names its file, not the long address it comes from.
    assert_eq!(
        harlo_core::timeline::call_detail(&json!({
            "url": "https://huggingface.co/a/b/resolve/main/c.safetensors",
            "filename": "c.safetensors",
        })),
        "c.safetensors"
    );
}

#[test]
fn a_running_script_shows_its_calls_and_files_as_they_come() {
    let mut live = Live::new();
    let started = live.apply(
        &session(|session_id| EventKind::ToolStarted {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            name: "execute".into(),
        }),
        1_000.0,
    );
    assert!(matches!(&*started, [Change::Put(Entry::Tool { label, .. })] if label == "Script"));
    live.apply(
        &session(|session_id| EventKind::ToolCalled {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            input: json!({ "code": "return await tools.fs.read({});" }),
        }),
        1_100.0,
    );
    let diff = FileDiff {
        file: "notes.md".into(),
        patch: "@@ -0,0 +1 @@\n+hi\n".into(),
        additions: 1,
        deletions: 0,
        status: "added".into(),
    };
    let progress = live.apply(
        &session(|session_id| EventKind::ToolProgress {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            files: vec![diff.clone()],
            calls: vec![script_call("fs.read", ToolStatus::Running)],
        }),
        1_200.0,
    );
    let [
        Change::Put(Entry::Tool {
            status,
            files,
            script: Some(script),
            ..
        }),
    ] = &*progress
    else {
        panic!("one row: {progress:?}")
    };
    assert_eq!(*status, ToolStatus::Running);
    assert_eq!(script.calls[0].status, ToolStatus::Running);
    assert_eq!(files, &vec![diff]);
    assert_eq!(script.code, "return await tools.fs.read({});");

    // The end shows the calls so far, then reads the stored result for
    // the last ones.
    let ended = live.apply(
        &session(|session_id| EventKind::ToolEnded {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_1".into(),
            failed: false,
            error: None,
            files: Vec::new(),
            child: None,
            pictures: Vec::new(),
            answers: Vec::new(),
            failure: None,
        }),
        1_500.0,
    );
    assert!(
        matches!(&*ended, [Change::Put(Entry::Tool { script: Some(script), status: ToolStatus::Completed, .. }), Change::Reload]
            if script.calls.len() == 1),
        "{ended:?}"
    );

    // Progress for a call it never saw start waits for the reload.
    let stray = live.apply(
        &session(|session_id| EventKind::ToolProgress {
            session_id,
            message_id: "msg_a".into(),
            call_id: "call_9".into(),
            files: Vec::new(),
            calls: Vec::new(),
        }),
        1_600.0,
    );
    assert_eq!(stray, [] as [harlo_core::timeline::Change; 0]);
}

fn step(id: &str, model: &str, parts: Vec<Part>) -> Message {
    Message::Assistant {
        id: id.into(),
        agent: "build".into(),
        model: Some(ModelRef {
            provider_id: "openai".into(),
            id: model.into(),
            variant: None,
        }),
        parts,
        files: Vec::new(),
    }
}

#[test]
fn a_step_by_another_model_is_marked() {
    let say = |text: &str| vec![Part::Text(text.into())];
    let rows = entries(&[
        step("msg_1", "gpt", say("one")),
        step("msg_2", "gpt", say("two")),
        step("msg_3", "opus", say("three")),
    ]);
    let keys: Vec<&str> = rows.iter().map(Entry::key).collect();
    assert_eq!(
        keys,
        [
            "msg_1/text/0",
            "msg_2/text/0",
            "msg_3/model",
            "msg_3/text/0"
        ]
    );
    assert!(matches!(&rows[2], Entry::Model { model, .. } if model.id == "opus"));

    // Live, the first step by another model than the history's last is too.
    let mut live = Live::new();
    live.answered_by(
        harlo_core::timeline::last_model(&[step("msg_1", "gpt", say("one"))]).cloned(),
    );
    let started = |message: &str, model: &str| {
        session(|session_id| EventKind::StepStarted {
            session_id,
            message_id: message.into(),
            agent: Some("build".into()),
            model: Some(ModelRef {
                provider_id: "openai".into(),
                id: model.into(),
                variant: None,
            }),
        })
    };
    assert_eq!(
        live.apply(&started("msg_2", "gpt"), 0.0),
        [] as [harlo_core::timeline::Change; 0]
    );
    let changed = live.apply(&started("msg_3", "opus"), 0.0);
    assert!(
        matches!(&*changed, [Change::Put(Entry::Model { key, .. })] if key == "msg_3/model"),
        "{changed:?}"
    );
    assert_eq!(
        live.apply(&started("msg_4", "opus"), 0.0),
        [] as [harlo_core::timeline::Change; 0]
    );
}

#[test]
fn claude_codes_own_tools_are_the_same_tools() {
    assert_eq!(tool_label("WebFetch"), "Fetch");
    assert_eq!(tool_label("Grep"), "Search in files");
    assert_eq!(
        tool_detail("Read", &json!({ "file_path": "src/lexer.rs" })),
        "src/lexer.rs"
    );
    assert_eq!(
        tool_detail(
            "question",
            &json!({ "questions": [{ "question": "Which unit?", "options": [] }] })
        ),
        "Which unit?"
    );
    // Claude Code's own question tool is a question like Harlo's.
    let asked = json!({ "questions": [{ "question": "Which unit?", "options": [] }] });
    assert_eq!(tool_detail("AskUserQuestion", &asked), "Which unit?");
    assert_eq!(tool_label("AskUserQuestion"), "Question");
}

#[test]
fn a_tool_lookup_is_left_out() {
    let rows = entries(&[step(
        "msg_1",
        "opus",
        vec![
            call(
                "ToolSearch",
                json!({ "query": "select:mcp__harlo__subagent" }),
                None,
            ),
            call("read", json!({ "path": "a.rs" }), None),
        ],
    )]);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(matches!(&rows[0], Entry::Tool { name, .. } if name == "read"));

    // Its live events change nothing, and ask for no reload.
    let mut live = Live::new();
    let changes = [
        session(|session_id| EventKind::ToolStarted {
            session_id,
            message_id: "m".into(),
            call_id: "c".into(),
            name: "ToolSearch".into(),
        }),
        session(|session_id| EventKind::ToolCalled {
            session_id,
            message_id: "m".into(),
            call_id: "c".into(),
            input: json!({ "query": "select:mcp__harlo__subagent" }),
        }),
        session(|session_id| EventKind::ToolEnded {
            session_id,
            message_id: "m".into(),
            call_id: "c".into(),
            failed: false,
            error: None,
            failure: None,
            answers: Vec::new(),
            files: Vec::new(),
            child: None,
            pictures: Vec::new(),
        }),
    ]
    .map(|event| live.apply(&event, 0.0));
    assert!(changes.iter().all(Vec::is_empty), "{changes:?}");
}

#[test]
fn a_call_the_person_decided_on_is_told_from_the_rest() {
    let ended = |failure: Option<Failure>, answers: &[&str]| {
        let Part::Tool(call) = call("bash", json!({ "command": "git log" }), None) else {
            unreachable!("a tool call");
        };
        let rows = entries(&[step(
            "msg_1",
            "gpt",
            vec![Part::Tool(ToolCall {
                status: if failure.is_some() {
                    ToolStatus::Failed
                } else {
                    ToolStatus::Completed
                },
                failure,
                answers: answers.iter().map(|a| (*a).to_owned()).collect(),
                ..call
            })],
        )]);
        rows[0].is_decision()
    };
    assert!(!ended(None, &[]), "a call that went well");
    assert!(ended(None, &["Feet"]), "an answer");
    assert!(ended(Some(Failure::Declined), &[]));
    assert!(ended(Some(Failure::Denied), &[]));
    assert!(!ended(Some(Failure::Tool), &[]), "the agent's to sort out");
    assert!(!ended(Some(Failure::Skipped), &[]), "it never ran");
}

#[test]
fn a_running_calls_progress_is_said_until_it_ends() {
    use harlo_core::timeline::Script;
    let mut running = script_call("comfyui.job", ToolStatus::Running);
    running.progress = Some("node 3: 8/20".to_owned());
    let mut script = Script {
        code: "return await tools.comfyui.job({})".to_owned(),
        calls: vec![script_call("read", ToolStatus::Completed), running],
    };
    assert_eq!(
        script.progress().as_deref(),
        Some("comfyui.job · node 3: 8/20")
    );
    script.calls[1].status = ToolStatus::Completed;
    assert_eq!(script.progress(), None);
    script.calls[1].status = ToolStatus::Running;
    script.calls[1].progress = None;
    assert_eq!(script.progress(), None);
}

#[test]
fn a_script_whose_calls_drew_pictures_or_videos_shows_media() {
    use harlo_core::server::{CallView, View, ViewPart, ViewPicture};
    let drawn = |parts: Vec<ViewPart>| {
        let mut made = script_call("comfyui.fetch_outputs", ToolStatus::Completed);
        made.view = Some(CallView {
            plugin: "comfyui".into(),
            view: View { parts },
        });
        made
    };
    let picture = ViewPicture {
        src: "http://127.0.0.1:8188/view?filename=cabin.png".into(),
        alt: Some("cabin.png".into()),
        action: None,
    };
    let video = ViewPart::from_json(&json!({ "type": "video", "src": "lake.mp4" }))
        .expect("a video part with a source");
    let row = |calls| {
        let Part::Tool(base) = call("execute", json!({ "code": "return 1;" }), Some(10.0)) else {
            unreachable!("a tool call")
        };
        entries(&[Message::Assistant {
            id: "msg_a".into(),
            agent: "build".into(),
            parts: vec![Part::Tool(ToolCall { calls, ..base })],
            files: Vec::new(),
            model: None,
        }])
        .remove(0)
    };
    // A picture, deep in a section, or a video: what the script made.
    let nested = ViewPart::Section {
        title: Some("Job".into()),
        children: vec![ViewPart::Stack(vec![ViewPart::Image(picture.clone())])],
    };
    assert!(row(vec![drawn(vec![nested])]).shows_media());
    assert!(row(vec![drawn(vec![ViewPart::Gallery(vec![picture])])]).shows_media());
    assert!(row(vec![drawn(vec![video])]).shows_media());
    // Words alone, or no view, are nothing to look at.
    let words = ViewPart::Badge {
        text: "Done".into(),
        tone: harlo_core::server::Tone::Good,
    };
    assert!(!row(vec![drawn(vec![words])]).shows_media());
    assert!(
        !row(vec![script_call(
            "comfyui.search_models",
            ToolStatus::Completed
        )])
        .shows_media()
    );
}

#[test]
fn a_retry_uses_the_servers_limit_and_never_hides_a_final_failure() {
    let mut live = Live::new();
    let retry = session(|session_id| EventKind::RetryScheduled {
        session_id,
        message_id: "msg_1".into(),
        attempt: 3,
        max_attempts: 4,
        status: Some(504),
        at: 0.0,
        error: "upstream response".into(),
    });
    assert!(
        matches!(live.apply(&retry, 0.0).as_slice(), [Change::Put(Entry::Note { text, .. })]
        if text == "The model provider timed out. Retrying automatically… (attempt 3 of 4)")
    );
    let failed = session(|session_id| EventKind::StepFailed {
        session_id,
        message_id: "msg_1".into(),
        error: "final error".into(),
    });
    assert!(matches!(live.apply(&failed, 1.0).as_slice(),
        [Change::Remove(key), Change::Put(Entry::Note { text, warning: true, .. })]
        if key == "ses_1/retry" && text.contains("final error")));
    let _ = live.apply(&retry, 2.0);
    let stopped = session(|session_id| EventKind::Done {
        session_id,
        outcome: "interrupted".into(),
    });
    assert_eq!(
        live.apply(&stopped, 3.0),
        [Change::Remove("ses_1/retry".into()), Change::Reload]
    );
}
