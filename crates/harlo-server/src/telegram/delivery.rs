//! Per-schedule Telegram notices and an authenticated exact-run view.
//!
//! The channel gets only the operator-written label, outcome and link.
//! Prompts, model text and tool results are never sent to team chats.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::header;
use axum::routing::get;
use axum::{Json, Router};
use harlo_engine::Message;
use reqwest::Url;
use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Bot, Token, require_password};
use crate::server::{Refusal, Server};

const MAX_LABEL: usize = 200;
/// The view returns only text in a bounded first page of the occurrence.
const VIEW_MESSAGES: usize = 128;
const VIEW_CHARS: usize = 24_000;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Destination {
    chat_id: i64,
    label: String,
    /// The HTTPS address the server opens at; empty when it has none, and
    /// notices then carry no link.
    #[serde(default)]
    base_url: String,
}

struct Run {
    automation: String,
    session: String,
    status: String,
    prompt: String,
}

pub(super) fn routes() -> Router<Arc<Server>> {
    Router::new()
        .route(
            "/harlo/telegram/schedule/{id}",
            get(destination)
                .put(set_destination)
                .delete(remove_destination),
        )
        .route("/harlo/telegram/run/{id}", get(open_run))
        .route("/harlo/telegram/run/{id}/delivery", get(delivery_status))
}

pub(in crate::telegram) fn make_tables(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS telegram_destination (
             schedule TEXT PRIMARY KEY, data TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS telegram_delivery (
             occurrence TEXT PRIMARY KEY, status TEXT NOT NULL
         );
         UPDATE telegram_delivery SET status = 'unconfirmed' WHERE status = 'sending';",
    )
}

fn https_base(value: &str) -> Result<Url, Refusal> {
    let why = || {
        Refusal::Bad(
            "Enter an HTTPS address for this Harlo server, without a path or credentials.".into(),
        )
    };
    let url = Url::parse(value.trim()).map_err(|_invalid| why())?;
    if url.scheme() != "https"
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(why());
    }
    Ok(url)
}

fn notice(id: &str, run: &Run, to: &Destination) -> Result<String, Refusal> {
    let outcome = match run.status.as_str() {
        "succeeded" => "Completed",
        "failed" => "Failed",
        "interrupted" => "Interrupted",
        _ => return Err(unavailable()),
    };
    // A run that ended before its prompt reached the session has no
    // transcript to open; with no address to open it at, the notice says
    // how it went alone.
    if run.prompt.is_empty() {
        return Ok(format!(
            "{}\n{outcome}\n\nThis run ended before it started.",
            to.label
        ));
    }
    if to.base_url.is_empty() {
        return Ok(format!("{}\n{outcome}", to.label));
    }
    let mut link = https_base(&to.base_url)?;
    link.path_segments_mut()
        .map_err(|()| Refusal::Bad("This server address cannot open a run.".into()))?
        .extend(["harlo", "telegram", "run", id]);
    Ok(format!("{}\n{outcome}\n\nOpen this run: {link}", to.label))
}

fn unavailable() -> Refusal {
    Refusal::NotFound("This scheduled occurrence is unavailable.".into())
}

/// Occurrence `occurrence` once it has ended, whether or not its prompt
/// reached the session: an empty `prompt` when it didn't.
fn ended(server: &Server, occurrence: &str) -> Result<Run, Refusal> {
    server
        .store
        .conn()
        .query_row(
            "SELECT automation, session, status, coalesce(message, '') FROM scheduled_prompt
         WHERE id = ?1 AND status IN ('succeeded', 'failed', 'interrupted')",
            [occurrence],
            |row| {
                Ok(Run {
                    automation: row.get(0)?,
                    session: row.get(1)?,
                    status: row.get(2)?,
                    prompt: row.get(3)?,
                })
            },
        )
        .optional()?
        .ok_or_else(unavailable)
}

