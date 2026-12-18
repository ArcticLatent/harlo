//! Exercise the desktop Telegram opt-in against a private loopback mock.

// Rust guideline compliant 2026-10-09

mod support;

use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode, header};
use axum::{Json, Router, routing::get};
use harlo::app::{Load, Message, Section};
use harlo_core::server::{Client, Connected, Endpoint, Update};
use serde_json::{Value, json};
use slint::{ComponentHandle as _, Model as _};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use support::tasks::Tasks;
use support::{Ui, demo, ui};

const WAIT: Duration = Duration::from_secs(3);
const CHAT: i64 = -1_001_234_567_890;
const LABEL: &str = "Morning update";
const HARLO: &str = "https://harlo.example.com/";
/// The account paired for private chat.
const PAIRED: i64 = 1_565_000_001;

fn automation(id: &str, name: &str, action: &Value) -> Value {
    json!({
        "id": id, "name": name, "action": action, "status": "active", "runCount": 0,
        "projectID": "global", "directory": "/home/demo", "tz": "UTC",
        "time": { "created": 0, "updated": 0 },
        "trigger": { "type": "every", "every": "30 minutes" }
    })
}

fn authorized(headers: &HeaderMap) {
    // Basic auth for the mock's synthetic Harlo credentials.
    assert_eq!(headers[header::AUTHORIZATION], "Basic aGFybG86dGVzdA==");
}

/// What the text box named `name` holds.
fn field_value(ui: &Ui, name: &str) -> String {
    ui.window
        .global::<harlo::ui::State>()
        .get_sheet_rows()
        .iter()
        .find(|row| row.name == name)
        .map(|row| row.value.to_string())
        .unwrap_or_default()
}

fn action_row(ui: &Ui, action: &str) -> bool {
    ui.window
        .global::<harlo::ui::State>()
        .get_sheet_rows()
        .iter()
        .any(|row| row.action == action)
}

/// A window on a stand-in server with three schedules, and what the
/// server keeps as the prompt schedule's destination.
fn schedules_window(tasks: &mut Tasks) -> (Ui, Arc<Mutex<Option<Value>>>) {
    let saved = Arc::new(Mutex::new(None::<Value>));
    let read = Arc::clone(&saved);
    let write = Arc::clone(&saved);
    let remove = Arc::clone(&saved);
    let routes = Router::new()
        .route("/api/experimental/automation", get(|| async {
            let prompt = json!({"type":"prompt", "prompt":"A private prompt", "to":{"session":"ses_private"}});
            Json(json!({"data": [
                automation("aut_prompt", "Private schedule", &prompt),
                automation("aut_old", "Unsupported schedule", &prompt),
                automation("aut_shell", "A command schedule", &json!({"type":"shell", "command":"true"})),
            ]}))
        }))
        .route("/harlo/telegram/chat", get(|| async {
            Json(json!({"status": "paired", "accountId": PAIRED}))
        }))
        .route("/api/experimental/automation/{id}/runs", get(|| async { Json(json!({"data": []})) }))
        .route("/harlo/telegram/schedule/aut_prompt", get(move |headers: HeaderMap| async move {
            authorized(&headers);
            Json(read.lock().await.clone())
        }).put(move |headers: HeaderMap, Json(body): Json<Value>| async move {
            authorized(&headers);
            *write.lock().await = Some(body.clone());
            Json(body)
        }).delete(move |headers: HeaderMap| async move {
            authorized(&headers);
            *remove.lock().await = None;
            StatusCode::NO_CONTENT
        }));
    let endpoint = tasks.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("loopback port");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        tokio::spawn(async move { axum::serve(listener, routes).await.expect("mock server") });
        Endpoint::new(url, Some("test".into()))
    });

    let mut app = demo::new_app();
    app.config_folder = None;
    let _ = app.update(Message::Server(Update::Connected(Arc::new(Connected {
        client: Client::new(endpoint),
        server: "Test server".into(),
        version: "test".into(),
        home: None,
        unattended: true,
        snapshot: demo::snapshot(),
    }))));
    let ui = ui(app);
    ui.press("Settings");
    assert_ne!(ui.app().sheets.section, Section::Schedules);
    ui.fill("Search settings", "Schedules");
    assert!(ui.shows("Search results"));
    assert!(
        tasks.until(&ui, WAIT, |ui| matches!(
            &ui.app().sheets.schedules.list,
            Load::Loaded(list) if list.iter().any(|a| a.id == "aut_prompt")
        )),
        "expected the prompt schedule: {:?}",
        ui.app().sheets.schedules.list
    );

    (ui, saved)
}

