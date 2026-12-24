//! The sidebar's right-click menus, the dialog that renames or deletes
//! from them, and dragging projects into another order, on the demo.
//!
//! The demo's client points at nothing: what would go to the server is
//! counted, not sent. What the server does with it is tested against a
//! private server in `sidebar_menu_server.rs`.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::{Asking, DialogEvent, Message, Section, Sheet, SheetEvent};
use harlo::model::Picker;
use slint::platform::Key;
use support::part::SIDEBAR;
use support::{Ui, demo, ui, ui_at};

/// The demo's project the tests right-click.
const HARLO: &str = "/home/burce/code/harlo";
/// The demo's first project.
const ARCTIC: &str = "/home/burce/code/ArcticLatent.github.io";
/// The demo's project holding its sessions.
const HOME: &str = "/home/burce";

/// The sidebar's projects, by folder, in order.
fn order(ui: &Ui) -> Vec<String> {
    ui.app()
        .projects
        .iter()
        .filter(|p| !p.other)
        .map(|p| p.directory.clone())
        .collect()
}

/// Ticks or clears the box labelled `label`.
fn tick(ui: &Ui, label: &str) {
    ui.find(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Checkbox))
        .unwrap_or_else(|| panic!("no box labelled {label:?}"))
        .invoke_accessible_default_action();
}

/// The demo, its requests to the server so far thrown away.
fn demo_ui() -> Ui {
    // Tall enough for every project's row to be in sight.
    let ui = ui_at(demo::app(), (harlo::fit::WINDOW.0, 1500.0));
    drop(ui.driver.take_tasks());
    ui
}

#[test]
fn a_projects_menu_offers_what_can_be_done_to_it() {
    let ui = demo_ui();
    ui.right_click("harlo");
    let app = ui.app();
    assert_eq!(app.picker, Some(Picker::ProjectMenu));
    assert_eq!(app.menu_for.as_deref(), Some(HARLO));
    drop(app);
    for item in [
        "New session here",
        "Project settings",
        "Rename…",
        "Colour and icon",
        "Move up",
        "Move down",
        "Open folder",
        "Open a terminal here",
        "Copy path",
        "Delete…",
    ] {
        assert!(ui.shows(item), "{item}");
    }

    // Its settings open at it, and the menu closes.
    ui.press("Project settings");
    let app = ui.app();
    assert_eq!(app.picker, None);
    assert_eq!(app.sheets.open, Some(Sheet::Settings));
    assert_eq!(app.sheets.section, Section::Projects);
    assert_eq!(app.sheets.projects.shown.as_deref(), Some(HARLO));
    drop(app);

    // The first project can't move up; a new session starts in it.
    ui.send(Message::Sheet(SheetEvent::Close));
    ui.right_click("ArcticLatent.github.io");
    assert!(!ui.shows("Move up"));
    assert!(ui.shows("Move down"));
    ui.press("New session here");
    let app = ui.app();
    assert_eq!(app.picker, None);
    assert_eq!(app.active, None);
    assert_eq!(app.new_folder.as_deref(), Some(ARCTIC));
}

#[test]
fn moving_a_project_up_or_down_changes_the_sidebars_order() {
    let ui = demo_ui();
    assert_eq!(order(&ui), [ARCTIC, HARLO, HOME]);
    ui.right_click("harlo");
    ui.press("Move up");
    assert_eq!(order(&ui), [HARLO, ARCTIC, HOME]);
    ui.right_click("harlo");
    ui.press("Move down");
    ui.right_click("harlo");
    ui.press("Move down");
    assert_eq!(order(&ui), [ARCTIC, HOME, HARLO]);
    assert!(
        ui.app().layout().order.starts_with(&[ARCTIC.to_owned()]),
        "kept for next time"
    );
}

#[test]
fn a_dragged_project_shows_where_it_goes_and_moves_there_when_dropped() {
    let ui = demo_ui();
    let resting = ui.find("harlo").len();
    // Held over the first project's top half, a line shows it would go
    // first, and a lifted copy of it follows the pointer.
    ui.drag_onto("harlo", "ArcticLatent.github.io", true, false);
    let place = ui.app().drop.clone().expect("a place to go");
    assert_eq!(place.landing.before(), Some(ARCTIC));
    assert_eq!(order(&ui), [ARCTIC, HARLO, HOME], "not moved yet");
    assert_eq!(ui.find("harlo").len(), resting + 1, "a lifted copy");
    // Dropped there, it goes there, and the copy goes away.
    ui.drag_onto("harlo", "ArcticLatent.github.io", true, true);
    assert_eq!(order(&ui), [HARLO, ARCTIC, HOME]);
    assert_eq!(ui.app().drop, None);
    assert_eq!(ui.find("harlo").len(), resting, "the copy put down");

    // Dropped over another project's sessions, it goes after that project.
    ui.drag_onto("harlo", "hi how are you", false, true);
    assert_eq!(order(&ui), [ARCTIC, HOME, HARLO]);

    // Where it is already, nothing shows and nothing moves.
    ui.drag_onto("harlo", "harlo", true, false);
    assert_eq!(ui.app().drop, None);
}

