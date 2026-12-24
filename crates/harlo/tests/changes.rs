//! The Changes panel: the session's and the folder's changes, opening a
//! diff, committing and pushing, ✦ writing the message, comments on diff
//! lines, reloading when files change, and an edit opening its turn.
//!
//! Loads and git actions are fed in as their results; the git commands
//! themselves are tested in `harlo-core`.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::{
    ChangedFile, ChangesEvent, ChangesLoaded, GitAction, LineComment, LineRef, Message, Panel,
    clean_message, comments_message, commit_prompt,
};
use harlo::timeline::Event as TimelineEvent;
use harlo_core::diff::LineKind;
use harlo_core::git::{FileState, Status};
use harlo_core::server::{FileDiff, Update};
use harlo_core::timeline::Entry;
use harlo_core::workspace::{Event, EventKind, ToolStatus};
use slint::platform::Key;
use slint::{ComponentHandle as _, Model as _};
use support::{Ui, WINDOW, demo, ui_at};

/// "pi update" in the demo data.
const PI_UPDATE: &str = "ses_demo_03";

fn diff(file: &str, patch: &str, additions: u64, deletions: u64) -> FileDiff {
    FileDiff {
        file: file.into(),
        patch: patch.into(),
        additions,
        deletions,
        status: "modified".into(),
    }
}

fn state(path: &str, staged: bool, unstaged: bool) -> FileState {
    FileState {
        path: path.into(),
        staged,
        unstaged,
        ..FileState::default()
    }
}

fn status(files: Vec<FileState>, ahead: u32) -> Status {
    Status {
        branch: Some("main".into()),
        upstream: Some("origin/main".into()),
        ahead,
        behind: 0,
        files,
        prefix: String::new(),
    }
}

/// The session's edit to `check.py`, and an untracked `notes.md`.
fn found(status: Option<Status>) -> ChangesLoaded {
    found_with(None, status)
}

/// [`found`], with the reviewed turn's changes.
fn found_with(turn: Option<Vec<FileDiff>>, status: Option<Status>) -> ChangesLoaded {
    let check = diff(
        "src/check.py",
        "@@ -1,1 +1,2 @@\n-import os\n+import socket\n+PORT = 9877\n",
        2,
        1,
    );
    ChangesLoaded::new(
        turn.map(Ok),
        Some(Ok(vec![check.clone()])),
        Ok(vec![
            check,
            diff("notes.md", "@@ -0,0 +1 @@\n+My notes\n", 1, 0),
        ]),
        status.map(Ok),
    )
}

/// The window with "pi update" open and the Changes panel showing `loaded`.
fn panel(loaded: ChangesLoaded) -> Ui {
    panel_at(loaded, WINDOW)
}

/// [`panel`], in a window `size` big.
fn panel_at(loaded: ChangesLoaded, size: (f32, f32)) -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui_at(app, size);
    ui.open("Changes");
    // Opening it starts the first load.
    ui.send(Message::Changes(ChangesEvent::Loaded(1, Box::new(loaded))));
    // The session's changes show first; most of these tests are about the
    // uncommitted files.
    ui.press("Uncommitted");
    ui
}

#[test]
fn the_changes_button_counts_the_sessions_files_with_the_panel_closed_or_open() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui_at(app, WINDOW);
    let count = || ui.window.global::<harlo::ui::State>().get_changes_count();
    assert_eq!(count(), 0, "nothing counted yet");

    // Opening the session asked for the count.
    let counted = |n, files| Message::Changes(ChangesEvent::Counted(n, PI_UPDATE.into(), files));
    ui.send(counted(1, Ok(4)));
    assert_eq!(count(), 4);
    // An answer nobody waits for changes nothing.
    ui.send(counted(1, Ok(9)));
    assert_eq!(count(), 4);

    // A run that ends is counted again; a count that fails keeps the last.
    ui.send(event(EventKind::Done {
        session_id: PI_UPDATE.into(),
        outcome: "completed".into(),
    }));
    ui.send(counted(2, Err("unreachable".into())));
    assert_eq!(count(), 4);

    // The panel's own list is the newest count.
    ui.open("Changes");
    let load = Message::Changes(ChangesEvent::Loaded(1, Box::new(found(None))));
    ui.send(load);
    assert_eq!(count(), 1);
}

fn event(kind: EventKind) -> Message {
    Message::Server(Update::Event(Event {
        id: "evt".into(),
        seq: None,
        time: 1.0,
        kind,
    }))
}

