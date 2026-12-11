//! How the window is arranged: the tool panel on the right, the side panels
//! making way in a narrow window, the edges the user drags, the terminals
//! under the center, and the center's tabs.
//!
//! Each test opens the real window headless and drives it as the user would:
//! rail buttons, tabs, and pointer drags on the edges.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::{Message, Panel};
use harlo::fit;
use slint::ComponentHandle as _;
use support::{demo, ui, ui_at};

/// Two sessions from the demo, and their titles.
const FIRST: (&str, &str) = ("ses_demo_00", "hi how are you");
const SECOND: (&str, &str) = ("ses_demo_03", "pi update");

#[test]
fn the_right_rail_shows_one_panel_at_a_time() {
    let ui = ui(demo::app());
    assert_eq!(ui.app().panel, None, "it starts with no panel");

    ui.open("Todos");
    assert!(ui.app().panel_shown(Panel::Todos));
    assert!(ui.shows("Close Todos"), "its header");

    // The next one takes its place.
    ui.open("Context");
    assert!(ui.app().panel_shown(Panel::Context));
    assert!(!ui.app().panel_shown(Panel::Todos));

    // The lit button closes it, and so does its header's close button.
    ui.open("Context");
    assert_eq!(ui.app().panel, None);
    assert!(!ui.shows("Close Context"));
    ui.open("Notes");
    ui.press("Close Notes");
    assert_eq!(ui.app().panel, None);
}

/// Where the home page's question is: it sits in the middle of the center,
/// so it moves as a panel or the terminals take room.
fn question_at(ui: &support::Ui) -> (f32, f32) {
    let found = ui.find("What are we working on?");
    let at = found.first().expect("the home page").absolute_position();
    (at.x, at.y)
}

#[test]
fn a_panel_slides_in_and_out() {
    let ui = ui(demo::app());
    // Once the window has been up a moment, the rail beside the panel
    // slides with it: the panel takes the room of the rail's names.
    ui.wait(300);
    let (closed, _) = question_at(&ui);

    ui.press("Todos");
    ui.wait(100);
    let (halfway, _) = question_at(&ui);
    ui.wait(support::SLIDE_MS);
    let (open, _) = question_at(&ui);
    assert!(
        open < halfway && halfway < closed,
        "the center makes way gradually: {closed}, {halfway}, {open}"
    );
    let note = ui
        .window
        .global::<harlo::ui::State>()
        .get_todos_card()
        .note
        .to_string();
    assert!(
        !note.is_empty() && ui.shows(&note),
        "the panel's body: {note:?}"
    );

    // Closing, it keeps its body as it slides away.
    ui.press("Close Todos");
    assert_eq!(ui.app().panel, None);
    ui.wait(50);
    assert!(ui.shows(&note), "still sliding, not blank");
    let (going, _) = question_at(&ui);
    assert!(open < going && going < closed, "{open}, {going}, {closed}");
    ui.wait(support::SLIDE_MS);
    let back = question_at(&ui).0;
    assert!(
        (back - closed).abs() < 0.5,
        "back where it was: {back}, {closed}"
    );
    assert!(!ui.shows("Close Todos"));
}

#[test]
fn a_panel_maximizes_and_comes_back() {
    let ui = ui(demo::app());
    ui.open("Changes");
    ui.press("Maximize");
    assert_eq!(ui.app().maximized, Some(Panel::Changes));
    assert!(ui.shows("Restore"));

    ui.press("Restore");
    assert_eq!(ui.app().maximized, None);
    assert!(ui.app().panel_shown(Panel::Changes), "back on the right");

    // Closing a maximized panel closes it outright.
    ui.press("Maximize");
    ui.press("Close Changes");
    assert_eq!(ui.app().maximized, None);
    assert_eq!(ui.app().panel, None);
}

#[test]
fn a_narrow_window_folds_the_panel_then_the_sidebar() {
    let ui = ui(demo::app());
    ui.open("Changes");
    assert!(ui.app().shown().sidebar.is_some());

    // 1,100 px leaves room for the sidebar beside the main area, not the panel too.
    ui.resize(1100.0);
    assert!(!ui.app().panel_shown(Panel::Changes));
    assert_eq!(ui.app().panel, Some(Panel::Changes), "still chosen");
    assert!(ui.app().shown().sidebar.is_some());
    assert!(ui.app().main_width() >= fit::MAIN_MIN);

    ui.resize(800.0);
    assert_eq!(ui.app().shown().sidebar, None);
    assert!(ui.app().sidebar, "still chosen");

    // Both come back when there's room.
    ui.resize(fit::WINDOW.0);
    assert!(ui.app().panel_shown(Panel::Changes));
    assert!(ui.app().shown().sidebar.is_some());
}

