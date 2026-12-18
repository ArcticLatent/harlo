//! Settings → Schedules: The server's automations that send a prompt to a
//! session, or run a shell command or code, at a time, every so often or
//! on a cron schedule. The server
//! keeps and runs them, so they run with Harlo closed; Harlo lists them,
//! makes new ones, and pauses, resumes and deletes them.
//!
//! The server runs automations unless `automations` is `false` in its
//! config. The switch here changes that in the global config, only when
//! the user asks, and the page says it changes every client's server.

// Rust guideline compliant 2026-10-09

use std::path::Path;

use harlo_core::config;
use harlo_core::schedules::{Does, When};
use harlo_core::server::{
    Automation, AutomationAction, AutomationTrigger, Effect as RuleEffect, NewAction,
    NewAutomation, Rule, ScheduleTiming, ScheduledRun, TelegramDestination,
};

use crate::model::ModelChoice;
use crate::task::{Effect, Task};
use harlo_core::workspace::ModelRef;

use super::sheets::{Event as SheetEvent, Field, Load, Section};
use super::{App, Message};

mod telegram;

pub(super) use telegram::Notices;

/// Something that happened in Settings → Schedules.
#[derive(Debug, Clone, PartialEq)]
pub enum ScheduleEvent {
    /// Whether the server's config allows automations, as read.
    Allowed(Result<bool, String>),
    /// Allow them, or stop allowing them.
    ToggleAllowed,
    /// They were allowed or not, or why the config couldn't change.
    AllowedSet(Result<bool, String>),
    /// Load the list again.
    Refresh,
    /// The list, as the server has it.
    Loaded(Result<Vec<Automation>, String>),
    /// Show a schedule's page, by ID.
    Open(String),
    /// Back to the list.
    Back,
    /// Start a new schedule.
    New,
    /// Starts an editable draft from a recipe.
    Recipe(Recipe),
    /// Chooses the new session's agent (or its default).
    Agent(Option<String>),
    /// Chooses the new session's model (or its default).
    Model(Option<ModelChoice>),
    /// Asks the server to preview the draft timing.
    Preview,
    /// A preview keyed to the exact timing the server checked.
    Previewed(AutomationTrigger, String, Result<ScheduleTiming, String>),
    /// Recent prompt runs for the selected schedule.
    Runs(String, Result<Vec<ScheduledRun>, String>),
    /// Read the shown schedule’s Telegram destination again.
    RefreshTelegram,
    /// The opt-in destination of the specified schedule.
    TelegramLoaded(String, Result<Option<TelegramDestination>, String>),
    /// The Telegram account paired for private chat, where notices go by
    /// default.
    TelegramPaired(Option<i64>),
    /// Enable Telegram notices with the shown schedule’s draft details.
    EnableTelegram,
    /// Disable Telegram notices for the shown schedule.
    DisableTelegram,
    /// The opt-in change was confirmed, or failed, for the specified schedule.
    TelegramChanged(String, Result<Option<TelegramDestination>, String>),
    /// Open a specific transcript prompt from a schedule.
    OpenRun(String, String),
    /// The exact prompt was looked up against current server history.
    RunOpened(
        String,
        String,
        Result<Box<crate::timeline::Stretch>, String>,
    ),
    /// The project a new schedule runs in.
    Folder(String),
    /// The session a new schedule's prompt goes to; `None` for a new one.
    Session(Option<String>),
    /// Create the new schedule.
    Create,
    /// It was created, or why not.
    Created(Result<Automation, String>),
    /// Pause a schedule, by ID.
    Pause(String),
    /// Resume a schedule, by ID.
    Resume(String),
    /// A schedule as it is after pausing or resuming, or why that failed.
    Changed(Result<Automation, String>),
    /// Delete a schedule, by ID: the first time asks again.
    Delete(String),
    /// A schedule was deleted, or why not.
    Deleted(String, Result<(), String>),
    /// Close Settings and open a schedule's session, by ID.
    OpenSession(String),
}

/// Which page Settings → Schedules shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Page {
    /// Every schedule.
    #[default]
    List,
    /// One schedule, by ID.
    Shown(String),
    /// The form for a new one.
    New,
}

/// Built-in starting points; none creates anything until enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipe {
    /// Recent repository changes and work in progress.
    DailyBrief,
    /// A draft release-style summary of the past week's changes.
    WeeklyChangelog,
    /// Recent repository maintenance signals, with evidence.
    ProjectHealth,
}