fn sent(ui: &Ui, wanted: impl Fn(&ChangesEvent) -> bool) -> bool {
    ui.messages()
        .iter()
        .any(|m| matches!(m, Message::Changes(event) if wanted(event)))
}

/// The folder the panel shows.
fn shown_folder(ui: &Ui) -> String {
    ui.app().changes.folder().expect("a folder").to_owned()
}

#[test]
fn the_panel_lists_the_session_and_uncommitted_files() {
    let ui = panel(found(Some(status(
        vec![
            state("src/check.py", true, false),
            state("notes.md", false, true),
        ],
        2,
    ))));
    // One list shows at a time, picked by the switch over them.
    assert!(ui.shows("This session"));
    assert!(ui.shows("Uncommitted"));
    assert!(ui.shows("notes.md"));
    ui.press("This session");
    assert!(ui.shows("check.py"), "the file's name");
    assert!(ui.shows("src"), "and its folder");
    assert!(!ui.shows("notes.md"));
    ui.press("Uncommitted");
    assert!(ui.shows("main"), "the branch");
    assert!(
        !ui.shows("Stage all"),
        "no staging: a commit takes them all"
    );
    assert!(ui.shows("Push 2 commits"));
    assert!(ui.shows("to origin/main"));
    // Diffs stay closed until asked for.
    assert!(!ui.shows("PORT = 9877"));
    // Each file's row has its type's icon, as the Files panel shows it.
    let rows = slint::ComponentHandle::global::<harlo::ui::State>(&ui.window).get_change_rows();
    let icon = |name: &str| {
        rows.iter()
            .find(|row| row.text == name)
            .expect("the file's row")
            .icon
    };
    let mocha = |path: &str| harlo::file_icons::file(path).image(harlo::file_icons::Flavor::Mocha);
    assert_eq!(icon("check.py"), mocha("src/check.py"));
    assert_eq!(icon("notes.md"), mocha("notes.md"));
}

#[test]
fn a_file_opens_to_its_diff() {
    let ui = panel(found(Some(status(vec![state("notes.md", false, true)], 0))));
    ui.press("notes.md");
    assert!(ui.shows("My notes"));
    ui.press("notes.md");
    assert!(!ui.shows("My notes"));
}

#[test]
fn a_long_diff_shows_its_start_then_all_of_it() {
    let patch = (0..60).fold(String::from("@@ -0,0 +1,60 @@\n"), |out, i| {
        out + &format!("+line {i}\n")
    });
    let loaded = ChangesLoaded::new(
        None,
        Some(Ok(Vec::new())),
        Ok(vec![diff("long.txt", &patch, 60, 0)]),
        Some(Ok(status(vec![state("long.txt", false, true)], 0))),
    );
    // Tall enough for the whole diff's start to be on screen.
    let ui = panel_at(loaded, (WINDOW.0, 1400.0));
    ui.press("long.txt");
    assert!(ui.shows("line 0"));
    assert!(!ui.shows("line 45"), "cut short");
    // The rest opens in the maximized panel, on this file.
    ui.press("20 more lines");
    assert_eq!(ui.app().maximized, Some(harlo::app::Panel::Changes));
    assert_eq!(ui.app().changes.selected.as_deref(), Some("tree:long.txt"));
    assert!(ui.shows("line 45"), "all of it");
}

#[test]
fn a_long_line_wraps_inside_the_panel() {
    let long = "word ".repeat(80);
    let patch = format!("@@ -0,0 +1,1 @@\n+{long}\n");
    let loaded = ChangesLoaded::new(
        None,
        Some(Ok(Vec::new())),
        Ok(vec![diff("wide.txt", &patch, 1, 0)]),
        Some(Ok(status(vec![state("wide.txt", false, true)], 0))),
    );
    let ui = panel(loaded);
    ui.press("wide.txt");
    // The width is sent once it has held still.
    ui.wait(100);
    let columns = ui.app().changes.columns[0];
    assert!(columns > 8, "the panel measured its width: {columns}");
    let rows = slint::ComponentHandle::global::<harlo::ui::State>(&ui.window).get_change_rows();
    let pieces: Vec<_> = rows.iter().filter(|row| row.line.kind == 1).collect();
    assert!(pieces.len() > 1, "the line wraps");
    assert!(
        pieces
            .iter()
            .all(|p| p.line.text.chars().count() <= columns)
    );
    assert_eq!(
        pieces
            .iter()
            .map(|p| p.line.text.to_string())
            .collect::<String>(),
        long,
        "nothing is lost"
    );
    assert!(pieces[1..].iter().all(|p| p.line.number.is_empty()));
}

