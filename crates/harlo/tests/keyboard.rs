//! The keyboard reaches what the pointer does.
//!
//! Tab stops on each control and once on each group: a rail, a tab strip,
//! the sidebar's list. The arrow keys move within a group, Enter or Space
//! presses, and F6 goes round the parts of the window, since Tab belongs
//! to the composer, the editor and a terminal. The shortcuts there were
//! stay as they are.

// Rust guideline compliant 2026-10-09

mod support;

use std::time::Duration;

use harlo::app::{Message, SheetEvent};
use harlo::model::Picker;
use harlo::ui::{Keyboard, RowKind, State};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle as _, LogicalPosition, Model as _};
use support::part::{COMPOSER, CONTENT, CONTROLS, PANEL, PANELS, RAIL, SIDEBAR, TABS, TERMINAL};
use support::tasks::Tasks;
use support::{Ui, demo, ui};

/// A session of the demo's.
const PI_UPDATE: &str = "ses_demo_03";

/// How often the window asks whether what has the keyboard is still
/// there, with room to spare: `Motion.watch` is 100 ms.
const WATCH_MS: u64 = 120;

/// The window with a session open and its history empty.
fn chatting() -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let ui = ui(app);
    let _ = ui.messages();
    ui
}

/// The titles of the sidebar's rows.
fn sidebar_rows(ui: &Ui) -> Vec<(RowKind, String, String)> {
    ui.window
        .global::<State>()
        .get_sidebar_rows()
        .iter()
        .map(|row| (row.kind, row.id.to_string(), row.title.to_string()))
        .collect()
}

#[test]
fn f6_goes_round_the_parts_that_show_and_shift_f6_goes_back() {
    // The start screen, the keyboard in the composer; no panel, no terminal.
    let ui = ui(demo::app());
    let round: Vec<i32> = (0..7)
        .map(|_| {
            ui.key(Key::F6);
            ui.part()
        })
        .collect();
    assert_eq!(
        round,
        [CONTROLS, PANELS, RAIL, SIDEBAR, TABS, CONTENT, COMPOSER]
    );
    ui.key_with(Key::Shift, Key::F6);
    assert_eq!(ui.part(), CONTENT);
    ui.key_with(Key::Shift, Key::F6);
    assert_eq!(ui.part(), TABS);

    // An open panel and the terminals join the round.
    ui.open("Changes");
    ui.f6_to(PANEL);
    assert_eq!(ui.keyboard_on(), "Maximize");
    ui.key(Key::F6);
    assert_eq!(ui.part(), PANELS);
}

#[test]
fn the_footer_is_one_tab_stop_and_the_arrow_keys_move_along_it() {
    let ui = ui(demo::app());
    ui.f6_to(RAIL);
    assert_eq!(ui.keyboard_on(), "Settings");
    ui.key(Key::RightArrow);
    assert_eq!(ui.keyboard_on(), "Usage");
    ui.key(Key::LeftArrow);
    assert_eq!(ui.keyboard_on(), "Settings");
    ui.key(Key::LeftArrow);
    assert_eq!(ui.keyboard_on(), "Settings", "it stops at its end");
    ui.key(Key::End);
    assert_eq!(ui.keyboard_on(), "Terminal");
    ui.key(Key::LeftArrow);
    assert_eq!(ui.keyboard_on(), "Stats");
    ui.key(Key::Home);
    assert_eq!(ui.keyboard_on(), "Settings");
    // Tab leaves the footer: its other buttons are no stops of their own.
    ui.key(Key::Tab);
    let after = ui.keyboard_on();
    assert!(
        !["Usage", "Stats", "Terminal", "Settings"].contains(&after.as_str()),
        "{after}"
    );
    // And Shift+Tab comes back to the button it was on.
    ui.key_with(Key::Shift, Key::Tab);
    assert_eq!(ui.keyboard_on(), "Settings");
    // The tools row, likewise.
    ui.f6_to(PANELS);
    assert_eq!(ui.keyboard_on(), "Context");
    ui.key(Key::End);
    assert_eq!(ui.keyboard_on(), "Side questions");
    ui.key(Key::LeftArrow);
    assert_eq!(ui.keyboard_on(), "Memory");
    ui.key(Key::Tab);
    assert_ne!(ui.keyboard_on(), "Context");
}

#[test]
fn enter_and_space_press_what_has_the_keyboard() {
    let ui = ui(demo::app());
    ui.f6_to(PANELS);
    assert_eq!(ui.keyboard_on(), "Context");
    ui.key(Key::Space);
    assert!(
        ui.app().panel_shown(harlo::app::Panel::Context),
        "Space presses the button"
    );
    ui.f6_to(RAIL);
    ui.key(Key::Return);
    assert!(ui.app().sheets.open.is_some(), "Enter opens Settings");
}

