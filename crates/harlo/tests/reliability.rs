//! Deliver real task replies out of order, independently of window navigation.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use futures_util::StreamExt as _;
use harlo::app::{App, FilesEvent, Message, Recovery};
use harlo::task::{Action, Task};
use harlo::text::Edit;
use harlo::ui::State;
use harlo_core::server::{Delivery, FileRead, Location};
use harlo_core::timeline::Entry;
use harlo_core::workspace::{Event, EventKind};
use slint::ComponentHandle as _;
use support::{demo, ui};

const SESSION: &str = "ses_demo_03";
const OTHER: &str = "ses_demo_04";

fn compose(text: &str) -> Message {
    Message::Compose(Edit::at(text, text.len()))
}

fn success() -> Message {
    Message::Sent(Ok(Box::new(demo::snapshot().sessions.remove(3))))
}

fn failed() -> Message {
    Message::Sent(Err("Connection interrupted".into()))
}

fn event(kind: EventKind) -> Message {
    Message::Server(harlo_core::server::Update::Event(Event {
        id: "live".into(),
        seq: None,
        time: 1.0,
        kind,
    }))
}

fn switch() -> Message {
    Message::PickLocation(Location::Server {
        url: "http://127.0.0.1:9".into(),
        password: None,
    })
}

#[test]
fn retry_keeps_the_exact_queued_prompt_and_the_next_draft() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(SESSION.into()));
    let _ = app.update(Message::Server(harlo_core::server::Update::Event(Event {
        id: "busy".into(),
        seq: None,
        time: 1.0,
        kind: EventKind::Busy {
            session_id: SESSION.into(),
        },
    })));
    let ui = ui(app);
    ui.send(compose("first"));
    ui.send(Message::Attached(vec!["/project/first.rs".into()]));
    ui.send(Message::Steer);
    let queued = ui
        .app()
        .queued_sending(SESSION)
        .expect("optimistic message")
        .clone();
    assert_eq!(queued.delivery, Delivery::Steer);
    ui.send(compose("second"));
    ui.send(Message::Attached(vec!["/project/second.rs".into()]));
    let next = ui.app().draft.clone();
    ui.send(failed());
    assert!(ui.app().queued_sending(SESSION).is_none());
    assert!(ui.shows("first · first.rs"));
    assert!(ui.shows("Connection interrupted"));
    ui.press("Edit");
    assert!(ui.shows("Finish or clear your current draft before editing this message."));
    ui.press("Retry");
    assert_eq!(ui.app().queued_sending(SESSION), Some(&queued));
    ui.send(failed());
    ui.press("Retry");
    assert_eq!(ui.app().queued_sending(SESSION), Some(&queued));
    ui.send(success());
    assert!(!ui.shows("Not sent"));
    assert_eq!(ui.app().composer.as_str(), "second");
    assert_eq!(ui.app().draft, next);
}

#[test]
fn failures_can_be_edited_or_discarded_independently() {
    let ui = ui(demo::app());
    ui.send(compose("first"));
    ui.send(Message::Attached(vec!["/project/example.rs".into()]));
    let draft = ui.app().draft.clone();
    ui.send(Message::Send);
    ui.send(compose("second"));
    ui.send(Message::Detach(0));
    ui.send(failed());
    assert!(ui.shows("Copy"));
    ui.send(Message::Send);
    ui.send(failed());
    ui.press("Next (2)");
    assert!(ui.shows("first · example.rs"));
    ui.press("Next (2)");
    ui.press("Discard");
    assert_eq!(ui.app().composer.as_str(), "");
    ui.press("Edit");
    assert_eq!(ui.app().composer.as_str(), "first");
    assert_eq!(ui.app().draft, draft);
    assert!(!ui.shows("Not sent"));
}

#[test]
fn discard_and_late_success_never_take_over_a_new_draft_or_session() {
    let ui = ui(demo::app());
    ui.send(compose("unsent"));
    ui.send(Message::Send);
    ui.send(compose("keep me"));
    ui.send(failed());
    ui.press("Discard");
    assert_eq!(ui.app().composer.as_str(), "keep me");
    ui.send(Message::Send);
    ui.send(Message::OpenSession(OTHER.into()));
    ui.send(success());
    assert_eq!(ui.app().active.as_deref(), Some(OTHER));
    ui.send(Message::OpenSession(SESSION.into()));
    ui.send(compose("outgoing"));
    ui.send(Message::Send);
    ui.send(Message::CloseTab(SESSION.into()));
    ui.send(success());
    assert_eq!(ui.app().active.as_deref(), Some(OTHER));
    assert!(ui.app().timeline(SESSION).is_none());
}