#[test]
fn a_message_commits_every_uncommitted_file() {
    let ui = panel(found(Some(status(
        vec![
            state("src/check.py", false, true),
            state("notes.md", false, true),
        ],
        0,
    ))));
    ui.press("Commit");
    assert!(
        !sent(&ui, |e| matches!(e, ChangesEvent::Commit)),
        "nothing to commit without a message"
    );

    ui.fill("Commit message", "Use port 9877");
    assert_eq!(ui.app().changes.message, "Use port 9877");
    ui.press("Commit");
    assert!(sent(&ui, |e| matches!(e, ChangesEvent::Commit)));
    assert!(ui.shows("Committing…"));

    ui.send(Message::Changes(ChangesEvent::Ran(
        shown_folder(&ui),
        GitAction::Commit,
        Ok("Committed 1a2b3c4 Use port 9877".into()),
    )));
    assert!(ui.shows("Committed 1a2b3c4 Use port 9877"));
    assert!(
        ui.app().changes.message.is_empty(),
        "the message is used up"
    );
}

#[test]
fn the_sparkle_writes_the_message_for_the_folder_it_was_asked_for() {
    let ui = panel(found(Some(status(
        vec![
            state("src/check.py", false, true),
            state("notes.md", false, true),
        ],
        0,
    ))));
    drop(ui.driver.take_tasks());
    ui.press("Write the message");
    assert!(sent(&ui, |e| matches!(e, ChangesEvent::WriteMessage)));
    assert_eq!(ui.driver.take_tasks().len(), 1, "a request to the server");
    assert!(ui.shows("Writing…"));
    ui.press("Writing the message…");
    assert!(ui.driver.take_tasks().is_empty(), "one at a time");

    let folder = ui.app().changes.folder().expect("a folder").to_owned();
    ui.send(Message::Changes(ChangesEvent::MessageWritten(
        "/elsewhere".into(),
        Ok("Wrong folder".into()),
    )));
    assert!(
        ui.app().changes.message.is_empty(),
        "another folder's message"
    );
    ui.send(Message::Changes(ChangesEvent::MessageWritten(
        folder.clone(),
        Ok("Use port 9877".into()),
    )));
    assert_eq!(ui.app().changes.message, "Use port 9877");
    assert!(ui.shows("Write the message"));

    ui.send(Message::Changes(ChangesEvent::MessageWritten(
        folder,
        Err("Couldn't write a message: no model".into()),
    )));
    assert!(ui.shows("Couldn't write a message: no model"));
}

#[test]
fn the_prompt_holds_the_diffs_and_names_what_doesnt_fit() {
    let small = ChangedFile::from_diff(&diff(
        "src/check.py",
        "@@ -1,1 +1,2 @@\n import socket\n+PORT = 9877\n",
        1,
        0,
    ));
    let prompt = commit_prompt(std::slice::from_ref(&small));
    assert!(prompt.starts_with("Write a git commit message"));
    assert!(
        prompt.contains("--- src/check.py (+1 -0)\n import socket\n+PORT = 9877\n"),
        "{prompt}"
    );

    let huge_patch = format!("@@ -0,0 +1,3000 @@\n{}", "+a line of text\n".repeat(3000));
    let huge = ChangedFile::from_diff(&diff("big.txt", &huge_patch, 3000, 0));
    let prompt = commit_prompt(&[small, huge]);
    assert!(prompt.len() < 25_000, "{}", prompt.len());
    assert!(prompt.contains("+PORT = 9877"));
    assert!(prompt.ends_with("Also changed, too large to show: big.txt\n"));
}

#[test]
fn a_reply_loses_its_fences_and_quotes() {
    assert_eq!(clean_message("  Fix the port\n\n"), "Fix the port");
    assert_eq!(
        clean_message("```text\nFix the port\n\nIt was wrong.\n```"),
        "Fix the port\n\nIt was wrong."
    );
    assert_eq!(clean_message("\"Fix the port\""), "Fix the port");
}