impl Recipe {
    /// In the order offered in Settings.
    pub const ALL: [Self; 3] = [Self::DailyBrief, Self::WeeklyChangelog, Self::ProjectHealth];

    /// The draft's initial name, cron schedule and prompt.
    pub(crate) const fn defaults(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::DailyBrief => (
                "Daily repository brief",
                "0 9 * * *",
                "Write a short repository brief: summarize commits from the last 24 hours, \
                 note uncommitted changes and open work visible locally, and cite commit IDs. \
                 Don't change files or post the brief elsewhere.",
            ),
            Self::WeeklyChangelog => (
                "Weekly changelog draft",
                "0 15 * * 5",
                "Draft a user-facing changelog for the last seven days of repository history. \
                 Group changes into Added, Changed, and Fixed where applicable. Cite commit IDs, \
                 flag uncertain entries, and don't publish or change files.",
            ),
            Self::ProjectHealth => (
                "Project health report",
                "0 9 * * 1",
                "Review the repository's working tree, recent changes, and available local build \
                 and test evidence. Report maintenance risks and suggest three priorities with \
                 supporting evidence. Mark checks you didn't run. Don't change files or post externally.",
            ),
        }
    }
}

/// A new schedule, as the form holds it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Draft {
    /// Its name.
    pub name: String,
    /// How its time is given.
    pub when: When,
    /// The time, as typed.
    pub time: String,
    /// An IANA time zone, empty for the server's default.
    pub time_zone: String,
    /// Whether the draft started from a recipe.
    pub recipe: Option<Recipe>,
    /// Agent selected for a new destination session.
    pub agent: Option<String>,
    /// Model selected for a new destination session.
    pub model: Option<ModelChoice>,
    /// What it does each time.
    pub does: Does,
    /// The project folder it runs in.
    pub folder: Option<String>,
    /// The session its prompt goes to; `None` for a new one named after
    /// the schedule.
    pub session: Option<String>,
    /// The prompt, command or code, by what it does.
    pub prompt: String,
}

/// The session a schedule belongs to: the one its prompt goes to, or the
/// one that made it, such as an agent's.
#[must_use]
pub fn session_of(automation: &Automation) -> Option<&str> {
    match &automation.action {
        AutomationAction::Prompt {
            session: Some(id), ..
        } => Some(id),
        _ => automation.session_id.as_deref(),
    }
}

/// Settings → Schedules' state.
#[derive(Debug, Default)]
pub struct Schedules {
    /// Whether the server's global config allows automations.
    pub allowed: Load<bool>,
    /// Why allowing them couldn't change.
    pub allow_error: Option<String>,
    /// The schedules.
    pub list: Load<Vec<Automation>>,
    /// The page shown.
    pub page: Page,
    /// The new schedule being written.
    pub draft: Draft,
    /// The timing preview for the current draft, if checked.
    pub timing: Load<ScheduleTiming>,
    /// Telegram opt-in controls for the schedule shown.
    pub(crate) telegram: Notices,
    /// Recent prompt runs for the schedule shown.
    pub runs: Load<Vec<ScheduledRun>>,
    /// Whether a history refresh is in progress.
    pub(super) reading_runs: bool,
    /// Whether another event arrived during a read.
    pub(super) refresh_runs: bool,
    /// Whether a change is on its way to the server.
    pub busy: bool,
    /// Why the last change failed.
    pub error: Option<String>,
    /// The schedule whose Delete was pressed once, by ID.
    pub deleting: Option<String>,
}

impl Schedules {
    /// The schedule with `id`, if it's loaded.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Automation> {
        match &self.list {
            Load::Loaded(list) => list.iter().find(|a| a.id == id),
            _ => None,
        }
    }

    fn deleted(&mut self, id: &str, result: Result<(), String>) {
        self.busy = false;
        self.deleting = None;
        match result {
            Ok(()) => {
                if let Load::Loaded(list) = &mut self.list {
                    list.retain(|a| a.id != id);
                }
                self.page = Page::List;
            }
            Err(why) => self.error = Some(why),
        }
    }

    /// Puts `automation` in the list in place of the one with its ID, or
    /// at its end.
    fn put(&mut self, automation: Automation) {
        if let Load::Loaded(list) = &mut self.list {
            match list.iter_mut().find(|a| a.id == automation.id) {
                Some(old) => *old = automation,
                None => list.push(automation),
            }
        }
    }
}