#[test]
fn recovery_is_scoped_to_the_original_session_even_with_a_queued_click() {
    let ui = ui(demo::app());
    ui.send(Message::OpenSession(SESSION.into()));
    ui.send(compose("original"));
    ui.send(Message::Send);
    ui.send(Message::OpenSession(OTHER.into()));
    ui.send(failed());
    assert_eq!(ui.app().composer.as_str(), "");
    assert!(!ui.shows("Not sent"));
    ui.send(Message::OpenSession(SESSION.into()));
    let id = ui.window.global::<State>().get_failed_id().to_string();
    assert_ne!(id, "");
    ui.send(Message::OpenSession(OTHER.into()));
    ui.send(Message::Recover(id, Recovery::Retry));
    assert!(!ui.app().is_sending());
    ui.send(Message::OpenSession(SESSION.into()));
    ui.press("Retry");
    assert!(ui.app().is_sending());
}

// The demo client points to a closed loopback port. Keep the real envelope
// (including its request revision), substituting just the server's payload.
async fn reply(task: Task<Message>, wanted: impl Fn(&Message) -> bool) -> Message {
    let mut running = task.into_stream().expect("request started");
    while let Some(action) = running.next().await {
        if let Action::Output(message) = action
            && wanted(&message)
        {
            return message;
        }
    }
    panic!("no matching reply");
}

#[tokio::test]
async fn switching_servers_keeps_late_failures_separate_from_current_sends() {
    let mut app = demo::app();
    let _ = app.update(Message::OpenSession(SESSION.into()));
    let _ = app.update(compose("original server"));
    let old = reply(app.update(Message::Send), |m| {
        matches!(m, Message::Submitted(..))
    })
    .await;
    let _ = app.update(switch());
    let _ = app.update(demo::connected(demo::snapshot()));
    let _ = app.update(Message::OpenSession(SESSION.into()));
    let _ = app.update(compose("new server"));
    let _ = app.update(Message::Send);
    let _ = app.update(old);
    assert!(app.is_sending());
    let ui = ui(app);
    assert!(!ui.shows("Not sent"));
    ui.send(success());
    ui.send(Message::PickLocation(Location::Local));
    ui.send(demo::connected(demo::snapshot()));
    ui.send(Message::OpenSession(SESSION.into()));
    assert!(ui.shows("original server"));
}

async fn history(task: Task<Message>, text: &str) -> Message {
    let mut response = reply(
        task,
        |m| matches!(m, Message::Response(_, inner) if matches!(**inner, Message::Recent(..))),
    )
    .await;
    if let Message::Response(_, inner) = &mut response
        && let Message::Recent(_, _, result) = inner.as_mut()
    {
        *result = Ok(vec![Entry::Answer {
            key: "msg/0".into(),
            text: text.into(),
        }]
        .into());
    }
    response
}

/// The session reads `task` asks for, by the names of their answers.
async fn reads(task: Task<Message>) -> Vec<String> {
    let Some(running) = task.into_stream() else {
        return Vec::new();
    };
    running
        .filter_map(|action| async move {
            match action {
                Action::Output(Message::Response(_, inner)) => {
                    let name = format!("{inner:?}");
                    let end = name.find(['(', ' ', '{']).unwrap_or(name.len());
                    Some(name[..end].to_owned())
                }
                _ => None,
            }
        })
        .collect()
        .await
}

#[tokio::test]
async fn a_send_reads_the_session_again_only_when_live_events_dont_tell() {
    let mut app = demo::app();
    let open = app.update(Message::OpenSession(SESSION.into()));
    assert!(reads(open).await.contains(&"Recent".to_owned()));
    let send = |app: &mut App| {
        let _ = app.update(compose("send"));
        let _ = app.update(Message::Send);
        app.update(success())
    };
    let there = history(app_history(&mut app), "there").await;
    let _ = app.update(there);
    let again = reads(send(&mut app)).await;
    assert!(again.is_empty(), "the events bring it all: {again:?}");

    // A history that couldn't be read is tried again.
    let failed = reply(
        app_history(&mut app),
        |m| matches!(m, Message::Response(_, inner) if matches!(**inner, Message::Recent(..))),
    )
    .await;
    let _ = app.update(failed);
    assert!(reads(send(&mut app)).await.contains(&"Recent".to_owned()));
}

/// Has the session's history read anew.
fn app_history(app: &mut App) -> Task<Message> {
    app.update(event(EventKind::RevertCommitted {
        session_id: SESSION.into(),
    }))
}