#[test]
fn a_failed_push_says_what_git_said() {
    let ui = panel(found(Some(status(Vec::new(), 1))));
    ui.press("Push 1 commit");
    assert!(sent(&ui, |e| matches!(e, ChangesEvent::Push)));
    assert!(ui.shows("Pushing…"));
    ui.send(Message::Changes(ChangesEvent::Ran(
        shown_folder(&ui),
        GitAction::Push,
        Err("! [rejected] main -> main (fetch first)".into()),
    )));
    assert!(ui.shows("! [rejected] main -> main (fetch first)"));
    assert!(ui.shows("Push 1 commit"), "and it can be tried again");
}

#[test]
fn a_failed_load_says_why_on_one_line() {
    let loaded = ChangesLoaded::new(
        None,
        Some(Err("the server answered 500:\nno such session".into())),
        Ok(Vec::new()),
        None,
    );
    let ui = panel(loaded);
    ui.press("This session");
    assert!(
        ui.shows("Couldn't load them: the server answered 500: no such session"),
        "a message's lines are joined, so none spills over the rows below"
    );
}

#[test]
fn without_git_here_the_list_is_read_only() {
    let ui = panel(found(None));
    assert!(ui.shows("notes.md"));
    assert!(ui.shows("Committing needs the folder on this computer, in a Git repository."));
    assert!(!ui.shows("Commit"));
}

#[test]
fn a_finished_run_reloads_and_a_late_answer_is_ignored() {
    let ui = panel(found(Some(status(vec![state("notes.md", false, true)], 0))));
    ui.send(event(EventKind::Done {
        session_id: PI_UPDATE.into(),
        outcome: "completed".into(),
    }));
    let fresh = ChangesLoaded::new(
        None,
        Some(Ok(Vec::new())),
        Ok(vec![diff("fresh.rs", "@@ -0,0 +1 @@\n+new\n", 1, 0)]),
        Some(Ok(status(vec![state("fresh.rs", false, true)], 0))),
    );
    // An answer to the first load, arriving late, changes nothing.
    let stale = ChangesLoaded::new(
        None,
        Some(Ok(Vec::new())),
        Ok(Vec::new()),
        Some(Ok(status(Vec::new(), 0))),
    );
    ui.send(Message::Changes(ChangesEvent::Loaded(1, Box::new(stale))));
    assert!(ui.shows("notes.md"));
    ui.send(Message::Changes(ChangesEvent::Loaded(2, Box::new(fresh))));
    assert!(ui.shows("fresh.rs"));
    ui.press("This session");
    assert!(ui.shows("The agent hasn't changed any files."));
}

#[test]
fn maximized_the_selected_files_diff_fills_the_right() {
    let ui = panel(found(Some(status(
        vec![
            state("src/check.py", false, true),
            state("notes.md", false, true),
        ],
        0,
    ))));
    ui.press("Maximize");
    assert!(ui.shows("src/check.py"), "the first file, selected");
    assert!(ui.shows("PORT = 9877"), "its diff beside the lists");
    // Picking another file shows its diff instead.
    ui.button("notes.md").invoke_accessible_default_action();
    assert!(ui.shows("My notes"));
    assert!(!ui.shows("PORT = 9877"));
}

#[test]
fn an_edit_opens_its_turn_on_the_hunk_it_changed() {
    let ui = panel(found(None));
    // The edit changed the second of the file's hunks this turn.
    let edit = diff(
        "src/check.py",
        "@@ -40,1 +40,1 @@\n-PORT = 80\n+PORT = 9877\n",
        1,
        1,
    );
    let turn = diff(
        "src/check.py",
        "@@ -1,1 +1,1 @@\n-import os\n+import socket\n@@ -40,1 +40,1 @@\n-PORT = 80\n+PORT = 9877\n",
        2,
        2,
    );
    let history = vec![
        Entry::Prompt {
            key: "msg_1".into(),
            text: "Pin the port".into(),
            attachments: Vec::new(),
            pictures: Vec::new(),
            skills: Vec::new(),
            agent: None,
            model: None,
        },
        Entry::Tool {
            key: "msg_2/0".into(),
            name: "edit".into(),
            label: "Edit".into(),
            detail: "src/check.py".into(),
            status: ToolStatus::Completed,
            took: None,
            files: vec![edit],
            todos: None,
            pictures: Vec::new(),
            error: None,
            command: None,
            script: None,
            answers: Vec::new(),
            failure: None,
        },
    ];
    ui.send(Message::History(PI_UPDATE.into(), Ok(history)));
    ui.send(Message::Timeline(
        PI_UPDATE.into(),
        TimelineEvent::Review {
            tool: "msg_2/0".into(),
            file: 0,
        },
    ));
    let review = ui
        .app()
        .changes
        .review
        .clone()
        .expect("a review of that turn");
    assert_eq!(review.from, "msg_1");
    assert_eq!(review.path, "src/check.py");

    // The turn's changes arrive.
    let loaded = found_with(Some(vec![turn]), None);
    ui.send(Message::Changes(ChangesEvent::Loaded(2, Box::new(loaded))));
    assert_eq!(
        ui.app().changes.selected.as_deref(),
        Some("turn:src/check.py")
    );
    assert_eq!(
        ui.app().changes.hunk,
        Some(1),
        "the hunk it changed, after a gap"
    );
    assert!(ui.shows("This turn"));
    assert!(ui.shows("Pin the port"));
    assert!(ui.shows("PORT = 9877"), "its diff open whole");
    assert!(ui.app().panel_shown(Panel::Changes));

    ui.press("End review");
    assert!(!ui.shows("This turn"));
}

