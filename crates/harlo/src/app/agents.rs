//! Settings → Agents: The server's agents, whether their commands run in
//! its sandbox, what it keeps from models, what a session may cost, and
//! the approvals it saved when someone chose "Allow always".

// Rust guideline compliant 2026-10-09

use std::path::Path;

use harlo_core::config::{self, SessionConfig};
use harlo_core::server::SavedApproval;

use crate::task::Task;

use super::sheets::{Event as SheetEvent, Load};
use super::{App, Message};

/// Something that happened on the saved approvals.
#[derive(Debug, Clone, PartialEq)]
pub enum ApprovalEvent {
    /// The server listed them, or couldn't.
    Loaded(Result<Vec<SavedApproval>, String>),
    /// Remove the approval at this place in the list.
    Remove(usize),
    /// Removing one ended.
    Removed(Result<(), String>),
    /// The server's sandbox setting, as read from its config.
    Sandbox(Result<bool, String>),
    /// Turn the sandbox for agents' commands on or off.
    ToggleSandbox,
    /// The sandbox was turned on or off, or why it couldn't be.
    SandboxSet(Result<bool, String>),
    /// What the server's config sets for every session, as read from it or
    /// just written there.
    SessionConfig(Result<SessionConfig, String>),
    /// Keep keys and passwords from models, or stop to.
    ToggleSecrets,
    /// Have sessions ask before they cost more than an amount, or stop to.
    ToggleLimit,
    /// The amount, in US dollars, as typed.
    LimitTyped(String),
    /// Let agents open apps on a hidden desktop, or stop to.
    ToggleHiddenDesktop,
    /// Why what is set for every session couldn't be changed.
    SessionConfigUnset(String),
}

/// What a session may cost, in US dollars, when the limit is turned on.
const FIRST_LIMIT: f64 = 5.0;

/// The amount in US dollars that `typed` says; none when it isn't one.
fn dollars(typed: &str) -> Option<f64> {
    let amount: f64 = typed.trim().trim_matches('$').trim().parse().ok()?;
    (amount > 0.0 && amount.is_finite()).then_some(amount)
}

/// The saved approvals Settings → Agents shows.
#[derive(Debug, Default)]
pub struct Approvals {
    /// Every saved approval, by project, then by what it allows.
    pub list: Load<Vec<SavedApproval>>,
    /// Why the last removal failed.
    pub error: Option<String>,
    /// Whether a removal is under way.
    pub busy: bool,
    /// Whether agents' commands run in the server's sandbox, once read.
    pub sandbox: Load<bool>,
    /// Why the sandbox couldn't be turned on or off.
    pub sandbox_error: Option<String>,
    /// What the server's config sets for every session, once read.
    pub session_config: Load<SessionConfig>,
    /// Why that couldn't be changed.
    pub session_config_error: Option<String>,
}

