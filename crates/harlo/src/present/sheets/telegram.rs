//! The native rows for Settings → Messaging.

// Rust guideline compliant 2026-10-09

use harlo_core::server::TelegramChat;

use super::{FIELD, heading, note, pair};
use crate::app::{App, Load};
use crate::ui::SheetRow;
use crate::window::{
    COPY_TELEGRAM_COMMAND, DISCONNECT_TELEGRAM, INVITE_TELEGRAM_CHAT, OPEN_TELEGRAM_CHAT,
    REFRESH_TELEGRAM, REFRESH_TELEGRAM_CHAT, REVOKE_TELEGRAM_CHAT,
};

pub(super) fn rows(app: &App) -> Vec<SheetRow> {
    let telegram = &app.sheets.telegram;
    let mut rows = vec![
        heading("Telegram"),
        note("Connect a Telegram bot to this server. Changes apply to everyone using it."),
    ];
    match &telegram.status {
        Load::Idle => rows.push(pair("Status", "Waiting for the server…", 3)),
        Load::Loading => rows.push(pair("Status", "Checking the connection…", 3)),
        Load::Failed(error) => rows.push(SheetRow {
            setting: REFRESH_TELEGRAM,
            action: "Retry".into(),
            ..pair("Couldn't check Telegram", error, 2)
        }),
        Load::Loaded(None) => rows.push(pair(
            "Unavailable",
            "This server doesn't support Telegram connections.",
            3,
        )),
        Load::Loaded(Some(status)) if telegram.changing.is_some() => rows.push(pair(
            "Status",
            if status.connected() {
                "Disconnecting…"
            } else {
                "Connecting…"
            },
            3,
        )),
        Load::Loaded(Some(status)) if status.connected() => {
            let identity = status
                .username()
                .map_or_else(|| "Connected".to_owned(), |name| format!("@{name}"));
            rows.push(SheetRow {
                setting: DISCONNECT_TELEGRAM,
                action: "Disconnect".into(),
                risky: true,
                ..pair("Connected bot", &identity, 1)
            });
        }
        Load::Loaded(Some(_)) => {
            rows.push(pair("Status", "Not connected", 3));
            rows.push(SheetRow {
                kind: FIELD,
                on: true,
                name: "Bot token".into(),
                hint: "Paste the token from BotFather".into(),
                action: "Connect".into(),
                secret_scope: app.telegram_scope().into(),
                ..SheetRow::default()
            });
        }
    }
    if let Some(error) = &telegram.error {
        rows.push(SheetRow {
            setting: REFRESH_TELEGRAM,
            action: "Refresh".into(),
            ..pair("Couldn't change the connection", error, 2)
        });
    }
    if telegram.changing.is_none()
        && matches!(&telegram.status, Load::Loaded(Some(status)) if status.connected())
    {
        private_chat(app, &mut rows);
    }
    rows
}

fn private_chat(app: &App, rows: &mut Vec<SheetRow>) {
    let chat = &app.sheets.telegram.chat;
    rows.extend([
        heading("Private text chat"),
        note("Off unless enabled here. One Telegram account can chat with the server's model. It has no access to Harlo sessions, projects, or tools, and cannot approve requests."),
    ]);
    if chat.pending.is_some() || matches!(chat.status, Load::Idle | Load::Loading) {
        rows.push(pair("Private chat status", "Checking Telegram chat…", 3));
        return;
    }
    match &chat.status {
        Load::Loaded(None) => rows.push(pair(
            "Unavailable",
            "This server doesn't support private Telegram chat.",
            3,
        )),
        Load::Failed(error) => rows.push(action(
            "Couldn't check private chat",
            error,
            2,
            "Retry",
            REFRESH_TELEGRAM_CHAT,
            false,
        )),
        Load::Loaded(Some(TelegramChat::Off)) => rows.push(action(
            "Private chat status",
            "Off",
            3,
            "Enable and create invite",
            INVITE_TELEGRAM_CHAT,
            false,
        )),
        Load::Loaded(Some(TelegramChat::Waiting { .. })) => waiting_chat(app, rows),
        Load::Loaded(Some(TelegramChat::Paired { account_id })) => {
            let detail = account_id.map_or_else(
                || "Paired".to_owned(),
                |id| format!("Paired · account {id}"),
            );
            rows.push(action(
                "Private chat access",
                &detail,
                1,
                "Revoke",
                REVOKE_TELEGRAM_CHAT,
                true,
            ));
            rows.push(action(
                "Pairing",
                "Check the paired account",
                3,
                "Refresh",
                REFRESH_TELEGRAM_CHAT,
                false,
            ));
        }
        Load::Idle | Load::Loading => {}
    }
    if let Some(error) = &chat.error {
        rows.push(pair("Private chat", error, 2));
    }
}

fn waiting_chat(app: &App, rows: &mut Vec<SheetRow>) {
    let chat = &app.sheets.telegram.chat;
    let active = !chat.waiting_expired(app.now);
    let link = chat.unexpired_invite(app.now).is_some();
    rows.push(pair(
        "Private chat status",
        if active {
            "Waiting for a Telegram account"
        } else {
            "Invite expired"
        },
        3,
    ));
    if active && link {
        rows.push(action(
            "Pair in Telegram",
            "The link works once and expires after five minutes.",
            3,
            "Open invite",
            OPEN_TELEGRAM_CHAT,
            false,
        ));
        rows.push(action(
            "Start button not working?",
            "Paste and send only in the bot's private Telegram chat.",
            3,
            "Copy pairing command",
            COPY_TELEGRAM_COMMAND,
            false,
        ));
    } else {
        rows.push(action(
            "Pair in Telegram",
            "A new invite replaces any outstanding link.",
            3,
            "Create new invite",
            INVITE_TELEGRAM_CHAT,
            false,
        ));
    }
    rows.push(action(
        "Pairing",
        "Check if the invite was accepted",
        3,
        "Refresh",
        REFRESH_TELEGRAM_CHAT,
        false,
    ));
    rows.push(action(
        "Private chat access",
        "Cancel this invitation",
        3,
        "Revoke",
        REVOKE_TELEGRAM_CHAT,
        true,
    ));
}

fn action(title: &str, value: &str, tone: i32, text: &str, setting: i32, risky: bool) -> SheetRow {
    SheetRow {
        setting,
        action: text.into(),
        risky,
        ..pair(title, value, tone)
    }
}