#[test]
fn the_sidebars_list_is_one_tab_stop() {
    let ui = ui(demo::app());
    let rows = sidebar_rows(&ui);
    ui.f6_to(SIDEBAR);
    assert_eq!(ui.keyboard_on(), rows[0].2);
    ui.key(Key::DownArrow);
    assert_eq!(ui.keyboard_on(), rows[1].2);
    ui.key(Key::End);
    assert_eq!(ui.keyboard_on(), rows.last().expect("rows").2);
    ui.key(Key::Home);
    assert_eq!(ui.keyboard_on(), rows[0].2);

    // Enter opens the session the keyboard is on.
    let (at, session) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.0 == RowKind::Session)
        .expect("a session's row");
    for _ in 0..at {
        ui.key(Key::DownArrow);
    }
    let _ = ui.messages();
    ui.key(Key::Return);
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::OpenSession(id) if *id == session.1)),
        "{session:?}"
    );

    // Tab leaves the list: no row is a stop of its own.
    ui.key(Key::Tab);
    let after = ui.keyboard_on();
    assert!(rows.iter().all(|row| row.2 != after), "{after}");
}

#[test]
fn the_list_starts_on_the_open_session() {
    let ui = chatting();
    let open = ui
        .window
        .global::<State>()
        .get_sidebar_rows()
        .iter()
        .find(|row| row.selected)
        .expect("the open session's row")
        .title
        .to_string();
    ui.f6_to(SIDEBAR);
    assert_eq!(ui.keyboard_on(), open);
}

#[test]
fn tab_in_the_composer_still_switches_the_agent() {
    let ui = chatting();
    ui.key(Key::Tab);
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::CycleAgent { back: false })),
        "Tab is the composer's"
    );
    assert_eq!(ui.keyboard_on(), "", "and the keyboard stays in it");
}

#[test]
fn settings_keep_the_keyboard_and_give_it_back() {
    let ui = chatting();
    ui.press("Settings");
    ui.turn();
    assert!(ui.app().sheets.open.is_some());
    // Tab goes round inside the card, never to what is behind it.
    let mut seen = Vec::new();
    for _ in 0..80 {
        ui.key(Key::Tab);
        seen.push(ui.keyboard_on());
    }
    assert!(seen.iter().any(|on| on == "General"), "{seen:?}");
    assert!(seen.iter().any(|on| on == "Close"), "{seen:?}");
    for behind in ["Toggle sidebar", "Add a project", "Context", "Attach files"] {
        assert!(seen.iter().all(|on| on != behind), "{behind}: {seen:?}");
    }
    // The sections are one stop: General comes round once a lap.
    let lap = seen.iter().position(|on| on == "General").expect("General");
    let next = seen[lap + 1..]
        .iter()
        .position(|on| on == "General")
        .expect("another lap");
    assert!(
        seen[lap + 1..lap + 1 + next]
            .iter()
            .all(|on| on != "Appearance"),
        "{seen:?}"
    );

    // The arrow keys move along the sections, and Enter opens one.
    while ui.keyboard_on() != "General" {
        ui.key(Key::Tab);
    }
    ui.key(Key::DownArrow);
    assert_eq!(ui.keyboard_on(), "Appearance");
    let _ = ui.messages();
    ui.key(Key::Return);
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::Sheet(SheetEvent::Section(_)))),
        "Enter opens the section"
    );
    assert_eq!(ui.keyboard_on(), "Appearance", "which keeps the keyboard");

    // Escape closes the card, and the composer has the keyboard again.
    ui.key(Key::Escape);
    ui.turn();
    assert!(ui.app().sheets.open.is_none());
    let _ = ui.messages();
    ui.key(Key::Tab);
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::CycleAgent { .. }))
    );
}

#[test]
fn what_goes_away_with_the_keyboard_on_it_gives_it_back() {
    let ui = chatting();
    ui.open("Changes");
    ui.f6_to(PANEL);
    ui.key(Key::Tab);
    assert_eq!(ui.keyboard_on(), "Close Changes");
    ui.key(Key::Return);
    ui.wait(support::SLIDE_MS);
    assert!(
        ui.app().panel.is_none(),
        "the panel closed, its button with it"
    );
    // No key reaches a window whose keyboard is on nothing: it notices
    // once two questions went unanswered.
    for _ in 0..4 {
        ui.wait(WATCH_MS);
    }
    assert!(!ui.window.global::<Keyboard>().get_held());
    ui.key(Key::F6);
    assert_eq!(ui.part(), CONTROLS, "it is in the composer again");
}