impl App {
    /// Applies something that happened in Settings → Schedules.
    pub(super) fn schedule_event(&mut self, event: ScheduleEvent) -> Task<Message> {
        let page = &mut self.sheets.schedules;
        match event {
            ScheduleEvent::Allowed(read) => {
                page.allowed = read.map_or_else(Load::Failed, Load::Loaded);
            }
            ScheduleEvent::ToggleAllowed => return self.toggle_allowed(),
            ScheduleEvent::AllowedSet(Ok(on)) => page.allowed = Load::Loaded(on),
            ScheduleEvent::AllowedSet(Err(why)) => page.allow_error = Some(why),
            ScheduleEvent::Refresh => {
                return Task::batch([self.load_schedules(), self.load_schedule_runs()]);
            }
            ScheduleEvent::Runs(id, result) => {
                if page.page == Page::Shown(id) {
                    page.reading_runs = false;
                    page.runs = result.map_or_else(Load::Failed, Load::Loaded);
                    if std::mem::take(&mut page.refresh_runs) {
                        return self.load_schedule_runs();
                    }
                }
            }
            ScheduleEvent::Loaded(list) => {
                page.list = list.map_or_else(Load::Failed, Load::Loaded);
                if matches!(page.telegram.status, Load::Idle) {
                    return self.load_schedule_telegram();
                }
            }
            ScheduleEvent::RefreshTelegram => return self.load_schedule_telegram(),
            ScheduleEvent::TelegramLoaded(id, result) => self.schedule_telegram_loaded(&id, result),
            ScheduleEvent::TelegramPaired(account) => self.schedule_telegram_paired(account),
            ScheduleEvent::EnableTelegram => return self.enable_schedule_telegram(),
            ScheduleEvent::DisableTelegram => return self.disable_schedule_telegram(),
            ScheduleEvent::TelegramChanged(id, result) => {
                return self.schedule_telegram_changed(&id, result);
            }
            ScheduleEvent::Open(id) => return self.select_schedule(id),
            ScheduleEvent::Back => {
                page.page = Page::List;
                page.error = None;
                page.deleting = None;
            }
            ScheduleEvent::Create => return self.create_schedule(),
            ScheduleEvent::Created(Ok(automation)) => {
                page.busy = false;
                let id = automation.id.clone();
                page.put(automation);
                return self.show_schedule(id);
            }
            ScheduleEvent::Created(Err(why)) | ScheduleEvent::Changed(Err(why)) => {
                page.busy = false;
                page.error = Some(why);
            }
            ScheduleEvent::Pause(id) => {
                return self.change_schedule(id, |client, id| async move {
                    client.pause_automation(&id).await
                });
            }
            ScheduleEvent::Resume(id) => {
                return self.change_schedule(id, |client, id| async move {
                    client.resume_automation(&id).await
                });
            }
            ScheduleEvent::Changed(Ok(automation)) => {
                page.busy = false;
                page.put(automation);
            }
            ScheduleEvent::Delete(id) => {
                if page.deleting.as_deref() != Some(id.as_str()) {
                    page.deleting = Some(id);
                    return Task::none();
                }
                return self.delete_schedule(id);
            }
            ScheduleEvent::Deleted(id, result) => page.deleted(&id, result),
            ScheduleEvent::OpenRun(session, message) => {
                return self.open_schedule_result(session, message);
            }
            ScheduleEvent::RunOpened(session, message, result) => {
                return self.schedule_result_opened(session, message, result);
            }
            event @ (ScheduleEvent::New
            | ScheduleEvent::Recipe(_)
            | ScheduleEvent::Folder(_)
            | ScheduleEvent::Session(_)
            | ScheduleEvent::Agent(_)
            | ScheduleEvent::Model(_)
            | ScheduleEvent::Preview
            | ScheduleEvent::Previewed(..)) => return self.schedule_draft_event(event),
            ScheduleEvent::OpenSession(id) => {
                return Task::batch([
                    Task::done(Message::Sheet(SheetEvent::Close)),
                    Task::done(Message::OpenSession(id)),
                ]);
            }
        }
        Task::none()
    }

