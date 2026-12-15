//! The open agent's memory file, its filters, editor and single-step undo.
//!
//! Each write (including undo) must match the last file the server showed us.
//! A request belongs to one connection, project and file; switching discards
//! its reply, never rebasing an edit onto another file.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;

use harlo_core::recall::Embedding;
use harlo_core::server::{Error, MemoryChange, MemoryEntry, MemoryWorkspace, NoteScope};

use super::sheets::Load;
use super::{App, EventKind, Message, Panel, Section, Sheet};
use crate::task::Task;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum Editor {
    #[default]
    Closed,
    Note(Option<usize>),
    Merge(Vec<usize>),
    Markdown,
}

/// The shared memory browser, shown in the panel or Settings.
#[derive(Debug, Default)]
pub struct Memory {
    /// The selected file, including the exact version shown.
    pub file: Load<MemoryWorkspace>,
    /// Why the last change failed, if it did.
    pub error: Option<String>,
    pub(crate) editor: Editor,
    pub(crate) query: String,
    pub(crate) semantic: bool,
    vectors: Vec<Embedding>,
    meaning: Option<Embedding>,
    pub(crate) scope: Option<NoteScope>,
    pub(crate) selected: HashSet<String>,
    pub(crate) changing: bool,
    undo: Option<String>,
    connection: u64,
    project: Option<String>,
    serial: u64,
    // Only the sidebar follows the active session; Settings can browse any agent.
    panel_agent: Option<String>,
    stale: bool,
}

impl Memory {
    pub(super) fn close_editor(&mut self) {
        self.editor = Editor::Closed;
        self.error = None;
        self.selected.clear();
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    pub(crate) fn in_panel(&self) -> bool {
        self.panel_agent.is_some()
    }

    pub(crate) fn includes(&self, entry: &MemoryEntry) -> bool {
        !self.in_panel() || entry.project.is_none() || entry.project == self.project
    }

    fn loaded(&mut self, file: MemoryWorkspace) {
        self.vectors = file
            .entries
            .iter()
            .map(|entry| Embedding::new(&entry.note.text))
            .collect();
        self.file = Load::Loaded(file);
    }

    fn review(&mut self) {
        let Load::Loaded(file) = &self.file else {
            return;
        };
        let mut indices: Vec<_> = file
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| self.selected.contains(&e.note.id))
            .map(|(i, _)| i)
            .collect();
        let Some(&first) = indices.first() else {
            return;
        };
        let source = &file.entries[first];
        let compatible = |other: &MemoryEntry| {
            source.project == other.project
                && source.note.scope == other.note.scope
                && source.note.standing == other.note.standing
                && other.note.superseded_by.is_none()
        };
        if indices.iter().any(|&i| !compatible(&file.entries[i])) {
            self.error =
                Some("Choose active notes with the same project, scope and standing.".into());
            return;
        }
        if indices.len() == 1 {
            // A high similarity is a suggestion only: even opposite rules can
            // share almost all of their words. Never silently combine them.
            let closest = file
                .entries
                .iter()
                .enumerate()
                .filter(|(i, e)| *i != first && compatible(e))
                .map(|(i, _)| (i, self.vectors[first].similarity(&self.vectors[i])))
                .filter(|(_, score)| *score >= 0.80)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let Some((index, _)) = closest else {
                self.error = Some(
                    "No close match in this scope. Select multiple notes to merge them manually."
                        .into(),
                );
                return;
            };
            indices.push(index);
            indices.sort_unstable();
        }
        self.error = None;
        self.editor = Editor::Merge(indices);
    }

    pub(crate) fn visible<'a>(
        &self,
        file: &'a MemoryWorkspace,
    ) -> impl Iterator<Item = (usize, &'a MemoryEntry)> {
        let query = self.query.trim().to_lowercase();
        file.entries
            .iter()
            .enumerate()
            .filter(move |(index, entry)| {
                self.includes(entry)
                    && self.scope.is_none_or(|scope| scope == entry.note.scope)
                    && (query.is_empty()
                        || entry.note.text.to_lowercase().contains(&query)
                        || entry.section.to_lowercase().contains(&query)
                        || (entry.note.superseded_by.is_none()
                            && self
                                .meaning
                                .as_ref()
                                .is_some_and(|q| q.relevance(&self.vectors[*index]).is_some()))
                        || entry
                            .project
                            .as_ref()
                            .is_some_and(|id| id.to_lowercase().contains(&query)))
            })
    }

    fn search(&mut self, query: String) {
        self.meaning = if self.semantic {
            Embedding::query(&query)
        } else {
            None
        };
        self.query = query;
        self.selected.clear();
        self.error = None;
    }

    fn finish(&mut self, result: Result<Box<MemoryWorkspace>, String>, undoing: bool) {
        self.changing = false;
        match result {
            Ok(file) => {
                if let Load::Loaded(before) = &mut self.file {
                    self.undo = (!undoing).then(|| core::mem::take(&mut before.raw));
                }
                self.loaded(*file);
                if matches!(self.editor, Editor::Merge(_))
                    || (self.in_panel() && matches!(self.editor, Editor::Note(None)))
                {
                    self.search(String::new());
                }
                self.close_editor();
            }
            // Keep the editor (and its local draft) mounted, with its original
            // expected version. Retrying must never clobber a concurrent edit.
            Err(why) => self.error = Some(why),
        }
    }
}

