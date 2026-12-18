//! Opt-in private text chat with one explicitly paired Telegram account.
//!
//! Chat has its own bounded conversation. It never sees Harlo sessions, projects,
//! memories, or tools. A paired chat cannot grant approvals or change settings.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::header;
use axum::routing::get;
use axum::{Json, Router};
use harlo_engine::now;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Bot, Connection, Token, require_password};
use crate::server::{Refusal, Server};

pub(super) const CHAT: &str = "telegram/private-chat";
const INVITE_MS: i64 = 5 * 60 * 1_000;
const POLL_WAIT: Duration = Duration::from_secs(3);
const ANSWER_WAIT: Duration = Duration::from_secs(90);
// At most four past question/answer pairs are sent to the model again.
const RETAINED: usize = 4;
// Telegram allows 4,096 characters. Even surrogate pairs fit this limit.
const TEXT_CHARS: usize = 2_000;

#[derive(Deserialize, Serialize)]
struct Chat {
    generation: String,
    expires: i64,
    started: i64,
    offset: i64,
    account: Option<i64>,
    #[serde(default)]
    history: Vec<Exchange>,
}

#[derive(Deserialize, Serialize)]
struct Exchange {
    prompt: String,
    answer: String,
}

#[derive(Deserialize)]
struct Update {
    update_id: i64,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    from: Option<Sender>,
    chat: TelegramChat,
    date: i64,
    text: Option<String>,
    forward_origin: Option<serde::de::IgnoredAny>,
    sender_chat: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Sender {
    id: i64,
    is_bot: bool,
}

#[derive(Deserialize)]
struct TelegramChat {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
}

impl Message {
    fn private_text(&self) -> Option<(i64, &str)> {
        let from = self.from.as_ref()?;
        if self.chat.kind != "private"
            || from.is_bot
            || from.id <= 0
            || from.id != self.chat.id
            || self.forward_origin.is_some()
            || self.sender_chat.is_some()
        {
            return None;
        }
        let text = self.text.as_deref()?.trim();
        (!text.is_empty() && text.chars().take(TEXT_CHARS + 1).count() <= TEXT_CHARS)
            .then_some((from.id, text))
    }
}

enum Action<'a> {
    Ignore,
    Pair(i64),
    Answer(i64, &'a str),
}

impl Chat {
    fn action<'a>(&self, message: &'a Message, at: i64) -> Action<'a> {
        let Some((account, text)) = message.private_text() else {
            return Action::Ignore;
        };
        if message.date < self.started / 1_000 {
            return Action::Ignore;
        }
        match self.account {
            Some(id) if id == account && !text.starts_with('/') => Action::Answer(account, text),
            None if self.expires > at && text.strip_prefix("/start ") == Some(&self.generation) => {
                Action::Pair(account)
            }
            _ => Action::Ignore,
        }
    }

    fn active(&self) -> bool {
        self.account.is_some() || self.expires > now()
    }
}

pub(super) fn routes() -> Router<Arc<Server>> {
    Router::new().route(
        "/harlo/telegram/chat",
        get(status).post(invite).delete(revoke),
    )
}

