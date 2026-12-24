//! The open session's menu: fork it, move it to another folder of its
//! project, export it to a file or import one, archive it, or delete it;
//! and forking from one of its prompts.
//!
//! The server does each; Harlo asks for the file or the confirmation, and
//! opens what comes of it.

// Rust guideline compliant 2026-10-09

use std::path::PathBuf;

use harlo_core::server::Client;
use harlo_core::timeline::Entry;
use harlo_core::workspace::Session;

use super::{App, Message, home_folder};
use crate::task::Task;

/// Something done from the open session's menu, or what came of it.
#[derive(Debug, Clone)]
pub enum SessionAction {
    /// Start a new session with a copy of the open one's history.
    Fork,
    /// Start a new session with the history before the prompt `key`, with
    /// that prompt in the composer to change and send again.
    ForkBefore(String),
    /// A fork or an import was made: open it, with the composer's text
    /// when there is one.
    Made(Result<Box<Session>, String>, Option<String>),
    /// Move the open session to another folder of its project.
    MoveTo(String),
    /// Ask where to save the open session's transcript.
    Export,
    /// Save the transcript of the session with this id to a file.
    ExportTo(String, PathBuf),
    /// Ask for a transcript to import.
    Import,
    /// Import the transcript in a file into this folder: the one of the
    /// session that was open when it was asked for.
    ImportFrom(String, PathBuf),
    /// Archive the open session: it leaves the lists but stays on the
    /// server.
    Archive,
    /// Ask before deleting the open session.
    AskDelete,
}

impl App {
    /// Folders of the open session's project it could move to, with their
    /// names: the project's own folder and its worktrees, less its own.
    #[must_use]
    pub fn move_targets(&self) -> Vec<(String, String)> {
        let Some(folder) = self
            .active
            .as_deref()
            .and_then(|id| self.workspace.session(id))
            .map(|s| s.directory.as_str())
        else {
            return Vec::new();
        };
        let Some(project) = self
            .projects
            .iter()
            .find(|p| p.directory == folder || p.worktrees.iter().any(|w| w.directory == folder))
        else {
            return Vec::new();
        };
        std::iter::once((project.directory.clone(), project.name.clone()))
            .chain(
                project
                    .worktrees
                    .iter()
                    .map(|w| (w.directory.clone(), w.name.clone())),
            )
            .filter(|(directory, _)| directory != folder)
            .collect()
    }

    /// Handles something done from the session's menu.
    pub(super) fn session_menu(&mut self, action: SessionAction) -> Task<Message> {
        if let SessionAction::Made(made, text) = action {
            return self.made(made, text);
        }
        // Each choice closes the menu; deleting asks first, in a dialog.
        self.picker = None;
        // Another session may have been opened while the file was chosen.
        match (action, self.client.clone()) {
            (SessionAction::ExportTo(id, path), Some(client)) => export(client, id, path),
            (SessionAction::ImportFrom(folder, path), Some(client)) => {
                self.requests.scoped(import(client, path, folder))
            }
            (action, _) => self.open_session_action(action),
        }
    }

    /// Does what was picked for the open session.
    fn open_session_action(&mut self, action: SessionAction) -> Task<Message> {
        let (Some(client), Some(id)) = (self.client.clone(), self.active.clone()) else {
            return Task::none();
        };
        match action {
            SessionAction::Fork => self.requests.scoped(fork(client, id, None, None)),
            SessionAction::ForkBefore(key) => {
                let text =
                    self.timeline_entries(&id).into_iter().flatten().find_map(
                        |entry| match entry {
                            Entry::Prompt { key: k, text, .. } if k == key => Some(text),
                            _ => None,
                        },
                    );
                self.requests.scoped(fork(client, id, Some(key), text))
            }
            SessionAction::MoveTo(folder) => {
                self.act(move |client, id| async move { client.move_session(&id, &folder).await })
            }
            SessionAction::Export => {
                let name = self
                    .workspace
                    .session(&id)
                    .and_then(|s| s.title.clone())
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| id.clone());
                ask_export(id, &name)
            }
            SessionAction::Import => ask_import(
                self.workspace
                    .session(&id)
                    .map_or_else(home_folder, |s| s.directory.clone()),
            ),
            SessionAction::Archive => {
                self.act(|client, id| async move { client.set_archived(&id, true).await })
            }
            SessionAction::AskDelete => self.ask(super::Asking::DeleteSession(id)),
            // (Handled above: they aren't about the open session.)
            SessionAction::Made(..)
            | SessionAction::ExportTo(..)
            | SessionAction::ImportFrom(..) => Task::none(),
        }
    }
}