#[test]
fn a_panel_opened_without_room_stays_and_the_sidebar_makes_way() {
    let ui = ui_at(demo::app(), (1100.0, fit::WINDOW.1));
    ui.open("Files");
    assert!(ui.app().panel_shown(Panel::Files), "kept on screen");
    assert_eq!(ui.app().shown().sidebar, None, "the sidebar made way");

    // Opening the sidebar again keeps it instead, and the panel makes way.
    ui.press("Toggle sidebar");
    assert!(ui.app().shown().sidebar.is_some());
    assert!(!ui.app().panel_shown(Panel::Files));

    // Once both fit, neither is kept: narrowing folds the panel first again.
    ui.resize(fit::WINDOW.0);
    assert!(ui.app().panel_shown(Panel::Files));
    ui.resize(1100.0);
    assert!(!ui.app().panel_shown(Panel::Files));
    assert!(ui.app().shown().sidebar.is_some());
}

#[test]
fn dragging_the_edges_resizes_within_limits() {
    let ui = ui(demo::app());
    ui.open("Notes");

    ui.drag("Sidebar width", (40.0, 0.0));
    assert_eq!(ui.app().shown().sidebar, Some(fit::SIDEBAR + 40.0));
    ui.drag("Panel width", (-60.0, 0.0));
    assert_eq!(ui.app().shown().panel, Some(fit::PANEL + 60.0));

    // Neither gets narrower than its least, nor squeezes the main area.
    ui.drag("Sidebar width", (-500.0, 0.0));
    assert_eq!(ui.app().shown().sidebar, Some(fit::SIDEBAR_RANGE.0));
    ui.drag("Panel width", (-2000.0, 0.0));
    let widest = (fit::WINDOW.0 - fit::SIDEBAR_RANGE.0 - fit::MAIN_MIN).min(fit::PANEL_RANGE.1);
    assert_eq!(ui.app().shown().panel, Some(widest));
    assert!(ui.app().main_width() >= fit::MAIN_MIN);

    // The sizes are saved with the layout.
    let layout = ui.app().layout();
    assert_eq!(layout.sidebar_width, Some(220));
    assert_eq!(layout.panel_width, Some(720));
    assert_eq!(layout.panel.as_deref(), Some("Notes"));
}

#[test]
fn the_terminals_open_in_a_strip_under_the_center() {
    // Real shells, in a scratch folder named like the project.
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let folder = scratch.path().join("harlo");
    std::fs::create_dir(&folder).expect("the folder");
    let ui = ui(demo::app().terminal_shell("/bin/sh", folder.to_string_lossy()));
    assert!(!ui.app().terminals_shown());

    // The rail button starts the first terminal, and its strip rises.
    let (_, down) = question_at(&ui);
    ui.press("Terminal");
    assert!(ui.app().terminals_shown());
    ui.wait(100);
    let (_, rising) = question_at(&ui);
    ui.wait(support::SLIDE_MS);
    let (_, up) = question_at(&ui);
    assert!(up < rising && rising < down, "{down}, {rising}, {up}");
    assert_eq!(ui.tabs("harlo").len(), 1);

    // Another one opens beside it and is shown.
    ui.press("New terminal");
    let ids: Vec<u32> = ui.app().terminals.shells().iter().map(|s| s.id).collect();
    assert_eq!(ui.tabs("harlo").len(), 2);
    assert_eq!(
        ui.app().terminals.active().map(|s| s.id),
        ids.last().copied()
    );
    ui.tabs("harlo")[0].invoke_accessible_default_action();
    assert_eq!(
        ui.app().terminals.active().map(|s| s.id),
        ids.first().copied()
    );

    // Closing one shows its neighbour.
    ui.press("Close harlo");
    assert_eq!(ui.app().terminals.shells().len(), 1);
    assert!(ui.app().terminals.active().is_some());

    // The top edge drags taller.
    ui.drag("Terminal height", (0.0, -100.0));
    assert!((ui.app().terminal_height() - (fit::TERMINAL + 100.0)).abs() < 0.5);
    assert_eq!(ui.app().layout().terminal_height, Some(360));

    // Hiding keeps them for the rail button to bring back.
    ui.press("Hide terminals");
    assert!(!ui.app().terminals_shown());
    assert_eq!(ui.app().terminals.shells().len(), 1);
    ui.wait(100);
    let (_, sinking) = question_at(&ui);
    assert!(up < sinking && sinking < down, "it slides down: {sinking}");
    ui.wait(support::SLIDE_MS);
    let (_, gone) = question_at(&ui);
    assert!((gone - down).abs() < 0.5, "and is gone: {gone}, {down}");
    ui.open("Terminal");
    assert!(ui.app().terminals_shown());
}