/// Something that happened in the memory panel or Settings.
#[derive(Debug, Clone)]
pub enum MemoryEvent {
    /// The requested file arrived, or couldn't.
    Loaded(u64, Result<Box<MemoryWorkspace>, String>),
    /// Re-read the selected file.
    Refresh,
    /// The server switch was flipped.
    Toggle,
    /// The current project's switch was flipped.
    ToggleProject,
    /// A switch changed, or failed.
    Changed(u64, Result<(), String>),
    /// Open another agent's long-term memory.
    Agent(String),
    /// Open a workspace file, or today's journal.
    File(String),
    /// Filter by text, section or project ID.
    Search(String),
    /// Toggle related results for the open file.
    Semantic,
    /// Review a suggested pair or a selection before merging.
    Review,
    /// Show all, global or project entries.
    Scope(Option<NoteScope>),
    /// Toggle one result in the selection.
    Select(usize),
    /// Select all visible entries or clear the selection.
    SelectAll,
    /// Remove the selected entries together.
    Delete,
    /// Restore the file before the last change.
    Undo,
    /// Open a new note or edit the entry at this file index.
    Note(Option<usize>),
    /// Edit the entire Markdown file.
    Markdown,
    /// Discard this draft.
    Cancel,
    /// Submit the open editor.
    Save {
        /// Note text or the complete Markdown file.
        text: String,
        /// Section heading for an individual note.
        section: String,
        /// Scope for an individual note.
        scope: NoteScope,
        /// Whether the note is a standing convention.
        standing: bool,
    },
    /// The response to an edit, including whether it was an undo.
    Applied(u64, Result<Box<MemoryWorkspace>, String>, bool),
}

impl App {
    /// Refresh after an agent turn, without replacing an in-progress edit.
    pub(super) fn memory_changed(&mut self, event: &EventKind) {
        if let EventKind::Done { session_id, .. } = event
            && self.active.as_ref() == Some(session_id)
            && self.sheets.memory.in_panel()
        {
            self.sheets.memory.stale = true;
        }
    }

    /// Update the active project's switch without replacing a draft or search.
    pub(super) fn project_memory_changed(&mut self, enabled: bool) {
        self.context_action(super::ContextEvent::Refresh);
        if self.memory_current() {
            let memory = &mut self.sheets.memory;
            if let Load::Loaded(file) = &mut memory.file {
                file.project_enabled = enabled;
            }
            if memory.changing || matches!(memory.file, Load::Loading) {
                memory.stale = true;
            }
        }
    }

    pub(crate) fn memory_settings(&self) -> bool {
        self.sheets.open == Some(Sheet::Settings)
            && self.sheets.section == Section::Memory
            && self.sheets.query.trim().is_empty()
    }

    /// Follow the visible agent and project without polling or reading hidden panels.
    pub(super) fn follow_memory(&mut self) -> Task<Message> {
        if self.memory_settings() {
            self.sheets.memory.panel_agent = None;
        } else if !self.panel_shown(Panel::Memory) {
            self.sheets.memory.panel_agent = None;
            return Task::none();
        } else if !self.memory_current()
            || self.sheets.memory.panel_agent.as_deref() != Some(self.memory_agent())
        {
            self.sheets.memory.panel_agent = Some(self.memory_agent().to_owned());
            return self.load_memory();
        }
        let memory = &self.sheets.memory;
        if memory.stale
            && self.memory_current()
            && memory.editor == Editor::Closed
            && !memory.changing
            && let Load::Loaded(file) = &memory.file
        {
            // A background refresh keeps the user's active search.
            return self.request_memory(file.agent.clone(), file.path.clone());
        }
        Task::none()
    }

