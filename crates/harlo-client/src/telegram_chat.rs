//! Opt-in text chat between the server and one Telegram account.

// Rust guideline compliant 2026-10-09

use core::fmt;

use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde_json::json;

use crate::telegram::{check, decode, unsupported};
use crate::{Client, Error};

const CHAT: &[&str] = &["harlo", "telegram", "chat"];

/// The private chat's status, without the invite link.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum TelegramChat {
    /// Private chat is off, or the unclaimed invite expired.
    Off,
    /// Waiting for a Telegram account to claim the invitation.
    Waiting {
        /// When the invite expires, in milliseconds since the Unix epoch.
        expires_at: Option<i64>,
    },
    /// A Telegram account claimed the invitation.
    Paired {
        /// The account's Telegram ID, if the server gave it.
        account_id: Option<i64>,
    },
}

/// A single-use invite link, redacted from diagnostics.
#[derive(Clone, PartialEq, Eq)]
pub struct TelegramChatInvite {
    url: Url,
    expires_at: i64,
}

impl fmt::Debug for TelegramChatInvite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelegramChatInvite")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl TelegramChatInvite {
    /// The private link to open only at the user's explicit request.
    #[must_use]
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    /// Builds the private `/start` command for manual pairing.
    ///
    /// Send this only to the invited bot in a private Telegram chat. It has
    /// the same expiration as the link and should not be logged or shared.
    #[must_use]
    pub fn start_command(&self) -> Option<String> {
        let (parameter, code) = self.url.query_pairs().next()?;
        (parameter == "start").then(|| format!("/start {code}"))
    }

    /// When the invite expires, in milliseconds since the Unix epoch.
    #[must_use]
    pub fn expires_at(&self) -> i64 {
        self.expires_at
    }
}

#[derive(Deserialize)]
struct Invite {
    url: String,
    #[serde(flatten)]
    status: TelegramChat,
}

fn invite_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    let username = url.path().strip_prefix('/')?;
    let mut query = url.query_pairs();
    let (name, code) = query.next()?;
    (url.scheme() == "https"
        && url.host_str() == Some("t.me")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && !username.is_empty()
        && username.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && name == "start"
        && (1..=64).contains(&code.len()) // Telegram's maximum deep-link payload.
        && code.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        && query.next().is_none())
    .then_some(url)
}

impl Client {
    /// Reads private Telegram chat status, without requesting an invitation.
    ///
    /// Returns `None` when the server does not support private chat.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure or the status cannot be read.
    pub async fn telegram_chat(&self) -> Result<Option<TelegramChat>, Error> {
        let response = self.telegram_request::<()>(Method::GET, CHAT, None).await?;
        if unsupported(&response) {
            return Ok(None);
        }
        decode(response).await.map(Some)
    }

    /// Enables chat by asking the server for a new single-use invitation.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure, the server rejects the request,
    /// or the invite response is invalid.
    pub async fn invite_telegram_chat(&self) -> Result<TelegramChatInvite, Error> {
        let response = self
            .telegram_request(Method::POST, CHAT, Some(&json!({})))
            .await?;
        let invite: Invite = decode(response).await?;
        if let TelegramChat::Waiting {
            expires_at: Some(expires_at),
        } = invite.status
            && expires_at > 0
            && let Some(url) = invite_url(&invite.url)
        {
            return Ok(TelegramChatInvite { url, expires_at });
        }
        Err(Error::other(
            "The server did not return a valid Telegram invitation.",
        ))
    }

    /// Revokes the private Telegram chat or its outstanding invitation.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure or the server does not confirm revocation.
    pub async fn revoke_telegram_chat(&self) -> Result<(), Error> {
        let response = self
            .telegram_request::<()>(Method::DELETE, CHAT, None)
            .await?;
        check(&response)?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(Error::other(
                "The server did not confirm Telegram chat was turned off.",
            ));
        }
        Ok(())
    }
}