fn run(server: &Server, occurrence: &str) -> Result<Run, Refusal> {
    server.store.conn().query_row(
        "SELECT automation, session, status, message FROM scheduled_prompt
         WHERE id = ?1 AND message IS NOT NULL AND status IN ('succeeded', 'failed', 'interrupted')",
        [occurrence],
        |row| Ok(Run { automation: row.get(0)?, session: row.get(1)?, status: row.get(2)?, prompt: row.get(3)? }),
    ).optional()?.ok_or_else(unavailable)
}

fn saved_prompt(server: &Server, run: &Run) -> Result<(String, Option<String>), Refusal> {
    let session = server.session(&run.session).map_err(|error| match error {
        Refusal::NotFound(_) => unavailable(),
        other => other,
    })?;
    let undone = session
        .revert
        .and_then(|revert| revert["messageID"].as_str().map(str::to_owned));
    if undone
        .as_deref()
        .is_some_and(|id| id <= run.prompt.as_str())
    {
        return Err(unavailable());
    }
    match server.store.message(&run.prompt)? {
        Some((session_id, Message::User { text, .. })) if session_id == run.session => {
            Ok((text, undone))
        }
        _ => Err(unavailable()),
    }
}

async fn open_run(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> Result<([(header::HeaderName, &'static str); 3], String), Refusal> {
    require_password(&server)?;
    let run = run(&server, &id)?;
    let (prompt, undone) = saved_prompt(&server, &run)?;
    let mut text: String = format!("Harlo · Scheduled run · {}\n\n{}\n\n", run.status, prompt)
        .chars()
        .take(VIEW_CHARS)
        .collect();
    let mut left = VIEW_CHARS.saturating_sub(text.chars().count());
    let (following, _) =
        server
            .store
            .message_page(&run.session, false, Some(&run.prompt), VIEW_MESSAGES)?;
    for message in following {
        if left == 0
            || undone.as_deref().is_some_and(|id| message.id() >= id)
            || matches!(message, Message::Idle { .. } | Message::User { .. })
        {
            break;
        }
        if let Message::Assistant(step) = message {
            for part in step.content {
                if let harlo_engine::Part::Text { text: said } = part {
                    let portion: String = said.chars().chain(['\n', '\n']).take(left).collect();
                    left -= portion.chars().count();
                    text.push_str(&portion);
                }
            }
        }
    }
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        text,
    ))
}

async fn destination(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> Result<Json<Option<Destination>>, Refusal> {
    require_password(&server)?;
    server.automation(&id)?;
    read_destination(&server, &id).map(Json)
}

async fn set_destination(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
    Json(mut to): Json<Destination>,
) -> Result<Json<Destination>, Refusal> {
    require_password(&server)?;
    if server.automation(&id)?["action"]["type"] != "prompt" {
        return Err(Refusal::Bad(
            "Telegram delivery is available for prompt schedules only.".into(),
        ));
    }
    if to.chat_id == 0 || to.label.trim().is_empty() || to.label.chars().count() > MAX_LABEL {
        return Err(Refusal::Bad(
            "Enter a Telegram chat ID and a short label that is safe to share.".into(),
        ));
    }
    to.base_url = if to.base_url.trim().is_empty() {
        String::new()
    } else {
        https_base(&to.base_url)?.to_string()
    };
    let raw = serde_json::to_string(&to)
        .map_err(|_serialize| Refusal::Store("Couldn’t save the Telegram destination.".into()))?;
    let conn = server.store.conn();
    if conn.execute(
        "INSERT INTO telegram_destination(schedule, data)
         SELECT ?1, ?2 WHERE EXISTS(SELECT 1 FROM setting WHERE key = ?3)
         ON CONFLICT(schedule) DO UPDATE SET data = excluded.data",
        params![id, raw, super::CONNECTION],
    )? == 0
    {
        return Err(Refusal::Bad("Connect a Telegram bot first.".into()));
    }
    Ok(Json(to))
}

async fn remove_destination(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, Refusal> {
    require_password(&server)?;
    server
        .store
        .conn()
        .execute("DELETE FROM telegram_destination WHERE schedule = ?1", [id])?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn delivery_status(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Refusal> {
    require_password(&server)?;
    let status: Option<String> = server
        .store
        .conn()
        .query_row(
            "SELECT status FROM telegram_delivery WHERE occurrence = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(Json(
        json!({"status": status.unwrap_or_else(|| "not-sent".to_owned())}),
    ))
}

fn read_destination(server: &Server, id: &str) -> Result<Option<Destination>, Refusal> {
    let raw: Option<String> = server
        .store
        .conn()
        .query_row(
            "SELECT data FROM telegram_destination WHERE schedule = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    raw.map(|data| {
        serde_json::from_str(&data)
            .map_err(|_parse| Refusal::Store("The saved Telegram destination is invalid.".into()))
    })
    .transpose()
}

pub(super) async fn deliver(server: &Server, occurrence: &str) -> Result<(), Refusal> {
    deliver_with(server, occurrence, async |bot: Bot, request: Value| {
        let chat = request["chat_id"].as_i64().unwrap_or_default();
        bot.request::<Value>("sendMessage", &request)
            .await
            .is_ok_and(|message| confirmed(&message, chat))
    })
    .await
}

async fn deliver_with(
    server: &Server,
    occurrence: &str,
    send: impl AsyncFnOnce(Bot, Value) -> bool,
) -> Result<(), Refusal> {
    if server.stopping() || require_password(server).is_err() {
        return Ok(());
    }
    let run = match ended(server, occurrence) {
        Ok(run) => run,
        Err(Refusal::NotFound(_)) => return Ok(()),
        Err(error) => return Err(error),
    };
    let Some(to) = read_destination(server, &run.automation)? else {
        return Ok(());
    };
    let Some(connection) = server.telegram_connection()? else {
        return Ok(());
    };
    let text = notice(occurrence, &run, &to)?;
    let bot = Bot::new(Token::try_from(connection.token.as_str())?)?;
    // Claim at most one attempted send and check this exact configuration
    // is still enabled. Telegram has no idempotency key for sendMessage.
    if server.store.conn().execute(
        "INSERT INTO telegram_delivery(occurrence, status) SELECT ?1, 'sending'
         WHERE EXISTS(SELECT 1 FROM telegram_destination WHERE schedule = ?2 AND data = ?3)
           AND EXISTS(SELECT 1 FROM automation WHERE id = ?2)
           AND EXISTS(SELECT 1 FROM setting WHERE key = ?4 AND value = ?5)
         ON CONFLICT DO NOTHING",
        params![
            occurrence,
            run.automation,
            serde_json::to_string(&to).map_err(|_serialize| Refusal::Store(
                "Couldn’t read the Telegram destination.".into()
            ))?,
            super::CONNECTION,
            serde_json::to_string(&connection).map_err(|_serialize| Refusal::Store(
                "Couldn’t read the Telegram connection.".into()
            ))?
        ],
    )? == 0
    {
        return Ok(());
    }
    let request =
        json!({"chat_id": to.chat_id, "text": text, "link_preview_options": {"is_disabled": true}});
    let status = if send(bot, request).await {
        "sent"
    } else {
        // A transport error is not proof that Telegram did not accept it.
        "unconfirmed"
    };
    server.store.conn().execute(
        "UPDATE telegram_delivery SET status = ?2 WHERE occurrence = ?1",
        params![occurrence, status],
    )?;
    Ok(())
}

fn confirmed(message: &Value, chat: i64) -> bool {
    message["message_id"].as_i64().is_some_and(|id| id > 0)
        && message["chat"]["id"].as_i64() == Some(chat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt as _;

    fn fixture(dir: &std::path::Path) -> Arc<Server> {
        Arc::new(Server::new(
            crate::Store::in_memory().expect("store"),
            harlo_engine::Config::load(dir).expect("config"),
            dir,
            Some("test-password".to_owned()),
            crate::PhoneHost::new(None, dir.join("phone.json")),
            dir.join("snapshot"),
            Vec::new(),
        ))
    }

    #[tokio::test]
    async fn an_exact_run_requires_auth_and_never_substitutes_a_later_prompt() {
        let dir = tempfile::tempdir().expect("scratch");
        let server = fixture(dir.path());
        let session = server
            .create_session(dir.path().to_str().expect("path"))
            .await
            .expect("session");
        for (id, text) in [("msg_001", "first report"), ("msg_002", "second report")] {
            server
                .store
                .put_message(
                    &session.id,
                    &Message::User {
                        id: id.into(),
                        time: harlo_engine::Created { created: 0 },
                        text: text.into(),
                        skills: vec![],
                        files: vec![],
                    },
                )
                .expect("message");
        }
        server.store.conn().execute(
            "INSERT INTO scheduled_prompt(id, automation, session, name, due, fired, status, message)
             VALUES ('run_first', 'schedule', ?1, 'label', 0, 0, 'succeeded', 'msg_001')",
            [&session.id],
        ).expect("run");
        let router = crate::router(Arc::clone(&server));
        let request = |authorized: bool| {
            let mut builder = Request::builder().uri("/harlo/telegram/run/run_first");
            if authorized {
                builder =
                    builder.header(header::AUTHORIZATION, "Basic aGFybG86dGVzdC1wYXNzd29yZA==");
            }
            builder.body(Body::empty()).expect("request")
        };
        let unauthenticated = router
            .clone()
            .oneshot(request(false))
            .await
            .expect("response");
        assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
        let response = router
            .clone()
            .oneshot(request(true))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = to_bytes(response.into_body(), 4_096).await.expect("body");
        let body = std::str::from_utf8(&body).expect("text");
        assert!(body.contains("first report"));
        assert!(!body.contains("second report"));
        server
            .change(&session.id, |session| {
                session.revert = Some(json!({"messageID": "msg_001"}));
            })
            .expect("stage undo");
        let missing = router.oneshot(request(true)).await.expect("response");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn only_a_finished_opted_in_occurrence_sends_and_only_once() {
        let dir = tempfile::tempdir().expect("scratch");
        let server = fixture(dir.path());
        let to = Destination {
            chat_id: -44,
            label: "Release check".into(),
            base_url: "https://harlo.example".into(),
        };
        server.store.put_setting(super::super::CONNECTION, &json!({
            "token": "123456:local_test_bot_secret_only", "id": 123_456, "username": "test_bot"
        }).to_string()).expect("bot");
        // Keep the same canonical field order as a connection saved by getMe.
        let connection = server
            .telegram_connection()
            .expect("read")
            .expect("connected");
        server
            .store
            .put_setting(
                super::super::CONNECTION,
                &serde_json::to_string(&connection).expect("encode"),
            )
            .expect("bot");
        server.store.conn().execute_batch(
            "INSERT INTO automation VALUES ('schedule', '{}');
             INSERT INTO scheduled_prompt VALUES
                 ('run_exact', 'schedule', 'session', 'private', 0, 0, 'running', 'msg_saved', NULL);",
        ).expect("scheduled run");
        let calls = std::cell::Cell::new(0);
        let send = async |_bot: Bot, request: Value| {
            calls.set(calls.get() + 1);
            assert_eq!(request["chat_id"], -44);
            assert_eq!(
                request["text"],
                "Release check\nCompleted\n\nOpen this run: https://harlo.example/harlo/telegram/run/run_exact"
            );
            confirmed(&json!({"message_id": 42, "chat": {"id": -44}}), -44)
        };
        deliver_with(&server, "run_exact", send)
            .await
            .expect("not yet opted in");
        server
            .store
            .conn()
            .execute(
                "INSERT INTO telegram_destination VALUES ('schedule', ?1)",
                [serde_json::to_string(&to).expect("destination")],
            )
            .expect("opt in");
        deliver_with(&server, "run_exact", send)
            .await
            .expect("still running");
        assert_eq!(calls.get(), 0);
        server
            .store
            .conn()
            .execute(
                "UPDATE scheduled_prompt SET status = 'succeeded' WHERE id = 'run_exact'",
                [],
            )
            .expect("finished");
        deliver_with(&server, "run_exact", send)
            .await
            .expect("send");
        deliver_with(&server, "run_exact", send)
            .await
            .expect("already sent");
        assert_eq!(calls.get(), 1);
        let status: String = server
            .store
            .conn()
            .query_row(
                "SELECT status FROM telegram_delivery WHERE occurrence = 'run_exact'",
                [],
                |row| row.get(0),
            )
            .expect("delivery state");
        assert_eq!(status, "sent");
    }

    /// A run removed from the queue, or whose session was deleted, before
    /// its prompt reached the session still sends its notice, once.
    #[tokio::test]
    async fn a_run_that_never_started_still_notifies() {
        let dir = tempfile::tempdir().expect("scratch");
        let server = fixture(dir.path());
        server.store.put_setting(super::super::CONNECTION, &json!({
            "token": "123456:local_test_bot_secret_only", "id": 123_456, "username": "test_bot"
        }).to_string()).expect("bot");
        let connection = server
            .telegram_connection()
            .expect("read")
            .expect("connected");
        server
            .store
            .put_setting(
                super::super::CONNECTION,
                &serde_json::to_string(&connection).expect("encode"),
            )
            .expect("bot");
        let to = Destination {
            chat_id: -44,
            label: "Release check".into(),
            base_url: "https://harlo.example".into(),
        };
        server.store.conn().execute_batch(
            "INSERT INTO automation VALUES ('schedule', '{}');
             INSERT INTO scheduled_prompt VALUES
                 ('run_never', 'schedule', 'session', 'private', 0, 0, 'interrupted', NULL, 'Removed from the queue.');",
        ).expect("scheduled run");
        server
            .store
            .conn()
            .execute(
                "INSERT INTO telegram_destination VALUES ('schedule', ?1)",
                [serde_json::to_string(&to).expect("destination")],
            )
            .expect("opt in");
        let calls = std::cell::Cell::new(0);
        let send = async |_bot: Bot, request: Value| {
            calls.set(calls.get() + 1);
            assert_eq!(
                request["text"],
                "Release check\nInterrupted\n\nThis run ended before it started."
            );
            confirmed(&json!({"message_id": 7, "chat": {"id": -44}}), -44)
        };
        deliver_with(&server, "run_never", send)
            .await
            .expect("sent");
        deliver_with(&server, "run_never", send)
            .await
            .expect("once");
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn a_notice_names_only_the_operator_label_and_exact_run() {
        let run = Run {
            automation: "private schedule".into(),
            session: "private session".into(),
            status: "succeeded".into(),
            prompt: "private prompt".into(),
        };
        let to = Destination {
            chat_id: -1,
            label: "Weekly update".into(),
            base_url: "https://harlo.example".into(),
        };
        assert_eq!(
            notice("occ_unique", &run, &to).expect("notice"),
            "Weekly update\nCompleted\n\nOpen this run: https://harlo.example/harlo/telegram/run/occ_unique"
        );
        // A run that never reached its session has nothing to open.
        let never = Run {
            automation: run.automation.clone(),
            session: run.session.clone(),
            status: "interrupted".into(),
            prompt: String::new(),
        };
        assert_eq!(
            notice("occ_unique", &never, &to).expect("notice"),
            "Weekly update\nInterrupted\n\nThis run ended before it started."
        );
        // With no HTTPS address there's no link, only how it went.
        let nowhere = Destination {
            base_url: String::new(),
            ..to
        };
        assert_eq!(
            notice("occ_unique", &run, &nowhere).expect("notice"),
            "Weekly update\nCompleted"
        );
    }

    #[test]
    fn a_run_link_never_carries_credentials_or_query_parameters() {
        for base in [
            "http://harlo.example",
            "https://admin:secret@harlo.example",
            "https://harlo.example/?token=secret",
            "https://harlo.example/#secret",
        ] {
            assert!(matches!(https_base(base), Err(Refusal::Bad(_))), "{base}");
        }
    }
}
