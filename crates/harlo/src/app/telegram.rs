//! The current server's Telegram connection in Settings → Messaging.

// Rust guideline compliant 2026-10-09

use core::fmt;

use harlo_core::server::{Error, TelegramStatus};

use super::sheets::{Event as SheetEvent, Load, Section, Sheet, Sheets};
use super::{App, Message};
use crate::task::{Handle, Task};

mod chat;
pub use chat::ChatEvent;

/// A token just submitted by the user, redacted from diagnostics.
#[derive(Clone, PartialEq)]
pub struct BotToken(String);

impl fmt::Debug for BotToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BotToken([redacted])")
    }
}

impl From<String> for BotToken {
    fn from(token: String) -> Self {
        Self(token)
    }
}

/// An action or reply for the Telegram connection.
#[derive(Debug, Clone, PartialEq)]
pub enum TelegramEvent {
    /// Read the connection status again.
    Refresh,
    /// The server's status, or why it could not be read.
    Loaded(Result<Option<TelegramStatus>, String>),
    /// Connect with this token, entered while following this connection.
    Connect(u64, BotToken),
    /// Disconnect the currently connected bot.
    Disconnect,
    /// The new status, or why it could not be changed.
    Changed(Result<TelegramStatus, String>),
    /// A private text chat action or response.
    Chat(ChatEvent),
}

#[derive(Debug, Default)]
pub(crate) struct Telegram {
    pub(crate) status: Load<Option<TelegramStatus>>,
    pub(crate) changing: Option<Handle>,
    pub(crate) error: Option<String>,
    pub(crate) chat: chat::Chat,
}

impl Sheets {
    pub(super) fn showing_messaging(&self) -> bool {
        self.open == Some(Sheet::Settings)
            && self.section == Section::Messaging
            && self.query.is_empty()
    }
}

impl App {
    /// Identifies the connection for which a Telegram token is entered.
    pub(crate) fn telegram_scope(&self) -> String {
        self.requests.connection.to_string()
    }

    pub(super) fn telegram_event(&mut self, event: TelegramEvent) -> Task<Message> {
        match event {
            TelegramEvent::Refresh if self.sheets.showing_messaging() => self.load_telegram(),
            TelegramEvent::Loaded(result) => {
                self.sheets.telegram.status = result.map_or_else(Load::Failed, Load::Loaded);
                self.load_telegram_chat()
            }
            TelegramEvent::Connect(scope, token) if scope == self.requests.connection => {
                self.change_telegram(Some(token))
            }
            TelegramEvent::Disconnect => self.change_telegram(None),
            TelegramEvent::Changed(result) => {
                let telegram = &mut self.sheets.telegram;
                telegram.changing = None;
                match result {
                    Ok(status) => {
                        telegram.status = Load::Loaded(Some(status));
                        return self.load_telegram_chat();
                    }
                    Err(error) => telegram.error = Some(error),
                }
                Task::none()
            }
            TelegramEvent::Chat(event) => self.telegram_chat_event(event),
            TelegramEvent::Refresh | TelegramEvent::Connect(..) => Task::none(),
        }
    }

    pub(super) fn load_telegram(&mut self) -> Task<Message> {
        let telegram = &mut self.sheets.telegram;
        if telegram.changing.is_some() || matches!(telegram.status, Load::Loading) {
            return Task::none();
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        telegram.error = None;
        telegram.status = Load::Loading;
        self.requests.scoped(Task::future(async move {
            let result = client.telegram_status().await.map_err(|error| {
                if error.http_status() == Some(400) {
                    "Telegram setup requires a server password.".into()
                } else {
                    error.to_string()
                }
            });
            telegram_message(TelegramEvent::Loaded(result))
        }))
    }

    fn change_telegram(&mut self, token: Option<BotToken>) -> Task<Message> {
        if !self.sheets.showing_messaging() {
            return Task::none();
        }
        let telegram = &mut self.sheets.telegram;
        let Load::Loaded(Some(status)) = &telegram.status else {
            return Task::none();
        };
        if telegram.changing.is_some()
            || telegram.chat.pending.is_some()
            || status.connected() == token.is_some()
        {
            return Task::none();
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        if token
            .as_ref()
            .is_some_and(|token| token.0.trim().is_empty())
        {
            return Task::none();
        }
        telegram.error = None;
        telegram.chat = chat::Chat::default();
        let (task, handle) = Task::future(async move {
            let result = if let Some(token) = token {
                client
                    .connect_telegram(token.0.trim())
                    .await
                    .map_err(|error| connect_error(&error))
            } else {
                client
                    .disconnect_telegram()
                    .await
                    .map_err(|error| error.to_string())
            };
            telegram_message(TelegramEvent::Changed(result))
        })
        .abortable();
        // Don't keep a queued token or a pending request after leaving this server.
        telegram.changing = Some(handle.abort_on_drop());
        self.requests.scoped(task)
    }
}

fn telegram_message(event: TelegramEvent) -> Message {
    Message::Sheet(SheetEvent::Telegram(event))
}

fn connect_error(error: &Error) -> String {
    if error.http_status() == Some(400) {
        "The server couldn't verify the bot token. Check it in BotFather and try again.".into()
    } else {
        error.to_string()
    }
}
