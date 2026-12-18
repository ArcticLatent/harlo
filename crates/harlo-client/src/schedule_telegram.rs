//! Manage the notification destination of one prompt schedule.

// Rust guideline compliant 2026-10-09

use reqwest::{Method, StatusCode, Url};
use serde::{Deserialize, Serialize};

use crate::telegram::{check, decode};
use crate::{Client, Error};

// Match the server's maximum length for the public label.
const MAX_LABEL: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Destination {
    chat_id: i64,
    label: String,
    #[serde(default)]
    base_url: String,
}

/// Where the server sends Telegram notices for a prompt schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelegramDestination(Destination);

impl TelegramDestination {
    /// Builds a destination from a chat ID, public label and Harlo address.
    ///
    /// # Errors
    ///
    /// An empty `base_url` means the server has no HTTPS address: notices
    /// then carry no link to the run.
    ///
    /// Rejects a zero ID, an empty or overlong label, and an address that
    /// isn't an HTTPS origin without credentials, a path, query or fragment.
    pub fn new(chat_id: i64, label: &str, base_url: &str) -> Result<Self, Error> {
        let label = label.trim();
        if chat_id == 0 {
            return Err(Error::other("Enter a nonzero numeric Telegram chat ID."));
        }
        if label.is_empty() || label.chars().count() > MAX_LABEL {
            return Err(Error::other(format!(
                "Enter a label safe to share, up to {MAX_LABEL} characters."
            )));
        }
        if base_url.trim().is_empty() {
            return Ok(Self(Destination {
                chat_id,
                label: label.to_owned(),
                base_url: String::new(),
            }));
        }
        let invalid_url = || {
            Error::other("Enter this Harlo server's HTTPS address, without a path or credentials.")
        };
        let url = Url::parse(base_url.trim()).map_err(|_invalid| invalid_url())?;
        if url.scheme() != "https"
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
        {
            return Err(invalid_url());
        }
        Ok(Self(Destination {
            chat_id,
            label: label.to_owned(),
            base_url: url.into(),
        }))
    }

    /// The signed numeric Telegram chat ID.
    #[must_use]
    pub fn chat_id(&self) -> i64 {
        self.0.chat_id
    }

    /// The public, operator-written label sent in Telegram notices.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.0.label
    }

    /// The HTTPS Harlo address used to build exact-run links; empty when
    /// notices carry no link.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.0.base_url
    }
}

impl Client {
    /// Reads the opt-in destination, or `None` when delivery is disabled.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure, the endpoint is unsupported,
    /// the server rejects the request, or the destination cannot be read.
    pub async fn schedule_telegram(&self, id: &str) -> Result<Option<TelegramDestination>, Error> {
        let response = self
            .telegram_request::<()>(Method::GET, &path(id), None)
            .await?;
        let destination: Option<Destination> = decode(response).await?;
        destination.map(TelegramDestination::try_from).transpose()
    }

    /// Enables Telegram notices for this prompt schedule.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure, the server rejects the request,
    /// or the resulting destination cannot be read.
    pub async fn set_schedule_telegram(
        &self,
        id: &str,
        destination: &TelegramDestination,
    ) -> Result<TelegramDestination, Error> {
        let response = self
            .telegram_request(Method::PUT, &path(id), Some(&destination.0))
            .await?;
        TelegramDestination::try_from(decode::<Destination>(response).await?)
    }

    /// Disables Telegram notices for this schedule.
    ///
    /// # Errors
    ///
    /// Fails when the connection is insecure or the server doesn't confirm removal.
    pub async fn remove_schedule_telegram(&self, id: &str) -> Result<(), Error> {
        let response = self
            .telegram_request::<()>(Method::DELETE, &path(id), None)
            .await?;
        check(&response)?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(Error::other(
                "The server did not confirm that Telegram notices were disabled.",
            ));
        }
        Ok(())
    }
}

impl TryFrom<Destination> for TelegramDestination {
    type Error = Error;

    fn try_from(value: Destination) -> Result<Self, Self::Error> {
        Self::new(value.chat_id, &value.label, &value.base_url)
            .map_err(|_invalid| unexpected_destination())
    }
}

fn path(id: &str) -> [&str; 4] {
    ["harlo", "telegram", "schedule", id]
}

fn unexpected_destination() -> Error {
    Error::other("Unexpected Telegram destination from the server.")
}