/// Forks session `id`, whole or before message `before`; the fork opens
/// with `text` in its composer.
pub(super) fn fork(
    client: Client,
    id: String,
    before: Option<String>,
    text: Option<String>,
) -> Task<Message> {
    Task::perform(
        async move {
            let made = client.fork_session(&id, before.as_deref()).await;
            SessionAction::Made(
                made.map(Box::new)
                    .map_err(|e| format!("Couldn't fork: {e}")),
                text,
            )
        },
        Message::SessionMenu,
    )
}

/// Asks where to save session `id`, named `name`.
fn ask_export(id: String, name: &str) -> Task<Message> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Export session")
        .set_file_name(format!("{}.json", file_name(name)))
        .add_filter("Session", &["json"])
        .save_file();
    Task::future(async move {
        match file.await {
            Some(file) => {
                Message::SessionMenu(SessionAction::ExportTo(id, file.path().to_path_buf()))
            }
            None => Message::ClosePicker,
        }
    })
}

/// Saves session `id`'s transcript to `path`, whole: it's written beside
/// it first, then moved into place, so `path` never holds part of it.
fn export(client: Client, id: String, path: PathBuf) -> Task<Message> {
    Task::perform(
        async move {
            let transcript = client
                .export_session(&id)
                .await
                .map_err(|e| e.to_string())?;
            let mut part = path.clone().into_os_string();
            part.push(".part");
            let part = PathBuf::from(part);
            tokio::fs::write(&part, transcript)
                .await
                .map_err(|e| e.to_string())?;
            if let Err(e) = tokio::fs::rename(&part, &path).await {
                // The partial copy goes; the error says why.
                let _ = tokio::fs::remove_file(&part).await;
                return Err(e.to_string());
            }
            Ok(())
        },
        |done: Result<(), String>| {
            Message::Acted(done.map_err(|e| format!("Couldn't export: {e}")))
        },
    )
}

/// Asks for a transcript to import into `folder`.
fn ask_import(folder: String) -> Task<Message> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Import session")
        .add_filter("Session", &["json"])
        .pick_file();
    Task::future(async move {
        match file.await {
            Some(file) => {
                Message::SessionMenu(SessionAction::ImportFrom(folder, file.path().to_path_buf()))
            }
            None => Message::ClosePicker,
        }
    })
}

/// Imports the transcript in `path` into `folder`; it opens once made.
fn import(client: Client, path: PathBuf, folder: String) -> Task<Message> {
    Task::perform(
        async move {
            let made = async {
                let transcript = tokio::fs::read_to_string(&path)
                    .await
                    .map_err(|e| e.to_string())?;
                client
                    .import_session(&transcript, &folder)
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            SessionAction::Made(
                made.map(Box::new)
                    .map_err(|e| format!("Couldn't import: {e}")),
                None,
            )
        },
        Message::SessionMenu,
    )
}

impl App {
    /// Opens a fork or an import that was made, with `text` in the
    /// composer when there is some; or says why it wasn't.
    fn made(&mut self, made: Result<Box<Session>, String>, text: Option<String>) -> Task<Message> {
        match made {
            Ok(session) => {
                let id = session.id.clone();
                let fetches = self.workspace.upsert(*session);
                self.refresh();
                let open = self.open(id);
                if let Some(text) = text
                    && self.composer.as_str().is_empty()
                    && self.draft.is_empty()
                {
                    self.composer.set(&text);
                }
                Task::batch([open, self.fetch(fetches)])
            }
            Err(reason) => {
                self.send_error = Some(reason);
                Task::none()
            }
        }
    }
}

/// `title` as a file name: the characters file systems refuse become `-`.
fn file_name(title: &str) -> String {
    title
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect()
}
