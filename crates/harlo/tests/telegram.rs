//! The Telegram page and its one-use password field on Slint's testing backend.

// Rust guideline compliant 2026-10-09

mod support;

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use harlo::app::{BotToken, Message, Section, Sheet, SheetEvent, TelegramChatEvent, TelegramEvent};
use harlo_core::server::{
    Client, Connected, Endpoint, Location, TelegramChat, TelegramStatus, Update,
};
use harlo_core::workspace::Snapshot;
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use serde_json::json;

use support::tasks::Tasks;
use support::{Ui, demo, ui};

const TOKEN: &str = "synthetic-ui-token";

fn telegram(ui: &Ui, event: TelegramEvent) {
    ui.send(Message::Sheet(SheetEvent::Telegram(event)));
}

fn status(connected: bool, username: Option<&str>) -> TelegramStatus {
    serde_json::from_value(json!({"connected": connected, "username": username}))
        .expect("a Telegram connection status")
}

fn connected(ui: &Ui) {
    ui.send(Message::Server(Update::Connected(Arc::new(Connected {
        client: Client::new(Endpoint::new("http://127.0.0.1:9", Some("test".into()))),
        server: "Test server".into(),
        version: "test".into(),
        home: None,
        unattended: true,
        snapshot: Snapshot::default(),
    }))));
}

fn token_field(ui: &Ui) -> ElementHandle {
    ui.find("Bot token")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the token field")
}

#[test]
fn native_rows_mask_the_token_and_show_the_shared_connection_status() {
    let ui = ui(demo::new_app());
    connected(&ui);
    ui.send(Message::Sheet(SheetEvent::Toggle(Sheet::Settings)));
    ui.section("Messaging");
    assert!(ui.shows("Checking the connection…"));
    telegram(&ui, TelegramEvent::Loaded(Ok(Some(status(false, None)))));
    assert!(ui.shows("Not connected"));
    assert!(ui.shows("Connect a Telegram bot to this server. Changes apply to everyone using it."));

    let field = token_field(&ui);
    field.set_accessible_value(TOKEN);
    assert!(
        field
            .accessible_value()
            .is_none_or(|value| value.is_empty())
    );
    ui.press("Connect Telegram bot");
    assert!(ui.shows("Connecting…"));
    assert!(!ui.shows("Bot token"));
    let messages = ui.messages();
    assert!(messages.iter().any(|message| matches!(message,
        Message::Sheet(SheetEvent::Telegram(TelegramEvent::Connect(_, token)))
            if *token == BotToken::from(TOKEN.to_owned())
    )));
    assert!(!format!("{messages:?}").contains(TOKEN));

    telegram(
        &ui,
        TelegramEvent::Changed(Ok(status(true, Some("example_bot")))),
    );
    assert!(ui.shows("@example_bot"));
    telegram(
        &ui,
        TelegramEvent::Chat(TelegramChatEvent::Loaded(Ok(Some(TelegramChat::Off)))),
    );
    ui.press("Disconnect");
    assert!(ui.shows("Disconnecting…"));
    telegram(&ui, TelegramEvent::Changed(Ok(status(false, None))));
    assert!(ui.shows("Not connected"));
}

#[test]
fn switching_servers_discards_the_draft_and_ignores_old_connection_replies() {
    let ui = ui(demo::new_app());
    connected(&ui);
    ui.send(Message::Sheet(SheetEvent::Open(Section::Messaging)));
    telegram(&ui, TelegramEvent::Loaded(Ok(Some(status(false, None)))));
    token_field(&ui).set_accessible_value(TOKEN);

    ui.send(Message::PickLocation(Location::Server {
        url: "http://127.0.0.1:8".into(),
        password: None,
    }));
    assert!(!ui.shows("Bot token"));
    ui.send(Message::OnConnection(
        1,
        Box::new(Message::Sheet(SheetEvent::Telegram(TelegramEvent::Loaded(
            Ok(Some(status(true, Some("old_bot")))),
        )))),
    ));
    assert!(!ui.shows("@old_bot"));

    connected(&ui);
    telegram(&ui, TelegramEvent::Loaded(Ok(Some(status(false, None)))));
    let _ = ui.messages();
    ui.press("Connect Telegram bot");
    assert!(!ui.messages().iter().any(|message| matches!(
        message,
        Message::Sheet(SheetEvent::Telegram(TelegramEvent::Connect(..)))
    )));
    assert!(ui.shows("Not connected"));

    telegram(&ui, TelegramEvent::Loaded(Ok(None)));
    assert!(ui.shows("This server doesn't support Telegram connections."));
    assert!(!ui.shows("Bot token"));
    assert!(!ui.shows("Disconnect"));
}

