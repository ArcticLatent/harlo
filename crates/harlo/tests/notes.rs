//! The Notes panel: a note per folder, todos in it, and putting it into
//! the message being written.
//!
//! The demo app has no database unless a test gives it one, so notes start
//! empty and live for the run.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::{Message, Note, NotesEvent};
use harlo::text::Edit;
use harlo_core::layout::Store;
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// How long the note may take to be read.
const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// "pi update" in the demo data.
const PI_UPDATE: &str = "ses_demo_03";

fn notes(event: NotesEvent) -> Message {
    Message::Notes(event)
}

/// The window with "pi update" open and the Notes panel showing.
fn with_notes() -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    ui.open("Notes");
    ui
}

fn text(ui: &Ui) -> String {
    ui.app().note().expect("a note").content.text()
}

/// Types `more` at the end of the note, leaving the cursor after it.
fn type_more(ui: &Ui, more: &str) {
    let now = format!("{}{more}", text(ui));
    ui.fill("Note", &now);
    // Filling the field leaves its cursor at the start, as typing wouldn't.
    let key = ui.app().note_key();
    let end = now.len();
    ui.send(notes(NotesEvent::Edit(key, Edit::at(now, end))));
}

fn dirty(ui: &Ui) -> bool {
    ui.app().note().is_some_and(Note::is_dirty)
}

#[test]
fn each_folder_has_a_note() {
    let ui = with_notes();
    let folder = ui.app().note_key().folder;
    let name = folder.rsplit('/').find(|p| !p.is_empty()).expect("a name");
    assert!(ui.shows(name), "the folder it belongs to");
    type_more(&ui, "Ship on Friday");
    assert_eq!(text(&ui), "Ship on Friday");
    assert!(dirty(&ui));

    // A pause in typing saves it (here, for the run only).
    let key = ui.app().note_key();
    ui.send(notes(NotesEvent::SaveDue { key, edit: 1 }));
    assert!(!dirty(&ui));

    // Another folder has a note of its own.
    ui.send(Message::NewSession(Some("/tmp/elsewhere".into())));
    assert_eq!(ui.app().note_key().folder, "/tmp/elsewhere");
    assert_eq!(text(&ui), "");
    ui.send(Message::OpenSession(PI_UPDATE.into()));
    assert_eq!(text(&ui), "Ship on Friday");
}

#[test]
fn todos_are_added_counted_and_ticked() {
    let ui = with_notes();
    type_more(&ui, "Plan");
    ui.press("Add a todo");
    type_more(&ui, "write the changelog");
    assert_eq!(text(&ui), "Plan\n- [ ] write the changelog");
    assert!(ui.shows("1 of 1 todos open"));

    // Ctrl+Enter ticks the todo under the cursor, and unticks it.
    ui.send(notes(NotesEvent::ToggleTodo));
    assert_eq!(text(&ui), "Plan\n- [x] write the changelog");
    assert!(ui.shows("All 1 todos done"));
    ui.send(notes(NotesEvent::ToggleTodo));
    assert_eq!(text(&ui), "Plan\n- [ ] write the changelog");

    // On a plain line, it makes a todo of it.
    let key = ui.app().note_key();
    ui.send(notes(NotesEvent::Edit(key, Edit::at(text(&ui), 0))));
    ui.send(notes(NotesEvent::ToggleTodo));
    assert_eq!(text(&ui), "- [ ] Plan\n- [ ] write the changelog");
    assert!(ui.shows("2 of 2 todos open"));
}

#[test]
fn the_note_goes_into_the_message() {
    let ui = with_notes();
    assert!(
        !ui.button("Insert into message")
            .accessible_enabled()
            .unwrap_or(true),
        "nothing to insert yet"
    );
    type_more(&ui, "first line\nsecond line\n");
    ui.press("Insert into message");
    assert_eq!(ui.app().composer.text(), "first line\nsecond line");

    // With a selection, only that goes in, after what's already written.
    let ui = with_notes();
    let key = ui.app().note_key();
    ui.send(notes(NotesEvent::Edit(
        key,
        Edit {
            text: "first line\nsecond line".into(),
            cursor: 17,
            anchor: 11,
        },
    )));
    ui.send(Message::Compose(Edit::at("See:", 4)));
    ui.press("Insert into message");
    assert_eq!(ui.app().composer.text(), "See:\nsecond");
}

#[test]
fn a_maximized_note_shows_what_was_typed() {
    let ui = with_notes();
    type_more(&ui, "Ship on Friday");
    let field = |ui: &Ui| {
        ui.find("Note")
            .into_iter()
            .find_map(|e| e.accessible_value())
            .map(|v| v.to_string())
    };
    assert_eq!(field(&ui).as_deref(), Some("Ship on Friday"));

    // The maximized panel makes its field afresh; it starts from the note.
    ui.open("Maximize");
    assert_eq!(field(&ui).as_deref(), Some("Ship on Friday"));
    ui.open("Restore");
    assert_eq!(field(&ui).as_deref(), Some("Ship on Friday"));
}

