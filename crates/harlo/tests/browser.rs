//! The browser's panel: offered only when it's turned on, its tabs and its
//! address, what a page asks, and what shows when there's no page. The
//! browser here only remembers what it's asked; tools/browser-panel.py
//! drives a real one.

// Rust guideline compliant 2026-10-09

mod support;

use std::path::PathBuf;

use harlo::app::browser::{Browser, BrowserEvent, Life, Places};
use harlo::app::browser_agents::{Reply, Request, Said, Want};
use harlo::app::browser_page::PageEvent;
use harlo::app::browser_points::PointEvent;
use harlo::app::{Message, Panel, Setting, SheetEvent};
use harlo::fit;
use harlo_browser::wire::{
    Act, Ask, Edit, FIRST_POPUP, Menu, Outcome, Page, Picked, Place, Question, Tab, Tell,
};
use harlo_browser::{Heard, Runtime, Why};
use slint::ComponentHandle as _;
use slint::platform::Key;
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
    tell(
        &ui,
        Tell::Opened {
            tab: FIRST_POPUP + 1,
            by: 1,
        },
    );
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
    tell(
        &ui,
        Tell::Opened {
            tab: FIRST_POPUP + 1,
            by: 1,
        },
    );
    tell(
        &ui,
        page(FIRST_POPUP + 1, "https://accounts.test/", "Sign in"),
    );
    let turn = ui.app().browser.turn();
    event(&ui, BrowserEvent::Heard(turn, Heard::Gone(None)));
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

/// Where an agent's answer arrives.
type Answer = tokio::sync::oneshot::Receiver<Said>;

/// Has the agent of the session in front want `want`, with `granted` just
/// allowed.
fn wants(ui: &Ui, want: Want, granted: Option<&str>) -> Answer {
    let session = ui.app().active.clone().expect("a session");
    wants_in(ui, &session, want, granted)
}

fn wants_in(ui: &Ui, session: &str, want: Want, granted: Option<&str>) -> Answer {
    let (reply, said) = Reply::new();
    let request = Request {
        session: session.to_owned(),
        want,
        granted: granted.map(str::to_owned),
        reply,
    };
    event(ui, BrowserEvent::Agent(request));
    said
}

/// The browser did what an agent's `call` asked.
fn acted(ui: &Ui, call: u64, outcome: Outcome) {
    let turn = ui.app().browser.turn();
    event(ui, BrowserEvent::Heard(turn, Heard::Acted(call, outcome)));
}

fn done(title: &str) -> Outcome {
    Outcome::Done {
        address: format!("{SITE}/"),
        title: title.to_owned(),
        note: String::new(),
    }
}

fn open_site() -> Want {
    Want::Open("localhost:3000".to_owned())
}

const SITE: &str = "http://localhost:3000";

/// The window with agents allowed in the browser, and no panel open.
fn for_agents() -> Ui {
    let mut app = demo::app();
    app.browser = Browser::pretending(places());
    app.preferences.browser = true;
    app.preferences.browser_agents = true;
    let ui = ui(app);
    in_front(&ui);
    ui
}

/// Opens a session.
fn in_front(ui: &Ui) {
    ui.send(Message::OpenSession("ses_demo_00".to_owned()));
    ui.turn();
}

/// An agent that opened the site, with nothing left to do.
fn agent_at_work() -> Ui {
    let ui = for_agents();
    let mut said = wants(&ui, open_site(), Some(SITE));
    tell(&ui, Tell::Ready);
    tell(&ui, page(1, "http://localhost:3000/", "Shop"));
    acted(&ui, 1, done("Shop"));
    assert_eq!(said.try_recv(), Ok(Said::Did(done("Shop"))));
    ui.wait(support::SLIDE_MS);
    let _ = ui.app().browser.take_asked();
    ui
}

