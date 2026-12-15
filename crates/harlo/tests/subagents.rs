//! The Subagents panel: a session's subagents are listed on the right, not
//! in the sidebar, and each opens its own session.

// Rust guideline compliant 2026-10-09

mod support;

use harlo::app::{App, Message, Panel};
use harlo_core::server::Location;
use slint::{ComponentHandle, Model};
use support::{demo, ui};

#[test]
fn a_sessions_subagents_show_in_their_panel_and_open_from_it() {
    let mut snapshot = demo::snapshot();
    let parent = snapshot.sessions[0].id.clone();
    let mut child = snapshot.sessions[0].clone();
    child.id = "ses_child_1".into();
    child.parent_id = Some(parent.clone());
    child.title = Some("Find the config".into());
    child.agent = Some("explore".into());
    snapshot.sessions.push(child);
    let app = App::new(Location::Local, vec![Location::Local], demo::layout());
    let ui = ui(app);
    ui.send(Message::Tick(demo::now()));
    ui.send(demo::connected(snapshot));
    ui.send(Message::OpenSession(parent.clone()));

    // Not in the sidebar.
    let state = ui.window.global::<harlo::ui::State>();
    let sidebar = || {
        let rows = state.get_sidebar_rows();
        (0..rows.row_count())
            .filter_map(|i| rows.row_data(i))
            .map(|row| (row.title.to_string(), row.selected))
            .collect::<Vec<_>>()
    };
    assert!(
        !sidebar()
            .iter()
            .any(|(title, _)| title == "Find the config")
    );

    ui.press("Subagents");
    assert!(ui.app().panel_shown(Panel::Subagents));
    ui.wait(support::SLIDE_MS);
    assert!(ui.shows("Explore"), "its agent");
    ui.press("Explore: Find the config");
    assert_eq!(ui.app().active.as_deref(), Some("ses_child_1"));
    // The parent's row stays marked, and the panel keeps the list.
    assert!(
        sidebar()
            .iter()
            .any(|(title, selected)| title == "hi how are you" && *selected),
        "{:?}",
        sidebar()
    );
    assert!(ui.shows("Explore: Find the config"));

    // A session without any says so.
    ui.send(Message::OpenSession("ses_demo_01".into()));
    assert!(ui.shows(
        "No subagents in this session. An agent starts one to work on part of a task apart."
    ));
}

#[test]
fn clearing_keeps_running_and_asking_children_and_their_parent_history() {
    use harlo_core::server::Update;
    use harlo_core::workspace::{Event, EventKind, Fetched, Form};

    let mut snapshot = demo::snapshot();
    let parent = snapshot.sessions[0].id.clone();
    for id in ["finished", "running", "asking"] {
        let mut child = snapshot.sessions[0].clone();
        child.parent_id = Some(parent.clone());
        child.id = id.into();
        child.title = Some(id.into());
        child.agent = Some("explore".into());
        snapshot.sessions.push(child);
    }
    snapshot.active = vec!["running".into(), "asking".into()];
    snapshot.forms.push(Form {
        id: "question".into(),
        session_id: "asking".into(),
        title: "Which file?".into(),
        fields: Vec::new(),
    });
    let window = ui(demo::new_app());
    window.send(demo::connected(snapshot.clone()));
    window.send(Message::OpenSession(parent.clone()));
    let state = window.window.global::<harlo::ui::State>();
    assert!(state.get_subagents_running());
    assert_eq!(window.described("Subagents"), "2");
    window.press("Subagents");
    window.wait(support::SLIDE_MS);
    for (id, status) in [
        ("finished", "Done"),
        ("running", "Running"),
        ("asking", "Asking"),
    ] {
        assert!(
            window
                .described(&format!("Explore: {id}"))
                .starts_with(status)
        );
    }
    window.press("Clear Subagents");
    assert_eq!(state.get_subagent_rows().row_count(), 2);
    assert!(!window.shows("Explore: finished"));
    assert!(!window.shows("Clear Subagents"));
    assert_eq!(window.app().crew(&parent).children.len(), 3);

    let restored = ui(demo::new_app_with(window.app().layout()));
    // A reconnect loads only parents. Children arrive on a separate fetch.
    let children = snapshot.sessions.split_off(snapshot.sessions.len() - 3);
    restored.send(demo::connected(snapshot));
    restored.send(Message::OpenSession(parent.clone()));
    restored.send(Message::Fetched(Ok(Fetched::Children(parent, children))));
    restored.send(Message::OpenPanel(Panel::Subagents));
    restored.wait(support::SLIDE_MS);
    let state = restored.window.global::<harlo::ui::State>();
    assert_eq!(state.get_subagents_count(), 2);
    let send = |kind| {
        restored.send(Message::Server(Update::Event(Event {
            id: "event".into(),
            seq: None,
            kind,
            time: 1.0,
        })));
    };
    send(EventKind::Done {
        session_id: "running".into(),
        outcome: "succeeded".into(),
    });
    assert!(
        !state.get_subagents_running(),
        "waiting alone does not pulse"
    );
    assert_eq!(restored.described("Subagents"), "1");
    restored.press("Clear Subagents");
    assert!(restored.shows("Explore: asking"));
    send(EventKind::Busy {
        session_id: "finished".into(),
    });
    assert!(state.get_subagents_running());
    assert!(restored.shows("Explore: finished"));
    assert_eq!(restored.described("Subagents"), "2");
}