#[tokio::test]
async fn late_history_cannot_replace_a_newer_load_reopened_tab_or_connection() {
    let mut app = demo::app();
    for mode in ["refresh", "reopen", "reconnect", "switch"] {
        let _ = app.update(Message::CloseTab(SESSION.into()));
        let old = history(app.update(Message::OpenSession(SESSION.into())), "old").await;
        let next = match mode {
            "refresh" => app_history(&mut app),
            "reopen" => {
                let _ = app.update(Message::CloseTab(SESSION.into()));
                app.update(Message::OpenSession(SESSION.into()))
            }
            "switch" => {
                let _ = app.update(switch());
                let _ = app.update(demo::connected(demo::snapshot()));
                app.update(Message::OpenSession(SESSION.into()))
            }
            _ => app.update(demo::connected(demo::snapshot())),
        };
        let _ = app.update(history(next, "latest").await);
        let _ = app.update(old);
        let rows = app.timeline_entries(SESSION).expect("history");
        assert!(
            matches!(rows.first(), Some(Entry::Answer { text, .. }) if text == "latest"),
            "{mode}: {rows:?}"
        );
    }
}

fn open_file(app: &mut App, text: &str) -> String {
    let _ = app.update(Message::Files(FilesEvent::Open("same.rs".into())));
    let file = app.shown_file().expect("file");
    let key = file.key.clone();
    let _ = app.update(Message::Files(FilesEvent::Read {
        key: key.clone(),
        request: file.request,
        bytes: Ok(Some(FileRead::Whole(text.as_bytes().to_vec()))),
    }));
    key
}

#[tokio::test]
async fn old_write_cannot_mark_a_reopened_file_clean_or_conflicted() {
    let mut app = demo::app();
    let key = open_file(&mut app, "first");
    let _ = app.update(Message::Files(FilesEvent::Editor(
        key.clone(),
        Edit::at("edited", 6),
    )));
    let old = reply(
        app.update(Message::Files(FilesEvent::Save(key.clone()))),
        |m| matches!(m, Message::FileWrite(..)),
    )
    .await;
    let Message::FileWrite(connection, tab, _) = old else {
        panic!("write")
    };
    let _ = app.update(Message::Files(FilesEvent::Saved {
        key: key.clone(),
        text: "edited".into(),
        result: Err("disconnected".into()),
    }));
    let _ = app.update(Message::Files(FilesEvent::Close(key.clone())));
    let _ = app.update(Message::Files(FilesEvent::Discard(key.clone())));
    assert!(app.shown_file().is_none());
    assert_eq!(open_file(&mut app, "new"), key);
    let _ = app.update(Message::Files(FilesEvent::Editor(
        key.clone(),
        Edit::at("edited", 6),
    )));
    let _ = app.update(Message::FileWrite(
        connection,
        tab.clone(),
        FilesEvent::Saved {
            key: key.clone(),
            text: "edited".into(),
            result: Ok(()),
        },
    ));
    assert!(app.shown_file().expect("new tab").is_dirty());
    assert!(
        app.update(Message::FileWrite(
            connection,
            tab,
            FilesEvent::Conflict(key)
        ))
        .is_none()
    );
}

#[tokio::test]
async fn a_panel_load_from_another_session_cannot_win_with_the_same_local_number() {
    use harlo::app::ContextEvent;
    let mut app = demo::app();
    let context = |m: &Message| matches!(m, Message::Response(_, inner) if matches!(**inner, Message::Context(ContextEvent::Loaded(..))));
    let old = reply(app.update(Message::OpenSession(SESSION.into())), context).await;
    let next = reply(app.update(Message::OpenSession(OTHER.into())), context).await;
    let _ = app.update(old);
    assert!(app.context_facts().expect("second context").loading);
    let _ = app.update(next);
    assert!(!app.context_facts().expect("second context").loading);
}