fn refused(said: &mut Answer) -> String {
    match said.try_recv() {
        Ok(Said::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn agents_use_the_browser_only_when_its_turned_on_for_them() {
    let mut app = demo::app();
    app.browser = Browser::pretending(places());
    app.preferences.browser = true;
    let ui = ui(app);
    in_front(&ui);
    let mut said = wants(&ui, open_site(), Some(SITE));
    assert!(refused(&mut said).contains("settings"));
    assert_eq!(ui.app().browser.tabs.len(), 0);
    ui.send(Message::Sheet(SheetEvent::Switch(Setting::BrowserAgents)));
    ui.turn();
    assert!(ui.app().agents_browse());
}

#[test]
fn an_agent_gets_a_site_once_the_person_allowed_it() {
    let ui = for_agents();
    let mut said = wants(&ui, open_site(), None);
    assert_eq!(said.try_recv(), Ok(Said::Ask(SITE.to_owned())));
    assert!(ui.app().browser.tabs.is_empty(), "nothing opens before");
    assert_eq!(ui.app().browser.life, Life::Off);

    let mut said = wants(&ui, open_site(), Some(SITE));
    assert!(said.try_recv().is_err(), "the browser is still starting");
    assert_eq!(ui.app().browser.life, Life::Starting);
    ui.wait(support::SLIDE_MS);
    assert!(
        ui.app().panel_shown(Panel::Browser),
        "the person sees what their agent does"
    );
    tell(&ui, Tell::Ready);
    let asked = ui.app().browser.take_asked();
    let opened = Ask::Open(1, "http://localhost:3000/".to_owned());
    let settle = Ask::Act {
        call: 1,
        tab: 1,
        sites: vec![SITE.to_owned()],
        act: Act::Settle,
    };
    let at = |ask: &Ask| asked.iter().position(|a| a == ask).expect("asked");
    assert!(at(&opened) < at(&settle), "{asked:?}");
    acted(&ui, 1, done("Shop"));
    assert_eq!(said.try_recv(), Ok(Said::Did(done("Shop"))));

    // A page that turns out to be of another site is asked about too.
    let mut said = wants(&ui, Want::Act(Act::Read), None);
    acted(&ui, 2, Outcome::Elsewhere("https://pay.test".to_owned()));
    assert_eq!(
        said.try_recv(),
        Ok(Said::Ask("https://pay.test".to_owned()))
    );

    // What one session may do, another may not.
    let mut other = wants_in(&ui, "another", open_site(), None);
    assert_eq!(other.try_recv(), Ok(Said::Ask(SITE.to_owned())));
    assert!(refused(&mut wants_in(&ui, "another", Want::Act(Act::Read), None)).contains("no page"));
}

#[test]
fn files_and_the_persons_own_tabs_are_out_of_an_agents_reach() {
    let ui = for_agents();
    for address in ["file:///etc/passwd", "about:blank", "javascript:alert(1)"] {
        let mut said = wants(&ui, Want::Open(address.to_owned()), None);
        assert!(refused(&mut said).contains("web address"), "{address}");
    }
    ui.press("Browser");
    ui.wait(support::SLIDE_MS);
    ui.enter("Address", "example.com");
    tell(&ui, Tell::Ready);
    tell(&ui, page(1, "https://example.com/", "Mine"));
    let mut said = wants(&ui, Want::Act(Act::Read), Some("https://example.com"));
    assert!(refused(&mut said).contains("no page open"));
    assert_eq!(ui.app().browser.agent_shown(), None);
}

#[test]
fn the_person_stops_an_agent_from_the_panel() {
    let ui = agent_at_work();
    assert!(ui.shows("Stop agent"));
    let mut reading = wants(&ui, Want::Act(Act::Read), None);
    let mut waiting = wants(&ui, Want::Act(Act::Picture), None);
    let asked = ui.app().browser.take_asked();
    assert_eq!(asked.len(), 1, "one thing at a time: {asked:?}");
    ui.press("Stop agent");
    assert!(refused(&mut reading).contains("stopped you"));
    assert!(refused(&mut waiting).contains("stopped you"));
    assert!(!ui.shows("Stop agent"));
    assert_eq!(ui.app().browser.tabs.len(), 1, "the page stays");
    // A late answer is nobody's, and the site is asked about again.
    acted(&ui, 2, Outcome::Read("secret".to_owned()));
    let mut said = wants(&ui, open_site(), None);
    assert_eq!(said.try_recv(), Ok(Said::Ask(SITE.to_owned())));
}

#[test]
fn a_browser_this_system_cannot_run_says_what_it_lacks() {
    let ui = browsing();
    let turn = ui.app().browser.turn();
    let library = Why::Library("libnss3.so".to_owned());
    event(&ui, BrowserEvent::Heard(turn, Heard::Gone(Some(library))));
    assert!(ui.shows("The browser needs a library that isn't installed"));
    assert!(ui.shows("Install libnss3.so with your system's package manager, then try again."));

    ui.press("Try again");
    let turn = ui.app().browser.turn();
    event(
        &ui,
        BrowserEvent::Heard(turn, Heard::Gone(Some(Why::Sandbox))),
    );
    assert!(ui.shows("This system doesn't let the browser protect you"));
}

#[test]
fn an_agents_call_ends_with_its_page_or_the_browser() {
    let ui = agent_at_work();
    let mut said = wants(&ui, Want::Act(Act::Read), None);
    event(&ui, BrowserEvent::Close(1));
    assert!(refused(&mut said).contains("closed"));

    let ui = agent_at_work();
    let mut said = wants(&ui, Want::Act(Act::Read), None);
    let turn = ui.app().browser.turn();
    event(&ui, BrowserEvent::Heard(turn, Heard::Gone(None)));
    assert!(refused(&mut said).contains("isn't running"));
}

#[test]
fn an_agent_goes_along_to_the_tab_its_page_opens() {
    let ui = agent_at_work();
    let mut said = wants(&ui, Want::Act(Act::Press("Enter".to_owned())), None);
    tell(
        &ui,
        Tell::Opened {
            tab: FIRST_POPUP + 1,
            by: 1,
        },
    );
    acted(&ui, 2, done("Shop"));
    let Ok(Said::Did(Outcome::Done { note, .. })) = said.try_recv() else {
        panic!("not done");
    };
    assert!(note.contains("new tab"));
    let _ = ui.app().browser.take_asked();
    let _said = wants(&ui, Want::Act(Act::Read), None);
    let asked = ui.app().browser.take_asked();
    assert!(
        matches!(asked[..], [Ask::Act { tab, .. }] if tab == FIRST_POPUP + 1),
        "{asked:?}"
    );
}

#[test]
fn an_agent_answers_what_its_page_asks() {
    let ui = agent_at_work();
    let mut said = wants(&ui, Want::Answer(true, String::new()), None);
    assert!(refused(&mut said).contains("asks nothing"));
    tell(
        &ui,
        Tell::Question {
            tab: 1,
            kind: Question::Confirm,
            text: "Sure?".to_owned(),
            default: String::new(),
        },
    );
    let _said = wants(&ui, Want::Answer(true, String::new()), None);
    let asked = ui.app().browser.take_asked();
    assert!(
        matches!(
            &*asked,
            [
                Ask::Answer {
                    tab: 1,
                    yes: true,
                    ..
                },
                Ask::Act {
                    act: Act::Settle,
                    ..
                }
            ]
        ),
        "{asked:?}"
    );
}

#[test]
fn the_browser_has_a_page_of_its_own_in_settings() {
    let mut app = demo::app();
    app.browser = Browser::pretending(places());
    let ui = ui(app);
    ui.press("Settings");
    ui.section("Browser");
    assert!(ui.shows("Browser panel"));
    assert!(!ui.shows("Agents use the browser"), "only with the panel");
    ui.send(Message::Sheet(SheetEvent::Switch(Setting::Browser)));
    ui.turn();
    assert!(ui.shows("Agents use the browser"));
    ui.section("Experimental");
    assert!(!ui.shows("Browser panel"));

    // A copy of Harlo without the browser's program says so.
    let ui = support::ui(demo::app());
    ui.press("Settings");
    ui.section("Browser");
    assert!(ui.shows("This copy of Harlo has no browser."));
}

/// Has the page in the first tab ask for a menu.
fn menu(ui: &Ui, menu: Menu) {
    tell(ui, Tell::Menu(Menu { tab: 1, ..menu }));
}

#[test]
fn a_links_menu_opens_it_aside_and_copies_it() {
    let ui = browsing();
    let link = || Menu {
        link: "https://example.com/more".into(),
        ..Menu::default()
    };
    menu(&ui, link());
    assert!(ui.shows("Copy link"));
    assert!(!ui.shows("Save picture"), "there's no picture");
    ui.press("Open link in a new tab");
    let asked = ui.app().browser.take_asked();
    assert!(
        matches!(&*asked, [Ask::Open(_, address)] if address == "https://example.com/more"),
        "{asked:?}"
    );
    assert_eq!(ui.app().browser.shown, Some(1), "the page stays");
    assert!(!ui.shows("Copy link"), "the menu closed");

    menu(&ui, link());
    ui.press("Copy link");
    assert_eq!(ui.app().browser.copying, "https://example.com/more");
    let script = Menu {
        link: "javascript:alert(1)".into(),
        ..Menu::default()
    };
    menu(&ui, script);
    assert!(!ui.shows("Open link in a new tab"), "not a page's address");
}

#[test]
fn a_fields_menu_changes_its_text() {
    let ui = browsing();
    let field = || Menu {
        editable: true,
        undo: true,
        ..Menu::default()
    };
    menu(&ui, field());
    assert!(!ui.shows("Cut"), "nothing is selected");
    assert!(!ui.shows("Redo"));
    ui.press("Undo");
    assert_eq!(ui.app().browser.take_asked(), [Ask::Edit(1, Edit::Undo)]);

    let turn = ui.app().browser.turn();
    let words = Heard::Selected("some words".into());
    event(&ui, BrowserEvent::Heard(turn, words));
    menu(&ui, field());
    ui.press("Cut");
    assert_eq!(ui.app().browser.copying, "some words");
    assert_eq!(ui.app().browser.take_asked(), [Ask::Edit(1, Edit::Delete)]);
}

#[test]
fn selected_words_are_searched_for_whatever_they_look_like() {
    let ui = browsing();
    let turn = ui.app().browser.turn();
    let words = Heard::Selected("harlo.run".into());
    event(&ui, BrowserEvent::Heard(turn, words));
    menu(&ui, Menu::default());
    ui.press("Search for “harlo.run”");
    let asked = ui.app().browser.take_asked();
    assert!(
        matches!(&*asked, [Ask::Open(_, address)] if address.ends_with("harlo%2Erun")),
        "{asked:?}"
    );
}

#[test]
fn a_menu_for_a_page_out_of_sight_doesnt_open() {
    let ui = browsing();
    tell(
        &ui,
        Tell::Menu(Menu {
            tab: 7,
            ..Menu::default()
        }),
    );
    assert!(!ui.shows("Find in page…"));
}

#[test]
fn zoom_goes_up_shows_and_goes_back() {
    let ui = browsing();
    event(&ui, BrowserEvent::Page(PageEvent::Larger));
    assert_eq!(ui.app().browser.take_asked(), [Ask::Zoom(1, 110)]);
    tell(
        &ui,
        Tell::Page(Page {
            tab: 1,
            address: "https://example.com/".into(),
            zoom: 110,
            ..Page::default()
        }),
    );
    ui.press("110%");
    assert_eq!(ui.app().browser.take_asked(), [Ask::Zoom(1, 100)]);
}

#[test]
fn a_text_is_found_in_the_page_and_only_there() {
    let ui = browsing();
    event(&ui, BrowserEvent::Page(PageEvent::Find));
    ui.enter("Find in page", "needle");
    let asked = ui.app().browser.take_asked();
    let find = |forward| Ask::Find {
        tab: 1,
        text: "needle".into(),
        forward,
    };
    assert!(asked.contains(&find(true)), "{asked:?}");
    let found = |count, at| Tell::Found { tab: 1, count, at };
    tell(&ui, found(3, 1));
    assert!(ui.shows("1 of 3"));
    // Counting goes on without saying again where it is.
    tell(&ui, found(4, 0));
    assert!(ui.shows("1 of 4"));
    ui.press("Previous match");
    assert_eq!(ui.app().browser.take_asked(), [find(false)]);

    event(&ui, BrowserEvent::New);
    assert!(ui.app().browser.take_asked().contains(&Ask::EndFind(1)));
    assert!(ui.app().browser.finding.is_none());
}

#[test]
fn a_page_waits_for_files_until_its_told_there_are_none() {
    let ui = browsing();
    let none = PageEvent::Chosen(1, Vec::new());
    event(&ui, BrowserEvent::Page(none));
    assert_eq!(ui.app().browser.take_asked(), [Ask::Chosen(1)]);
}

fn place(x: i32, y: i32) -> Place {
    Place {
        x,
        y,
        width: 80,
        height: 30,
    }
}

/// Points at something, which the browser takes down; returns its number.
fn point_at(ui: &Ui, what: &str) -> u64 {
    event(ui, BrowserEvent::Point(PointEvent::Pick(place(40, 60))));
    let asked = ui.app().browser.take_asked();
    let id = (asked.iter())
        .find_map(|ask| match ask {
            Ask::Pick { tab: 1, id, .. } => Some(*id),
            _ => None,
        })
        .expect("asked for it");
    let picked = Picked {
        what: what.into(),
        title: "Example".into(),
        address: "https://example.com/".into(),
        place: place(40, 60),
        ..Picked::default()
    };
    let turn = ui.app().browser.turn();
    event(
        ui,
        BrowserEvent::Heard(turn, Heard::Picked(id, Box::new(picked))),
    );
    id
}

fn pointing(ui: &Ui, marks: Vec<(u64, Place)>) {
    tell(
        ui,
        Tell::Pointing {
            tab: 1,
            under: Some(("button “Buy”".into(), place(40, 60))),
            marks,
        },
    );
}

fn said(ui: &Ui) -> Vec<String> {
    (ui.app().draft.points.iter())
        .map(|p| p.says.clone())
        .collect()
}

#[test]
fn a_thing_pointed_at_goes_into_the_message_with_the_persons_words() {
    let ui = browsing();
    ui.press("Point at something on the page");
    let watch = |marks| Ask::Point {
        tab: 1,
        over: None,
        marks,
    };
    assert!(ui.app().browser.take_asked().contains(&watch(vec![])));
    assert!(ui.shows("Click something on the page, or drag around an area."));

    let id = point_at(&ui, "button “Buy”");
    ui.enter("Note about this", "make it green");
    assert_eq!(said(&ui), ["make it green"], "Enter puts it in");
    assert!(!ui.shows("Add to message"), "its box closed");
    assert!(ui.app().browser.pointing.on, "another can follow");
    assert_eq!(ui.app().composer.as_str(), "");
    assert!(ui.shows("1 · make it green"), "a chip in the message box");
    assert!(ui.app().browser.take_asked().contains(&watch(vec![id])));

    // Its mark opens it again.
    pointing(&ui, vec![(id, place(10, 20))]);
    ui.press("Page note 1: make it green");
    ui.fill("Note about this", "make it red");
    ui.press("Save");
    assert_eq!(said(&ui), ["make it red"]);
    pointing(&ui, vec![(id, place(10, 20))]);
    ui.press("Page note 1: make it red");
    ui.press("Remove");
    assert_eq!(said(&ui), [] as [String; 0]);
    ui.press("Done");
    assert!(!ui.app().browser.pointing.on);
    let asked = ui.app().browser.take_asked();
    assert!(asked.contains(&Ask::EndPoint(1)), "{asked:?}");
}

#[test]
fn going_on_keeps_the_words_typed_and_drops_an_empty_box() {
    let ui = browsing();
    event(&ui, BrowserEvent::Point(PointEvent::Toggle));
    point_at(&ui, "heading “Shop”");
    point_at(&ui, "button “Buy”");
    assert!(said(&ui).is_empty(), "nothing was said of the first");
    ui.fill("Note about this", "too small");
    point_at(&ui, "picture");
    assert_eq!(said(&ui), ["too small"]);
    ui.fill("Note about this", "blurry");
    event(&ui, BrowserEvent::New);
    assert_eq!(said(&ui), ["too small", "blurry"], "another tab took over");
    assert!(!ui.app().browser.pointing.on);

    // The chip takes one out, though its page is out of sight.
    ui.press("Remove 1 · too small");
    assert_eq!(said(&ui), ["blurry"]);
    assert!(ui.shows("1 · blurry"));
}

#[test]
fn what_cant_be_taken_says_why_and_a_late_answer_opens_nothing() {
    let ui = browsing();
    event(&ui, BrowserEvent::Point(PointEvent::Toggle));
    event(&ui, BrowserEvent::Point(PointEvent::Pick(Place::default())));
    let turn = ui.app().browser.turn();
    let why = Picked {
        why: "Nothing is there.".into(),
        ..Picked::default()
    };
    event(
        &ui,
        BrowserEvent::Heard(turn, Heard::Picked(1, Box::new(why))),
    );
    assert!(ui.shows("Nothing is there."));
    event(&ui, BrowserEvent::Point(PointEvent::Pick(Place::default())));
    event(&ui, BrowserEvent::Point(PointEvent::Toggle));
    let late = Picked::default();
    event(
        &ui,
        BrowserEvent::Heard(turn, Heard::Picked(2, Box::new(late))),
    );
    assert!(ui.app().browser.pointing.noting.is_none());
}

/// An address being typed isn't lost to the page moving on, and leaving
/// the field shows where the page is.
#[test]
fn the_address_catches_up_once_the_field_is_left() {
    let ui = browsing();
    let holds = |address: &str| ui.holds("Address").as_deref() == Some(address);
    assert!(holds("https://example.com/"));

    // The keyboard in the field alone changes nothing.
    ui.focus("Address");
    ui.turn();
    tell(&ui, page(1, "https://example.com/two", "Two"));
    ui.turn();
    assert!(holds("https://example.com/two"));

    ui.key(Key::End);
    let slash = slint::SharedString::from("/x");
    ui.window
        .window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slash });
    ui.turn();
    assert!(holds("https://example.com/two/x"));
    tell(&ui, page(1, "https://example.com/three", "Three"));
    ui.turn();
    assert!(holds("https://example.com/two/x"), "it's being typed");

    ui.key(Key::Tab);
    ui.turn();
    assert!(holds("https://example.com/three"));
}
