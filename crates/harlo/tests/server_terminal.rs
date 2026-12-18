//! Terminals whose shells run on the server, as for a server on another
//! computer: the terminal connects once the shell has started, shows what it
//! prints, and closing the tab removes the shell from the server.
//!
//! Runs against a private `harlo-server` with scratch `HOME`/`XDG_*`
//! folders, never the shared service.

// Rust guideline compliant 2026-10-09

#[path = "../../harlo-client/tests/support/mod.rs"]
mod server;
mod support;

use std::sync::Arc;

use futures_util::StreamExt as _;
use harlo::app::{App, Message, TerminalEvent};
use harlo::task::Action;
use harlo_core::server::{Client, Connected, Endpoint, Location, Update};
use server::{Sandbox, WAIT};
use support::tasks::Tasks;
use support::{Ui, demo, ui};
use tokio::time::timeout;

/// The app connected to a private server, with shells on the server.
fn connected(client: Client, project: String) -> App {
    let mut app = demo::new_app()
        .terminal_shell("/bin/sh", project.clone())
        .terminals_on_server();
    let _ = app.update(Message::Tick(demo::now()));
    app.new_folder = Some(project);
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client,
        server: "Harlo".into(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home: None,
        unattended: true,
        snapshot: demo::snapshot(),
    }))));
    app
}

/// Whether terminal `id` shows `text`, even wrapped onto the next row.
///
/// The screen has 80 columns, and a scratch folder's path can be longer: a
/// Mac's temporary folders are under `/private/var/folders/…`.
fn shows(ui: &Ui, id: u32, text: &str) -> bool {
    ui.app()
        .terminals
        .get(id)
        .is_some_and(|shell| shell.screen.text().concat().contains(text))
}

/// Types `text` into the shown terminal.
fn type_text(ui: &Ui, text: &str) {
    ui.send(Message::Terminal(TerminalEvent::Typed(
        text.as_bytes().to_vec(),
    )));
}

#[test]
fn a_server_shell_answers_and_closing_its_tab_removes_it() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let project = sandbox.project_str();
    let ui = ui(connected(sandbox.client(), sandbox.project_str()));

    ui.open("Terminal");
    assert!(ui.app().terminals_shown());
    // Typed before the shell has started; it arrives once connected.
    type_text(&ui, "echo $((6 * 7)); pwd\n");
    assert!(
        tasks.until(&ui, WAIT, |ui| shows(ui, 0, "42")),
        "it answers"
    );
    assert!(tasks.until(&ui, WAIT, |ui| shows(ui, 0, &project)));
    assert!(ui.shows("42"), "the window draws it");
    let pty = ui
        .app()
        .terminals
        .get(0)
        .and_then(|s| s.pty())
        .map(str::to_owned)
        .expect("the server's shell");

    // Reconnecting the workspace does not transfer a live PTY to that client.
    ui.send(demo::connected(demo::snapshot()));
    let _ = ui.driver.take_tasks(); // Don't run the demo client's background reads.
    ui.send(Message::Terminal(TerminalEvent::Close(0)));
    assert!(ui.app().terminals.get(0).is_none());
    // Lets the removal reach the server.
    let _ = tasks.until(&ui, std::time::Duration::from_secs(2), |_| false);
    let client = sandbox.client();
    assert!(
        tasks.block_on(client.connect_pty(&project, &pty)).is_err(),
        "the shell is gone from the server"
    );
}

#[test]
fn a_server_shell_that_exits_closes_its_tab() {
    let mut tasks = Tasks::new();
    let sandbox = tasks.block_on(Sandbox::start());
    let ui = ui(connected(sandbox.client(), sandbox.project_str()));
    ui.open("Terminal");
    type_text(&ui, "exit\n");
    let closed = tasks.until(&ui, WAIT, |ui| ui.app().terminals.get(0).is_none());
    assert!(closed, "the tab closes with the shell");
    assert!(!ui.app().terminals_shown());
    assert_eq!(ui.app().send_error, None, "an exit isn't an error");
}

