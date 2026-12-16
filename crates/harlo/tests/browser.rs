//! The browser's panel: offered only when it's turned on, its tabs and its
//! address, what a page asks, and what shows when there's no page. The
//! browser here only remembers what it's asked; tools/browser-panel.py
//! drives a real one.

// Rust guideline compliant 2026-10-09

mod support;

use std::path::PathBuf;

use harlo::app::browser::{Browser, BrowserEvent, Life, Places};
use harlo::app::{Message, Panel, Setting, SheetEvent};
use harlo::fit;
use harlo_browser::wire::{Ask, FIRST_POPUP, Page, Question, Tab, Tell};
use harlo_browser::{Heard, Runtime};
use support::{Ui, demo, ui};

/// Folders that aren't there: nothing here reads or writes them.
fn places() -> Places {
    let nowhere = PathBuf::from("/nonexistent/harlo-browser-test");
    Places {
        runtime: Runtime::new(nowhere.join("browser")),
        program: nowhere.join("helper"),
        profile: nowhere.join("profile"),
        downloads: nowhere.join("downloads"),
    }
}

/// The window with the browser turned on and its panel open.
fn open() -> Ui {
    let mut app = demo::app();
    app.browser = Browser::pretending(places());
    app.preferences.browser = true;
    let ui = ui(app);
    ui.press("Browser");
    ui.wait(support::SLIDE_MS);
    assert!(ui.app().panel_shown(Panel::Browser));
    ui
}

fn event(ui: &Ui, event: BrowserEvent) {
    ui.send(Message::Browser(event));
    ui.turn();
}

/// The panel's width on screen.
fn width(ui: &Ui) -> Option<f32> {
    ui.app().shown().panel
}

/// Has the running browser say `tell`.
fn tell(ui: &Ui, tell: Tell) {
    let turn = ui.app().browser.turn();
    event(ui, BrowserEvent::Heard(turn, Heard::Told(tell)));
}

fn page(tab: Tab, address: &str, title: &str) -> Tell {
    Tell::Page(Page {
        tab,
        address: address.into(),
        title: title.into(),
        ..Page::default()
    })
}

/// Opens a page in a first tab, with the browser running.
fn browsing() -> Ui {
    let ui = open();
    ui.enter("Address", "example.com");
    tell(&ui, Tell::Ready);
    tell(&ui, page(1, "https://example.com/", "Example"));
    let _ = ui.app().browser.take_asked();
    ui
}

#[test]
fn the_panel_is_offered_only_when_turned_on() {
    let mut app = demo::app();
    app.browser = Browser::pretending(places());
    let ui = ui(app);
    assert!(!ui.shows("Browser"), "off by default");

    ui.send(Message::Sheet(SheetEvent::Switch(Setting::Browser)));
    ui.turn();
    assert!(ui.shows("Browser"));
    ui.press("Browser");
    assert!(ui.app().panel_shown(Panel::Browser));
    assert_eq!(ui.app().browser.life, Life::Off, "nothing runs yet");

    ui.send(Message::Sheet(SheetEvent::Switch(Setting::Browser)));
    ui.turn();
    assert!(!ui.shows("Browser"), "off again, with its panel");
    assert!(!ui.app().panel_shown(Panel::Browser));
}

#[test]
fn a_copy_without_the_browser_never_offers_it() {
    let mut app = demo::app();
    app.preferences.browser = true;
    let ui = ui(app);
    assert!(!ui.shows("Browser"));
}

#[test]
fn its_panel_has_a_width_of_its_own_and_takes_all_the_room() {
    let ui = open();
    ui.resize(2400.0);
    assert_eq!(width(&ui), Some(fit::BROWSER));
    ui.drag("Panel width", (-3000.0, 0.0));
    let room = |window: f32| window - fit::SIDEBAR - fit::MAIN_MIN;
    assert_eq!(
        width(&ui),
        Some(room(2400.0)),
        "past the other panels' most"
    );

    // The others keep theirs.
    ui.press("Notes");
    assert_eq!(width(&ui), Some(fit::PANEL));
    ui.press("Browser");
    assert_eq!(width(&ui), Some(room(2400.0)));

    // In a smaller window it narrows, and dragging goes on from there.
    ui.resize(1400.0);
    assert_eq!(width(&ui), Some(room(1400.0)));
    ui.drag("Panel width", (50.0, 0.0));
    assert_eq!(width(&ui), Some(room(1400.0) - 50.0));

    // With too little room even for that, it makes way like any other.
    ui.resize(1100.0);
    assert_eq!(width(&ui), None);
    ui.resize(2400.0);
    assert_eq!(width(&ui), Some(room(1400.0) - 50.0));
    assert_eq!(ui.app().layout().browser_width, Some(518));
    assert_eq!(ui.app().layout().panel_width, Some(350));
}

