//! The current server's private Telegram chat and its transient invite.

// Rust guideline compliant 2026-10-09

use std::time::{SystemTime, UNIX_EPOCH};

use harlo_core::server::{TelegramChat, TelegramChatInvite};

use super::{App, Handle, Load, Message, Task, TelegramEvent, telegram_message};

/// An explicit private chat action or its result.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEvent {
    /// Refresh the server's private chat status, without creating an invite.
    Refresh,
    /// Enable private chat and create a new pairing invitation.
    Invite,
    /// Open the invitation that was just requested.
    Open,
    /// Copy the private command for pairing without the deep link.
    CopyCommand,
    /// Revoke private chat or its pending invitation.
    Revoke,
    /// The status read from the server, or why it could not be read.
    Loaded(Result<Option<TelegramChat>, String>),
    /// The requested invitation, or why it could not be created.
    Invited(Result<TelegramChatInvite, String>),
    /// The result of asking the server to revoke private chat.
    Revoked(Result<(), String>),
    /// Whether the browser opened the requested invite.
    Opened(Result<(), String>),
}

#[derive(Debug, Default)]
pub(crate) struct Chat {
    pub(crate) status: Load<Option<TelegramChat>>,
    pub(crate) invite: Option<TelegramChatInvite>,
    pub(crate) pending: Option<Handle>,
    pub(crate) error: Option<String>,
}

impl Chat {
    pub(crate) fn waiting_expired(&self, now: SystemTime) -> bool {
        matches!(&self.status, Load::Loaded(Some(TelegramChat::Waiting { expires_at: Some(at) }))
            if !live(*at, now))
    }

    pub(crate) fn unexpired_invite(&self, now: SystemTime) -> Option<&TelegramChatInvite> {
        self.invite
            .as_ref()
            .filter(|invite| live(invite.expires_at(), now))
    }
}

fn live(expires_at: i64, now: SystemTime) -> bool {
    let Ok(expires_at) = u128::try_from(expires_at) else {
        return false;
    };
    now.duration_since(UNIX_EPOCH)
        .is_ok_and(|since| since.as_millis() < expires_at)
}

impl App {
    pub(super) fn telegram_chat_event(&mut self, event: ChatEvent) -> Task<Message> {
        match event {
            ChatEvent::Refresh => self.load_telegram_chat(),
            ChatEvent::Invite => self.change_telegram_chat(Change::Invite),
            ChatEvent::Revoke => self.change_telegram_chat(Change::Revoke),
            ChatEvent::Open => self.open_telegram_invite(),
            ChatEvent::CopyCommand => {
                if let Some(command) = self
                    .telegram_invite()
                    .and_then(TelegramChatInvite::start_command)
                {
                    crate::clipboard::copy(command);
                }
                Task::none()
            }
            result => {
                self.chat_result(result);
                Task::none()
            }
        }
    }

    pub(super) fn load_telegram_chat(&mut self) -> Task<Message> {
        if !self.sheets.showing_messaging() || !self.can_manage_chat() {
            return Task::none();
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let chat = &mut self.sheets.telegram.chat;
        chat.error = None;
        let (task, handle) = Task::future(async move {
            reply(ChatEvent::Loaded(
                client.telegram_chat().await.map_err(|e| e.to_string()),
            ))
        })
        .abortable();
        chat.pending = Some(handle.abort_on_drop());
        self.requests.scoped(task)
    }

    fn can_manage_chat(&self) -> bool {
        let telegram = &self.sheets.telegram;
        telegram.changing.is_none()
            && telegram.chat.pending.is_none()
            && matches!(&telegram.status, Load::Loaded(Some(status)) if status.connected())
    }

    fn change_telegram_chat(&mut self, change: Change) -> Task<Message> {
        if !self.sheets.showing_messaging() || !self.can_manage_chat() {
            return Task::none();
        }
        let chat = &mut self.sheets.telegram.chat;
        if !matches!(
            (&chat.status, change),
            (
                Load::Loaded(Some(TelegramChat::Off | TelegramChat::Waiting { .. })),
                Change::Invite
            ) | (
                Load::Loaded(Some(
                    TelegramChat::Waiting { .. } | TelegramChat::Paired { .. }
                )),
                Change::Revoke
            )
        ) {
            return Task::none();
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        chat.error = None;
        chat.invite = None;
        let (task, handle) = Task::future(async move {
            reply(match change {
                Change::Invite => ChatEvent::Invited(
                    client
                        .invite_telegram_chat()
                        .await
                        .map_err(|e| e.to_string()),
                ),
                Change::Revoke => ChatEvent::Revoked(
                    client
                        .revoke_telegram_chat()
                        .await
                        .map_err(|e| e.to_string()),
                ),
            })
        })
        .abortable();
        chat.pending = Some(handle.abort_on_drop());
        self.requests.scoped(task)
    }

    fn chat_result(&mut self, event: ChatEvent) {
        let chat = &mut self.sheets.telegram.chat;
        match event {
            ChatEvent::Loaded(result) => {
                chat.pending = None;
                match result {
                    Ok(status) => {
                        if !matches!(&status, Some(TelegramChat::Waiting { expires_at })
                            if chat.invite.as_ref().is_some_and(|invite| Some(invite.expires_at()) == *expires_at))
                        {
                            chat.invite = None;
                        }
                        chat.status = Load::Loaded(status);
                    }
                    Err(error) => {
                        chat.invite = None;
                        chat.status = Load::Failed(error);
                    }
                }
            }
            ChatEvent::Invited(result) => {
                chat.pending = None;
                match result {
                    Ok(invite) => {
                        chat.status = Load::Loaded(Some(TelegramChat::Waiting {
                            expires_at: Some(invite.expires_at()),
                        }));
                        chat.invite = Some(invite);
                    }
                    Err(error) => chat.error = Some(error),
                }
            }
            ChatEvent::Revoked(result) => {
                chat.pending = None;
                match result {
                    Ok(()) => chat.status = Load::Loaded(Some(TelegramChat::Off)),
                    Err(error) => chat.error = Some(error),
                }
            }
            ChatEvent::Opened(result) => chat.error = result.err(),
            ChatEvent::Refresh
            | ChatEvent::Invite
            | ChatEvent::Open
            | ChatEvent::CopyCommand
            | ChatEvent::Revoke => {}
        }
    }

    fn telegram_invite(&self) -> Option<&TelegramChatInvite> {
        (self.sheets.showing_messaging() && self.can_manage_chat() && self.opens_pages)
            .then_some(())?;
        self.sheets
            .telegram
            .chat
            .unexpired_invite(SystemTime::now())
    }

    fn open_telegram_invite(&self) -> Task<Message> {
        let Some(invite) = self.telegram_invite().cloned() else {
            return Task::none();
        };
        self.requests.scoped(Task::future(async move {
            // Never send the link through the generic OpenLink message or show a launch error
            // that could contain the link.
            let opened = if live(invite.expires_at(), SystemTime::now()) {
                open::that_detached(invite.url())
                    .map_err(|_private| "Couldn't open Telegram.".into())
            } else {
                Err("The Telegram invitation has expired.".into())
            };
            reply(ChatEvent::Opened(opened))
        }))
    }
}

#[derive(Clone, Copy)]
enum Change {
    Invite,
    Revoke,
}

fn reply(event: ChatEvent) -> Message {
    telegram_message(TelegramEvent::Chat(event))
}