#[tokio::test]
async fn a_reconnect_invalidates_pending_file_reads_and_save_confirmations() {
    let mut app = demo::app();
    let key = open_file(&mut app, "before");
    let old_request = app.shown_file().expect("file").request;
    let _ = app.update(demo::connected(demo::snapshot()));
    let _ = app.update(Message::Files(FilesEvent::Read {
        key: key.clone(),
        request: old_request,
        bytes: Ok(Some(FileRead::Whole(b"obsolete".to_vec()))),
    }));
    assert_eq!(app.file_text(&key).as_deref(), Some("before"));
    let _ = app.update(Message::Files(FilesEvent::Editor(
        key.clone(),
        Edit::at("after", 5),
    )));
    let mut old = reply(
        app.update(Message::Files(FilesEvent::Save(key.clone()))),
        |m| matches!(m, Message::FileWrite(..)),
    )
    .await;
    if let Message::FileWrite(_, _, FilesEvent::Saved { result, .. }) = &mut old {
        *result = Ok(());
    } else {
        panic!("a write response")
    }
    let _ = app.update(demo::connected(demo::snapshot()));
    let _ = app.update(old);
    let file = app.shown_file().expect("open editor");
    assert!(file.is_dirty());
    assert!(matches!(&file.body, harlo::app::FileBody::Text(text) if !text.saving));
    let request = file.request;
    let _ = app.update(Message::Files(FilesEvent::Read {
        key,
        request,
        bytes: Ok(Some(FileRead::Whole(b"after".to_vec()))),
    }));
    assert!(!app.shown_file().expect("rechecked").is_dirty());
}

#[test]
fn an_old_follower_cannot_disconnect_the_new_server() {
    use harlo_core::server::Update;
    let mut app = demo::app();
    let _ = app.update(switch());
    let _ = app.update(demo::connected(demo::snapshot()));
    let _ = app.update(Message::Following(
        0,
        Update::Lost {
            reason: "old server".into(),
            retry_in: std::time::Duration::ZERO,
            absent: true,
        },
    ));
    let _ = app.update(compose("still here"));
    let _ = app.update(Message::Send);
    assert!(app.is_sending());
}

#[test]
fn a_multiline_send_error_does_not_push_the_composer_out_of_view() {
    let ui = ui(demo::app());
    ui.send(compose("sent text"));
    ui.send(Message::Send);
    ui.send(Message::Sent(Err(
        "No connection\nmore details\n".repeat(100)
    )));
    assert!(ui.shows("No connection"));
    assert!(ui.shows("Retry"));
    ui.send(Message::Send);
    ui.send(success());
    assert!(!ui.shows("Not sent"));
    assert_eq!(ui.app().composer.as_str(), "");
}

#[test]
fn a_send_during_reconnection_waits_for_explicit_retry() {
    use harlo_core::server::Update;
    let ui = ui(demo::app());
    ui.send(Message::OpenSession(SESSION.into()));
    ui.send(compose("while offline"));
    ui.send(Message::Server(Update::Lost {
        reason: "offline".into(),
        retry_in: std::time::Duration::ZERO,
        absent: false,
    }));
    ui.send(Message::Send);
    ui.send(compose("newer"));
    ui.send(demo::connected(demo::snapshot()));
    assert!(!ui.app().is_sending());
    assert!(ui.shows("while offline"));
    ui.press("Retry");
    assert!(ui.app().is_sending());
    ui.send(success());
    assert_eq!(ui.app().composer.as_str(), "newer");
}

#[test]
fn retry_after_creation_uses_the_same_real_session_and_original_attachment() {
    use harlo_core::server::{Connected, Update};
    use std::sync::Arc;
    use support::tasks::Tasks;

    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(server::Sandbox::start());
    let client = sandbox.client();
    let missing = sandbox.project().join("missing.txt");
    let mut app = demo::new_app();
    app.new_folder = Some(sandbox.project_str());
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client: client.clone(),
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        unattended: true,
        snapshot: demo::snapshot(),
    }))));
    let ui = ui(app);
    ui.send(compose("say original"));
    ui.send(Message::Attached(vec![missing.clone()]));
    ui.send(Message::Send);
    ui.send(compose("new draft"));
    ui.send(Message::Detach(0));
    assert!(tasks.until(&ui, server::WAIT, |u| u.shows("Not sent")));
    let sessions = || async {
        client
            .sessions(Some(&sandbox.project_str()))
            .await
            .expect("sessions")
    };
    let created = tasks.block_on(sessions());
    assert_eq!(created.len(), 1);
    std::fs::write(&missing, "now readable").expect("restore attachment");
    ui.press("Retry");
    assert!(tasks.until(&ui, server::WAIT, |u| !u.app().is_sending()));
    let id = &created[0].id;
    assert_eq!(ui.app().active.as_ref(), Some(id));
    assert_eq!(tasks.block_on(sessions()).len(), 1);
    assert_eq!(ui.app().composer.as_str(), "new draft");
    tasks.block_on(server::wait_idle(&client, id));
    let messages = tasks
        .block_on(client.messages(id))
        .expect("stored messages");
    assert!(messages.iter().any(|m| matches!(m, harlo_core::workspace::Message::User { text, attachments, .. } if text == "say original" && attachments == &["missing.txt"])));
}
