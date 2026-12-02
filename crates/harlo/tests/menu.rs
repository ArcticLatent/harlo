//! The composer's `/` menu: typing `/` offers the folder's commands over
//! the field, a click puts one in, and Escape closes it for that word.
//!
//! The catalog is fed in as the server would send it; the matching rules
//! are tested in `harlo-core`.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::Message;
use harlo::text::Edit;
use harlo_core::server::{Catalog, Command, FileMatch, McpResource, Update};
use harlo_core::workspace::{Event, EventKind};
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

fn command(name: &str, description: &str, subagent: bool) -> Command {
    Command {
        name: name.into(),
        description: Some(description.into()),
        agent: None,
        subagent,
    }
}

/// The window with "pi update" open and two commands in its folder.
fn chatting() -> Ui {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(PI_UPDATE.into()));
    let _ = app.update(Message::History(PI_UPDATE.into(), Ok(Vec::new())));
    let catalog = Catalog {
        commands: vec![
            command("review", "Review what changed", true),
            command("release", "Cut a release", false),
        ],
        ..Catalog::default()
    };
    let _ = app.update(Message::Catalog(folder(), Ok(Box::new(catalog))));
    ui(app)
}

#[test]
fn typing_a_slash_offers_commands_and_a_click_puts_one_in() {
    let ui = chatting();
    assert!(!ui.shows("/review"));

    ui.send(Message::Compose(Edit::at("/re", 3)));
    assert!(ui.shows("/review"), "the menu over the field");
    assert!(ui.shows("/release"));
    assert!(ui.shows("Review what changed · subagent"), "how it runs");

    ui.press("/release");
    assert!(ui.app().menu.is_none(), "picked, it closes");
    assert!(ui.app().composer.as_str().starts_with("/release"));
    assert!(!ui.shows("Review what changed · subagent"));
}

#[test]
fn escape_closes_the_menu_until_the_word_changes() {
    let ui = chatting();
    ui.send(Message::Compose(Edit::at("/", 1)));
    assert!(ui.shows("/review"));
    ui.send(Message::MenuClose);
    assert!(!ui.shows("/review"));
    ui.send(Message::Compose(Edit::at("/r", 2)));
    assert!(!ui.shows("/review"), "closed for that word");
    ui.send(Message::Compose(Edit::at("", 0)));
    ui.send(Message::Compose(Edit::at("/", 1)));
    assert!(ui.shows("/review"), "a new word opens it again");
}

#[test]
fn files_in_the_at_menu_show_the_icons_the_files_panel_gives_them() {
    use harlo::file_icons::{self, Flavor};
    use harlo::ui::State;
    use slint::{ComponentHandle as _, Model as _};

    let ui = chatting();
    ui.send(Message::Compose(Edit::at("@", 1)));
    // The answer to the menu's first search, as the server would give it.
    let found = |path: &str, directory| FileMatch {
        path: path.into(),
        directory,
    };
    ui.send(Message::Found(
        1,
        Ok(vec![found("src/main.rs", false), found("src/", true)]),
    ));
    let items = ui.window.global::<State>().get_composer_menu();
    let icon = |label: &str| {
        items
            .iter()
            .find(|item| item.label == label)
            .unwrap_or_else(|| {
                let labels: Vec<_> = items.iter().map(|item| item.label).collect();
                panic!("{label} in the menu: {labels:?}")
            })
            .icon
    };
    assert_eq!(
        icon("@src/main.rs"),
        file_icons::file("src/main.rs").image(Flavor::Mocha)
    );
    assert_eq!(
        icon("@src/"),
        file_icons::folder("src", false).image(Flavor::Mocha)
    );
}

/// MCP servers are often still starting when a folder's catalog is loaded,
/// so their resources come in afterwards: the `@` menu offers them then,
/// and the rest of the catalog stays as it was.
#[test]
fn resources_that_arrive_after_the_catalog_join_the_at_menu() {
    let ui = chatting();
    ui.send(Message::Compose(Edit::at("@Fir", 4)));
    assert!(!ui.shows("@First note"), "none is offered yet");

    ui.send(Message::Server(Update::Event(Event {
        id: "evt".into(),
        seq: None,
        time: 1.0,
        kind: EventKind::ResourcesChanged,
    })));
    ui.send(Message::Resources(
        folder(),
        vec![McpResource {
            server: "notes".into(),
            name: "First note".into(),
            uri: "notes://one".into(),
            description: None,
        }],
    ));
    assert!(ui.shows("@First note"), "the open menu takes it in");
    assert!(ui.shows("notes"), "with the server it comes from");

    ui.send(Message::Compose(Edit::at("/re", 3)));
    assert!(ui.shows("/review"), "the commands are still there");
}

/// A prompt an MCP server offers is a command once the server is up: the
/// list loaded again joins the `/` menu, and the commands already there
/// keep how they run.
#[test]
fn a_servers_prompts_join_the_slash_menu_once_it_connects() {
    let ui = chatting();
    ui.send(Message::Compose(Edit::at("/", 1)));
    assert!(!ui.shows("/guide:review"));

    ui.send(Message::Commands(
        folder(),
        Ok(vec![
            command("review", "Review what changed", false),
            command("release", "Cut a release", false),
            command("guide:review", "Reviews a file.", false),
        ]),
    ));
    assert!(ui.shows("/guide:review"), "the open menu takes it in");
    assert!(ui.shows("Reviews a file."));
    assert!(
        ui.shows("Review what changed · subagent"),
        "a known command keeps its agent"
    );

    // A list that couldn't be read changes nothing.
    ui.send(Message::Commands(folder(), Err("down".into())));
    assert!(ui.shows("/guide:review"));
}