impl App {
    /// Handles `event` on the saved approvals.
    pub(super) fn approval_event(&mut self, event: ApprovalEvent) -> Task<Message> {
        let folder = self.global_config().map(Path::to_path_buf);
        let page = &mut self.sheets.approvals;
        match event {
            ApprovalEvent::Sandbox(read) => {
                page.sandbox = match read {
                    Ok(on) => Load::Loaded(on),
                    Err(why) => Load::Failed(why),
                };
            }
            ApprovalEvent::ToggleSandbox => {
                let (Load::Loaded(on), Some(folder)) = (&page.sandbox, folder) else {
                    return Task::none();
                };
                let on = !*on;
                page.sandbox_error = None;
                return Task::perform(config::set_sandbox_later(folder, on), move |result| {
                    approval_message(ApprovalEvent::SandboxSet(
                        result
                            .map(|()| on)
                            .map_err(|e| format!("Couldn't change harlo.json: {e}")),
                    ))
                });
            }
            ApprovalEvent::SandboxSet(Ok(on)) => page.sandbox = Load::Loaded(on),
            ApprovalEvent::SandboxSet(Err(why)) => page.sandbox_error = Some(why),
            ApprovalEvent::SessionConfig(read) => {
                page.session_config = match read {
                    Ok(set) => Load::Loaded(set),
                    Err(why) => Load::Failed(why),
                };
            }
            ApprovalEvent::ToggleSecrets => {
                return self.set_for_sessions(|set| set.hide_secrets = !set.hide_secrets);
            }
            ApprovalEvent::ToggleLimit => {
                return self.set_for_sessions(|set| {
                    set.spending_limit = match set.spending_limit {
                        Some(_) => None,
                        None => Some(FIRST_LIMIT),
                    };
                });
            }
            ApprovalEvent::LimitTyped(typed) => match dollars(&typed) {
                Some(amount) => {
                    return self.set_for_sessions(|set| set.spending_limit = Some(amount));
                }
                None => {
                    page.session_config_error =
                        Some("The limit is an amount in dollars, such as 5 or 2.50.".to_owned());
                }
            },
            ApprovalEvent::ToggleHiddenDesktop => {
                return self.set_for_sessions(|set| set.hidden_desktop = !set.hidden_desktop);
            }
            ApprovalEvent::SessionConfigUnset(why) => page.session_config_error = Some(why),
            ApprovalEvent::Loaded(result) => {
                page.list = match result {
                    Ok(mut list) => {
                        list.sort_by(|a, b| {
                            (&a.project_id, &a.action, &a.resource).cmp(&(
                                &b.project_id,
                                &b.action,
                                &b.resource,
                            ))
                        });
                        Load::Loaded(list)
                    }
                    Err(why) => Load::Failed(why),
                };
            }
            ApprovalEvent::Remove(index) => {
                let id = match &page.list {
                    Load::Loaded(list) => list.get(index).map(|a| a.id.clone()),
                    Load::Idle | Load::Loading | Load::Failed(_) => None,
                };
                let (Some(id), Some(client)) = (id, self.client.clone()) else {
                    return Task::none();
                };
                page.busy = true;
                page.error = None;
                return self.requests.scoped(Task::perform(
                    async move {
                        client
                            .remove_saved_approval(&id)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| approval_message(ApprovalEvent::Removed(result)),
                ));
            }
            ApprovalEvent::Removed(result) => {
                page.busy = false;
                page.error = result.err();
                return self.load_approvals();
            }
        }
        Task::none()
    }

    /// Lists the saved approvals again, and reads the server's sandbox
    /// setting where Harlo may change it.
    pub(super) fn load_approvals(&mut self) -> Task<Message> {
        let sandbox = Task::batch([self.load_sandbox(), self.load_session_config()]);
        let Some(client) = self.client.clone() else {
            self.sheets.approvals.list = Load::Idle;
            return sandbox;
        };
        if !matches!(self.sheets.approvals.list, Load::Loaded(_)) {
            self.sheets.approvals.list = Load::Loading;
        }
        let approvals = self.requests.scoped(Task::perform(
            async move { client.saved_approvals().await.map_err(|e| e.to_string()) },
            |result| approval_message(ApprovalEvent::Loaded(result)),
        ));
        Task::batch([approvals, sandbox])
    }

    /// Reads whether agents' commands run in the sandbox, from the config
    /// of the server on this computer.
    fn load_sandbox(&mut self) -> Task<Message> {
        self.sheets.approvals.sandbox_error = None;
        let Some(folder) = self.global_config().map(Path::to_path_buf) else {
            self.sheets.approvals.sandbox = Load::Idle;
            return Task::none();
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || config::sandbox(&folder))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|read| read.map_err(|e| e.to_string()))
            },
            |read| approval_message(ApprovalEvent::Sandbox(read)),
        )
    }

    /// Reads what the config of the server on this computer sets for every
    /// session.
    pub(super) fn load_session_config(&mut self) -> Task<Message> {
        self.sheets.approvals.session_config_error = None;
        let Some(folder) = self.global_config().map(Path::to_path_buf) else {
            self.sheets.approvals.session_config = Load::Idle;
            return Task::none();
        };
        Task::perform(SessionConfig::read_later(folder), |read| {
            approval_message(ApprovalEvent::SessionConfig(
                read.map_err(|e| e.to_string()),
            ))
        })
    }

    /// Changes what the config of the server on this computer sets for
    /// every session.
    fn set_for_sessions(&mut self, change: impl FnOnce(&mut SessionConfig)) -> Task<Message> {
        let folder = self.global_config().map(Path::to_path_buf);
        let page = &mut self.sheets.approvals;
        let (Load::Loaded(set), Some(folder)) = (&page.session_config, folder) else {
            return Task::none();
        };
        let mut set = *set;
        change(&mut set);
        page.session_config_error = None;
        Task::perform(set.write_later(folder), move |result| {
            approval_message(match result {
                Ok(()) => ApprovalEvent::SessionConfig(Ok(set)),
                Err(e) => {
                    ApprovalEvent::SessionConfigUnset(format!("Couldn't change harlo.json: {e}"))
                }
            })
        })
    }

    /// The name of the project with server ID `id`, as the sidebar shows
    /// it, or its folder.
    #[must_use]
    pub fn project_name_by_id(&self, id: &str) -> Option<String> {
        let project = self.workspace.project_by_id(id)?;
        let shown = self
            .projects
            .iter()
            .find(|p| p.directory == project.directory)
            .map(|p| p.name.clone());
        Some(
            shown
                .or_else(|| project.name.clone())
                .unwrap_or_else(|| project.directory.clone()),
        )
    }
}

/// `event` as the app's message.
fn approval_message(event: ApprovalEvent) -> Message {
    Message::Sheet(SheetEvent::Approval(event))
}