/// Writes `text` as a comment on the line with the number button `line`.
fn comment(ui: &Ui, line: &str, text: &str) {
    ui.press(line);
    ui.fill("Comment on this line", text);
    ui.press("Add");
}

#[test]
fn a_line_number_takes_a_comment_and_send_sends_them_as_one_message() {
    let ui = panel(found(Some(status(vec![state("notes.md", false, true)], 0))));
    ui.press("notes.md");
    assert!(!ui.shows("Send to the agent"), "nothing to send yet");

    comment(&ui, "Comment on line 1", "Say whose notes");
    assert!(ui.shows("Say whose notes"), "under its line");
    assert!(!ui.shows("Comment on this line"), "the field closes");
    assert!(ui.shows("1 comment"));
    // A second comment, on the same line.
    comment(&ui, "Comment on line 1", "And date them");
    assert!(ui.shows("2 comments"));

    ui.press("Send to the agent");
    assert!(ui.app().is_sending(), "sent the way the composer sends");
    assert!(
        ui.app().changes.comments.is_empty(),
        "and gone from the panel"
    );
    assert!(!ui.shows("Send to the agent"));
    assert_eq!(ui.app().composer.text(), "");
}

#[test]
fn the_composers_text_goes_first() {
    let ui = panel(found(Some(status(vec![state("notes.md", false, true)], 0))));
    ui.press("notes.md");
    comment(&ui, "Comment on line 1", "Say whose notes");
    ui.send(Message::Compose(harlo::text::Edit {
        text: "Please fix these".into(),
        cursor: 16,
        anchor: 16,
    }));
    assert!(ui.shows("Sent as one message after what's in the composer."));
    ui.press("Send to the agent");
    // A failed send puts the whole message back in the composer.
    ui.send(Message::Sent(Err("refused".into())));
    let text = ui.app().composer.text();
    assert!(
        text.starts_with("Please fix these\n\nA comment on the changes:\n\nnotes.md, line 1:"),
        "{text}"
    );
    assert!(text.ends_with("Say whose notes\n"), "{text}");
}

/// A session in another folder than [`PI_UPDATE`]'s.
const ELSEWHERE: &str = "ses_demo_00";

/// [`panel`], with session [`ELSEWHERE`] moved to another folder.
fn panel_beside_another(loaded: ChangesLoaded) -> Ui {
    let ui = panel(loaded);
    let mut snapshot = demo::snapshot();
    let moved = snapshot
        .sessions
        .iter_mut()
        .find(|session| session.id == ELSEWHERE)
        .expect("it's in the demo data");
    "/home/burce/code/harlo".clone_into(&mut moved.directory);
    ui.send(demo::connected(snapshot));
    ui
}