#[test]
fn an_address_starts_the_browser_and_opens_once_its_there() {
    let ui = open();
    assert!(ui.shows("Enter an address above to open a page."));
    ui.enter("Address", "example.com");
    assert_eq!(ui.app().browser.life, Life::Starting);
    assert!(ui.shows("Starting the browser…"));

    tell(&ui, Tell::Ready);
    let asked = ui.app().browser.take_asked();
    assert!(
        asked.contains(&Ask::Open(1, "https://example.com".into())),
        "{asked:?}"
    );
    assert!(
        asked.iter().any(|ask| matches!(ask, Ask::Size { .. })),
        "it knows the view's size first: {asked:?}"
    );
    tell(&ui, page(1, "https://example.com/", "Example"));
    assert_eq!(ui.tabs("Example").len(), 1);
}

#[test]
fn tabs_open_and_close_and_the_last_one_ends_the_browser() {
    let ui = browsing();
    ui.press("New browser tab");
    assert_eq!(ui.tabs("New tab").len(), 1);
    ui.press("New browser tab");
    assert_eq!(ui.tabs("New tab").len(), 1, "one empty tab is enough");

    // One that a page opens shows beside it.
    event(&ui, BrowserEvent::Select(1));
    tell(&ui, Tell::Opened(FIRST_POPUP + 1));
    tell(
        &ui,
        page(FIRST_POPUP + 1, "https://accounts.test/", "Sign in"),
    );
    assert_eq!(ui.app().browser.shown, Some(FIRST_POPUP + 1));
    tell(&ui, Tell::Closed(FIRST_POPUP + 1));
    assert!(ui.tabs("Sign in").is_empty());

    ui.press("Close New tab");
    ui.press("Close Example");
    assert_eq!(ui.app().browser.life, Life::Off);
}

#[test]
fn a_browser_that_stopped_starts_again_with_tabs_of_its_own_numbers() {
    let ui = browsing();
    tell(&ui, Tell::Opened(FIRST_POPUP + 1));
    tell(
        &ui,
        page(FIRST_POPUP + 1, "https://accounts.test/", "Sign in"),
    );
    let turn = ui.app().browser.turn();
    event(&ui, BrowserEvent::Heard(turn, Heard::Gone));
    assert!(ui.shows("The browser stopped"));

    ui.press("Start again");
    tell(&ui, Tell::Ready);
    let numbers: Vec<Tab> = (ui.app().browser.tabs.iter())
        .map(|tab| tab.page.tab)
        .collect();
    assert_eq!(numbers, [1, 2], "the new browser counts its own again");
    assert_eq!(ui.app().browser.shown, Some(2));

    // What the one before says late is not heard.
    event(&ui, BrowserEvent::Heard(turn, Heard::Told(Tell::Closed(1))));
    assert_eq!(ui.app().browser.tabs.len(), 2);
}

#[test]
fn a_page_asks_and_the_answer_goes_back() {
    let ui = browsing();
    tell(
        &ui,
        Tell::Question {
            tab: 1,
            kind: Question::Prompt,
            text: "Your name?".into(),
            default: "Ada".into(),
        },
    );
    assert!(ui.shows("Your name?"));
    ui.press("OK");
    assert_eq!(
        ui.app().browser.take_asked(),
        [Ask::Answer {
            tab: 1,
            yes: true,
            text: "Ada".into()
        }]
    );
    assert!(!ui.shows("Your name?"));

    tell(
        &ui,
        Tell::Question {
            tab: 1,
            kind: Question::Leave,
            text: String::new(),
            default: String::new(),
        },
    );
    ui.press("Stay");
    assert_eq!(
        ui.app().browser.take_asked(),
        [Ask::Answer {
            tab: 1,
            yes: false,
            text: String::new()
        }]
    );
}

#[test]
fn a_page_that_doesnt_open_says_why_in_words() {
    let ui = browsing();
    tell(
        &ui,
        Tell::Page(Page {
            tab: 1,
            address: "https://nowhere.test/".into(),
            failed: Some("ERR_NAME_NOT_RESOLVED".into()),
            ..Page::default()
        }),
    );
    assert!(ui.shows("This page didn't open"));
    assert!(ui.shows("No site was found at this address."));
    ui.press("Try again");
    assert_eq!(ui.app().browser.take_asked(), [Ask::Reload(1)]);
}