#[test]
fn renaming_a_project_asks_for_the_name_and_sends_it_to_the_server() {
    let ui = demo_ui();
    ui.right_click("harlo");
    ui.press("Rename…");
    let app = ui.app();
    assert_eq!(app.picker, None);
    assert_eq!(
        app.dialog.as_ref().map(|d| d.asking.clone()),
        Some(Asking::RenameProject(HARLO.to_owned()))
    );
    drop(app);
    assert!(ui.shows("Rename project"));

    // Escape puts it away, and nothing is sent.
    drop(ui.driver.take_tasks());
    ui.key(Key::Escape);
    assert_eq!(ui.app().dialog, None);
    assert!(ui.driver.take_tasks().is_empty());

    // Enter in the name saves it.
    ui.right_click("harlo");
    ui.press("Rename…");
    drop(ui.driver.take_tasks());
    ui.enter("Name", "Harlo app");
    assert_eq!(ui.app().dialog, None);
    assert_eq!(ui.driver.take_tasks().len(), 1, "a request to the server");
}

#[test]
fn deleting_a_project_asks_and_ticking_the_box_goes_as_far_as_the_server() {
    let ui = demo_ui();
    ui.right_click("harlo");
    ui.press("Delete…");
    assert!(ui.shows("Delete \u{201c}harlo\u{201d}?"));
    assert!(ui.shows("Also delete its sessions from the server"));
    assert!(ui.shows("Remove"));

    // Ticked, it says so and the button warns.
    ui.press("Cancel");
    assert_eq!(ui.app().dialog, None);
    ui.right_click("harlo");
    ui.press("Delete…");
    tick(&ui, "Also delete its sessions from the server");
    assert!(ui.shows("Delete for good"));
    assert!(ui.shows(
        "Its sessions, archived ones too, are deleted from the server for good. The folder \
         and its files stay."
    ));
    ui.send(Message::Dialog(DialogEvent::ForGood));

    // Left clear, it only leaves the sidebar: nothing goes to the server.
    ui.press("Remove");
    assert_eq!(ui.app().dialog, None);
    assert_eq!(order(&ui), [ARCTIC, HOME]);
    assert!(ui.app().hidden_projects().contains(&HARLO.to_owned()));
}

#[test]
fn a_projects_colour_is_picked_from_its_menu() {
    let ui = demo_ui();
    ui.right_click("harlo");
    ui.press("Colour and icon");
    assert_eq!(ui.app().picker, Some(Picker::ProjectLook));
    for item in ["No colour", "Blue", "Gray", "Choose an image…"] {
        assert!(ui.shows(item), "{item}");
    }
    drop(ui.driver.take_tasks());
    ui.press("Blue");
    assert_eq!(ui.app().picker, None);
    assert_eq!(ui.driver.take_tasks().len(), 1, "a request to the server");
}

#[test]
fn a_sessions_menu_renames_forks_archives_or_deletes_it() {
    let ui = demo_ui();
    ui.right_click("hi how are you");
    let app = ui.app();
    assert_eq!(app.picker, Some(Picker::SessionRowMenu));
    assert_eq!(app.menu_for.as_deref(), Some("ses_demo_00"));
    drop(app);
    for item in ["Rename…", "Fork", "Archive", "Delete…"] {
        assert!(ui.shows(item), "{item}");
    }

    // Renaming starts from its name, and an empty one can't be saved.
    ui.press("Rename…");
    assert!(ui.shows("Rename session"));
    assert_eq!(
        ui.app().dialog.as_ref().map(|d| d.name.clone()).as_deref(),
        Some("hi how are you")
    );
    drop(ui.driver.take_tasks());
    ui.enter("Name", "  ");
    assert!(ui.app().dialog.is_some(), "still asking");
    assert!(ui.driver.take_tasks().is_empty());
    ui.enter("Name", "Greeting");
    assert_eq!(ui.app().dialog, None);
    assert_eq!(ui.driver.take_tasks().len(), 1, "a request to the server");

    // Deleting asks; left clear it archives, ticked it deletes for good.
    ui.right_click("hi how are you");
    ui.press("Delete…");
    assert!(ui.shows("Delete \u{201c}hi how are you\u{201d}?"));
    assert!(ui.shows("It leaves the lists and stays on the server, archived."));
    tick(&ui, "Also delete it from the server");
    assert!(ui.shows("Delete for good"));
    drop(ui.driver.take_tasks());
    ui.press("Delete for good");
    assert_eq!(ui.app().dialog, None);
    assert_eq!(ui.driver.take_tasks().len(), 1, "a request to the server");
}

#[test]
fn the_menu_key_opens_the_menu_of_the_row_the_keyboard_is_on() {
    let ui = demo_ui();
    ui.f6_to(SIDEBAR);
    // The list starts on its first row, the first project.
    ui.key(Key::Menu);
    let app = ui.app();
    assert_eq!(app.picker, Some(Picker::ProjectMenu));
    assert_eq!(app.menu_for.as_deref(), Some(ARCTIC));
}

/// A session open in a tab, of a project the sidebar doesn't list, is
/// asked about by its name.
#[test]
fn a_session_outside_the_sidebar_is_deleted_by_its_name() {
    let mut snapshot = demo::snapshot();
    let mut session = snapshot.sessions[0].clone();
    "ses_elsewhere".clone_into(&mut session.id);
    "prj_gone".clone_into(&mut session.project_id);
    session.title = Some("Lexer".into());
    snapshot.sessions.push(session);
    let mut app = demo::new_app();
    let _ = app.update(Message::Tick(demo::now()));
    let _ = app.update(demo::connected(snapshot));
    let ui = ui(app);
    ui.send(Message::OpenSession("ses_elsewhere".into()));
    ui.press("Session actions");
    ui.press("Delete…");
    assert!(ui.shows("Delete \u{201c}Lexer\u{201d}?"));
}