    /// Selects a schedule from its list or from Settings search.
    fn select_schedule(&mut self, id: String) -> Task<Message> {
        self.sheets.section = Section::Schedules;
        self.sheets.under = None;
        self.sheets.query.clear();
        self.show_schedule(id)
    }

    /// Shows a schedule and starts reading its history.
    fn show_schedule(&mut self, id: String) -> Task<Message> {
        let page = &mut self.sheets.schedules;
        page.page = Page::Shown(id);
        page.error = None;
        page.deleting = None;
        page.runs = Load::Idle;
        page.reading_runs = false;
        page.refresh_runs = false;
        page.telegram.reset_form();
        Task::batch([self.load_schedule_runs(), self.load_schedule_telegram()])
    }

    /// Edits the new schedule draft without writing anything to the server.
    fn schedule_draft_event(&mut self, event: ScheduleEvent) -> Task<Message> {
        if matches!(
            event,
            ScheduleEvent::Folder(_)
                | ScheduleEvent::Session(_)
                | ScheduleEvent::Agent(_)
                | ScheduleEvent::Model(_)
        ) {
            // Chosen from a menu, which closes.
            self.picker = None;
        }
        let page = &mut self.sheets.schedules;
        match event {
            ScheduleEvent::Preview => return self.preview_schedule(),
            ScheduleEvent::Previewed(trigger, zone, result) => {
                if page.page == Page::New
                    && page.draft.when.trigger(&page.draft.time) == trigger
                    && page.draft.time_zone == zone
                {
                    page.timing = result.map_or_else(Load::Failed, Load::Loaded);
                }
            }
            ScheduleEvent::New | ScheduleEvent::Recipe(_) => {
                let folder = self.schedule_folder();
                let page = &mut self.sheets.schedules;
                page.draft = Draft {
                    folder,
                    ..Draft::default()
                };
                page.page = Page::New;
                page.error = None;
                page.timing = Load::Idle;
                let recipe = if let ScheduleEvent::Recipe(recipe) = event {
                    let (name, time, prompt) = recipe.defaults();
                    name.clone_into(&mut page.draft.name);
                    page.draft.when = When::Cron;
                    time.clone_into(&mut page.draft.time);
                    prompt.clone_into(&mut page.draft.prompt);
                    page.draft.recipe = Some(recipe);
                    self.preview_schedule()
                } else {
                    Task::none()
                };
                return Task::batch([recipe, self.load_schedule_catalog()]);
            }
            ScheduleEvent::Agent(agent) => {
                page.draft.agent = agent;
                page.draft.model = None;
            }
            ScheduleEvent::Model(model) => page.draft.model = model,
            ScheduleEvent::Folder(folder) => {
                if page.draft.folder.as_deref() != Some(folder.as_str()) {
                    page.draft.folder = Some(folder);
                    // A session belongs to one folder.
                    page.draft.session = None;
                    page.draft.agent = None;
                    page.draft.model = None;
                    return self.load_schedule_catalog();
                }
            }
            ScheduleEvent::Session(session) => page.draft.session = session,
            _ => {}
        }
        Task::none()
    }

    /// Opens only the prompt verified against the server's history.
    fn schedule_result_opened(
        &mut self,
        session: String,
        message: String,
        result: Result<Box<crate::timeline::Stretch>, String>,
    ) -> Task<Message> {
        match result {
            Ok(history) => {
                self.sheets.open = None;
                self.picker = None;
                let mark = self
                    .timelines
                    .get(&session)
                    .map_or(0, crate::timeline::Timeline::mark);
                let open = self.open(session.clone());
                self.requests.cancel(&super::Read::Recent(session.clone()));
                Task::batch([
                    open,
                    self.loaded(&session, mark, Ok(*history)),
                    self.fetch(vec![harlo_core::workspace::Fetch::Session(session)]),
                    Task::effect(Effect::RevealPrompt(message)),
                    Task::effect(Effect::Raise),
                ])
            }
            Err(why) => {
                self.send_error = Some(why.clone());
                self.sheets.schedules.error = Some(why);
                Task::effect(Effect::Raise)
            }
        }
    }