type PrivateJson = ([(header::HeaderName, &'static str); 1], Json<Value>);

async fn status(State(server): State<Arc<Server>>) -> Result<PrivateJson, Refusal> {
    require_password(&server)?;
    let value = match read_chat(&server)? {
        Some(chat) if chat.account.is_some() => {
            json!({"status": "paired", "accountId": chat.account})
        }
        Some(chat) if chat.active() => json!({"status": "waiting", "expiresAt": chat.expires}),
        _ => json!({"status": "off"}),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(value)))
}

async fn invite(
    State(server): State<Arc<Server>>,
    Json(intent): Json<Value>,
) -> Result<PrivateJson, Refusal> {
    require_password(&server)?;
    if intent.as_object().is_none_or(|fields| !fields.is_empty()) {
        return Err(Refusal::Bad("Expected an empty pairing request.".into()));
    }
    let connection = server
        .telegram_connection()?
        .ok_or_else(|| Refusal::Bad("Connect a Telegram bot first.".into()))?;
    let mut random = [0; 16];
    getrandom::fill(&mut random)
        .map_err(|_entropy| Refusal::Store("Couldn’t create a pairing link.".into()))?;
    let at = now();
    let chat = Chat {
        generation: hex::encode(random),
        expires: at + INVITE_MS,
        started: at,
        offset: 0,
        account: None,
        history: Vec::new(),
    };
    let conn = server.store.conn();
    if conn.execute(
        "INSERT INTO setting (key, value) SELECT ?1, ?2
         WHERE EXISTS(SELECT 1 FROM setting WHERE key = ?3 AND value = ?4)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params![
            CHAT,
            encoded(&chat)?,
            super::CONNECTION,
            encoded(&connection)?
        ],
    )? == 0
    {
        return Err(Refusal::Bad("The Telegram bot changed. Try again.".into()));
    }
    let link = format!(
        "https://t.me/{}?start={}",
        connection.username, chat.generation
    );
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"status": "waiting", "url": link, "expiresAt": chat.expires})),
    ))
}