    /// Takes an event from the memory browser.
    pub(super) fn memory_event(&mut self, event: MemoryEvent) -> Task<Message> {
        if !self.memory_current() {
            return if matches!(event, MemoryEvent::Refresh) {
                self.load_memory()
            } else {
                Task::none()
            };
        }
        let memory = &mut self.sheets.memory;
        match event {
            MemoryEvent::Loaded(serial, result) if serial == memory.serial => {
                memory.changing = false;
                match result {
                    Ok(file) => memory.loaded(*file),
                    Err(why) => memory.file = Load::Failed(why),
                }
            }
            MemoryEvent::Applied(serial, result, undoing) if serial == memory.serial => {
                memory.finish(result, undoing);
            }
            MemoryEvent::Changed(serial, result) if serial == memory.serial => {
                memory.changing = false;
                match result {
                    Ok(()) => return self.refresh_memory(),
                    Err(why) => memory.error = Some(why),
                }
            }
            MemoryEvent::Loaded(..) | MemoryEvent::Applied(..) | MemoryEvent::Changed(..) => {}
            _ if memory.changing => {}
            MemoryEvent::Cancel => memory.close_editor(),
            MemoryEvent::Save {
                text,
                section,
                scope,
                standing,
            } => {
                let Load::Loaded(file) = &memory.file else {
                    return Task::none();
                };
                let change = match memory.editor {
                    Editor::Closed => return Task::none(),
                    Editor::Markdown => MemoryChange::Write { content: text },
                    Editor::Merge(ref indices) => MemoryChange::Merge {
                        ids: indices
                            .iter()
                            .map(|&i| file.entries[i].note.id.clone())
                            .collect(),
                        text,
                    },
                    Editor::Note(index) => {
                        if text.trim().is_empty() {
                            memory.error = Some("A note needs text.".into());
                            return Task::none();
                        }
                        let id = index.map(|i| file.entries[i].note.id.clone());
                        MemoryChange::Save {
                            id,
                            text,
                            scope,
                            section,
                            standing,
                        }
                    }
                };
                return self.write_memory(change, false);
            }
            _ if memory.editor != Editor::Closed => {}
            MemoryEvent::Refresh => return self.refresh_memory(),
            event => return self.browse_memory(event),
        }
        Task::none()
    }

    fn browse_memory(&mut self, event: MemoryEvent) -> Task<Message> {
        let memory = &mut self.sheets.memory;
        let Load::Loaded(file) = &memory.file else {
            return Task::none();
        };
        match event {
            MemoryEvent::Toggle | MemoryEvent::ToggleProject => {
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                let project = if matches!(event, MemoryEvent::ToggleProject) {
                    let Some(project) = memory.project.clone() else {
                        return Task::none();
                    };
                    Some((project, !file.project_enabled))
                } else {
                    None
                };
                let enabled = !file.enabled;
                memory.close_editor();
                memory.changing = true;
                memory.serial = memory.serial.wrapping_add(1);
                let serial = memory.serial;
                return Task::perform(
                    async move {
                        match project {
                            Some((id, on)) => client.set_project_memory(&id, on).await,
                            None => client.set_notes_on(enabled).await,
                        }
                        .map_err(|e| e.to_string())
                    },
                    move |result| Message::Memory(MemoryEvent::Changed(serial, result)),
                );
            }
            MemoryEvent::Agent(agent) if file.agents.contains(&agent) => {
                return self.open_memory_file(agent, "MEMORY.md".into());
            }
            MemoryEvent::File(path) => {
                let agent = file.agent.clone();
                return self.open_memory_file(agent, path);
            }
            MemoryEvent::Search(text) => memory.search(text),
            MemoryEvent::Semantic => {
                memory.semantic = !memory.semantic;
                memory.search(memory.query.clone());
            }
            MemoryEvent::Review if !memory.in_panel() => memory.review(),
            MemoryEvent::Scope(scope) => {
                memory.scope = scope;
                memory.selected.clear();
            }
            MemoryEvent::Select(index) => {
                memory.error = None;
                if let Some(entry) = file.entries.get(index)
                    && !memory.selected.remove(&entry.note.id)
                {
                    memory.selected.insert(entry.note.id.clone());
                }
            }
            MemoryEvent::SelectAll => {
                let matches: HashSet<_> = memory
                    .visible(file)
                    .map(|(_, e)| e.note.id.clone())
                    .collect();
                if memory.selected == matches {
                    memory.selected.clear();
                } else {
                    memory.selected = matches;
                }
            }
            MemoryEvent::Delete if !memory.selected.is_empty() => {
                let ids = memory.selected.iter().cloned().collect();
                return self.write_memory(MemoryChange::Delete { ids }, false);
            }
            MemoryEvent::Undo => {
                if let Some(content) = memory.undo.clone() {
                    return self.write_memory(MemoryChange::Write { content }, true);
                }
            }
            MemoryEvent::Note(index) if index.is_none_or(|i| i < file.entries.len()) => {
                memory.close_editor();
                memory.editor = Editor::Note(index);
            }
            MemoryEvent::Markdown => {
                memory.close_editor();
                memory.editor = Editor::Markdown;
            }
            _ => {}
        }
        Task::none()
    }