#[test]
fn a_comment_being_written_is_kept() {
    let loaded = || found(Some(status(vec![state("src/check.py", false, true)], 0)));
    let ui = panel_beside_another(loaded());
    ui.button("src/check.py").invoke_accessible_default_action();
    let field = "Comment on this line";
    ui.press("Comment on line 2");
    ui.fill(field, "Read the port");

    // The changes load again while it's written.
    ui.send(Message::Changes(ChangesEvent::Refresh));
    ui.send(Message::Changes(ChangesEvent::Loaded(
        2,
        Box::new(loaded()),
    )));
    assert_eq!(ui.holds(field).as_deref(), Some("Read the port"));

    // Begun on another line, that one starts empty, and each has its own.
    ui.press("Comment on line 1");
    assert_eq!(ui.holds(field).as_deref(), Some(""));
    ui.press("Comment on line 2");
    assert_eq!(ui.holds(field).as_deref(), Some("Read the port"));
    ui.press("Add");
    assert!(ui.shows("Read the port"));

    // Another folder's session shows, then this one again.
    ui.press("Comment on line 1");
    ui.fill(field, "Unused");
    ui.send(Message::OpenSession(ELSEWHERE.into()));
    assert!(!ui.shows("Read the port"));
    ui.send(Message::OpenSession(PI_UPDATE.into()));
    assert_eq!(ui.app().changes.comments.len(), 1, "added ones wait");
    let loads = ui.app().changes.loads();
    ui.send(Message::Changes(ChangesEvent::Loaded(
        loads,
        Box::new(loaded()),
    )));
    ui.press("Uncommitted");
    if !ui.shows("Comment on line 1") {
        ui.button("src/check.py").invoke_accessible_default_action();
    }
    assert!(ui.shows("Read the port"));
    ui.press("Comment on line 1");
    assert_eq!(ui.holds(field).as_deref(), Some("Unused"));
}

#[test]
fn a_commit_message_and_its_commit_stay_with_their_folder() {
    let ui = panel_beside_another(found(Some(status(
        vec![state("src/check.py", false, true)],
        0,
    ))));
    let folder = ui.app().changes.folder().expect("a folder").to_owned();
    ui.fill("Commit message", "Use port 9877");
    ui.send(Message::OpenSession(ELSEWHERE.into()));
    assert_ne!(ui.app().changes.folder(), Some(folder.as_str()));
    assert_eq!(ui.app().changes.message, "");
    ui.send(Message::OpenSession(PI_UPDATE.into()));
    assert_eq!(ui.app().changes.message, "Use port 9877");

    // One that ends while another folder shows says so in its own.
    ui.send(Message::Changes(ChangesEvent::Commit));
    ui.send(Message::OpenSession(ELSEWHERE.into()));
    ui.send(Message::Changes(ChangesEvent::Message("Other work".into())));
    ui.send(Message::Changes(ChangesEvent::Ran(
        folder,
        GitAction::Commit,
        Ok("Committed 1a2b3c4 Use port 9877".into()),
    )));
    assert_eq!(ui.app().changes.message, "Other work", "not used up");
    assert_eq!(ui.app().changes.outcome, None);
    ui.send(Message::OpenSession(PI_UPDATE.into()));
    assert_eq!(ui.app().changes.message, "", "used up");
    assert_eq!(ui.app().changes.running, None);
    assert!(matches!(&ui.app().changes.outcome, Some(Ok(done)) if done.contains("1a2b3c4")));
}

#[test]
fn a_comment_stays_with_its_line_and_can_be_removed_or_discarded() {
    let ui = panel(found(Some(status(
        vec![state("src/check.py", false, true)],
        0,
    ))));
    // The session's list has it first.
    ui.button("src/check.py").invoke_accessible_default_action();
    ui.press("Comment on line 2");
    // The same number again closes the field.
    ui.press("Comment on line 2");
    assert!(!ui.shows("Comment on this line"));
    ui.press("Comment on line 2");
    ui.press("Cancel the comment");
    assert!(!ui.shows("Comment on this line"));

    comment(&ui, "Comment on line 2", "Read the port from the config");
    comment(&ui, "Comment on line 1", "Unused import");
    // A reload keeps them under their lines.
    ui.send(Message::Changes(ChangesEvent::Refresh));
    ui.send(Message::Changes(ChangesEvent::Loaded(
        2,
        Box::new(found(Some(status(
            vec![state("src/check.py", false, true)],
            0,
        )))),
    )));
    assert!(ui.shows("Read the port from the config"));

    ui.press("Remove the comment");
    assert!(ui.shows("1 comment"));
    ui.press("Discard");
    assert!(!ui.shows("Read the port from the config") && !ui.shows("Unused import"));
    assert_eq!(
        ui.app().changes.comments,
        [] as [harlo::app::LineComment; 0]
    );
}

#[test]
fn the_maximized_diff_takes_comments_too() {
    let ui = panel(found(Some(status(vec![state("notes.md", false, true)], 0))));
    ui.press("Maximize");
    ui.button("notes.md").invoke_accessible_default_action();
    comment(&ui, "Comment on line 1", "Say whose notes");
    assert!(ui.shows("Say whose notes"));
    assert!(ui.shows("1 comment"));
}