#[test]
fn prompt_schedule_notices_are_explicit_opt_in_and_can_be_disabled() {
    let mut tasks = Tasks::new();
    let (ui, saved) = schedules_window(&mut tasks);
    ui.press_on_page("Private schedule");
    assert_eq!(ui.app().sheets.section, Section::Schedules);
    assert_eq!(ui.app().sheets.query, "");
    assert!(ui.shows("Back to Schedules"));
    assert!(tasks.until(&ui, WAIT, |ui| action_row(ui, "Enable Telegram notices")));
    ui.scroll_page(-12);
    assert!(ui.shows("Telegram gets only the public label you write and how the run went: completed, failed or interrupted. Prompts and results are not sent to Telegram."));

    // The paired account is filled in, and no HTTPS address is needed:
    // notices then come without a link.
    assert!(
        tasks.until(&ui, WAIT, |ui| field_value(ui, "Telegram chat ID")
            == PAIRED.to_string())
    );
    ui.fill("Public label", LABEL);
    ui.press_on_page("Enable Telegram notices");
    assert!(tasks.until(&ui, WAIT, |ui| action_row(ui, "Disable Telegram notices")));
    assert_eq!(
        tasks.block_on(saved.lock()).clone(),
        Some(json!({"chatId": PAIRED, "label": LABEL, "baseUrl": ""}))
    );
    ui.scroll_page(-12);
    assert!(ui.shows("None: notices have no link"));
    ui.press_on_page("Disable Telegram notices");
    assert!(tasks.until(&ui, WAIT, |ui| action_row(ui, "Enable Telegram notices")));
    assert!(
        tasks.until(&ui, WAIT, |ui| field_value(ui, "Telegram chat ID")
            == PAIRED.to_string())
    );

    // Another chat, with an address: notices link to their run.
    ui.scroll_page(-12);
    ui.fill("Telegram chat ID", &CHAT.to_string());
    ui.fill("Public label", LABEL);
    ui.fill(
        "Harlo HTTPS address",
        "https://harlo.example.com/not-an-origin",
    );
    ui.press_on_page("Enable Telegram notices");
    ui.scroll_page(-3);
    assert!(ui.shows("Enter this Harlo server's HTTPS address, without a path or credentials."));
    assert_eq!(tasks.block_on(saved.lock()).as_ref(), None);
    ui.fill("Harlo HTTPS address", HARLO);
    ui.press_on_page("Enable Telegram notices");
    assert!(tasks.until(&ui, WAIT, |ui| action_row(ui, "Disable Telegram notices")));
    ui.scroll_page(-12);
    assert!(ui.shows(LABEL));
    assert_eq!(
        tasks.block_on(saved.lock()).clone(),
        Some(json!({"chatId": CHAT, "label": LABEL, "baseUrl": HARLO}))
    );

    ui.press("Back to Schedules");
    ui.press_on_page("Private schedule");
    assert!(tasks.until(&ui, WAIT, |ui| action_row(ui, "Disable Telegram notices")));
    ui.press_on_page("Disable Telegram notices");
    assert!(tasks.until(&ui, WAIT, |ui| action_row(ui, "Enable Telegram notices")));
    assert_eq!(tasks.block_on(saved.lock()).as_ref(), None);

    ui.press("Back to Schedules");
    ui.press_on_page("Unsupported schedule");
    assert!(tasks.until(&ui, WAIT, |ui| action_row(ui, "Retry")));
    ui.scroll_page(-12);
    assert!(ui.shows("Telegram notices are unavailable on this server or for this schedule."));
    assert!(!action_row(&ui, "Enable Telegram notices"));
    assert!(!ui.shows("Telegram chat ID"));

    ui.press("Back to Schedules");
    ui.press_on_page("A command schedule");
    assert!(ui.shows("A shell command, with no model"));
    assert!(!ui.shows("Telegram notices"));
}