    fn write_memory(&mut self, change: MemoryChange, undoing: bool) -> Task<Message> {
        let memory = &mut self.sheets.memory;
        let Load::Loaded(file) = &memory.file else {
            return Task::none();
        };
        let Some(client) = self.client.clone() else {
            memory.error = Some("Not connected to the server.".into());
            return Task::none();
        };
        let (agent, path, expected) = (file.agent.clone(), file.path.clone(), file.raw.clone());
        let project = memory.project.clone();
        memory.error = None;
        memory.changing = true;
        memory.serial = memory.serial.wrapping_add(1);
        let serial = memory.serial;
        Task::perform(
            async move {
                client
                    .change_memory(&agent, &path, project.as_deref(), &expected, &change)
                    .await
                    .map(Box::new)
                    .map_err(|error| memory_error(&error))
            },
            move |result| Message::Memory(MemoryEvent::Applied(serial, result, undoing)),
        )
    }

    /// Whether this page still belongs to the current server and project.
    pub(crate) fn memory_current(&self) -> bool {
        let memory = &self.sheets.memory;
        self.requests.connection == memory.connection
            && self.notes_project() == memory.project.as_deref()
    }

    /// The project shown beside a saved note, including other projects' notes.
    pub(crate) fn memory_project_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.workspace
            .project_by_id(id)
            .map_or(id, |p| p.name.as_deref().unwrap_or(&p.directory))
    }

    /// The open session's project, or the current folder's.
    pub(crate) fn notes_project(&self) -> Option<&str> {
        self.active
            .as_deref()
            .and_then(|id| self.workspace.session(id))
            .map(|s| s.project_id.as_str())
            .or_else(|| {
                let folder = self.folder();
                let main = self
                    .projects
                    .iter()
                    .find(|p| p.worktrees.iter().any(|w| w.directory == folder))
                    .map_or(folder.as_str(), |p| p.directory.as_str());
                self.workspace.project(main).map(|p| p.id.as_str())
            })
            .filter(|id| !id.is_empty())
    }

    /// Opens the session agent's long-term memory.
    pub(super) fn load_memory(&mut self) -> Task<Message> {
        // A write to a different agent must not block switching the sidebar.
        if self.sheets.memory.changing
            && self.memory_current()
            && let Load::Loaded(file) = &self.sheets.memory.file
            && file.agent == self.memory_agent()
        {
            return Task::none();
        }
        self.sheets.memory.project = self.notes_project().map(str::to_owned);
        self.sheets.memory.connection = self.requests.connection;
        self.open_memory_file(self.memory_agent().to_owned(), "MEMORY.md".into())
    }

    fn memory_agent(&self) -> &str {
        let agent = self.active.as_deref().map_or_else(
            || self.new_agent.as_deref(),
            |id| self.workspace.session(id).and_then(|s| s.agent.as_deref()),
        );
        match agent {
            None | Some("build" | "") => "main",
            Some(id) => id,
        }
    }

    fn refresh_memory(&mut self) -> Task<Message> {
        let Load::Loaded(file) = &self.sheets.memory.file else {
            return self.load_memory();
        };
        self.open_memory_file(file.agent.clone(), file.path.clone())
    }

    fn open_memory_file(&mut self, agent: String, path: String) -> Task<Message> {
        self.sheets.memory.search(String::new());
        self.sheets.memory.scope = None;
        self.request_memory(agent, path)
    }

    fn request_memory(&mut self, agent: String, path: String) -> Task<Message> {
        let memory = &mut self.sheets.memory;
        memory.close_editor();
        memory.changing = false;
        memory.stale = false;
        memory.undo = None;
        memory.vectors.clear();
        memory.serial = memory.serial.wrapping_add(1);
        let serial = memory.serial;
        let Some(client) = self.client.clone() else {
            memory.file = Load::Failed("Not connected to the server yet.".into());
            return Task::none();
        };
        memory.file = Load::Loading;
        let project = memory.project.clone();
        Task::perform(
            async move {
                client
                    .memory_workspace(&agent, &path, project.as_deref())
                    .await
                    .map(Box::new)
                    .map_err(|error| memory_error(&error))
            },
            move |result| Message::Memory(MemoryEvent::Loaded(serial, result)),
        )
    }
}

fn memory_error(error: &Error) -> String {
    if error.is_not_found() || error.is_unavailable() {
        "Update the Harlo server to manage memory files.".into()
    } else {
        error.to_string()
    }
}