    /// Takes the text of a new schedule's field, as it's typed.
    pub(super) fn schedule_text(&mut self, field: Field, value: &str) -> Task<Message> {
        let page = &mut self.sheets.schedules;
        let draft = &mut page.draft;
        if matches!(field, Field::ScheduleTime | Field::ScheduleZone) {
            page.timing = Load::Idle;
        }
        match field {
            Field::ScheduleName => value.clone_into(&mut draft.name),
            Field::ScheduleTime => value.clone_into(&mut draft.time),
            Field::ScheduleZone => value.clone_into(&mut draft.time_zone),
            Field::SchedulePrompt => value.clone_into(&mut draft.prompt),
            _ => {}
        }
        Task::none()
    }

    /// Loads the selected project's normal catalog, without changing the composer.
    fn load_schedule_catalog(&mut self) -> Task<Message> {
        match self.sheets.schedules.draft.folder.clone() {
            Some(folder) => self.load_catalog_for(&folder),
            None => Task::none(),
        }
    }

    /// The normal catalog for the selected project's agent and model choices.
    pub(crate) fn schedule_catalog(&self) -> Option<&harlo_core::server::Catalog> {
        self.catalogs
            .get(self.sheets.schedules.draft.folder.as_deref()?)
    }

    /// The agent the draft uses, including one chosen by the project default.
    pub(crate) fn schedule_agent(&self) -> Option<&harlo_core::server::Agent> {
        let catalog = self.schedule_catalog()?;
        match self.sheets.schedules.draft.agent.as_deref() {
            Some(id) => catalog.primary_agents().find(|a| a.id == id),
            None => catalog.primary_agents().next(),
        }
    }