#[test]
fn the_message_names_each_file_and_line() {
    let line = |path: &str, kind, number, text: &str| LineRef {
        path: path.into(),
        kind,
        number: Some(number),
        text: text.into(),
    };
    let comments = [
        LineComment {
            folder: "/p".into(),
            on: line("src/check.py", LineKind::Added, 2, "PORT = 9877"),
            text: "Read it from the config".into(),
        },
        LineComment {
            folder: "/p".into(),
            on: line("src/old.py", LineKind::Removed, 7, "import os"),
            text: "Still needed".into(),
        },
    ];
    assert_eq!(
        comments_message(&comments),
        "Comments on the changes:\n\
         \nsrc/check.py, line 2:\n```diff\n+PORT = 9877\n```\nRead it from the config\n\
         \nsrc/old.py, line 7 (removed):\n```diff\n-import os\n```\nStill needed\n"
    );
}

#[test]
fn only_changed_lines_show_with_a_break_where_unchanged_ones_are_left_out() {
    let patch =
        "@@ -1,5 +1,5 @@\n-first old\n+first new\n kept one\n kept two\n-last old\n+last new\n";
    let loaded = ChangesLoaded::new(
        None,
        Some(Ok(vec![diff("src/two.py", patch, 2, 2)])),
        Ok(vec![]),
        None,
    );
    let ui = panel(loaded);
    ui.press("This session");
    ui.button("src/two.py").invoke_accessible_default_action();
    assert!(ui.shows("first new") && ui.shows("last old"));
    assert!(!ui.shows("kept one") && !ui.shows("kept two"));
}

#[test]
fn the_keyboard_moves_along_the_list_as_one_tab_stop() {
    let ui = panel(found(Some(status(
        vec![
            state("src/check.py", true, false),
            state("notes.md", false, true),
        ],
        0,
    ))));
    let rows: Vec<String> = slint::ComponentHandle::global::<harlo::ui::State>(&ui.window)
        .get_change_rows()
        .iter()
        .map(|row| row.text.to_string())
        .collect();
    // F6 goes to the panel, and Tab on from its header to the list, on
    // its first row.
    ui.f6_to(support::part::PANEL);
    ui.tab_to(&rows[0]);

    // Down moves along the rows; Enter opens a file's diff and shuts it.
    let file = rows
        .iter()
        .position(|text| text == "notes.md")
        .expect("the file's row");
    for _ in 0..file {
        ui.key(Key::DownArrow);
    }
    assert_eq!(ui.keyboard_on(), "notes.md");
    ui.key(Key::Return);
    assert!(ui.shows("My notes"), "its diff");
    ui.key(Key::Space);
    assert!(!ui.shows("My notes"), "shut again");

    // Tab leaves the list, and Shift+Tab comes back to the row it was on.
    ui.key(Key::Tab);
    assert!(!rows.contains(&ui.keyboard_on()), "{}", ui.keyboard_on());
    ui.key_with(Key::Shift, Key::Tab);
    assert_eq!(ui.keyboard_on(), "notes.md");

    // Down goes into an open diff's lines, where Enter comments on one:
    // the comment's field takes the keyboard.
    ui.key(Key::Return);
    ui.key(Key::DownArrow);
    ui.key(Key::Return);
    assert!(ui.shows("Comment on this line"), "the comment's field");
    assert_eq!(ui.keyboard_on(), "");
}

/// The rows are made again only when something they show changed, not each
/// time an agent at work has the window say something new.
#[test]
fn the_rows_stay_while_the_changes_do() {
    let ui = panel(found(Some(status(
        vec![state("src/check.py", false, true)],
        0,
    ))));
    let revision = || ui.app().changes.revision();
    let before = revision();
    for second in 1..5 {
        ui.send(Message::Tick(
            demo::now() + std::time::Duration::from_secs(second),
        ));
    }
    assert_eq!(revision(), before);

    ui.button("src/check.py").invoke_accessible_default_action();
    assert_ne!(revision(), before);
    assert!(ui.shows("Comment on line 2"), "its diff opened");
    // Away and back, everything is there again.
    ui.send(Message::ClosePanel);
    ui.wait(1000);
    assert!(!ui.shows("Comment on line 2"));
    ui.open("Changes");
    assert!(ui.shows("Comment on line 2"));
}
