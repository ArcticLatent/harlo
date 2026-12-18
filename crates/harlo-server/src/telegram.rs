//! The Telegram Bot API, accessed only by the server over HTTPS.
//!
//! Telegram puts bot credentials in request paths. Never forward redirects,
//! expose request URLs, or return descriptions from a remote error response.

// Rust guideline compliant 2026-10-09

mod chat;
mod delivery;

use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::server::{Refusal, Server};

const ORIGIN: &str = "https://api.telegram.org";
const CONNECTION: &str = "telegram/connection";
/// Leaves room for the response metadata; this integration accepts no files.
const MAX_RESPONSE: usize = 256 * 1024;
/// Enough for connection setup and a bounded Bot API response.
const TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) fn routes() -> axum::Router<std::sync::Arc<Server>> {
    use axum::extract::State;
    use axum::{Json, Router, routing::get};

    #[derive(Deserialize)]
    struct Connect {
        token: String,
    }

    Router::new().merge(delivery::routes()).merge(chat::routes()).route(
        "/harlo/telegram",
        get(|State(server): State<std::sync::Arc<Server>>| async move {
            require_password(&server)?;
            server.telegram_status().map(Json)
        })
        .put(
            |State(server): State<std::sync::Arc<Server>>, Json(body): Json<Connect>| async move {
                require_password(&server)?;
                server.connect_telegram(&body.token).await.map(Json)
            },
        )
        .delete(|State(server): State<std::sync::Arc<Server>>| async move {
            require_password(&server)?;
            server.disconnect_telegram().map(Json)
        }),
    )
}

fn require_password(server: &Server) -> Result<(), Refusal> {
    if server.password().is_none_or(str::is_empty) {
        return Err(Refusal::Bad(
            "Telegram setup requires a server password.".into(),
        ));
    }
    Ok(())
}

pub(crate) fn make_tables(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    delivery::make_tables(conn)
}

pub(crate) fn deliver(server: &std::sync::Arc<Server>, occurrence: &str) {
    let server = std::sync::Arc::clone(server);
    let occurrence = occurrence.to_owned();
    tokio::spawn(async move {
        if let Err(error) = delivery::deliver(&server, &occurrence).await {
            tracing::warn!(%error, %occurrence, "could not send the Telegram notice");
        }
    });
}

/// A token validated before it is ever interpolated into a URL.
struct Token(String);

impl TryFrom<&str> for Token {
    type Error = Refusal;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let value = value.trim();
        if let Some((id, secret)) = value.split_once(':')
            && (1..=20).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_digit())
            && (20..=120).contains(&secret.len())
            && secret
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Ok(Self(value.to_owned()));
        }
        Err(Refusal::Bad(
            "Enter a bot token from Telegram’s BotFather.".into(),
        ))
    }
}

#[derive(Deserialize, serde::Serialize)]
struct Connection {
    token: String,
    id: i64,
    username: String,
}

struct Bot {
    http: reqwest::Client,
    token: Token,
}

impl Bot {
    fn new(token: Token) -> Result<Self, Refusal> {
        let http = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .timeout(TIMEOUT)
            .build()
            .map_err(|_private| {
                Refusal::Store("Couldn’t initialize the Telegram connection.".into())
            })?;
        Ok(Self { http, token })
    }

    async fn request<T: DeserializeOwned>(&self, method: &str, body: &Value) -> Result<T, Refusal> {
        self.request_at(ORIGIN, method, body).await
    }