    /// Validates the draft's timing with the scheduler, without enabling it.
    fn preview_schedule(&mut self) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let page = &mut self.sheets.schedules;
        let trigger = page.draft.when.trigger(&page.draft.time);
        let zone = page.draft.time_zone.clone();
        page.timing = Load::Loading;
        let preview = Task::perform(
            async move {
                let timing = client
                    .preview_schedule(&trigger, zone_arg(&zone))
                    .await
                    .map_err(|e| said(&e));
                (trigger, zone, timing)
            },
            |(trigger, zone, timing)| {
                schedule_message(ScheduleEvent::Previewed(trigger, zone, timing))
            },
        );
        self.requests.latest(super::Read::SchedulePreview, preview)
    }

    /// Resolves the exact prompt before opening a session, never its latest run instead.
    pub(super) fn open_schedule_result(
        &mut self,
        session: String,
        message: String,
    ) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            self.send_error = Some("Can't open the scheduled run while disconnected.".to_owned());
            return Task::effect(Effect::Raise);
        };
        let task = Task::perform(
            async move {
                let history = async {
                let (metadata, history) = futures_util::try_join!(
                    client.session(&session), client.recent_messages(&session, super::HISTORY_PAGE),
                ).map_err(|e| format!("Couldn't open that scheduled run: {}", said(&e)))?;
                let reverted = metadata.revert.as_ref().is_some_and(|r| message >= r.message_id);
                let history = super::stretch(history);
                let found = history.entries.iter().any(|e| matches!(e, harlo_core::timeline::Entry::Prompt { key, .. } if key == &message))
                    || history.earlier_prompts.iter().any(|p| p.id == message);
                if reverted || !found {
                    return Err("That scheduled run is no longer in the transcript.".to_owned());
                }
                Ok(Box::new(history))
            }.await;
                (session, message, history)
            },
            |(session, message, result)| {
                schedule_message(ScheduleEvent::RunOpened(session, message, result))
            },
        );
        self.requests.latest(super::Read::ScheduledResult, task)
    }

    /// Keeps the visible history current as its prompt runs and approvals change.
    pub(super) fn schedule_run_changed(
        &mut self,
        event: &harlo_core::workspace::EventKind,
    ) -> Task<Message> {
        use harlo_core::workspace::EventKind as E;
        if self.sheets.open != Some(super::Sheet::Settings)
            || self.sheets.section != super::sheets::Section::Schedules
        {
            return Task::none();
        }
        let page = &self.sheets.schedules;
        let relevant = match (&page.page, event) {
            (Page::Shown(id), E::ScheduledRunChanged(run)) => *id == run.automation_id,
            (
                Page::Shown(id),
                E::PermissionAsked(_)
                | E::PermissionReplied { .. }
                | E::FormCreated(_)
                | E::FormSettled { .. },
            ) => page.get(id).and_then(session_of) == event.session_id(),
            _ => false,
        };
        let list = if matches!(event, E::ScheduledRunChanged(run) if run.status == harlo_core::server::ScheduledRunStatus::Queued)
        {
            self.load_schedules()
        } else {
            Task::none()
        };
        Task::batch([
            list,
            if relevant {
                self.load_schedule_runs()
            } else {
                Task::none()
            },
        ])
    }

    /// Refreshes only the visible history, without replacing it with Loading.
    pub(super) fn load_schedule_runs(&mut self) -> Task<Message> {
        let page = &mut self.sheets.schedules;
        let (Page::Shown(id), Some(client)) = (&page.page, self.client.clone()) else {
            return Task::none();
        };
        if !page
            .get(id)
            .is_some_and(|a| matches!(a.action, AutomationAction::Prompt { .. }))
        {
            return Task::none();
        }
        if page.reading_runs {
            page.refresh_runs = true;
            return Task::none();
        }
        if matches!(page.runs, Load::Idle) {
            page.runs = Load::Loading;
        }
        page.reading_runs = true;
        let id = id.clone();
        let runs = Task::perform(
            async move {
                let runs = client.scheduled_runs(&id).await.map_err(|e| said(&e));
                (id, runs)
            },
            |(id, runs)| schedule_message(ScheduleEvent::Runs(id, runs)),
        );
        self.requests.latest(super::Read::ScheduleRuns, runs)
    }

    /// Reads whether the server allows automations, where Harlo may change
    /// that, and lists the schedules.
    pub(super) fn load_schedules(&mut self) -> Task<Message> {
        let list = match self.client.clone() {
            Some(client) => {
                if !matches!(self.sheets.schedules.list, Load::Loaded(_)) {
                    self.sheets.schedules.list = Load::Loading;
                }
                let task = Task::perform(
                    async move { client.automations().await.map_err(|e| e.to_string()) },
                    |list| schedule_message(ScheduleEvent::Loaded(list)),
                );
                self.requests.latest(super::Read::ScheduleList, task)
            }
            None => Task::none(),
        };
        let Some(folder) = self.global_config().map(Path::to_path_buf) else {
            self.sheets.schedules.allowed = Load::Idle;
            return list;
        };
        let allowed = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || config::automations(&folder))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|read| read.map_err(|e| e.to_string()))
            },
            |read| schedule_message(ScheduleEvent::Allowed(read)),
        );
        Task::batch([list, self.requests.scoped(allowed)])
    }

    /// The folder a new schedule starts in: the one new sessions start in,
    /// or the first project's.
    fn schedule_folder(&self) -> Option<String> {
        self.new_folder
            .clone()
            .or_else(|| self.projects.first().map(|p| p.directory.clone()))
    }

    /// Allows automations in the server's global config, or stops allowing
    /// them.
    fn toggle_allowed(&mut self) -> Task<Message> {
        let folder = self.global_config().map(Path::to_path_buf);
        let page = &mut self.sheets.schedules;
        let (Load::Loaded(on), Some(folder)) = (&page.allowed, folder) else {
            return Task::none();
        };
        let on = !*on;
        page.allow_error = None;
        Task::perform(config::set_automations_later(folder, on), move |result| {
            schedule_message(ScheduleEvent::AllowedSet(
                result
                    .map(|()| on)
                    .map_err(|e| format!("Couldn't change harlo.json: {e}")),
            ))
        })
    }

    /// Creates the new schedule: a session for it first when it gets a new
    /// one, kept archived until the first run brings it back, or for good
    /// if the server refuses the schedule.
    fn create_schedule(&mut self) -> Task<Message> {
        let page = &mut self.sheets.schedules;
        if page.busy {
            return Task::none();
        }
        let draft = page.draft.clone();
        let missing = if draft.name.trim().is_empty() {
            Some("Give it a name.")
        } else if draft.time.trim().is_empty() {
            Some("Say when it runs.")
        } else if draft.prompt.trim().is_empty() {
            Some(draft.does.missing())
        } else if draft.folder.is_none() {
            Some("Choose a project.")
        } else if draft.recipe.is_some() && !matches!(page.timing, Load::Loaded(_)) {
            Some("Check the next run before enabling this recipe.")
        } else {
            None
        };
        if let Some(missing) = missing {
            page.error = Some(missing.to_owned());
            return Task::none();
        }
        let (Some(client), Some(folder)) = (self.client.clone(), draft.folder.clone()) else {
            return Task::none();
        };
        page.busy = true;
        page.error = None;
        Task::perform(
            async move { save_schedule(&client, draft, &folder).await },
            |created| {
                schedule_message(ScheduleEvent::Created(
                    created.map_err(|e: harlo_core::server::Error| said(&e)),
                ))
            },
        )
    }

    /// Pauses or resumes the schedule with `id` through `change`.
    fn change_schedule<F, Fut>(&mut self, id: String, change: F) -> Task<Message>
    where
        F: FnOnce(harlo_core::server::Client, String) -> Fut,
        Fut: Future<Output = Result<Automation, harlo_core::server::Error>> + Send + 'static,
    {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let page = &mut self.sheets.schedules;
        if page.busy {
            return Task::none();
        }
        page.busy = true;
        page.error = None;
        let future = change(client, id);
        Task::perform(
            async move { future.await.map_err(|e| said(&e)) },
            |result| schedule_message(ScheduleEvent::Changed(result)),
        )
    }

    /// Deletes the schedule with `id`.
    fn delete_schedule(&mut self, id: String) -> Task<Message> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let page = &mut self.sheets.schedules;
        page.busy = true;
        page.error = None;
        Task::perform(
            async move {
                let result = client.delete_automation(&id).await.map_err(|e| said(&e));
                (id, result)
            },
            |(id, result)| schedule_message(ScheduleEvent::Deleted(id, result)),
        )
    }
}

