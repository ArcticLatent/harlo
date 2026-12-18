//! Manage the Telegram bot attached to a Harlo server.

// Rust guideline compliant 2026-10-09

use core::net::IpAddr;
use core::time::Duration;

use reqwest::{Method, Response, StatusCode, redirect};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{Client, Error};

// Leave time for the server to verify a token with Telegram.
const TIMEOUT: Duration = Duration::from_secs(30);

const BOT: &[&str] = &["harlo", "telegram"];

/// The public status of the server's Telegram bot connection.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TelegramStatus {
    connected: bool,
    username: Option<String>,
}

impl TelegramStatus {
    /// Whether the server has a connected Telegram bot.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.connected
    }

    /// The connected bot's public username, when known.
    #[must_use]
    pub fn username(&self) -> Option<&str> {
        self.username.as_deref().filter(|name| !name.is_empty())
    }
}

#[derive(Serialize)]
struct Connect<'a> {
    token: &'a str,
}

impl Client {
    /// Reads the server's Telegram connection without asking for its token.
    ///
    /// Returns `None` when this server does not support the endpoint.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure, the server rejects the request,
    /// or the status cannot be read.
    pub async fn telegram_status(&self) -> Result<Option<TelegramStatus>, Error> {
        let response = self.telegram_request::<()>(Method::GET, BOT, None).await?;
        if unsupported(&response) {
            return Ok(None);
        }
        decode(response).await.map(Some)
    }

    /// Asks the server to connect a Telegram bot using this token.
    ///
    /// The token is sent only in the request body and redirects are not followed.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure, the server rejects the request,
    /// or the resulting status cannot be read.
    pub async fn connect_telegram(&self, token: &str) -> Result<TelegramStatus, Error> {
        let response = self
            .telegram_request(Method::PUT, BOT, Some(&Connect { token }))
            .await?;
        decode(response).await
    }

    /// Asks the server to disconnect its Telegram bot.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure, the server rejects the request,
    /// or the resulting status cannot be read.
    pub async fn disconnect_telegram(&self) -> Result<TelegramStatus, Error> {
        let response = self
            .telegram_request::<()>(Method::DELETE, BOT, None)
            .await?;
        decode(response).await
    }

    pub(super) async fn telegram_request<T: Serialize>(
        &self,
        method: Method,
        path: &[&str],
        body: Option<&T>,
    ) -> Result<Response, Error> {
        let url = self.address(path)?;
        let loopback = url.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
            return Err(Error::other(
                "Use HTTPS or an SSH connection to manage Telegram on a remote server.",
            ));
        }
        // In particular, a redirect or proxy must not receive a PUT containing a token.
        let mut http = reqwest::Client::builder()
            .redirect(redirect::Policy::none())
            .timeout(TIMEOUT);
        if loopback {
            http = http.no_proxy();
        }
        let mut request = self.authorized(http.build()?.request(method, url));
        if let Some(body) = body {
            request = request.json(body);
        }
        Ok(request.send().await?)
    }
}

pub(super) fn unsupported(response: &Response) -> bool {
    matches!(
        response.status(),
        StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED | StatusCode::NOT_IMPLEMENTED
    )
}

pub(super) fn check(response: &Response) -> Result<(), Error> {
    let status = response.status();
    if !status.is_success() {
        // An error page could echo request data. Keep only its status.
        return Err(Error::status(status.as_u16(), "Telegram request failed"));
    }
    Ok(())
}

pub(super) async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, Error> {
    check(&response)?;
    let bytes = response.bytes().await?;
    // Serde's diagnostics can include unexpected values from the response.
    serde_json::from_slice(&bytes)
        .map_err(|_private| Error::other("Unexpected Telegram status from the server."))
}