#[test]
fn what_stays_keeps_the_keyboard() {
    let ui = chatting();
    ui.f6_to(RAIL);
    ui.key(Key::End);
    assert_eq!(ui.keyboard_on(), "Terminal");
    // The window asks again and again; the answer may come a turn late,
    // as it does when nothing else wakes the window between two questions.
    for _ in 0..12 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(WATCH_MS));
        ui.turn();
    }
    assert_eq!(ui.keyboard_on(), "Terminal");
    ui.key(Key::LeftArrow);
    assert_eq!(
        ui.keyboard_on(),
        "Stats",
        "the footer still has the keyboard"
    );
}

#[test]
fn an_open_menu_keeps_tab_from_wandering() {
    let ui = chatting();
    ui.f6_to(CONTROLS);
    let before = ui.keyboard_on();
    ui.send(Message::TogglePicker(Picker::Shield));
    ui.turn();
    assert_eq!(ui.app().picker, Some(Picker::Shield));
    ui.key(Key::Tab);
    ui.key(Key::Tab);
    assert_eq!(ui.keyboard_on(), before);
    assert_eq!(ui.app().picker, Some(Picker::Shield), "still open");
    // The arrow keys are the menu's.
    let at = ui.app().picker_index;
    ui.key(Key::DownArrow);
    assert_ne!(ui.app().picker_index, at);
    ui.key(Key::Escape);
    assert_eq!(ui.app().picker, None);
    assert_eq!(ui.keyboard_on(), before, "the keyboard is where it was");
}

#[test]
fn the_tabs_are_one_tab_stop() {
    let ui = chatting();
    ui.send(Message::NewSession(None));
    ui.turn();
    let titles: Vec<String> = ui
        .window
        .global::<State>()
        .get_documents()
        .iter()
        .map(|tab| tab.title.to_string())
        .collect();
    assert_eq!(titles.len(), 2, "{titles:?}");
    ui.f6_to(TABS);
    assert_eq!(ui.keyboard_on(), titles[1], "the shown tab");
    ui.key(Key::LeftArrow);
    assert_eq!(ui.keyboard_on(), titles[0]);
    ui.key(Key::LeftArrow);
    assert_eq!(ui.keyboard_on(), titles[0], "it stops at its end");
    ui.key(Key::End);
    assert_eq!(ui.keyboard_on(), titles[1]);
    ui.key(Key::Home);
    // Tab leaves the strip.
    ui.key(Key::Tab);
    assert!(!titles.contains(&ui.keyboard_on()), "{}", ui.keyboard_on());
    // Coming back, the strip's stop is the shown tab again.
    ui.key_with(Key::Shift, Key::Tab);
    assert_eq!(ui.keyboard_on(), titles[1]);
    // Enter shows the tab the keyboard is on.
    ui.key(Key::LeftArrow);
    let _ = ui.messages();
    ui.key(Key::Return);
    assert!(
        ui.messages()
            .iter()
            .any(|m| matches!(m, Message::ShowDocument(_))),
    );
}

#[test]
fn an_edge_moves_with_the_arrow_keys() {
    let ui = ui(demo::app());
    // The edges come after the footer, the last part of the window.
    ui.f6_to(RAIL);
    ui.tab_to("Sidebar width");
    let before = ui.app().layout().sidebar_width.expect("a width");
    ui.key(Key::RightArrow);
    assert_eq!(ui.app().layout().sidebar_width, Some(before + 16));
    ui.key(Key::LeftArrow);
    ui.key(Key::LeftArrow);
    assert_eq!(ui.app().layout().sidebar_width, Some(before - 16));
}

#[test]
fn a_terminal_keeps_f6_and_control_f6_leaves_it() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let ui = ui(demo::app().terminal_shell("/bin/sh", scratch.path().to_string_lossy()));
    let mut tasks = Tasks::new();
    ui.open("Terminal");
    assert!(
        tasks.until(&ui, Duration::from_secs(10), |ui| {
            ui.app()
                .terminals
                .active()
                .is_some_and(|shell| !shell.screen.text().concat().is_empty())
        }),
        "the shell prompts"
    );
    // A click in the terminal gives it the keyboard.
    let screen = ui
        .find("Terminal screen")
        .into_iter()
        .next()
        .expect("the terminal");
    let at = screen.absolute_position();
    let size = screen.size();
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    let window = ui.window.window();
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    let keyboard = ui.window.global::<Keyboard>();
    assert!(keyboard.get_in_terminal());

    // Plain F6 is the shell's programs'.
    let left = keyboard.get_leave();
    ui.key(Key::F6);
    assert_eq!(keyboard.get_leave(), left);
    assert!(keyboard.get_in_terminal());
    // Ctrl+F6 leaves the terminal, for the rail before it going back.
    ui.key_with(Key::Control, Key::F6);
    assert_eq!(keyboard.get_leave(), left + 1);
    assert_eq!(ui.part(), RAIL);
    assert!(!keyboard.get_in_terminal());
    // And F6 comes round to it again.
    ui.f6_to(TERMINAL);
    assert!(keyboard.get_in_terminal());
}