#[test]
fn the_center_has_a_tab_for_each_session() {
    let ui = ui(demo::app());
    assert_eq!(ui.tabs("New session").len(), 1, "the start screen's tab");

    ui.send(Message::OpenSession(FIRST.0.into()));
    ui.send(Message::OpenSession(SECOND.0.into()));
    assert!(
        ui.tabs("New session").is_empty(),
        "gone once a session shows"
    );
    assert_eq!(ui.tabs(FIRST.1).len(), 1);
    assert_eq!(ui.app().active.as_deref(), Some(SECOND.0));

    // Clicking a tab shows its session; Ctrl+Tab goes round.
    ui.tabs(FIRST.1)[0].invoke_accessible_default_action();
    assert_eq!(ui.app().active.as_deref(), Some(FIRST.0));
    ui.send(Message::CycleTab { back: false });
    assert_eq!(ui.app().active.as_deref(), Some(SECOND.0));
    ui.send(Message::CycleTab { back: false });
    assert_eq!(
        ui.app().active.as_deref(),
        Some(FIRST.0),
        "round from the end"
    );

    // Its close button closes it.
    ui.press(&format!("Close {}", FIRST.1));
    assert!(ui.tabs(FIRST.1).is_empty());
    assert_eq!(ui.app().active.as_deref(), Some(SECOND.0));
}

/// Where a tab is across the window: its left and right edges.
fn span(tab: &i_slint_backend_testing::ElementHandle) -> (f32, f32) {
    let at = tab.absolute_position();
    (at.x, at.x + tab.size().width)
}

#[test]
fn the_tab_strip_scrolls_and_keeps_the_shown_tab_in_sight() {
    /// More sessions than a narrow center has room for tabs.
    const OPENED: usize = 8;
    /// The window's width for this test: room for about three tabs.
    const NARROW: f32 = 1000.0;

    let ui = ui(demo::app());
    ui.resize(NARROW);
    // (The demo's older sessions: each has a title of its own.)
    let sessions: Vec<(String, String)> = (0..OPENED)
        .map(|i| {
            let id = format!("ses_demo_{:02}", 12 + i);
            let title = ui.app().title(&id);
            (id, title)
        })
        .collect();
    for (id, _) in &sessions {
        ui.send(Message::OpenSession(id.clone()));
    }
    ui.wait(50);

    // The strip ends where the window does. (A tab scrolled out of sight
    // isn't found at all.)
    let rail = NARROW;
    let shown = |title: &str| {
        ui.tabs(title)
            .first()
            .map(span)
            .is_some_and(|(left, right)| left >= 0.0 && right <= rail + 1.0)
    };
    let (first, last) = (&sessions[0].1, &sessions[OPENED - 1].1);
    assert!(shown(last), "the session opened last is the one shown");
    assert!(!shown(first), "the first tab is out of sight to the left");

    // Showing another session brings its tab into sight.
    ui.send(Message::OpenSession(sessions[0].0.clone()));
    ui.wait(50);
    assert!(shown(first), "the first tab is back in sight");
    assert!(!shown(last), "and the last one makes way");

    // The wheel moves the strip along, as far as its ends.
    let before = span(&ui.tabs(first)[0]).0;
    ui.wheel(first, -2);
    assert!(!shown(first), "wheeling down moves the tabs to the left");
    assert_eq!(
        ui.app().active.as_deref(),
        Some(sessions[0].0.as_str()),
        "the session shown stays the same"
    );
    ui.wheel(&sessions[3].1, 20);
    assert!(
        (span(&ui.tabs(first)[0]).0 - before).abs() < 1.0,
        "and wheeling up stops at the first tab"
    );
}

#[test]
fn a_full_tab_strip_lists_every_open_tab() {
    /// More sessions than a narrow center has room for tabs.
    const OPENED: usize = 8;
    /// The tab bar's height: the menu's rows are under it.
    const BAR: f32 = 43.0;

    let ui = ui(demo::app());
    assert!(!ui.shows("Open tabs"), "no list while the tabs fit");
    ui.resize(1000.0);
    let sessions: Vec<(String, String)> = (0..OPENED)
        .map(|i| {
            let id = format!("ses_demo_{:02}", 12 + i);
            let title = ui.app().title(&id);
            (id, title)
        })
        .collect();
    for (id, _) in &sessions {
        ui.send(Message::OpenSession(id.clone()));
    }
    ui.wait(50);

    // The button says how many tabs are out of sight, and lists them all.
    assert!(
        ui.described("Open tabs").ends_with("out of sight"),
        "{}",
        ui.described("Open tabs")
    );
    ui.press("Open tabs");
    ui.wait(50);
    assert!(
        ui.shows(&format!("Open tabs · {OPENED}")),
        "the menu's heading"
    );

    // The filter narrows the list; choosing a tab shows it.
    let first = &sessions[0];
    ui.fill("Filter tabs", &first.1);
    ui.wait(50);
    // (The menu's row, under the strip: not the tab of the same name.)
    ui.button_where(&first.1, |e| e.absolute_position().y > BAR)
        .invoke_accessible_default_action();
    ui.wait(50);
    assert_eq!(ui.app().active.as_deref(), Some(first.0.as_str()));
    assert!(!ui.shows("Filter tabs"), "the menu closes");
    let at = span(&ui.tabs(&first.1)[0]);
    assert!(at.0 >= 0.0 && at.1 <= 1001.0, "its tab is in sight: {at:?}");
}
