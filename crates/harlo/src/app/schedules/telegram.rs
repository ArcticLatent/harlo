//! Opt-in Telegram notices for the prompt schedule shown in Settings.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;

use harlo_core::server::{AutomationAction, TelegramChat, TelegramDestination};

use super::{App, Field, Load, Message, Page, ScheduleEvent, schedule_message};
use crate::app::Read;
use crate::app::sheets::{Section, Sheet};
use crate::task::Task;

/// The current destination and unsaved details for the shown schedule.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    pub(crate) status: Load<Option<TelegramDestination>>,
    pub(crate) chat: String,
    pub(crate) label: String,
    pub(crate) url: String,
    pub(crate) error: Option<String>,
    /// The account paired for private chat, filled in as the chat.
    paired: Option<i64>,
    // Writes may finish after navigation. Keep their ownership across pages.
    pending: HashSet<String>,
}

impl Notices {
    pub(super) fn reset_form(&mut self) {
        self.status = Load::Idle;
        self.chat = self.paired.map(|a| a.to_string()).unwrap_or_default();
        self.label.clear();
        self.url.clear();
        self.error = None;
    }

    pub(crate) fn saving(&self, id: &str) -> bool {
        self.pending.contains(id)
    }
}

impl App {
    /// Refreshes the shown prompt schedule's opt-in state.
    pub(in crate::app) fn load_schedule_telegram(&mut self) -> Task<Message> {
        let (Some(id), Some(client)) = (self.shown_prompt_schedule(), self.client.clone()) else {
            return Task::none();
        };
        if self.sheets.schedules.telegram.saving(id) {
            return Task::none();
        }
        let id = id.to_owned();
        self.sheets.schedules.telegram.status = Load::Loading;
        let task = Task::future(async move {
            let result = client.schedule_telegram(&id).await.map_err(|error| {
                if error.is_not_found()
                    || error.is_unavailable()
                    || error.http_status() == Some(405)
                {
                    "Telegram notices are unavailable on this server or for this schedule.".into()
                } else if error.http_status() == Some(400) {
                    "Telegram notices require a server password.".into()
                } else {
                    error.to_string()
                }
            });
            schedule_message(ScheduleEvent::TelegramLoaded(id, result))
        });
        let paired = self.client.clone().map_or_else(Task::none, |client| {
            Task::future(async move {
                let account = match client.telegram_chat().await {
                    Ok(Some(TelegramChat::Paired { account_id })) => account_id,
                    _ => None,
                };
                schedule_message(ScheduleEvent::TelegramPaired(account))
            })
        });
        Task::batch([self.requests.latest(Read::ScheduleTelegram, task), paired])
    }

    /// Fills in the account paired for private chat as the chat to notify,
    /// unless a chat was already written.
    pub(super) fn schedule_telegram_paired(&mut self, account: Option<i64>) {
        let Some(account) = account else {
            return;
        };
        let telegram = &mut self.sheets.schedules.telegram;
        telegram.paired = Some(account);
        if telegram.chat.trim().is_empty() && !matches!(telegram.status, Load::Loaded(Some(_))) {
            telegram.chat = account.to_string();
        }
    }

    pub(super) fn schedule_telegram_loaded(
        &mut self,
        id: &str,
        result: Result<Option<TelegramDestination>, String>,
    ) {
        if matches!(&self.sheets.schedules.page, Page::Shown(shown) if shown == id) {
            self.sheets.schedules.telegram.status = result.map_or_else(Load::Failed, Load::Loaded);
        }
    }

    pub(in crate::app) fn schedule_telegram_text(
        &mut self,
        field: Field,
        value: &str,
    ) -> Task<Message> {
        let Some(id) = self.shown_prompt_schedule() else {
            return Task::none();
        };
        let telegram = &self.sheets.schedules.telegram;
        if telegram.saving(id) || !matches!(telegram.status, Load::Loaded(None)) {
            return Task::none();
        }
        let telegram = &mut self.sheets.schedules.telegram;
        match field {
            Field::ScheduleTelegramChat => value.clone_into(&mut telegram.chat),
            Field::ScheduleTelegramLabel => value.clone_into(&mut telegram.label),
            Field::ScheduleTelegramUrl => value.clone_into(&mut telegram.url),
            _ => return Task::none(),
        }
        telegram.error = None;
        Task::none()
    }

    pub(super) fn enable_schedule_telegram(&mut self) -> Task<Message> {
        let telegram = &mut self.sheets.schedules.telegram;
        if !matches!(telegram.status, Load::Loaded(None)) {
            return Task::none();
        }
        let destination = telegram
            .chat
            .trim()
            .parse()
            .map_err(|_invalid| {
                "Enter a signed numeric Telegram chat ID, such as -1001234567890.".to_owned()
            })
            .and_then(|chat| {
                TelegramDestination::new(chat, &telegram.label, &telegram.url)
                    .map_err(|error| error.to_string())
            });
        match destination {
            Ok(destination) => self.change_schedule_telegram(Some(destination)),
            Err(why) => {
                telegram.error = Some(why);
                Task::none()
            }
        }
    }

    pub(super) fn disable_schedule_telegram(&mut self) -> Task<Message> {
        if !matches!(self.sheets.schedules.telegram.status, Load::Loaded(Some(_))) {
            return Task::none();
        }
        self.change_schedule_telegram(None)
    }

    fn change_schedule_telegram(
        &mut self,
        destination: Option<TelegramDestination>,
    ) -> Task<Message> {
        let (Some(id), Some(client)) = (self.shown_prompt_schedule(), self.client.clone()) else {
            return Task::none();
        };
        let id = id.to_owned();
        let telegram = &mut self.sheets.schedules.telegram;
        if !telegram.pending.insert(id.clone()) {
            return Task::none();
        }
        telegram.error = None;
        self.requests.scoped(Task::future(async move {
            let result = if let Some(destination) = destination {
                client.set_schedule_telegram(&id, &destination).await.map(Some).map_err(|error| {
                    if error.http_status() == Some(400) {
                        "Check the destination details and connect a bot in Settings → Messaging first.".into()
                    } else {
                        error.to_string()
                    }
                })
            } else {
                client.remove_schedule_telegram(&id).await.map(|()| None).map_err(|error| error.to_string())
            };
            schedule_message(ScheduleEvent::TelegramChanged(id, result))
        }))
    }

    pub(super) fn schedule_telegram_changed(
        &mut self,
        id: &str,
        result: Result<Option<TelegramDestination>, String>,
    ) -> Task<Message> {
        let page = &mut self.sheets.schedules;
        if !page.telegram.pending.remove(id)
            || !matches!(&page.page, Page::Shown(shown) if shown == id)
        {
            return Task::none();
        }
        let telegram = &mut page.telegram;
        match result {
            Ok(destination) => {
                telegram.reset_form();
                telegram.status = Load::Loaded(destination);
            }
            Err(why) => {
                telegram.error = Some(why);
                if matches!(telegram.status, Load::Idle) {
                    return self.load_schedule_telegram();
                }
            }
        }
        Task::none()
    }

    fn shown_prompt_schedule(&self) -> Option<&str> {
        if self.sheets.open != Some(Sheet::Settings)
            || self.sheets.section != Section::Schedules
            || !self.sheets.query.is_empty()
        {
            return None;
        }
        let page = &self.sheets.schedules;
        let Page::Shown(id) = &page.page else {
            return None;
        };
        matches!(page.get(id)?.action, AutomationAction::Prompt { .. }).then_some(id.as_str())
    }
}