/// Creates the destination session, when needed, then enables the schedule.
async fn save_schedule(
    client: &harlo_core::server::Client,
    draft: Draft,
    folder: &str,
) -> Result<Automation, harlo_core::server::Error> {
    let name = draft.name.trim().to_owned();
    let text = draft.prompt.trim().to_owned();
    let trigger = draft.when.trigger(&draft.time);
    // Nobody is there to approve a command or code when it's
    // created, so it gets a session of its own whose rules
    // allow it: the user asked for it here.
    let (action, allowed) = match draft.does {
        Does::Shell => (
            NewAction::Shell(text.clone()),
            Some(Rule {
                action: "shell".to_owned(),
                resource: text,
                effect: RuleEffect::Allow,
            }),
        ),
        Does::Code => (
            NewAction::Code(text),
            Some(Rule::any("execute", RuleEffect::Allow)),
        ),
        Does::Prompt => (NewAction::Prompt(text), None),
    };
    let (session, made) = if let Some(id) = draft.session.filter(|_| allowed.is_none()) {
        (id, false)
    } else {
        let session = client.create_session(folder).await?;
        let configured = async {
            client.set_title(&session.id, &name).await?;
            if let Some(rule) = allowed {
                client.set_permissions(&session.id, &[rule]).await?;
            } else {
                if let Some(agent) = &draft.agent {
                    client.set_agent(&session.id, agent).await?;
                }
                if let Some(model) = draft.model {
                    client
                        .set_model(
                            &session.id,
                            &ModelRef {
                                provider_id: model.provider_id,
                                id: model.id,
                                variant: None,
                            },
                        )
                        .await?;
                }
            }
            Ok::<(), harlo_core::server::Error>(())
        }
        .await;
        if let Err(error) = configured {
            let _ = client.set_archived(&session.id, true).await;
            return Err(error);
        }
        (session.id, true)
    };
    let new = NewAutomation {
        name,
        session_id: Some(session.clone()),
        directory: None,
        trigger,
        action,
    };
    let created = client
        .create_automation_in_zone(&new, zone_arg(&draft.time_zone))
        .await;
    // Nothing uses it yet: it leaves the lists, and a prompt's comes back
    // with its first run. A command's or code's only holds its rule.
    if made && (created.is_err() || draft.does == Does::Prompt) {
        let _ = client.set_archived(&session, true).await;
    }
    created
}

/// An empty field means the scheduler should use its own time zone.
fn zone_arg(zone: &str) -> Option<&str> {
    let zone = zone.trim();
    (!zone.is_empty()).then_some(zone)
}

/// What the server said about a refused change, or the whole error when
/// it said nothing.
fn said(error: &harlo_core::server::Error) -> String {
    error
        .server_message()
        .map_or_else(|| error.to_string(), ToOwned::to_owned)
}

/// `event` as the app's message.
pub(crate) fn schedule_message(event: ScheduleEvent) -> Message {
    Message::Sheet(SheetEvent::Schedule(event))
}