    async fn request_at<T: DeserializeOwned>(
        &self,
        origin: &str,
        method: &str,
        body: &Value,
    ) -> Result<T, Refusal> {
        let mut response = self
            .http
            .post(format!("{origin}/bot{}/{method}", self.token.0))
            .json(body)
            .send()
            .await
            .map_err(|_private| Refusal::Store("Couldn’t reach Telegram.".into()))?;
        if !response.status().is_success() {
            return Err(rejected(response.status().as_u16()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_private| Refusal::Store("Couldn’t read Telegram’s response.".into()))?
        {
            if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE {
                return Err(Refusal::Store("Telegram’s response was too large.".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        let reply: Reply<T> = serde_json::from_slice(&bytes)
            .map_err(|_private| Refusal::Store("Telegram returned an invalid response.".into()))?;
        if !reply.ok {
            return Err(rejected(reply.error_code.unwrap_or_default()));
        }
        reply
            .result
            .ok_or_else(|| Refusal::Store("Telegram did not return a result.".into()))
    }
}

#[derive(Deserialize)]
struct Reply<T> {
    ok: bool,
    result: Option<T>,
    error_code: Option<u16>,
}

#[derive(Deserialize)]
struct Identity {
    id: i64,
    is_bot: bool,
    username: String,
}

fn rejected(status: u16) -> Refusal {
    match status {
        401 | 404 => Refusal::Bad("Telegram did not accept this bot token.".into()),
        403 => Refusal::Bad("Telegram did not allow this bot to perform that action.".into()),
        409 => {
            Refusal::Bad("This bot is already connected to another Telegram integration.".into())
        }
        429 => Refusal::Store("Telegram is rate limiting the bot. Try again later.".into()),
        _ => Refusal::Store("Telegram did not accept the request.".into()),
    }
}

impl Server {
    /// Sends the notices of the scheduled prompts the last stop cut short,
    /// and starts polling, which reads only while private Telegram chat is
    /// opted in.
    pub fn start_telegram(self: &std::sync::Arc<Self>) {
        for occurrence in std::mem::take(&mut *crate::server::lock(&self.stopped)) {
            deliver(self, &occurrence);
        }
        tokio::spawn(chat::poll(std::sync::Arc::clone(self)));
    }

    /// Returns the connected bot’s public identity, never its token.
    pub(crate) fn telegram_status(&self) -> Result<Value, Refusal> {
        Ok(match self.telegram_connection()? {
            Some(bot) => json!({"connected": true, "username": bot.username}),
            None => json!({"connected": false}),
        })
    }

    /// Checks a candidate with Telegram before replacing the stored token.
    pub(crate) async fn connect_telegram(&self, token: &str) -> Result<Value, Refusal> {
        let bot = Bot::new(Token::try_from(token)?)?;
        let identity = bot.request::<Identity>("getMe", &json!({})).await?;
        if !identity.is_bot
            || identity.id <= 0
            || !(1..=64).contains(&identity.username.len())
            || !identity
                .username
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(Refusal::Bad(
                "Telegram did not return a bot identity.".into(),
            ));
        }
        let connection = Connection {
            token: bot.token.0,
            id: identity.id,
            username: identity.username,
        };
        let data = serde_json::to_string(&connection)
            .map_err(|_private| Refusal::Store("Couldn’t save the Telegram connection.".into()))?;
        let mut conn = self.store.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM telegram_destination", [])?;
        tx.execute("DELETE FROM setting WHERE key = ?1", [chat::CHAT])?;
        tx.execute(
            "INSERT INTO setting(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![CONNECTION, data],
        )?;
        tx.commit()?;
        Ok(json!({"connected": true, "username": connection.username}))
    }

    /// Removes the connection and its destinations.
    pub(crate) fn disconnect_telegram(&self) -> Result<Value, Refusal> {
        let mut conn = self.store.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM setting WHERE key = ?1", [CONNECTION])?;
        tx.execute("DELETE FROM telegram_destination", [])?;
        tx.execute("DELETE FROM setting WHERE key = ?1", [chat::CHAT])?;
        tx.commit()?;
        Ok(json!({"connected": false}))
    }

    fn telegram_connection(&self) -> Result<Option<Connection>, Refusal> {
        self.store
            .setting(CONNECTION)?
            .map(|value| {
                serde_json::from_str(&value).map_err(|_private| {
                    Refusal::Store("The stored Telegram connection is invalid.".into())
                })
            })
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE_TOKEN: &str = "123456:local_test_bot_secret_only";

    #[test]
    fn a_token_cannot_change_the_request_path() {
        for suffix in ["/getUpdates", "#token", "?extra=1", "%2f", ":123"] {
            assert!(Token::try_from(format!("{FAKE_TOKEN}{suffix}").as_str()).is_err());
        }
        assert_eq!(
            Token::try_from(FAKE_TOKEN).expect("valid token").0,
            FAKE_TOKEN
        );
    }

    #[tokio::test]
    async fn an_api_error_does_not_repeat_the_server_description() {
        let (bot, origin) = fake(Some(json!({"ok": false, "error_code": 401,
            "description": format!("wrong token: {FAKE_TOKEN}")})))
        .await;
        let error = bot
            .request_at::<Value>(&origin, "getMe", &json!({}))
            .await
            .expect_err("refused");
        assert_eq!(error.to_string(), "Telegram did not accept this bot token.");
    }

    #[tokio::test]
    async fn the_bot_identity_comes_from_get_me() {
        let (bot, origin) = fake(Some(json!({"ok": true,
            "result": {"id": 123_456, "is_bot": true, "username": "my_test_bot"}})))
        .await;
        let identity = bot
            .request_at::<Identity>(&origin, "getMe", &json!({}))
            .await
            .expect("identity");
        assert_eq!(identity.username, "my_test_bot");
        assert!(identity.is_bot);
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let (bot, origin) = fake(None).await;
        let _ = bot
            .request_at::<Value>(&origin, "getMe", &json!({}))
            .await
            .expect_err("redirect rejected");
    }

    async fn fake(reply: Option<Value>) -> (Bot, String) {
        use axum::http::StatusCode;
        use axum::response::IntoResponse as _;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("loopback");
        let origin = format!("http://{}", listener.local_addr().expect("address"));
        let app = axum::Router::new()
            .route(
                &format!("/bot{FAKE_TOKEN}/getMe"),
                axum::routing::post(move || {
                    let reply = reply.clone();
                    async move {
                        if let Some(reply) = reply {
                            return axum::Json(reply).into_response();
                        }
                        (StatusCode::TEMPORARY_REDIRECT, [("location", "/target")]).into_response()
                    }
                }),
            )
            .route(
                "/target",
                axum::routing::post(|| async { axum::Json(json!({"ok":true,"result": {}})) }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await.expect("server") });
        let bot = Bot {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
                .expect("client"),
            token: Token::try_from(FAKE_TOKEN).expect("token"),
        };
        (bot, origin)
    }
}