async fn revoke(State(server): State<Arc<Server>>) -> Result<axum::http::StatusCode, Refusal> {
    require_password(&server)?;
    server
        .store
        .conn()
        .execute("DELETE FROM setting WHERE key = ?1", [CHAT])?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

fn encoded<T: Serialize>(value: &T) -> Result<String, Refusal> {
    serde_json::to_string(value)
        .map_err(|_encode| Refusal::Store("Couldn’t save Telegram chat state.".into()))
}

fn read_chat(server: &Server) -> Result<Option<Chat>, Refusal> {
    server
        .store
        .setting(CHAT)?
        .map(|saved| {
            serde_json::from_str(&saved).map_err(|_decode| {
                Refusal::Store("The saved Telegram chat state is invalid.".into())
            })
        })
        .transpose()
}

fn update_chat(server: &Server, before: &str, chat: &Chat) -> Result<bool, Refusal> {
    let changed = server.store.conn().execute(
        "UPDATE setting SET value = ?3 WHERE key = ?1 AND value = ?2",
        rusqlite::params![CHAT, before, encoded(chat)?],
    )?;
    Ok(changed == 1)
}

pub(super) async fn poll(server: Arc<Server>) {
    while !server.stopping() {
        if let Err(error) = next(&server).await {
            // Never log update contents, tokens, or arbitrary provider errors.
            tracing::debug!(%error, "Telegram chat poll did not finish");
        }
        tokio::time::sleep(POLL_WAIT).await;
    }
}

async fn next(server: &Arc<Server>) -> Result<(), Refusal> {
    if require_password(server).is_err() {
        return Ok(());
    }
    let (Some(mut chat), Some(connection)) = (read_chat(server)?, server.telegram_connection()?)
    else {
        return Ok(());
    };
    if !chat.active() {
        return Ok(());
    }
    let bot = Bot::new(Token::try_from(connection.token.as_str())?)?;
    let mut updates: Vec<Update> = bot.request("getUpdates", &json!({"offset": chat.offset, "limit": 10, "timeout": 8, "allowed_updates": ["message"]})).await?;
    updates.sort_unstable_by_key(|update| update.update_id);
    for update in updates {
        if update.update_id < chat.offset {
            continue;
        }
        if !apply(server, &connection, &bot, &mut chat, update).await? {
            break;
        }
    }
    Ok(())
}

async fn apply(
    server: &Arc<Server>,
    connection: &Connection,
    bot: &Bot,
    chat: &mut Chat,
    update: Update,
) -> Result<bool, Refusal> {
    let before = encoded(chat)?;
    let action = update
        .message
        .as_ref()
        .map_or(Action::Ignore, |message| chat.action(message, now()));
    chat.offset = update.update_id.saturating_add(1);
    if let Action::Pair(id) = action {
        chat.account = Some(id);
    }
    // Claim an update before processing it. Revocation or a replacement
    // invite changes the saved state, so a stale poll cannot claim anything.
    if !update_chat(server, &before, chat)? {
        return Ok(false);
    }
    match action {
        Action::Ignore => {}
        Action::Pair(account) => {
            reply(server, connection, bot, chat, account,
                "Paired to Harlo. Send a private text message. This conversation has no project or tool access.").await?;
        }
        Action::Answer(account, text) => {
            let answer = model_answer(server, chat, text, ANSWER_WAIT)
                .await
                .inspect_err(AnswerFailure::warn);
            let output = match &answer {
                Ok(text) => text.as_str(),
                Err(failure) => failure.reply(),
            };
            reply(server, connection, bot, chat, account, output).await?;
            if let Ok(answer) = answer {
                let before = encoded(chat)?;
                chat.history.push(Exchange {
                    prompt: text.to_owned(),
                    answer,
                });
                if chat.history.len() > RETAINED {
                    chat.history.remove(0);
                }
                if !update_chat(server, &before, chat)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

// This is the full set of details safe to retain from a model failure.
#[derive(Debug, PartialEq, Eq)]
enum AnswerFailure {
    NoDefault,
    UnknownDefault,
    Timeout,
    Request(Option<u16>),
    EmptyText,
}

impl AnswerFailure {
    /// What the bot says instead of an answer: what went wrong, in words
    /// that hold no provider detail, and what the person can do.
    fn reply(&self) -> &'static str {
        match *self {
            Self::NoDefault => {
                "Harlo has no default model. Choose one in Harlo, then send your message again."
            }
            Self::UnknownDefault => {
                "Harlo’s default model isn’t available. Choose another default model in Harlo, then send your message again."
            }
            Self::Timeout => "The model took too long to answer. Try again in a moment.",
            Self::Request(Some(401)) => {
                "The model’s provider didn’t accept Harlo’s sign-in. Sign in again in Harlo’s settings, then send your message again."
            }
            Self::Request(Some(429)) => {
                "The model’s provider is busy, or your plan’s limit is reached. Try again later."
            }
            Self::Request(Some(400 | 403 | 404)) => {
                "The model’s provider refused Harlo’s default model. Choose another default model in Harlo, then send your message again."
            }
            Self::Request(_) => "The model’s provider had a problem. Try again in a moment.",
            Self::EmptyText => {
                "The model sent an empty answer. Try again, or choose another default model in Harlo."
            }
        }
    }

    fn warn(&self) {
        let (reason, status) = match *self {
            Self::NoDefault => ("no_default_model", None),
            Self::UnknownDefault => ("unresolved_default_model", None),
            Self::Timeout => ("timeout", None),
            Self::Request(Some(status)) => ("provider_rejected_request", Some(status)),
            Self::Request(None) => ("model_request_failed", None),
            Self::EmptyText => ("empty_reply", None),
        };
        tracing::warn!(
            name: "telegram.reply.failed",
            reason,
            http_status = status,
            "Telegram private reply failed"
        );
    }
}

/// What the model is told in a private Telegram chat.
const SYSTEM: &str = "You are Harlo in a private Telegram text chat. You have no tools, files or access to projects. Answer concisely. Be clear about what you cannot see or do.";

/// The answer of `model`, reached through its provider's API, to `text`
/// after `chat`'s short history.
async fn api_answer(
    provider: &harlo_engine::ProviderSpec,
    chat: &Chat,
    text: &str,
    model: &harlo_engine::ModelRef,
    wait: Duration,
) -> Result<String, AnswerFailure> {
    let mut history: Vec<_> = chat
        .history
        .iter()
        .flat_map(|exchange| {
            [
                harlo_engine::generate::user(&exchange.prompt),
                harlo_engine::Message::Assistant(Box::new(harlo_engine::Assistant {
                    id: String::new(),
                    time: harlo_engine::StepTime::default(),
                    agent: "telegram".into(),
                    model: model.clone(),
                    content: vec![harlo_engine::Part::Text {
                        text: exchange.answer.clone(),
                    }],
                    finish: Some("stop".into()),
                    raw_finish: None,
                    cost: 0.0,
                    tokens: harlo_engine::Tokens::default(),
                    error: None,
                    snapshot: None,
                })),
            ]
        })
        .collect();
    history.push(harlo_engine::generate::user(text));
    let stop = CancellationToken::new();
    let answer = tokio::time::timeout(
        wait,
        harlo_engine::generate::answer(provider, model, SYSTEM, &history, &stop),
    )
    .await
    .map_err(|_elapsed| AnswerFailure::Timeout)?
    .map_err(|error| AnswerFailure::Request(error.status()))?;
    Ok(answer.text)
}

/// The answer of `model` on Claude Code to `text` after `chat`'s short
/// history.
///
/// Claude Code's models answer only through its own program, which keeps
/// no session here: the history goes in the prompt.
async fn claude_answer(
    chat: &Chat,
    text: &str,
    model: &harlo_engine::ModelRef,
    wait: Duration,
) -> Result<String, AnswerFailure> {
    let mut prompt = String::new();
    if !chat.history.is_empty() {
        prompt.push_str("Earlier in this chat:\n\n");
        for exchange in &chat.history {
            let _ = write!(
                prompt,
                "<person>\n{}\n</person>\n<harlo>\n{}\n</harlo>\n\n",
                exchange.prompt, exchange.answer
            );
        }
        prompt.push_str("The person's new message:\n\n");
    }
    prompt.push_str(text);
    // Claude Code's own limit comes after ours, so a slow answer reads as
    // one that took too long rather than as a failure.
    let program = crate::claude::program();
    tokio::time::timeout(
        wait,
        harlo_engine::claude::answer_on(
            &program,
            model,
            SYSTEM,
            &prompt,
            wait + Duration::from_secs(5),
        ),
    )
    .await
    .map_err(|_elapsed| AnswerFailure::Timeout)?
    .map_err(|_why| AnswerFailure::Request(None))
}

async fn model_answer(
    server: &Arc<Server>,
    chat: &Chat,
    text: &str,
    wait: Duration,
) -> Result<String, AnswerFailure> {
    server.fresh_sign_ins().await;
    let config = server.with_sign_ins();
    let model = config.default_model().ok_or(AnswerFailure::NoDefault)?;
    let (provider, _) = config
        .resolve(&model)
        .ok_or(AnswerFailure::UnknownDefault)?;
    let answer = if model.provider == harlo_engine::claude::PROVIDER {
        claude_answer(chat, text, &model, wait).await?
    } else {
        api_answer(provider, chat, text, &model, wait).await?
    };
    let text: String = answer.trim().chars().take(TEXT_CHARS).collect();
    if text.is_empty() {
        return Err(AnswerFailure::EmptyText);
    }
    Ok(text)
}

async fn reply(
    server: &Server,
    connection: &Connection,
    bot: &Bot,
    chat: &Chat,
    account: i64,
    text: &str,
) -> Result<(), Refusal> {
    if server.store.setting(CHAT)?.as_deref() != Some(encoded(chat)?.as_str())
        || server.store.setting(super::CONNECTION)?.as_deref()
            != Some(encoded(connection)?.as_str())
    {
        return Ok(());
    }
    let _: Value = bot.request("sendMessage", &json!({"chat_id": account, "text": text, "link_preview_options": {"is_disabled": true}})).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn revocation_invalidates_a_claimed_private_reply() {
        let dir = tempfile::tempdir().expect("scratch");
        let server = Server::new(
            crate::Store::in_memory().expect("store"),
            harlo_engine::Config::load(dir.path()).expect("config"),
            dir.path(),
            Some("private-test-password".to_owned()),
            crate::PhoneHost::new(None, dir.path().join("phone.json")),
            dir.path().join("snapshot"),
            Vec::new(),
        );
        let mut chat = chat(Some(12));
        let before = encoded(&chat).expect("state");
        server.store.put_setting(CHAT, &before).expect("pair");
        chat.offset = 39;
        assert!(update_chat(&server, &before, &chat).expect("claim update"));
        server
            .store
            .conn()
            .execute("DELETE FROM setting WHERE key = ?1", [CHAT])
            .expect("revoke");
        let claimed = encoded(&chat).expect("claimed state");
        chat.history.push(Exchange {
            prompt: "previous request".into(),
            answer: "not kept".into(),
        });
        assert!(!update_chat(&server, &claimed, &chat).expect("stale claim"));
        assert!(read_chat(&server).expect("chat state").is_none());
    }

    #[tokio::test]
    async fn private_text_goes_to_the_model_without_project_data_or_tools() {
        let dir = tempfile::tempdir().expect("scratch");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("local model");
        let address = listener.local_addr().expect("address");
        let folder = harlo_engine::config_folder(dir.path());
        std::fs::create_dir_all(&folder).expect("config folder");
        std::fs::write(
            folder.join("harlo.json"),
            json!({
                "model": "fake/fake-coder",
                "providers": {"fake": {
                    "name": "Fake",
                    "settings": {"baseURL": format!("http://{address}/v1"), "apiKey": "fake-key"},
                    "models": {"fake-coder": {"name": "Fake Coder"}}
                }}
            })
            .to_string(),
        )
        .expect("config");
        let transport = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(|Json(body): Json<Value>| async move {
                let messages = body["messages"].as_array().expect("messages");
                assert_eq!(messages.len(), 4);
                assert_eq!(
                    messages[1],
                    json!({"role": "user", "content": "Earlier question"})
                );
                assert_eq!(
                    messages[2],
                    json!({"role": "assistant", "content": "Earlier reply"})
                );
                assert_eq!(messages[3]["role"], "user");
                assert!(
                    body.get("tools")
                        .is_none_or(|tools| tools.as_array().is_some_and(Vec::is_empty))
                );
                scripted_response(messages[3]["content"].as_str().expect("plain text")).await
            }),
        );
        let model = tokio::spawn(async move {
            axum::serve(listener, transport)
                .await
                .expect("model server");
        });
        let server = Arc::new(Server::new(
            crate::Store::in_memory().expect("store"),
            harlo_engine::Config::load(dir.path()).expect("config"),
            dir.path(),
            Some("private-test-password".to_owned()),
            crate::PhoneHost::new(None, dir.path().join("phone.json")),
            dir.path().join("snapshot"),
            Vec::new(),
        ));
        let mut conversation = chat(Some(12));
        conversation.history.push(Exchange {
            prompt: "Earlier question".into(),
            answer: "Earlier reply".into(),
        });
        for (prompt, expected) in [
            ("how are you", "ok."),
            ("say Private pairing works", "Private pairing works"),
        ] {
            assert_eq!(
                model_answer(&server, &conversation, prompt, ANSWER_WAIT)
                    .await
                    .as_deref(),
                Ok(expected)
            );
        }
        for (prompt, wait, expected) in [
            ("refused", ANSWER_WAIT, AnswerFailure::Request(Some(401))),
            ("stream failed", ANSWER_WAIT, AnswerFailure::Request(None)),
            ("empty", ANSWER_WAIT, AnswerFailure::EmptyText),
            ("slow", Duration::from_millis(100), AnswerFailure::Timeout),
        ] {
            assert_eq!(
                model_answer(&server, &conversation, prompt, wait).await,
                Err(expected)
            );
        }
        model.abort();
    }

    async fn scripted_response(prompt: &str) -> axum::response::Response {
        use axum::http::StatusCode;
        use axum::response::IntoResponse as _;

        let delta = |text| json!({"choices": [{"index": 0, "delta": {"content": text}}]});
        let event = match prompt {
            "how are you" => delta("ok."),
            "say Private pairing works" => delta("Private pairing works"),
            "empty" => delta("   "),
            "stream failed" => json!({"error": {"message": "Private provider stream detail"}}),
            "refused" => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"error": {"message": "Private provider detail"}})),
                )
                    .into_response();
            }
            "slow" => return std::future::pending().await,
            _ => panic!("unexpected mock model prompt"),
        };
        (
            [(header::CONTENT_TYPE, "text/event-stream")],
            format!("data: {event}\n\ndata: [DONE]\n\n"),
        )
            .into_response()
    }

    #[tokio::test]
    async fn distinguishes_absent_and_unresolved_defaults() {
        let conversation = chat(Some(12));
        for (config, expected) in [
            (json!({}), AnswerFailure::NoDefault),
            (
                json!({"model": "missing/model"}),
                AnswerFailure::UnknownDefault,
            ),
        ] {
            let dir = tempfile::tempdir().expect("scratch");
            let folder = harlo_engine::config_folder(dir.path());
            std::fs::create_dir_all(&folder).expect("config folder");
            std::fs::write(folder.join("harlo.json"), config.to_string()).expect("config");
            let server = Arc::new(Server::new(
                crate::Store::in_memory().expect("store"),
                harlo_engine::Config::load(dir.path()).expect("config"),
                dir.path(),
                Some("private-test-password".to_owned()),
                crate::PhoneHost::new(None, dir.path().join("phone.json")),
                dir.path().join("snapshot"),
                Vec::new(),
            ));
            assert_eq!(
                model_answer(&server, &conversation, "how are you", ANSWER_WAIT).await,
                Err(expected)
            );
        }
    }

    #[test]
    fn a_refused_default_model_says_to_choose_another() {
        for failure in [
            AnswerFailure::UnknownDefault,
            AnswerFailure::Request(Some(400)),
            AnswerFailure::Request(Some(404)),
        ] {
            assert!(
                failure.reply().contains("Choose another default model"),
                "{failure:?}"
            );
        }
        for failure in [
            AnswerFailure::Timeout,
            AnswerFailure::Request(Some(429)),
            AnswerFailure::Request(Some(502)),
            AnswerFailure::Request(None),
        ] {
            assert!(failure.reply().contains("Try again"), "{failure:?}");
            assert!(!failure.reply().contains("Choose another"), "{failure:?}");
        }
        assert!(
            AnswerFailure::Request(Some(401))
                .reply()
                .contains("Sign in again")
        );
    }

    fn chat(account: Option<i64>) -> Chat {
        Chat {
            generation: "local-invite".into(),
            expires: 15_000,
            started: 10_000,
            offset: 0,
            account,
            history: Vec::new(),
        }
    }

    fn message(sender: i64, chat_id: i64, kind: &str, text: &str) -> Message {
        serde_json::from_value(json!({"from": {"id": sender, "is_bot": false}, "date": 12, "chat": {"id": chat_id, "type": kind}, "text": text})).expect("message")
    }

    #[test]
    fn a_current_invite_pairs_only_a_private_account() {
        let invite = chat(None);
        let direct = message(12, 12, "private", "/start local-invite");
        let group = message(12, -23, "group", "/start local-invite");
        assert!(matches!(invite.action(&direct, 12_000), Action::Pair(12)));
        assert!(matches!(invite.action(&group, 12_000), Action::Ignore));
        assert!(matches!(invite.action(&direct, 15_000), Action::Ignore));
    }

    #[test]
    fn pairing_does_not_allow_groups_other_senders_or_bot_commands() {
        let chat = chat(Some(12));
        let direct = message(12, 12, "private", "Hello");
        assert!(matches!(
            chat.action(&direct, 12_000),
            Action::Answer(12, "Hello")
        ));
        for untrusted in [
            message(13, 13, "private", "Hello"),
            message(12, -23, "group", "Hello"),
            message(13, 12, "private", "Hello"),
            message(12, 12, "private", "/approve"),
        ] {
            assert!(matches!(chat.action(&untrusted, 12_000), Action::Ignore));
        }
    }
}