#[test]
fn private_chat_has_its_own_opt_in_refresh_and_revoke() {
    let ui = ui(demo::new_app());
    let chat = |event| telegram(&ui, TelegramEvent::Chat(event));
    connected(&ui);
    ui.send(Message::Sheet(SheetEvent::Open(Section::Messaging)));
    telegram(
        &ui,
        TelegramEvent::Loaded(Ok(Some(status(true, Some("example_bot"))))),
    );
    assert!(ui.shows("Checking Telegram chat…"));
    chat(TelegramChatEvent::Loaded(Ok(Some(TelegramChat::Off))));
    assert!(ui.shows("Off"));
    assert!(!ui.shows("Open invite"));
    assert!(!ui.messages().iter().any(|message| matches!(
        message,
        Message::Sheet(SheetEvent::Telegram(TelegramEvent::Chat(
            TelegramChatEvent::Invite
        )))
    )));
    ui.press("Enable and create invite");
    assert!(ui.shows("Checking Telegram chat…"));
    assert!(ui.messages().iter().any(|message| matches!(
        message,
        Message::Sheet(SheetEvent::Telegram(TelegramEvent::Chat(
            TelegramChatEvent::Invite
        )))
    )));
    // A status refresh never returns an invite URL, even while pairing.
    chat(TelegramChatEvent::Loaded(Ok(Some(TelegramChat::Waiting {
        expires_at: None,
    }))));
    assert!(ui.shows("Waiting for a Telegram account"));
    assert!(!ui.shows("Open invite"));
    ui.press("Refresh");
    chat(TelegramChatEvent::Loaded(Ok(Some(TelegramChat::Paired {
        account_id: Some(1234),
    }))));
    assert!(ui.shows("Paired · account 1234"));
    ui.press("Revoke");
    chat(TelegramChatEvent::Revoked(Ok(())));
    assert!(ui.shows("Off"));
    assert!(ui.shows("@example_bot"));
}

#[test]
fn an_active_invite_offers_a_manual_pairing_command_until_it_expires() {
    let ui = ui(demo::new_app());
    connected(&ui);
    ui.send(Message::Sheet(SheetEvent::Open(Section::Messaging)));
    telegram(
        &ui,
        TelegramEvent::Loaded(Ok(Some(status(true, Some("example_bot"))))),
    );
    ui.send(Message::Tick(UNIX_EPOCH));
    let invite = Tasks::new().block_on(async {
        let routes = axum::Router::new().route(
            "/harlo/telegram/chat",
            axum::routing::post(|| async {
                axum::Json(json!({
                    "status": "waiting",
                    "url": "https://t.me/example_bot?start=synthetic-invite",
                    "expiresAt": 60_000,
                }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port for the invite fixture");
        let endpoint = Endpoint::new(
            format!("http://{}", listener.local_addr().expect("fixture address")),
            None,
        );
        tokio::spawn(async move { axum::serve(listener, routes).await.expect("fixture server") });
        Client::new(endpoint)
            .invite_telegram_chat()
            .await
            .expect("fixture invite")
    });
    let event = |event| telegram(&ui, TelegramEvent::Chat(event));
    event(TelegramChatEvent::Invited(Ok(invite)));
    assert!(!ui.shows("synthetic-invite"));
    ui.press_on_page("Copy pairing command");
    assert!(ui.messages().iter().any(|message| matches!(
        message,
        Message::Sheet(SheetEvent::Telegram(TelegramEvent::Chat(
            TelegramChatEvent::CopyCommand
        )))
    )));
    ui.send(Message::Tick(UNIX_EPOCH + Duration::from_secs(61)));
    assert!(ui.shows("Invite expired"));
    assert!(!ui.shows("Copy pairing command"));
}