/// Hold the real server's reply in the window queue while the user leaves.
#[tokio::test]
async fn queued_create_after_close_or_switch_removes_only_the_original_shell() {
    let sandbox = Sandbox::start().await;
    let client = sandbox.client();
    let project = sandbox.project_str();
    for leave in [
        Message::Terminal(TerminalEvent::Close(0)),
        Message::PickLocation(Location::Server {
            url: "http://127.0.0.1:9".into(),
            password: None,
        }),
    ] {
        let mut app = connected(sandbox.client(), sandbox.project_str());
        let mut running = app
            .update(Message::Terminal(TerminalEvent::New))
            .into_stream()
            .expect("a create request");
        let (directory, pty) = timeout(WAIT, async {
            loop {
                let action = running.next().await.expect("a terminal response");
                if let Action::Output(Message::Terminal(TerminalEvent::Started(
                    _,
                    directory,
                    result,
                ))) = action
                {
                    break (directory, result.expect("the server started a shell"));
                }
            }
        })
        .await
        .expect("create reply");
        let _ = app.update(leave);
        let _ = app.update(demo::connected(demo::snapshot()));
        assert!(app.terminals.shells().is_empty());
        let id = pty.id.clone();
        let _ = app.update(Message::Terminal(TerminalEvent::Started(
            0,
            directory,
            Ok(pty),
        )));
        timeout(WAIT, running.collect::<Vec<_>>())
            .await
            .expect("terminal cleanup");
        assert!(
            client.connect_pty(&project, &id).await.is_err(),
            "the original server no longer has the shell"
        );
        assert_eq!(app.send_error, None);
    }
}

#[test]
fn late_terminal_errors_do_not_overwrite_another_servers_error() {
    let mut app = demo::app().terminals_on_server();
    let _ = app.update(Message::Terminal(TerminalEvent::New));
    let _ = app.update(Message::Terminal(TerminalEvent::Close(0)));
    app.send_error = Some("current error".into());
    let _ = app.update(Message::Terminal(TerminalEvent::Started(
        0,
        "/old".into(),
        Err("late failure".into()),
    )));
    let _ = app.update(Message::Terminal(TerminalEvent::Remote(
        0,
        harlo_core::terminal::Update::Ended(Some("late disconnect".into())),
    )));
    assert_eq!(app.send_error.as_deref(), Some("current error"));
}

/// Pause the HTTP response so the tab closes during the POST, not just before
/// dispatch of an already queued result.
#[tokio::test]
async fn closing_during_create_deletes_the_late_pty_without_connecting() {
    use axum::routing::{delete, get, post};
    use tokio::sync::{Notify, mpsc};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let reply = Arc::new(Notify::new());
    let gate = Arc::clone(&reply);
    let (seen, mut requests) = mpsc::channel(4);
    let created = seen.clone();
    let attached = seen.clone();
    let routes = axum::Router::new()
        .route(
            "/api/pty",
            post(move || async move {
                created.send("create").await.expect("record create");
                gate.notified().await;
                axum::Json(serde_json::json!({"data": {
                    "id": "pty_late", "args": [], "command": "/bin/sh", "cwd": "/original",
                    "pid": 1, "status": "running", "title": "shell"
                }}))
            }),
        )
        .route(
            "/api/pty/pty_late/connect",
            get(move || async move {
                attached.send("connect").await.expect("record connection");
            }),
        )
        .route(
            "/api/pty/pty_late",
            delete(move || async move {
                seen.send("delete").await.expect("record removal");
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, routes).await });
    let mut app = connected(Client::new(Endpoint::new(url, None)), "/original".into());
    let running = app
        .update(Message::Terminal(TerminalEvent::New))
        .into_stream()
        .expect("a terminal task");
    let worker = tokio::spawn(running.collect::<Vec<_>>());
    assert_eq!(
        timeout(WAIT, requests.recv()).await.expect("request"),
        Some("create")
    );
    let _ = app.update(Message::Terminal(TerminalEvent::Close(0)));
    let _ = app.update(demo::connected(demo::snapshot()));
    reply.notify_one();
    let actions = timeout(WAIT, worker)
        .await
        .expect("cleanup")
        .expect("worker");
    assert_eq!(requests.try_recv(), Ok("delete"));
    assert!(requests.try_recv().is_err(), "only one removal");
    assert!(!actions.iter().any(|action| matches!(
        action,
        Action::Output(Message::Terminal(TerminalEvent::Started(..)))
    )));
    assert!(app.terminals.shells().is_empty());
    server.abort();
}