#[tokio::test]
async fn quitting_flushes_the_latest_edit_even_if_an_earlier_save_is_in_flight() {
    use futures_util::StreamExt as _;
    use harlo::app::Panel;
    use harlo::task::{Action, Effect};
    use harlo_core::layout::Store;

    let scratch = tempfile::tempdir().expect("scratch");
    let store = Store::new(scratch.path().join("notes.db"));
    let mut app = demo::new_app().saving_to(store.clone());
    let _ = app.update(Message::OpenPanel(Panel::Notes));
    let key = app.note_key();
    let _ = app.update(notes(NotesEvent::Loaded {
        key: key.clone(),
        text: Ok(String::new()),
    }));
    let edit = |text: &str| notes(NotesEvent::Edit(key.clone(), Edit::at(text, text.len())));
    let _ = app.update(edit("one"));
    let first = app.update(notes(NotesEvent::SaveDue {
        key: key.clone(),
        edit: 1,
    }));
    let _ = app.update(edit("two"));
    let quit = app.update(Message::Quit);
    let mut pending = vec![quit, first];
    let mut exited = false;
    while let Some(task) = pending.pop() {
        let Some(mut stream) = task.into_stream() else {
            continue;
        };
        while let Some(action) = stream.next().await {
            match action {
                Action::Output(message @ Message::Notes(NotesEvent::Saved { .. })) => {
                    pending.push(app.update(message));
                }
                Action::Effect(Effect::Quit) => {
                    assert_eq!(
                        store.load_note(&key.location, &key.folder).expect("read"),
                        "two"
                    );
                    exited = true;
                }
                _ => {}
            }
        }
    }
    assert!(exited, "the last write allows the pending quit");
}

#[test]
fn a_message_being_written_is_there_on_the_next_start() {
    use harlo_core::layout::Store;

    let scratch = tempfile::tempdir().expect("scratch");
    let store = Store::new(scratch.path().join("harlo.db"));
    let mut app = demo::new_app().saving_to(store.clone());
    let typed = harlo::text::Edit {
        text: "Rename the port\nand say why".into(),
        cursor: 15,
        anchor: 15,
    };
    let _ = app.update(Message::Compose(typed));
    let _ = app.update(Message::Quit);
    assert_eq!(
        store.load_draft().expect("read"),
        "Rename the port\nand say why"
    );

    let mut again = demo::new_app().saving_to(store.clone());
    assert_eq!(again.composer.as_str(), "Rename the port\nand say why");
    // Used up, it doesn't come back a third time.
    let _ = again.update(Message::Compose(harlo::text::Edit::at("", 0)));
    let _ = again.update(Message::Quit);
    assert_eq!(store.load_draft().expect("read"), "");
}

/// A note that can't be read isn't shown as an empty one, which typing
/// would then save over it; it can be read again.
#[test]
fn a_note_that_cant_be_read_is_kept_and_read_again() {
    let mut tasks = Tasks::new();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("harlo.db");
    std::fs::write(&path, b"not a database").expect("a junk file");
    let mut app = demo::app().saving_to(Store::new(&path));
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    ui.open("Notes");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Try again")));
    assert!(!ui.shows("Add a todo"), "nothing to type in");
    let key = ui.app().note_key();
    ui.send(notes(NotesEvent::Edit(
        key.clone(),
        Edit::at("New".to_owned(), 3),
    )));
    assert!(!dirty(&ui), "nothing is saved over it");

    std::fs::remove_file(&path).expect("removed");
    Store::new(&path)
        .save_note(&key.location, &key.folder, "Ship on Friday")
        .expect("saved");
    ui.press("Try again");
    assert!(tasks.until(&ui, WAIT, |ui| {
        ui.app().note().is_some_and(|note| note.loaded)
    }));
    assert_eq!(text(&ui), "Ship on Friday");
    assert!(!ui.shows("Try again"));
}

/// Harlo starts though its settings can't be read, and a note in the same
/// file isn't taken for an empty one.
#[test]
fn a_note_beside_settings_that_cant_be_read_isnt_shown_as_empty() {
    let mut tasks = Tasks::new();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("harlo.db");
    std::fs::write(&path, b"not a database").expect("a junk file");
    let ui = ui(demo::app().saving_notes_to(Store::new(&path)));
    ui.open("Notes");
    assert!(tasks.until(&ui, WAIT, |ui| ui.shows("Try again")));
    ui.open("Files");
    assert_eq!(
        std::fs::read(&path).expect("still there"),
        b"not a database",
        "and nothing is saved over it"
    );
}
